//! `std.net` (section 19.11), the parts that came with the web server:
//!
//! - `tests/net/files.ppl`: `connection.send_file`;
//! - `tests/net/channels.ppl`: `std.shm` channels, messages with descriptors;
//! - `tests/net/many.ppl`: 1,000 connections to one echo server, each from
//!   a thread of its own and all open at the same time;
//! - `tests/net/tls.ppl`: `std.tls` and `std.http.client` against an HTTPS
//!   server in Python (`tls_server.py`, which needs the `cryptography`
//!   package) with its own certificate authority.
//!
//! - `tests/net/ssh.ppl`: `std.net.ssh` against an sshd that the test starts,
//!   where OpenSSH is installed.
//!
//! Each runs with each memory manager and must print its `.out` file, with
//! nothing left in memory at the end.
//!
//! `send_file` is in the standard library of the compiler written in PPL
//! only, so these tests use that compiler: the one that `PPLC_TEST_BIN`
//! names, or one built from `selfhost/` when that is not set.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// The memory managers (section 12.7).
const MANAGERS: [&str; 3] = ["rc", "check", "tiered"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/net")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The compiler written in PPL.
fn compiler() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        if let Ok(exe) = std::env::var("PPLC_TEST_BIN") {
            return exe.into();
        }
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-net");
        let out = Command::new(env!("CARGO_BIN_EXE_pplc"))
            .args(["-c", ".", "-o"])
            .arg(&exe)
            .current_dir(root().join("selfhost"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "building selfhost failed:\n{}",
            text(&out.stderr)
        );
        exe
    })
}

/// Builds a test program with a memory manager and runs it: what it
/// printed. Nothing may stay in memory at its end.
fn run(name: &str, memory: &str) -> String {
    run_with(name, memory, &[])
}

fn run_with(name: &str, memory: &str, env: &[(&str, String)]) -> String {
    let work = std::env::temp_dir().join(format!("pplc-net-{}-{}-{}", name, memory, std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let exe = work.join(name);
    let built = Command::new(compiler())
        .args(["build", &format!("{}.ppl", name), &format!("--memory={}", memory), "-o"])
        .arg(&exe)
        .current_dir(data())
        .output()
        .unwrap();
    assert!(built.status.success(), "{} with {}:\n{}", name, memory, text(&built.stderr));
    let out = Command::new(&exe)
        .env("PPL_LEAKCHECK", "1")
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&work);
    let err = text(&out.stderr);
    assert!(out.status.success(), "{} with {}: {}\n{}", name, memory, out.status, err);
    assert!(err.contains("ppl leak check: 0 live"), "{} with {}:\n{}", name, memory, err);
    text(&out.stdout)
}

fn same_with_each_manager(name: &str) {
    let want = std::fs::read_to_string(data().join(format!("{}.out", name))).unwrap();
    for memory in MANAGERS {
        let got = run(name, memory);
        assert!(got == want, "{} with {}\n--- want\n{}\n--- got\n{}", name, memory, want, got);
    }
}

#[test]
fn a_channel_carries_descriptors() {
    same_with_each_manager("channels");
}

#[test]
fn a_file_is_sent_over_a_connection() {
    same_with_each_manager("files");
}

#[test]
fn a_thousand_connections_at_once() {
    same_with_each_manager("many");
}

#[test]
fn tls_and_fetch_check_certificates() {
    let dir = std::env::temp_dir().join(format!("pplc-net-tls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut server = Command::new("python3").arg(data().join("tls_server.py")).arg(&dir).spawn().unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !dir.join("port").exists() {
        assert!(std::time::Instant::now() < until, "the HTTPS server did not start");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let port = std::fs::read_to_string(dir.join("port")).unwrap();
    let want = std::fs::read_to_string(data().join("tls.out")).unwrap();
    let env = [("TLS_PORT", port.clone()), ("SSL_CERT_FILE", dir.join("ca.pem").display().to_string())];
    for memory in MANAGERS {
        let got = run_with("tls", memory, &env);
        assert!(got == want, "tls with {}\n--- want\n{}\n--- got\n{}", memory, want, got);
    }
    // Without the authority, nothing is trusted.
    let got = run_with("tls", "rc", &[("TLS_PORT", port), ("SSL_CERT_FILE", "/nonexistent".into())]);
    assert!(got.starts_with("error: the certificate of localhost:") && got.contains("cannot be trusted"), "{}", got);
    let _ = server.kill();
    let _ = server.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `std.net.ssh` against a real sshd on 127.0.0.1, with keys made here. It
/// runs as this user, whose shell runs the commands.
#[test]
fn ssh_logs_in_and_opens_tunnels() {
    let sshd = ["/usr/sbin/sshd", "/usr/local/sbin/sshd", "/usr/bin/sshd"].iter().find(|p| Path::new(p).exists());
    let (Some(sshd), true) = (sshd, Command::new("ssh").arg("-V").output().is_ok()) else {
        eprintln!("skipped: OpenSSH is not installed");
        return;
    };
    let want = std::fs::read_to_string(data().join("ssh.out")).unwrap();
    for memory in MANAGERS {
        let dir = std::env::temp_dir().join(format!("pplc-ssh-{}-{}", memory, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.display();
        for (name, phrase) in [("host", ""), ("id", ""), ("locked", "it's a phrase"), ("other", "")] {
            let made = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", phrase, "-f"]).arg(dir.join(name)).status().unwrap();
            assert!(made.success());
        }
        let public = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
        std::fs::write(dir.join("auth"), public("id.pub") + &public("locked.pub")).unwrap();
        // As root it wants this folder of its own.
        let _ = std::fs::create_dir_all("/run/sshd");
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        std::fs::write(
            dir.join("sshd_config"),
            format!("Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/host\nAuthorizedKeysFile {d}/auth\nStrictModes no\nUsePAM no\nPidFile none\nSubsystem sftp internal-sftp\nPerSourcePenalties no\n"),
        )
        .unwrap();
        std::fs::write(
            dir.join("config"),
            format!("UserKnownHostsFile {d}/known\nGlobalKnownHostsFile /dev/null\nHost there\n  HostName 127.0.0.1\n  Port {port}\n  LocalForward 127.0.0.1:1 127.0.0.1:1\n"),
        )
        .unwrap();
        let start = || Command::new(sshd).args(["-D", "-f"]).arg(dir.join("sshd_config")).arg("-E").arg(dir.join("log")).spawn().unwrap();
        let mut server = start();
        std::thread::sleep(std::time::Duration::from_millis(500));
        // The test fails to log in on purpose, which newer ones punish; older
        // ones do not know the option and end.
        if server.try_wait().unwrap().is_some() {
            let config = std::fs::read_to_string(dir.join("sshd_config")).unwrap().replace("PerSourcePenalties no\n", "");
            std::fs::write(dir.join("sshd_config"), config).unwrap();
            server = start();
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(std::time::Instant::now() < until, "sshd does not start:\n{}", public("log"));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // Two servers that send back what comes.
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let echo = tcp.local_addr().unwrap().port();
        let unix = std::os::unix::net::UnixListener::bind(dir.join("echo.sock")).unwrap();
        std::thread::spawn(move || {
            for c in tcp.incoming().flatten() {
                std::thread::spawn(move || std::io::copy(&mut c.try_clone().unwrap(), &mut &c));
            }
        });
        std::thread::spawn(move || {
            for c in unix.incoming().flatten() {
                std::thread::spawn(move || std::io::copy(&mut c.try_clone().unwrap(), &mut &c));
            }
        });
        let runtime = dir.join("run");
        std::fs::create_dir(&runtime).unwrap();
        let got = run_with("ssh", memory, &[("SSH_DIR", d.to_string()), ("ECHO_PORT", echo.to_string()), ("XDG_RUNTIME_DIR", runtime.display().to_string())]);
        let _ = server.kill();
        let _ = server.wait();
        let left = std::fs::read_dir(&runtime).unwrap().count();
        assert!(got == want, "ssh with {}\n--- want\n{}\n--- got\n{}\n--- sshd\n{}", memory, want, got, public("log"));
        assert_eq!(left, 0, "folders of a session are left with {}", memory);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
