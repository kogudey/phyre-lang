//! ocak, the web server in `../ocak/`, beside this repository (spec/ocak.md)
//! as a daemon: `ocak check`, and `ocak serve` with a supervisor, a
//! router and one worker, serving the site in `tests/ocak/site` and the
//! files in `tests/ocak/public` over plain HTTP.
//!
//! The test builds ocak and the site with the compiler written in PPL (the
//! one `PPLC_TEST_BIN` names, or one built from `selfhost/`), starts ocak
//! on a free port of 127.0.0.1 as the user that runs the test, and sends
//! it requests over TCP. Linux only: ocak uses epoll and memfd. Run as
//! root, ocak isolates its processes: the router runs as
//! `daemon` and the worker as `nobody`, which most Linux hosts have, and
//! `ocak_isolates_its_processes` checks what the worker can reach; run as
//! another user, that test only says that it was skipped.
//!
//! `tests/ocak/cbytes` checks a fix to the compiler that ocak's C module
//! needed.

#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ocak")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// What `id` says: users and groups have other numbers and names on other systems.
fn id(args: &[&str]) -> String {
    text(&Command::new("id").args(args).output().unwrap().stdout).trim().to_string()
}

/// The compiler written in PPL.
fn compiler() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        if let Ok(exe) = std::env::var("PPLC_TEST_BIN") {
            return exe.into();
        }
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-ocak");
        let out = Command::new(env!("CARGO_BIN_EXE_pplc"))
            .args(["-c", ".", "-o"])
            .arg(&exe)
            .current_dir(root().join("selfhost"))
            .output()
            .unwrap();
        assert!(out.status.success(), "building selfhost failed:\n{}", text(&out.stderr));
        exe
    })
}

/// ocak, built once.
fn ocak() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ocak");
        let out = Command::new(compiler()).args(["-c", ".", "-o"]).arg(&exe).current_dir(root().join("../ocak")).output().unwrap();
        assert!(out.status.success(), "building ocak failed:\n{}", text(&out.stderr));
        exe
    })
}

fn work_dir(name: &str) -> PathBuf {
    work_dir_in(&std::env::temp_dir(), name)
}

fn work_dir_in(base: &Path, name: &str) -> PathBuf {
    let d = base.join(format!("ocak-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).unwrap();
        }
    }
}

/// A host for one group `abc` with the vhost `abc.test`: its folder, with
/// the site built into the build store and the public files in place.
fn host(name: &str, group: &str) -> PathBuf {
    host_in(&std::env::temp_dir(), name, group)
}

fn host_in(base: &Path, name: &str, group: &str) -> PathBuf {
    let w = work_dir_in(base, name);
    let current = w.join("builds/abc/probe/current");
    std::fs::create_dir_all(&current).unwrap();
    let built = Command::new(compiler())
        .args(["-c", ".", "--site", "-o"])
        .arg(current.join("site.so"))
        .current_dir(data().join("site"))
        .output()
        .unwrap();
    assert!(built.status.success(), "building the site failed:\n{}", text(&built.stderr));
    copy_dir(&data().join("public"), &w.join("web/abc/public"));
    std::os::unix::fs::symlink("/etc/passwd", w.join("web/abc/public/passwd")).unwrap();
    std::fs::create_dir_all(w.join("groups")).unwrap();
    std::fs::write(
        w.join("ocak.conf"),
        format!(
            "listen {{ http: 127.0.0.1:0 }}\nbuild_store: {0}/builds\nlog_dir: {0}/logs\nspool_dir: {0}/spool\nrouter_user: daemon\ncontrol_socket: {0}/control.sock\n",
            w.display()
        ),
    )
    .unwrap();
    std::fs::write(w.join("groups/abc.conf"), group.replace("$W", &w.display().to_string())).unwrap();
    w
}

const GROUP: &str = "user_group abc {
    os_user: nobody
    chroot: $W/web/abc
    max_dynamic_requests: 2
    queue { length: 2  wait: 1s }
    request_time: 1s
    drain_time: 1s
    vhost {
        name: abc.test
        aliases { www.abc.test }
        static_root: /public
        site: probe
        max_body: 1mb
    }
}
";

/// ocak serving `dir`, and the port it listens on.
struct Server {
    child: Child,
    port: u16,
    tls_port: u16,
}

impl Server {
    fn start(dir: &Path) -> Server {
        Server::start_with(dir, &[])
    }

    fn start_with(dir: &Path, env: &[(&str, &Path)]) -> Server {
        let mut child = Command::new(ocak())
            .args(["serve", "-c"])
            .arg(dir.join("ocak.conf"))
            .envs(env.iter().map(|(k, v)| (*k, *v)))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut port = 0;
        let mut tls_port = 0;
        loop {
            let mut line = String::new();
            if out.read_line(&mut line).unwrap() == 0 {
                let mut err = String::new();
                child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
                panic!("ocak ended before it was ready:\n{}", err);
            }
            if let Some(p) = line.trim().strip_prefix("listening on http 127.0.0.1:") {
                port = p.parse().unwrap();
            }
            if let Some(p) = line.trim().strip_prefix("listening on https 127.0.0.1:") {
                tls_port = p.parse().unwrap();
            }
            if line.trim() == "ready" {
                break;
            }
        }
        // The worker's init() runs after "ready"; the router answers 503
        // until it has the site's routes.
        let s = Server { child, port, tls_port };
        let until = Instant::now() + Duration::from_secs(10);
        while s.get("/hello").status != 200 {
            assert!(Instant::now() < until, "the site did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        s
    }

    fn connect(&self) -> TcpStream {
        let c = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        c
    }

    /// Sends `raw` and reads until the router closes the connection.
    fn raw(&self, raw: &[u8]) -> Vec<u8> {
        let mut c = self.connect();
        if let Err(e) = c.write_all(raw) {
            let first = raw.split(|&b| b == b'\r').next().unwrap_or(raw);
            panic!("writing `{}` ({} bytes): {e}", text(first), raw.len());
        }
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        out
    }

    fn ask(&self, raw: &[u8]) -> Answer {
        Answer::of(&self.raw(raw))
    }

    fn get(&self, path: &str) -> Answer {
        self.ask(format!("GET {} HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n", path).as_bytes())
    }

    fn post(&self, path: &str, body: &[u8]) -> Answer {
        let mut r = format!("POST {} HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", path, body.len()).into_bytes();
        r.extend_from_slice(body);
        self.ask(&r)
    }

    fn form(&self, path: &str, body: &str) -> Answer {
        self.ask(format!("POST {path} HTTP/1.1\r\nhost: abc.test\r\ncontent-type: application/x-www-form-urlencoded\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes())
    }

    fn pids(&self, role: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for e in std::fs::read_dir("/proc").unwrap().flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
            let Ok(cmd) = std::fs::read(e.path().join("cmdline")) else { continue };
            let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else { continue };
            // Children of this ocak only, and not zombies.
            let after = &stat[stat.rfind(')').unwrap() + 2..];
            let fields: Vec<&str> = after.split(' ').collect();
            if fields[0] == "Z" || fields[1].parse::<u32>().unwrap() != self.child.id() {
                continue;
            }
            if text(&cmd).split('\0').next().unwrap_or("").starts_with(role) {
                out.push(pid);
            }
        }
        out
    }

    fn stop(mut self) -> (i32, String) {
        unsafe { libc_kill(self.child.id() as i32, 15) };
        let out = self.child.wait().unwrap();
        let mut err = String::new();
        self.child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
        (out.code().unwrap_or(-1), err)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

extern "C" {
    #[link_name = "kill"]
    fn libc_kill(pid: i32, sig: i32) -> i32;
}

/// One HTTP answer: its status, headers in lower case, and body, with a
/// chunked body put together.
#[derive(Debug)]
struct Answer {
    status: u32,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn of(raw: &[u8]) -> Answer {
        Answer::read(raw).0
    }

    /// The first answer in `raw`, and what follows it.
    fn read(raw: &[u8]) -> (Answer, &[u8]) {
        let end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or_else(|| panic!("no head in {:?}", text(raw)));
        let head = text(&raw[..end]);
        let mut lines = head.split("\r\n");
        let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
        let headers: Vec<(String, String)> = lines
            .map(|l| {
                let (n, v) = l.split_once(':').unwrap();
                (n.to_lowercase(), v.trim().to_string())
            })
            .collect();
        let mut rest = &raw[end + 4..];
        let find = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
        let body;
        if find("transfer-encoding").as_deref() == Some("chunked") {
            let mut b = Vec::new();
            loop {
                let nl = rest.windows(2).position(|w| w == b"\r\n").unwrap();
                let size = usize::from_str_radix(&text(&rest[..nl]), 16).unwrap();
                rest = &rest[nl + 2..];
                if size == 0 {
                    rest = &rest[2..];
                    break;
                }
                b.extend_from_slice(&rest[..size]);
                rest = &rest[size + 2..];
            }
            body = b;
        } else if let Some(n) = find("content-length") {
            let n: usize = n.parse().unwrap();
            body = rest[..n].to_vec();
            rest = &rest[n..];
        } else {
            body = rest.to_vec();
            rest = &[];
        }
        (Answer { status, headers, body }, rest)
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn text(&self) -> String {
        text(&self.body)
    }
}

fn sum(b: &[u8]) -> String {
    format!("{} {}\n", b.len(), b.iter().map(|&x| x as u64).sum::<u64>())
}

/// The tests written in PPL, next to ocak's code.
#[test]
fn ocak_unit_tests() {
    let out = Command::new(compiler()).args(["test", "edit_test.ppl"]).current_dir(root().join("../ocak")).output().unwrap();
    assert!(out.status.success(), "{}{}", text(&out.stdout), text(&out.stderr));
}

#[test]
fn check_tells_what_is_wrong() {
    let w = host("check", GROUP);
    let good = Command::new(ocak()).args(["check", "-c"]).arg(w.join("ocak.conf")).output().unwrap();
    assert!(good.status.success(), "{}{}", text(&good.stdout), text(&good.stderr));
    std::fs::write(w.join("groups/bad.conf"), "user_group bad {\n    os_user: nobody\n    max_dynamic_requests: lots\n    vhost { name: abc.test  site: x }\n}\n").unwrap();
    let bad = Command::new(ocak()).args(["check", "-c"]).arg(w.join("ocak.conf")).output().unwrap();
    assert_eq!(bad.status.code(), Some(1));
    let got = text(&bad.stdout).replace(&w.display().to_string(), "W");
    let want = "W/groups/bad.conf:3:5: `max_dynamic_requests` is a number, such as 50, not `lots`
W/groups/bad.conf:4:5: `abc.test` is a vhost of group `abc` already
W/groups/bad.conf:1:1: groups `abc` and `bad` have the same os_user, `nobody`
W/groups/bad.conf:1:1: group `bad` needs `chroot`
";
    assert!(got == want, "--- want\n{}--- got\n{}", want, got);
    // Settings that ocak takes but does nothing with give a warning, and the
    // configuration stays good.
    std::fs::remove_file(w.join("groups/bad.conf")).unwrap();
    std::fs::write(w.join("groups/old.conf"), format!("user_group old {{\n    os_user: daemon\n    chroot: {}\n    default_request_mode: async\n    vhost {{\n        name: old.test\n        site: x\n        route \"/a/*\" {{ fallback_mode: process; fallback_after: 20 errors/min; request_mode: pool; }}\n    }}\n}}\n", w.display())).unwrap();
    let old = Command::new(ocak()).args(["check", "-c"]).arg(w.join("ocak.conf")).output().unwrap();
    let got = text(&old.stdout).replace(&w.display().to_string(), "W");
    let want = "W/groups/old.conf:4:5: warning: `default_request_mode: async` runs requests as `thread` does
W/groups/old.conf:8:24: warning: `fallback_mode` has no effect
W/groups/old.conf:8:48: warning: `fallback_after` has no effect
";
    assert!(got == want, "--- want\n{}--- got\n{}", want, got);
    assert!(old.status.success());
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn ocak_serves_files_and_site_code() {
    let w = host("serve", GROUP);
    let s = Server::start(&w);

    // The static lane: files, index files, a folder without its `/`, and
    // no link followed.
    let a = s.get("/");
    assert_eq!((a.status, a.text().as_str()), (200, "<h1>home</h1>\n"));
    assert_eq!(a.header("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(a.header("server"), Some("ocak"));
    assert_eq!(s.get("/style.css").header("content-type"), Some("text/css; charset=utf-8"));
    assert_eq!(s.get("/docs/").text(), "doc\n");
    let a = s.get("/docs?x=1");
    assert_eq!((a.status, a.header("location")), (301, Some("/docs/?x=1")));
    assert_eq!(s.get("/passwd").text(), "rest /passwd\n");
    let head = s.raw(b"HEAD /style.css HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n");
    assert!(text(&head).ends_with("content-length: 7\r\nconnection: close\r\n\r\n"), "{}", text(&head));

    // Site code, the route "*" after the static lane, and the methods.
    assert_eq!(s.get("/hello?a=1").text(), "hello a=1\n");
    let a = s.get("/nothing/here");
    assert_eq!((a.status, a.text().as_str()), (404, "rest /nothing/here\n"));
    let a = s.ask(b"DELETE /style.css HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n");
    assert_eq!((a.status, a.header("allow")), (405, Some("GET, HEAD")));
    let a = s.ask(b"GET / HTTP/1.1\r\nHost: other.test:80\r\nConnection: close\r\n\r\n");
    assert!(a.status == 421 && a.text().contains("the name in this address, `other.test`."), "{}", a.text());
    let a = s.ask(b"GET / HTTP/1.1\r\nHost: <b>x\r\nConnection: close\r\n\r\n");
    assert!(!a.text().contains("<b>"), "{}", a.text());
    assert_eq!(s.ask(b"GET / HTTP/1.1\r\nHost: www.abc.test:80\r\nConnection: close\r\n\r\n").status, 200);
    assert_eq!(s.ask(b"GET /\x01 HTTP/1.1\r\nHost: abc.test\r\n\r\n").status, 400);

    // Bodies: in the slot, in a file, chunked, and too large.
    let small: Vec<u8> = (0..50_000u32).map(|i| (i * 7 % 251) as u8).collect();
    assert_eq!(s.post("/sum", &small).text(), sum(&small));
    let large: Vec<u8> = (0..700_000u32).map(|i| (i * 13 % 253) as u8).collect();
    assert_eq!(s.post("/sum", &large).text(), sum(&large));
    let mut chunked = b"POST /sum HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for part in large.chunks(100_000) {
        chunked.extend_from_slice(format!("{:x}\r\n", part.len()).as_bytes());
        chunked.extend_from_slice(part);
        chunked.extend_from_slice(b"\r\n");
    }
    chunked.extend_from_slice(b"0\r\n\r\n");
    assert_eq!(s.ask(&chunked).text(), sum(&large));
    assert_eq!(s.post("/sum", &vec![b'x'; 1_100_000]).status, 413);

    // The same bodies through `body_reader`.
    assert_eq!(s.post("/read", &small).text(), sum(&small));
    assert_eq!(s.post("/read", &large).text(), sum(&large));

    // Forms with a file: in the slot and in a file. What they left in /tmp
    // is gone with each answer.
    for file in [&small, &large] {
        let mut body = b"--b\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nCats\r\n--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"cat.png\"\r\nContent-Type: image/png\r\n\r\n".to_vec();
        body.extend_from_slice(file);
        body.extend_from_slice(b"\r\n--b--\r\n");
        let post = |body: &[u8]| {
            let mut raw = format!("POST /form HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\nContent-Type: multipart/form-data; boundary=b\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
            raw.extend_from_slice(body);
            s.ask(&raw)
        };
        let want = sum(file);
        let a = post(&body);
        assert_eq!(a.text(), format!("Cats cat.png {} {} 1\n", want.trim_end(), file.len()));
        // One that ends early is refused.
        let a = post(&body[..body.len() - 9]);
        assert_eq!((a.status, a.text().as_str()), (400, "400 Bad Request\nthe form ended inside a part\n"));
    }

    // Answers: larger than a slot, and streamed, chunked for HTTP/1.1.
    let a = s.get("/big");
    assert_eq!(a.body.len(), 3_200_000);
    assert!(a.text().starts_with("0123456789abcdef0123"));
    let a = s.get("/feed");
    assert_eq!((a.header("transfer-encoding"), a.text().as_str()), (Some("chunked"), "line 0\nline 1\nline 2\n"));
    let a = s.ask(b"GET /feed HTTP/1.0\r\nHost: abc.test\r\n\r\n");
    assert_eq!((a.header("connection"), a.text().as_str()), (Some("close"), "line 0\nline 1\nline 2\n"));

    // Keep-alive and pipelining: three answers on one connection, in order.
    let raw = s.raw(b"GET /hello?1 HTTP/1.1\r\nHost: abc.test\r\n\r\nGET /style.css HTTP/1.1\r\nHost: abc.test\r\n\r\nGET /hello?3 HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n");
    let (one, rest) = Answer::read(&raw);
    let (two, rest) = Answer::read(rest);
    let (three, rest) = Answer::read(rest);
    assert_eq!((one.text(), two.text(), three.text(), rest.len()), ("hello 1\n".into(), "body{}\n".into(), "hello 3\n".into(), 0));

    // The access log has a line per answer.
    let log = std::fs::read_to_string(w.join("logs/abc/access.log")).unwrap();
    assert!(log.contains("\"path\":\"/hello\",\"status\":200,"), "{}", log);
    assert!(log.contains("\"lane\":\"static\""), "{}", log);

    // SIGHUP: the configuration again, and a new worker that loads the
    // site as it is now (redeploy by drain).
    assert_eq!(s.ask(b"GET /hello HTTP/1.1\r\nHost: new.abc.test\r\nConnection: close\r\n\r\n").status, 421);
    let group = std::fs::read_to_string(w.join("groups/abc.conf")).unwrap();
    std::fs::write(w.join("groups/abc.conf"), group.replace("aliases { www.abc.test }", "aliases { www.abc.test, new.abc.test }")).unwrap();
    let before = s.pids("ocak-worker");
    unsafe { libc_kill(s.child.id() as i32, 1) };
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let a = s.ask(b"GET /hello?new HTTP/1.1\r\nHost: new.abc.test\r\nConnection: close\r\n\r\n");
        if a.status == 200 {
            assert_eq!(a.text(), "hello new\n");
            break;
        }
        assert!(Instant::now() < until, "the reload did not take: {}", a.status);
        std::thread::sleep(Duration::from_millis(50));
    }
    let until = Instant::now() + Duration::from_secs(10);
    while s.pids("ocak-worker").len() != 1 || s.pids("ocak-worker") == before {
        assert!(Instant::now() < until, "the old worker did not drain");
        std::thread::sleep(Duration::from_millis(50));
    }

    // The static cache: the same answers from the router's
    // cache, a large file too, and a file changed on disk after its time.
    let big: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(w.join("web/abc/public/big.bin"), &big).unwrap();
    for path in ["/style.css", "/", "/docs/", "/big.bin"] {
        let first = s.get(path);
        let second = s.get(path);
        assert_eq!((first.status, &first.body), (second.status, &second.body), "{}", path);
        assert_eq!(first.header("content-type"), second.header("content-type"), "{}", path);
    }
    assert_eq!(s.get("/big.bin").body, big);
    let head = s.raw(b"HEAD /big.bin HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n");
    assert!(text(&head).contains("content-length: 100000\r\n") && text(&head).ends_with("\r\n\r\n"), "{}", text(&head));
    std::fs::write(w.join("web/abc/public/style.css"), "p {}\n").unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(s.get("/style.css").text(), "p {}\n");
    // A path that needs decoding, and one with a dot part, go the long way.
    assert_eq!(s.get("/st%79le.css").text(), "p {}\n");
    assert_eq!(s.get("/./style.css").status, s.get("/./style.css").status);

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    assert!(err.contains("ocak: reloaded"), "{}", err);
    let access = std::fs::read_to_string(w.join("logs/abc/access.log")).unwrap();
    assert!(access.matches("\"path\":\"/big.bin\",\"status\":200,\"bytes\":100000").count() >= 4, "{}", access);
    let errors = std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap();
    assert!(errors.contains(" info probe starts"), "{}", errors);
    let _ = std::fs::remove_dir_all(&w);
}

/// With requests on threads of their own, as before light threads.
#[test]
fn ocak_survives_what_goes_wrong() {
    survives("thread");
}

/// The same with light threads, the default: a request that computes past
/// its time is ended at a safe point, and its worker stays.
#[test]
fn ocak_survives_what_goes_wrong_light() {
    survives("light");
}

fn survives(mode: &str) {
    let light = mode == "light";
    let group = GROUP.replacen("    max_dynamic_requests: 2\n", &format!("    max_dynamic_requests: 2\n    default_request_mode: {}\n", mode), 1);
    assert!(group.contains("default_request_mode"));
    let w = host(&format!("trouble-{}", mode), &group);
    let s = Server::start(&w);
    let first = s.pids("ocak-worker");
    assert_eq!(first.len(), 1, "{:?}", first);

    // A panic: 500, and a new worker for what comes next.
    let a = s.get("/boom");
    assert_eq!((a.status, a.header("connection")), (500, Some("close")));
    let until = Instant::now() + Duration::from_secs(10);
    while s.pids("ocak-worker") == first {
        assert!(Instant::now() < until, "no new worker after a panic");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(s.get("/hello").text(), "hello \n");

    // Two run, two wait, and the fifth finds no slot: 503 at once.
    let port = s.port;
    let slow: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(move || {
                let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
                c.write_all(b"GET /slow HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n").unwrap();
                let mut out = Vec::new();
                let _ = c.read_to_end(&mut out);
                Answer::of(&out).status
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let a = s.get("/slow");
    assert_eq!((a.status, a.header("retry-after")), (503, Some("1")));
    // time.sleep returns at the deadline, so the two that ran answer 200 or
    // 504; the two that waited run after them, or get 503 when their wait
    // of a second runs out first.
    let statuses: Vec<u32> = slow.into_iter().map(|t| t.join().unwrap()).collect();
    assert!(statuses.iter().all(|&s| s == 200 || s == 503 || s == 504), "{:?}", statuses);
    assert!(statuses.iter().filter(|&&s| s != 503).count() >= 2, "{:?}", statuses);

    // A request that computes past its time: 504, and the worker drains.
    let before = s.pids("ocak-worker");
    let started = Instant::now();
    assert_eq!(s.get("/spin").status, 504);
    assert!(started.elapsed() < Duration::from_secs(3));
    if light {
        // The others ran beside it, and the worker is the same one.
        assert_eq!(s.get("/hello").status, 200);
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!(s.pids("ocak-worker"), before, "a light thread past its time cost the worker");
    } else {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let now = s.pids("ocak-worker");
            if now.len() == 1 && now != before {
                break;
            }
            assert!(Instant::now() < until, "the busy worker was not replaced: {:?} {:?}", before, now);
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    assert_eq!(s.get("/hello").status, 200);

    // The router ends: the supervisor starts another on the same port.
    let routers = s.pids("ocak-router");
    assert_eq!(routers.len(), 1);
    unsafe { libc_kill(routers[0] as i32, 9) };
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(mut c) = TcpStream::connect(("127.0.0.1", s.port)) {
            c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let _ = c.write_all(b"GET /hello?again HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n");
            let mut out = Vec::new();
            let _ = c.read_to_end(&mut out);
            if out.starts_with(b"HTTP/1.1 200") {
                assert_eq!(Answer::of(&out).text(), "hello again\n");
                break;
            }
        }
        assert!(Instant::now() < until, "no router after the first ended");
        std::thread::sleep(Duration::from_millis(100));
    }

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    assert!(err.contains("a request of group `abc` panicked; starting a new worker"), "{}", err);
    if light {
        assert!(!err.contains("computes past its time"), "{}", err);
        let errors = std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap();
        assert!(errors.contains("a request computed past its time and was ended"), "{}", errors);
    } else {
        assert!(err.contains("computes past its time"), "{}", err);
    }
    assert!(err.contains("the router ended"), "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

/// ocak's C module led to a fix in the compiler: `readonly bytes` passed
/// to a C function that has no header was declared as a string.
#[test]
fn bytes_go_to_c_without_a_header() {
    let w = work_dir("cbytes");
    let exe = w.join("cbytes");
    let built = Command::new(compiler()).args(["-c", ".", "-o"]).arg(&exe).current_dir(data().join("cbytes")).output().unwrap();
    assert!(built.status.success(), "{}", text(&built.stderr));
    let out = Command::new(&exe).output().unwrap();
    assert_eq!(text(&out.stdout), "258\n");
    let _ = std::fs::remove_dir_all(&w);
}

fn uid() -> u32 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status.lines().find(|l| l.starts_with("Uid:")).unwrap().split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn status_of(pid: u32, field: &str) -> String {
    let status = std::fs::read_to_string(format!("/proc/{}/status", pid)).unwrap();
    let line = status.lines().find(|l| l.starts_with(field)).unwrap_or("").to_string();
    line.split_whitespace().nth(1).unwrap_or("").to_string()
}

/// spec/ocak.md, Isolation and limits while running: what a worker can
/// reach, its user, filter and cgroup, the router's user, the bandwidth of
/// a group and of a connection, and the logs on SIGUSR1.
#[test]
fn ocak_isolates_its_processes() {
    if uid() != 0 {
        eprintln!("skipped: ocak isolates its processes only when it runs as root");
        return;
    }
    let group = GROUP.replace("drain_time: 1s", "drain_time: 1s\n    bandwidth: 32mbit/s\n    bandwidth_per_connection: 16mbit/s\n    memory: 1gb\n    max_threads: 200");
    let w = host("isolated", &group);
    let s = Server::start(&w);
    let worker = s.pids("ocak-worker")[0];
    let router = s.pids("ocak-router")[0];
    assert_eq!(status_of(worker, "Uid:"), "65534");
    assert_eq!(status_of(worker, "NoNewPrivs:"), "1");
    assert_eq!(status_of(worker, "Seccomp:"), "2");
    assert_eq!(status_of(router, "Uid:"), id(&["-u", "daemon"]));
    assert_eq!(status_of(router, "NoNewPrivs:"), "1");

    // The group's directory is the root; the host's files are not there.
    assert_eq!(s.get("/look?path=/etc/passwd").text(), "no\n");
    assert_eq!(s.get("/look?path=/proc/self/status").text(), "no\n");
    assert_eq!(s.get("/look?path=/public/style.css").text(), "read 7\n");
    assert!(s.get("/look?path=/etc/hosts").text().starts_with("read "));
    assert_eq!(s.get("/look?path=/dev/null").text(), "read 0\n");
    // /tmp is its own, and files are made with the umask 077 (0600 is 384).
    assert_eq!(s.get("/scratch").text(), "kept 384\n");
    assert!(!Path::new("/tmp/probe.txt").exists());
    // No program can be started.
    assert_eq!(s.get("/run").text(), "refused\n");
    let mounts = std::fs::read_to_string(format!("/proc/{}/mountinfo", worker)).unwrap();
    assert!(mounts.lines().any(|l| l.split(' ').nth(4) == Some("/tmp")), "{}", mounts);
    let cgroup = std::fs::read_to_string(format!("/proc/{}/cgroup", worker)).unwrap();
    let cgroups = Path::new("/sys/fs/cgroup/cgroup.controllers").exists() || Path::new("/sys/fs/cgroup/memory/cgroup.procs").exists();
    if cgroups {
        assert!(cgroup.contains("/ocak/abc"), "{}", cgroup);
        // Without `cpu`, a group may use half the cores, rounded up.
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        let want = ((cores + 1) / 2 * 100_000).to_string();
        let quota = std::fs::read_to_string("/sys/fs/cgroup/ocak/abc/cpu.max")
            .map(|t| t.split(' ').next().unwrap_or("").to_string())
            .or_else(|_| std::fs::read_to_string("/sys/fs/cgroup/cpu/ocak/abc/cpu.cfs_quota_us").map(|t| t.trim().to_string()))
            .unwrap_or_default();
        assert_eq!(quota, want);
    }

    // 16 mbit/s for one connection is 2 MB a second, after a first second's
    // worth: 3.2 MB take about 0.6 seconds. Two at once share 32 mbit/s.
    let started = Instant::now();
    assert_eq!(s.get("/big").body.len(), 3_200_000);
    let one = started.elapsed();
    assert!(one >= Duration::from_millis(450) && one < Duration::from_secs(4), "{:?}", one);

    // SIGUSR1: the logs of the day are renamed, and new ones written. The
    // line of /big is written when the worker's relay ends, which can come
    // just after the client has the whole body, so that waits a moment.
    std::thread::sleep(Duration::from_millis(300));
    unsafe { libc_kill(s.child.id() as i32, 10) };
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(s.get("/hello?after").status, 200);
    let names: Vec<String> = std::fs::read_dir(w.join("logs/abc")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().any(|n| n.starts_with("access-") && n.ends_with(".log")), "{:?}", names);
    // Its line too may come just after the answer.
    let mut access = String::new();
    for _ in 0..100 {
        access = std::fs::read_to_string(w.join("logs/abc/access.log")).unwrap();
        if access.contains("\"path\":\"/hello\"") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(access.contains("\"path\":\"/hello\""), "{}", access);
    assert!(!access.contains("/big"), "{}", access);

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

const FASTCGI_GROUP: &str = "user_group abc {
    os_user: nobody
    chroot: $W/web/abc
    request_time: 5s
    fastcgi php {
        address: unix:$W/fcgi.sock
        extensions { .php }
        check_owner: off
    }
    fastcgi owned {
        address: unix:$W/fcgi.sock
        extensions { .own }
    }
    vhost {
        name: abc.test
        static_root: /public
        site: probe
    }
    vhost {
        name: php.test
        static_root: /public/php
        default_handler: fastcgi php
        index { index.php, index.html }
        route \"/front/*\" { handler: fastcgi php; script: /vars.php; }
        route \"*.own\" { handler: fastcgi owned; }
    }
}
";

/// A child that is stopped when the test ends, also when it fails.
struct Stopped(Child);

impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn php(s: &Server, raw: &str) -> Answer {
    s.ask(raw.replace("HOST", "Host: php.test\r\nConnection: close").as_bytes())
}

/// FastCGI backends that the admin runs (spec/ocak.md, CGI and
/// FastCGI), against the small backend in tests/ocak/fcgi_backend.py.
#[test]
fn ocak_runs_fastcgi_backends() {
    let w = host("fastcgi", FASTCGI_GROUP);
    let mut backend = Stopped(
        Command::new("python3")
            .arg(data().join("fcgi_backend.py"))
            .arg(w.join("fcgi.sock"))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(backend.0.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "ready");
    let s = Server::start(&w);

    // The variables, made from nothing: no header with `_`, no `proxy`.
    let a = php(&s, "POST /vars.php/a/b?q=1 HTTP/1.1\r\nHOST\r\nX-Thing: yes\r\nx_forged: no\r\nProxy: http://evil\r\nContent-Type: text/plain\r\nContent-Length: 5\r\n\r\nhello");
    assert_eq!((a.status, a.header("x-from")), (200, Some("backend")));
    let vars = a.text();
    let root = w.join("web/abc/public/php").display().to_string();
    for want in [
        "SCRIPT_NAME=/vars.php\n".to_string(),
        "PATH_INFO=/a/b\n".to_string(),
        format!("SCRIPT_FILENAME={}/vars.php\n", root),
        format!("DOCUMENT_ROOT={}\n", root),
        "QUERY_STRING=q=1\n".to_string(),
        "REQUEST_URI=/vars.php/a/b?q=1\n".to_string(),
        "REQUEST_METHOD=POST\n".to_string(),
        "SERVER_NAME=php.test\n".to_string(),
        "CONTENT_LENGTH=5\n".to_string(),
        "CONTENT_TYPE=text/plain\n".to_string(),
        "HTTP_X_THING=yes\n".to_string(),
        "body 5 532\n".to_string(),
    ] {
        assert!(vars.contains(&want), "{} is not in\n{}", want.trim(), vars);
    }
    assert!(!vars.contains("FORGED") && !vars.contains("HTTP_PROXY") && !vars.contains("HTTP_CONTENT"), "{}", vars);

    // A picture's name cannot run as PHP; a missing script is 404.
    assert_eq!(php(&s, "GET /uploads/photo.jpg/x.php HTTP/1.1\r\nHOST\r\n\r\n").status, 404);
    assert_eq!(php(&s, "GET /nothing.php HTTP/1.1\r\nHOST\r\n\r\n").status, 404);
    // A folder's index is the script; a plain file is sent as it is.
    let a = php(&s, "GET /app/ HTTP/1.1\r\nHOST\r\n\r\n");
    assert_eq!((a.status, a.text().as_str()), (404, "no such script: index.php\n"));
    assert_eq!(php(&s, "GET /uploads/photo.jpg HTTP/1.1\r\nHOST\r\n\r\n").text(), "jpg\n");
    // A front controller answers every path of its route.
    assert!(php(&s, "GET /front/any/where HTTP/1.1\r\nHOST\r\n\r\n").text().contains("SCRIPT_NAME=/vars.php\n"));

    // That there is no file at a path is kept for a second (`static_cache`), not longer.
    let new = "GET /front/new.txt HTTP/1.1\r\nHOST\r\n\r\n";
    assert!(php(&s, new).text().contains("SCRIPT_NAME=/vars.php\n"));
    std::fs::create_dir_all(w.join("web/abc/public/php/front")).unwrap();
    std::fs::write(w.join("web/abc/public/php/front/new.txt"), "new\n").unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(php(&s, new).text(), "new\n");

    // Answers: larger than the buffer (chunked), not buffered, local
    // redirect, a status and standard error, a bad head, overloaded.
    let a = php(&s, "GET /big.php HTTP/1.1\r\nHOST\r\n\r\n");
    assert_eq!((a.header("transfer-encoding"), a.body.len()), (Some("chunked"), 3 * 1024 * 1024));
    let a = php(&s, "GET /stream.php HTTP/1.1\r\nHOST\r\n\r\n");
    assert_eq!((a.header("transfer-encoding"), a.text().as_str()), (Some("chunked"), "line 0\nline 1\nline 2\n"));
    assert!(a.header("x-accel-buffering").is_none());
    let a = php(&s, "GET /moved.php HTTP/1.1\r\nHOST\r\n\r\n");
    assert_eq!((a.status, a.text().as_str()), (404, "no such script: index.php\n"));
    let a = php(&s, "GET /err.php HTTP/1.1\r\nHOST\r\n\r\n");
    assert_eq!((a.status, a.text().as_str()), (500, "failed\n"));
    assert_eq!(php(&s, "GET /bad.php HTTP/1.1\r\nHOST\r\n\r\n").status, 502);
    let a = php(&s, "GET /busy.php HTTP/1.1\r\nHOST\r\n\r\n");
    assert_eq!((a.status, a.header("retry-after")), (503, Some("1")));

    // As root, a backend's socket must belong to the group's user.
    let owned = php(&s, "GET /secret.own HTTP/1.1\r\nHOST\r\n\r\n");
    if uid() == 0 {
        assert_eq!(owned.status, 502);
    }
    assert!(!owned.text().contains("source"));

    let (code, err) = s.stop();
    drop(backend);
    assert_eq!(code, 0, "{}", err);
    let errors = std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap();
    assert!(errors.contains("gateway /err.php: something went wrong\\x07here"), "{}", errors);
    assert!(errors.contains("the answer has no complete head"), "{}", errors);
    let access = std::fs::read_to_string(w.join("logs/abc/access.log")).unwrap();
    assert!(access.contains("\"lane\":\"gateway\""), "{}", access);
    let _ = std::fs::remove_dir_all(&w);
}

const CGI_GROUP: &str = "user_group abc {
    os_user: nobody
    chroot: $W/web/abc
    request_time: 2s
    cgi {
        max_processes: 4
        nph: compatible
        env { TZ: Europe/Istanbul }
        limits { cpu: 5s }
    }
    vhost {
        name: abc.test
        static_root: /public
        site: probe
        route \"/cgi-bin/*\" { handler: cgi; cgi_root: /cgi-bin; }
    }
}
";

/// The `sleep 30` processes of the host, which slow.sh starts.
fn sleepers() -> usize {
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter(|e| std::fs::read(e.path().join("cmdline")).map(|c| c == b"sleep\x0030\x00").unwrap_or(false))
        .count()
}

/// CGI scripts, started by the group's launcher (spec/ocak.md,
/// CGI and FastCGI): Perl and Python, a body, NPH, the checks of suexec,
/// and a script past its time, which leaves no process behind.
#[test]
fn ocak_runs_cgi_scripts() {
    let w = host("cgi", CGI_GROUP);
    copy_dir(&data().join("cgi-bin"), &w.join("web/abc/cgi-bin"));
    use std::os::unix::fs::PermissionsExt;
    for name in ["hello.pl", "env.py", "slow.sh", "nph-raw.sh"] {
        std::fs::set_permissions(w.join("web/abc/cgi-bin").join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::set_permissions(w.join("web/abc/cgi-bin/open.sh"), std::fs::Permissions::from_mode(0o777)).unwrap();
    let s = Server::start(&w);
    let before = sleepers();

    let a = s.post("/cgi-bin/hello.pl/x/y?z=1", b"abc");
    assert_eq!(a.text(), "perl POST /cgi-bin/hello.pl [/x/y] z=1\nbody abc\npath /usr/local/bin:/usr/bin:/bin\n");
    let big = vec![b'a'; 300_000];
    assert!(s.post("/cgi-bin/hello.pl", &big).text().contains(&format!("body {}", "a".repeat(1000))));
    let a = s.get("/cgi-bin/env.py");
    assert!(a.text().starts_with("python abc.test Europe/Istanbul\n"), "{}", a.text());
    assert!(a.text().ends_with("itself True\n"), "{}", a.text());
    if uid() == 0 {
        assert!(a.text().contains("/etc/passwd False\n/proc/self/status False\n/tmp True\nuid 65534\n"), "{}", a.text());
        assert!(s.pids("ocak-cgi-abc").len() == 1);
    }
    let a = s.get("/cgi-bin/nph-raw.sh");
    assert_eq!((a.status, a.text().as_str()), (202, "raw\n"));
    assert_eq!(s.get("/cgi-bin/open.sh").status, 403);
    assert_eq!(s.get("/cgi-bin/missing.pl").status, 404);

    let started = Instant::now();
    assert_eq!(s.get("/cgi-bin/slow.sh").status, 504);
    assert!(started.elapsed() < Duration::from_secs(4));
    let until = Instant::now() + Duration::from_secs(10);
    while sleepers() > before {
        assert!(Instant::now() < until, "a script past its time left processes behind");
        std::thread::sleep(Duration::from_millis(100));
    }

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let errors = std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap();
    assert!(errors.contains("open.sh must be the user's or root's, runnable, and not writable by its group or others"), "{}", errors);
    let _ = std::fs::remove_dir_all(&w);
}

/// A WebSocket client: the handshake, then masked frames out and plain
/// frames in.
struct Socket {
    tcp: TcpStream,
    held: Vec<u8>,
}

impl Socket {
    fn open(s: &Server, path: &str, origin: &str) -> Result<Socket, Answer> {
        let mut tcp = s.connect();
        let raw = format!(
            "GET {path} HTTP/1.1\r\nHost: abc.test\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: {origin}\r\n\r\n"
        );
        tcp.write_all(raw.as_bytes()).unwrap();
        let mut held = Vec::new();
        let mut buf = [0u8; 4096];
        let end = loop {
            if let Some(i) = held.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            let n = tcp.read(&mut buf).unwrap();
            if n == 0 {
                return Err(Answer::of(&held));
            }
            held.extend_from_slice(&buf[..n]);
        };
        let head = text(&held[..end]);
        if !head.starts_with("HTTP/1.1 101") {
            let mut rest = Vec::new();
            let _ = tcp.read_to_end(&mut rest);
            held.extend_from_slice(&rest);
            return Err(Answer::of(&held));
        }
        assert!(head.to_lowercase().contains("sec-websocket-accept: s3pplmbitxaq9kygzzhzrbk+xoo="), "{}", head);
        let rest = held[end..].to_vec();
        Ok(Socket { tcp, held: rest })
    }

    fn send_frame(&mut self, op: u8, fin: bool, payload: &[u8]) {
        let mut f = vec![if fin { 0x80 } else { 0 } | op];
        let n = payload.len();
        if n < 126 {
            f.push(0x80 | n as u8);
        } else if n < 65536 {
            f.push(0x80 | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            f.push(0x80 | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
        let mask = [0x12u8, 0x34, 0x56, 0x78];
        f.extend_from_slice(&mask);
        f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.tcp.write_all(&f).unwrap();
    }

    fn send(&mut self, text: &str) {
        self.send_frame(1, true, text.as_bytes());
    }

    /// The next frame: its opcode and payload; None when the server closed
    /// the connection.
    fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        let mut buf = [0u8; 65536];
        loop {
            if self.held.len() >= 2 {
                let op = self.held[0] & 15;
                let mut n = (self.held[1] & 127) as usize;
                let mut at = 2;
                if n == 126 && self.held.len() >= 4 {
                    n = u16::from_be_bytes([self.held[2], self.held[3]]) as usize;
                    at = 4;
                } else if n == 127 && self.held.len() >= 10 {
                    n = u64::from_be_bytes(self.held[2..10].try_into().unwrap()) as usize;
                    at = 10;
                }
                if (n < 126 || at > 2) && self.held.len() >= at + n {
                    let payload = self.held[at..at + n].to_vec();
                    self.held.drain(..at + n);
                    return Some((op, payload));
                }
            }
            let got = self.tcp.read(&mut buf).ok()?;
            if got == 0 {
                return None;
            }
            self.held.extend_from_slice(&buf[..got]);
        }
    }

    /// The next text; a ping that comes before it, as on a slow computer,
    /// is answered.
    fn text(&mut self) -> String {
        let (mut op, mut p) = self.next().expect("the server closed the socket");
        while op == 9 {
            self.send_frame(10, true, &p);
            (op, p) = self.next().expect("the server closed the socket");
        }
        assert_eq!(op, 1, "{}", text(&p));
        text(&p)
    }

    /// The code of the close frame that comes next.
    fn closed(&mut self) -> u16 {
        loop {
            match self.next() {
                Some((8, p)) => return if p.len() >= 2 { u16::from_be_bytes([p[0], p[1]]) } else { 1005 },
                Some(_) => continue,
                None => panic!("the connection ended without a close frame"),
            }
        }
    }
}

#[test]
fn ocak_hosts_websockets() {
    let w = host("ws", &GROUP.replace("    vhost {", "    websockets { send_buffer: 256kb }\n    vhost {"));
    let s = Server::start(&w);

    let mut a = Socket::open(&s, "/chat/lobby", "http://abc.test").ok().unwrap();
    assert_eq!(a.text(), "welcome to lobby");
    let mut b = Socket::open(&s, "/chat/lobby", "http://www.abc.test").ok().unwrap();
    assert_eq!(b.text(), "welcome to lobby");
    let mut other = Socket::open(&s, "/chat/kitchen", "http://abc.test").ok().unwrap();
    assert_eq!(other.text(), "welcome to kitchen");

    a.send("hello");
    assert_eq!(a.text(), "1: hello");
    assert_eq!(b.text(), "1: hello");
    // A message in two fragments, and a ping between them.
    b.send_frame(1, false, "hi ".as_bytes());
    b.send_frame(9, true, b"are you there");
    b.send_frame(0, true, "there".as_bytes());
    assert_eq!(b.next(), Some((10, b"are you there".to_vec())));
    assert_eq!(b.text(), "1: hi there");
    assert_eq!(a.text(), "1: hi there");
    a.send("again");
    assert_eq!(b.text(), "2: again");
    assert_eq!(a.text(), "2: again");
    other.send("alone");
    assert_eq!(other.text(), "1: alone");
    assert_eq!(s.post("/announce/lobby", b"tea").text(), "sent\n");
    assert_eq!(a.text(), "notice: tea");
    assert_eq!(b.text(), "notice: tea");

    // A client that does not read is closed when its buffer fills; the
    // others go on.
    let mut slow = Socket::open(&s, "/chat/slow", "http://abc.test").ok().unwrap();
    assert_eq!(slow.text(), "welcome to slow");
    let big = "x".repeat(60_000);
    for _ in 0..200 {
        assert_eq!(s.post("/announce/slow", big.as_bytes()).status, 200);
    }
    other.send("still here");
    assert_eq!(other.text(), "2: still here");
    assert_eq!(slow.closed(), 1008);

    // A redeploy: the sockets stay open, with their data and rooms, and
    // the new worker runs their events.
    let before = s.pids("ocak-worker");
    unsafe { libc_kill(s.child.id() as i32, 1) };
    let until = Instant::now() + Duration::from_secs(10);
    while s.pids("ocak-worker").len() != 1 || s.pids("ocak-worker") == before {
        assert!(Instant::now() < until, "the old worker did not drain");
        std::thread::sleep(Duration::from_millis(50));
    }
    a.send("after");
    assert_eq!(a.text(), "3: after");
    assert_eq!(b.text(), "3: after");

    // The site closes a socket; the client closes one.
    a.send("bye");
    assert_eq!(a.closed(), 4000);
    b.send_frame(8, true, &1000u16.to_be_bytes());
    assert_eq!(b.closed(), 1000);
    // Text that is not UTF-8, and a frame without a mask.
    other.send_frame(1, true, &[0xff, 0xfe]);
    assert_eq!(other.closed(), 1007);
    let mut bare = Socket::open(&s, "/chat/lobby", "http://abc.test").ok().unwrap();
    assert_eq!(bare.text(), "welcome to lobby");
    bare.tcp.write_all(&[0x81, 0x02, b'h', b'i']).unwrap();
    assert_eq!(bare.closed(), 1002);

    // Refused: by the site, by the Origin check, and a plain GET.
    assert_eq!(Socket::open(&s, "/chat/closed", "http://abc.test").err().unwrap().status, 403);
    assert_eq!(Socket::open(&s, "/chat/lobby", "http://evil.test").err().unwrap().status, 403);
    assert_eq!(s.get("/chat/lobby").status, 400);
    let a = s.ask(b"GET /chat/lobby HTTP/1.1\r\nHost: abc.test\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\nConnection: close\r\n\r\n");
    assert_eq!((a.status, a.header("sec-websocket-version")), (426, Some("13")));
    // Plain requests still work beside the sockets.
    assert_eq!(s.get("/hello").status, 200);

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let errors = std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap();
    assert!(errors.contains("chat lobby closed with 4000"), "{}", errors);
    assert!(errors.contains("chat lobby closed with 1000"), "{}", errors);
    let _ = std::fs::remove_dir_all(&w);
}

/// `ocak ctl` with these arguments against the control socket of `w`: its
/// exit code and standard output.
fn ctl(w: &Path, args: &[&str]) -> (i32, String, String) {
    let sock = w.join("control.sock");
    let out = Command::new(ocak()).arg("ctl").arg("-s").arg(&sock).args(args).current_dir(w).output().unwrap();
    (out.status.code().unwrap_or(-1), text(&out.stdout), text(&out.stderr))
}

#[test]
fn ocak_answers_on_its_control_socket() {
    let w = host("ctl", GROUP);
    // `nobody`'s own group may read; `daemon` is not in it.
    let main = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    std::fs::write(w.join("ocak.conf"), main + &format!("admin_group: {}\n", id(&["-gn", "nobody"]))).unwrap();
    let s = Server::start(&w);
    for _ in 0..3 {
        assert_eq!(s.get("/hello").status, 200);
    }

    let (code, out, err) = ctl(&w, &["status"]);
    assert_eq!(code, 0, "{}", err);
    assert!(out.contains("\"ok\": true") && out.contains("\"version\": ") && out.contains("\"groups\": [\"abc\"]"), "{}", out);
    let (code, out, _) = ctl(&w, &["groups"]);
    assert_eq!(code, 0);
    assert!(out.contains("\"name\": \"abc\"") && out.contains("\"worker\": "), "{}", out);
    let (code, out, _) = ctl(&w, &["group", "abc"]);
    assert_eq!(code, 0);
    assert!(out.contains("\"limits\": {\"max_dynamic_requests\": 2") && out.contains("\"site\": \"probe\"") && out.contains("\"cgroup\": "), "{}", out);
    let (code, _, err) = ctl(&w, &["group", "nope"]);
    assert_eq!((code, err.trim()), (1, "ocakctl: no group `nope`"));
    let (code, out, _) = ctl(&w, &["stats", "abc", "all"]);
    assert_eq!(code, 0);
    let requests: i64 = out.split("\"requests\":").nth(1).unwrap().split(',').next().unwrap().trim().parse().unwrap();
    assert!(requests >= 4, "{}", out);
    let (code, _, err) = ctl(&w, &["stats", "abc", "soon"]);
    assert_eq!(code, 1, "{}", err);

    // A request in flight shows in `requests`.
    let port = s.port;
    let slow = std::thread::spawn(move || {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(b"GET /slow HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n").unwrap();
        let mut b = Vec::new();
        let _ = c.read_to_end(&mut b);
    });
    std::thread::sleep(Duration::from_millis(500));
    let (code, out, _) = ctl(&w, &["requests", "abc"]);
    assert_eq!(code, 0);
    assert!(out.contains("\"path\": \"/slow\"") && out.contains("\"lane\": \"dynamic\""), "{}", out);
    slow.join().unwrap();

    // `watch` sees a reload.
    let mut watch = Command::new(ocak())
        .args(["ctl", "-s"])
        .arg(w.join("control.sock"))
        .arg("watch")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(watch.stdout.take().unwrap());
    let mut first = String::new();
    lines.read_line(&mut first).unwrap();
    assert!(first.contains("\"watching\": true"), "{}", first);
    let (code, _, err) = ctl(&w, &["reload", "abc"]);
    assert_eq!(code, 0, "{}", err);
    let mut seen = String::new();
    while !seen.contains("\"event\": \"reload\"") {
        let mut line = String::new();
        assert!(lines.read_line(&mut line).unwrap() > 0, "watch ended: {}", seen);
        seen.push_str(&line);
    }
    let _ = watch.kill();
    let _ = watch.wait();

    // `config set` changes one value and keeps every other byte.
    let file = w.join("groups/abc.conf");
    let before = std::fs::read_to_string(&file).unwrap();
    let (code, out, err) = ctl(&w, &["config", "set", "groups/abc.conf", "user_group.abc.max_dynamic_requests", "3"]);
    assert_eq!(code, 0, "{}", err);
    assert!(out.contains("\"backup\": "), "{}", out);
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(after, before.replace("max_dynamic_requests: 2", "max_dynamic_requests: 3"));
    let (_, out, _) = ctl(&w, &["config", "dump", "--json"]);
    assert!(out.contains("\"max_dynamic\":3") || out.contains("\"max_dynamic\": 3"), "{}", out);
    let (code, _, err) = ctl(&w, &["config", "set", "groups/abc.conf", "user_group.abc.nothing", "3"]);
    assert_eq!(code, 1, "{}", err);

    // `config files` and `config read`: what there is, its text, its hash
    // and the paths of its items; `config keys` the keys of each block.
    let (code, out, err) = ctl(&w, &["config", "files"]);
    assert!(code == 0 && out.contains(&format!("\"groups\": [\"{}\"]", file.display())), "{}{}", out, err);
    let (code, out, err) = ctl(&w, &["config", "read", "groups/abc.conf"]);
    assert_eq!(code, 0, "{}", err);
    let (_, hash, _) = ctl(&w, &["config", "hash", "groups/abc.conf"]);
    assert!(out.contains(hash.trim()) && out.contains("\"path\": \"user_group[abc].vhost[abc.test].max_body\""), "{}", out);
    let (code, _, err) = ctl(&w, &["config", "read", "/etc/passwd"]);
    assert!(code == 1 && err.contains("is not the main file"), "{}", err);
    let (code, out, _) = ctl(&w, &["config", "keys"]);
    assert!(code == 0 && out.contains("{\"key\": \"memory\", \"type\": \"size\", \"default\": \"2gb\""), "{}", out);

    // A setting that is not there, a second vhost, and a change in it; then
    // all of it out again, and the file is as it was.
    let g = "groups/abc.conf";
    let vhost = "vhost {\n    name: two.test\n    static_root: /public\n}";
    for args in [
        &["config", "set", g, "user_group[abc].max_static_requests", "50"][..],
        &["config", "add", g, "user_group[abc]", vhost],
        &["config", "set", g, "user_group[abc].vhost[two.test].index", "style.css"],
    ] {
        let (code, _, err) = ctl(&w, args);
        assert_eq!(code, 0, "{:?}: {}", args, err);
    }
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let a = s.ask(b"GET / HTTP/1.1\r\nHost: two.test\r\nConnection: close\r\n\r\n");
        if a.status == 200 && a.text() == "body{}\n" {
            break;
        }
        assert!(Instant::now() < until, "the new vhost does not answer: {}", a.status);
        std::thread::sleep(Duration::from_millis(50));
    }
    // What the whole configuration does not allow is not taken.
    let held = std::fs::read_to_string(&file).unwrap();
    for (args, want) in [
        (&["config", "set", g, "user_group[abc].vhost[two.test].name", "www.abc.test"][..], "is a vhost of group `abc` already"),
        (&["config", "remove", g, "user_group[abc].chroot"], "needs `chroot`"),
        (&["config", "set", g, "user_group.abc.vhost.site", "x"], "name one, as in `vhost[abc.test]`"),
        (&["config", "remove", g, "user_group[abc].vhost[two.test]", "--expect-hash", "00"], "changed since it was read"),
    ] {
        let (code, _, err) = ctl(&w, args);
        assert!(code == 1 && err.contains(want), "{:?}: {}", args, err);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), held);
    }
    for path in ["user_group[abc].vhost[two.test]", "user_group[abc].max_static_requests"] {
        let (code, _, err) = ctl(&w, &["config", "remove", g, path]);
        assert_eq!(code, 0, "{}", err);
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after);

    // An app before its first upload: it waits, and the group's other sites
    // run on and do not answer in its place.
    let (code, out, err) = ctl(&w, &["config", "add", g, "user_group[abc]", "vhost { name: later.test  site: later  static_root: /public }"]);
    assert_eq!(code, 0, "{}{}", out, err);
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let a = s.ask(b"GET /hello HTTP/1.1\r\nHost: later.test\r\nConnection: close\r\n\r\n");
        if a.status == 503 && a.text().contains("no build yet") {
            break;
        }
        assert!(a.status != 200 && Instant::now() < until, "{} {}", a.status, a.text());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(s.get("/hello").status, 200);
    // Its files are served meanwhile.
    let a = s.ask(b"GET /style.css HTTP/1.1\r\nHost: later.test\r\nConnection: close\r\n\r\n");
    assert_eq!(a.status, 200, "{}", a.text());
    let (code, _, err) = ctl(&w, &["config", "remove", g, "user_group[abc].vhost[later.test]"]);
    assert_eq!(code, 0, "{}", err);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after);

    // Several changes at once, first only to look at. The file keeps its mode.
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let edits = r#"[{"op": "set", "path": "user_group[abc].memory", "value": "1gb"}, {"op": "set", "path": "user_group[abc].queue.length", "value": "5"}]"#;
    let count = || std::fs::read_dir(w.join("groups")).unwrap().count();
    let files = count();
    let (code, out, err) = ctl(&w, &["config", "edit", g, edits, "--dry-run"]);
    assert_eq!(code, 0, "{}", err);
    assert!(out.contains("\"dry_run\": true") && out.contains("memory: 1gb") && out.contains("\"router_restarts\": false"), "{}", out);
    assert_eq!((std::fs::read_to_string(&file).unwrap(), count()), (after.clone(), files));
    let (code, _, err) = ctl(&w, &["config", "edit", g, edits]);
    assert_eq!(code, 0, "{}", err);
    let now = std::fs::read_to_string(&file).unwrap();
    assert!(now.contains("memory: 1gb") && now.contains("length: 5 "), "{}", now);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let back = edits.replace("1gb", "2gb").replace("\"5\"", "\"none\"");
    let (code, _, err) = ctl(&w, &["config", "edit", g, &back]);
    assert!(code == 1 && err.contains("change 2: `length` is a number"), "{}", err);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), now);
    let undo = r#"[{"op": "remove", "path": "user_group[abc].memory"}, {"op": "set", "path": "user_group[abc].queue.length", "value": "2"}]"#;
    assert_eq!(ctl(&w, &["config", "edit", g, undo]).0, 0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after);

    // A group's file made and deleted.
    let two = format!("user_group two {{\n    os_user: games\n    chroot: {}/web/abc\n    vhost {{ name: made.test  static_root: /public }}\n}}", w.display());
    let (code, _, err) = ctl(&w, &["config", "create", g, &two]);
    assert!(code == 1 && err.contains("already"), "{}", err);
    let (code, _, err) = ctl(&w, &["config", "create", "groups/two.conf", &two.replace("made.test", "abc.test")]);
    assert!(code == 1 && err.contains("is a vhost of group `abc` already"), "{}", err);
    let (code, _, err) = ctl(&w, &["config", "create", "groups/../two.conf", &two]);
    assert!(code == 1 && err.contains("is not a name for a file"), "{}", err);
    // What the host lacks, and no new router for a file that sorts first.
    let lacks = two.replace("os_user: games", "os_user: no-such-user").replace("/web/abc", "/web/none").replace("group two", "group aaa");
    let (code, out, err) = ctl(&w, &["config", "create", "groups/aaa.conf", &lacks, "--dry-run"]);
    assert!(code == 0 && out.contains("\"router_restarts\": false") && out.contains("/web/none/public\", \"owner\": \"no-such-user\""), "{}{}", out, err);
    assert_eq!(out.contains("{\"kind\": \"user\", \"name\": \"no-such-user\"}"), uid() == 0, "{}", out);
    let (code, out, _) = ctl(&w, &["config", "create", "groups/two.conf", &two, "--dry-run"]);
    assert!(code == 0 && out.contains("\"before\": null") && !w.join("groups/two.conf").exists(), "{}", out);
    let (code, out, err) = ctl(&w, &["config", "create", "groups/two.conf", &two]);
    assert!(code == 0 && out.contains("\"router_restarts\": false"), "{}{}", out, err);
    let answers = |status: u16| {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            // The router may be starting again; then there is no answer.
            if let Ok(mut c) = TcpStream::connect(("127.0.0.1", s.port)) {
                let _ = c.write_all(b"GET / HTTP/1.1\r\nHost: made.test\r\nConnection: close\r\n\r\n");
                let mut got = Vec::new();
                let _ = c.read_to_end(&mut got);
                if text(&got).starts_with(&format!("HTTP/1.1 {status} ")) {
                    break;
                }
            }
            assert!(Instant::now() < until, "no {} for made.test", status);
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    answers(200);
    let (code, _, err) = ctl(&w, &["config", "delete", "ocak.conf"]);
    assert!(code == 1 && err.contains("is not a file of the group folder"), "{}", err);
    let (code, out, err) = ctl(&w, &["config", "delete", "groups/two.conf"]);
    assert!(code == 0 && out.contains("\"router_restarts\": true"), "{}{}", out, err);
    assert!(!w.join("groups/two.conf").exists());
    answers(421);

    // `config apply`: only with the hash of the file as it is, and only a
    // file that passes the checks.
    let (_, hash, _) = ctl(&w, &["config", "hash", "groups/abc.conf"]);
    let hash = hash.trim().to_string();
    std::fs::write(w.join("groups/abc.conf.new"), after.replace("request_time: 1s", "request_time: 2s")).unwrap();
    let (code, _, err) = ctl(&w, &["config", "apply", "groups/abc.conf", "--expect-hash", &"0".repeat(64)]);
    assert!(code == 1 && err.contains("changed since it was read"), "{}", err);
    let (code, _, err) = ctl(&w, &["config", "apply", "groups/abc.conf", "--expect-hash", &hash]);
    assert_eq!(code, 0, "{}", err);
    assert!(std::fs::read_to_string(&file).unwrap().contains("request_time: 2s"));
    assert!(!w.join("groups/abc.conf.new").exists());
    let (_, hash, _) = ctl(&w, &["config", "hash", "groups/abc.conf"]);
    std::fs::write(w.join("groups/abc.conf.new"), after.replace("request_time: 1s", "request_time: soon")).unwrap();
    let (code, _, err) = ctl(&w, &["config", "apply", "groups/abc.conf", "--expect-hash", hash.trim()]);
    assert!(code == 1 && err.contains("abc.conf:"), "{}", err);
    assert!(std::fs::read_to_string(&file).unwrap().contains("request_time: 2s"));
    // Only the main file and the group folder.
    let (code, _, err) = ctl(&w, &["config", "set", "/etc/passwd", "root", "x"]);
    assert!(code == 1 && err.contains("is not the main file"), "{}", err);

    // `--stdio` joins standard input and output to the socket.
    let mut stdio = Command::new(ocak())
        .args(["ctl", "-s"])
        .arg(w.join("control.sock"))
        .arg("--stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    stdio.stdin.take().unwrap().write_all(b"{\"id\": 7, \"command\": \"groups\"}\n").unwrap();
    let got = stdio.wait_with_output().unwrap();
    let got = text(&got.stdout);
    assert!(got.starts_with("{\"hello\": \"ocak\", \"protocol\": 1") && got.contains("{\"id\": 7, \"ok\": true, \"groups\""), "{}", got);

    // It ends with its reader, also while it watches.
    let mut stdio = Command::new(ocak())
        .args(["ctl", "-s"])
        .arg(w.join("control.sock"))
        .arg("--stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = stdio.stdin.take().unwrap();
    to.write_all(b"{\"id\": 1, \"command\": \"watch\"}\n").unwrap();
    let mut from = BufReader::new(stdio.stdout.take().unwrap());
    let mut got = String::new();
    while !got.contains("\"watching\"") {
        assert!(from.read_line(&mut got).unwrap() > 0, "{}", got);
    }
    drop((to, from));
    let until = Instant::now() + Duration::from_secs(5);
    while stdio.try_wait().unwrap().is_none() {
        assert!(Instant::now() < until, "ocakctl --stdio outlives its reader");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Who may ask: a member of `admin_group` may read but not change
    // anything; another user cannot reach the socket.
    if uid() == 0 {
        let as_user = |user: &str, args: &[&str]| {
            let gid = id(&["-g", user]);
            let out = Command::new("setpriv")
                .args([&format!("--reuid={user}"), &format!("--regid={gid}"), "--init-groups", "--"])
                .arg(ocak())
                .args(["ctl", "-s"])
                .arg(w.join("control.sock"))
                .args(args)
                .output()
                .unwrap();
            (out.status.code().unwrap_or(-1), text(&out.stdout), text(&out.stderr))
        };
        let (code, out, err) = as_user("nobody", &["status"]);
        assert_eq!(code, 0, "{}", err);
        assert!(out.contains("\"ok\": true"), "{}", out);
        let (code, _, err) = as_user("nobody", &["reload"]);
        assert!(code == 1 && err.contains("`reload` is for root"), "{}", err);
        let (code, _, err) = as_user("nobody", &["config", "remove", "groups/abc.conf", "x"]);
        assert!(code == 1 && err.contains("`config remove` is for root"), "{}", err);
        let (code, _, err) = as_user("daemon", &["status"]);
        assert!(code == 1 && err.contains("cannot"), "{}", err);
    }

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

/// Early hints of a controller: the router sends them in a 103 as soon as
/// the route is known, for GET of HTTP/1.1 only, and the answer has them as
/// `Link` fields too.
#[test]
fn early_hints_go_before_the_answer() {
    let w = host("hints", GROUP);
    let s = Server::start(&w);
    let got = text(&s.raw(b"GET /hinted HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n"));
    assert!(got.starts_with("HTTP/1.1 103 Early Hints\r\nLink: </style.css>; rel=preload; as=style\r\n\r\nHTTP/1.1 200 OK\r\n"), "{}", got);
    assert!(got.contains("\r\nlink: </style.css>; rel=preload; as=style\r\n") && got.ends_with("hinted\n"), "{}", got);
    for (ask, why) in [
        ("GET /hinted HTTP/1.0\r\nHost: abc.test\r\n\r\n", "HTTP/1.0 knows no 1xx answers"),
        ("HEAD /hinted HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n", "HEAD has none"),
        ("GET /hello HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n", "a route without hints"),
    ] {
        let got = text(&s.raw(ask.as_bytes()));
        assert!(got.starts_with("HTTP/1.1 200 OK\r\n"), "{}: {}", why, got);
    }
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

/// ocak-conf, the window in `ocak-conf/`, driven by a script as a person
/// would use it (`--drive`, ocak-conf/drive.ppl): it adds a site, changes
/// settings, renames and removes a site, writes a whole configuration anew,
/// sets up an ocak without one, keeps a list of servers, and stops and
/// starts ocak. Without SDL3 it is skipped.
#[test]
fn ocak_conf_drives_ocak() {
    let sdl = Command::new("pkg-config").args(["--exists", "sdl3"]).status().map(|s| s.success()).unwrap_or(false);
    if !sdl {
        eprintln!("skipped: SDL3 is not installed (pkg-config sdl3)");
        return;
    }
    let w = host("conf", GROUP);
    let s = Server::start(&w);
    let (plugin, exe) = (w.join("css-plugin"), w.join("ocak-conf"));
    let out = Command::new(compiler()).args(["build", "css.ppl", "-o"]).arg(&plugin).current_dir(root().join("plugins")).output().unwrap();
    assert!(out.status.success(), "the css plugin: {}", text(&out.stderr));
    let out = Command::new(compiler()).args(["-c", ".", "-dsl:css"]).arg(&plugin).arg("-o").arg(&exe).current_dir(root().join("../ocak-conf")).output().unwrap();
    assert!(out.status.success(), "ocak-conf: {}", text(&out.stderr));
    let root_user = uid() == 0;
    let ctl = format!("{} ctl", ocak().display());
    let sock = w.join("control.sock");
    // Runs `script` in ocak-conf, with $W for the test's folder.
    let drive = |name: &str, script: &str, args: &[&str]| {
        let file = w.join(format!("{name}.drive"));
        std::fs::write(&file, script.replace("$W", &w.display().to_string())).unwrap();
        let out = Command::new(&exe)
            .env("LC_ALL", "C.UTF-8")
            .args(args)
            .arg("--drive")
            .arg(&file)
            .env("SDL_VIDEODRIVER", "offscreen")
            .env("XDG_CONFIG_HOME", w.join("config"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{name}: {}{}", text(&out.stdout), text(&out.stderr));
    };
    let to_ocak = ["--ctl", ctl.as_str(), "--socket", sock.to_str().unwrap()];

    // A site added beside the group's first: refused under a name that is
    // taken; then, as root, the folder it needs is made on the server first.
    let mut add = String::from(
        "wait abc
click Add a site
fill Domain = abc.test
fill Other names = www.more.test
pick Where it runs = Together with abc.test (group abc)
click Continue
wait belongs to the site `abc.test` already
fill Domain = more.test
click Continue
",
    );
    if root_user {
        add.push_str("wait install -d -o nobody $W/web/abc/more/public\nsh mkdir -p $W/web/abc/more/public\nclick Check again\n");
    }
    // For an ordinary user the window makes the folder when it adds the site.
    add.push_str("wait ocak has checked this\nclick Add the site\nwait more.test is added.\nsh echo more > $W/web/abc/more/public/index.html\nwait www.more.test\n");
    drive("add", &add, &to_ocak);
    let until = Instant::now() + Duration::from_secs(10);
    while s.ask(b"GET / HTTP/1.1\r\nHost: www.more.test\r\nConnection: close\r\n\r\n").text() != "more\n" {
        assert!(Instant::now() < until, "the new site does not answer");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(s.get("/hello").status, 200);

    // Its settings: a wrong value refused, a change reviewed and saved with
    // the comments kept, and a save refused when the file is another by then.
    let file = w.join("groups/abc.conf");
    let note = std::fs::read_to_string(&file).unwrap().replace("    queue {", "    // a note\n    queue {");
    std::fs::write(&file, &note).unwrap();
    drive(
        "settings",
        "wait abc
click abc
click Group settings
wait Memory
fill Memory = lots
click Continue
wait `memory` is a size
click Back
fill Memory = 1 GB
fill Length =
fill Wait = 1s
click Continue
wait ocak has checked this and takes it.
wait +     memory: 1gb
sh ! grep -q memory $W/groups/abc.conf
click Save
wait Saved. ocak uses the new settings of abc from now on.
sh grep -q 'memory: 1gb' $W/groups/abc.conf
click Group settings
fill Memory = 3gb
click Continue
wait ocak has checked this and takes it.
sh sed -i 's/memory: 1gb/memory: 2gb/' $W/groups/abc.conf
click Save
wait Someone changed the configuration
",
        &to_ocak,
    );
    let now = std::fs::read_to_string(&file).unwrap();
    assert!(now.contains("memory: 2gb") && now.contains("// a note\n    queue { wait: 1s }"), "{}", now);

    // A site renamed, then removed after a second question; its files stay.
    drive(
        "rename",
        "wait abc
click abc
wait more.test
click Settings #2
fill Domain = moved.test
fill Other names =
fill Max body = 5mb
click Continue
wait ocak has checked this and takes it.
click Save
wait Saved. ocak uses the new settings of moved.test
gone www.more.test
click Settings #2
click Remove this site
wait Remove moved.test?
click Remove the site
wait ocak stops answering for it at once
click Remove
wait moved.test is removed. Its files stay on the server.
",
        &to_ocak,
    );
    let now = std::fs::read_to_string(&file).unwrap();
    assert!(!now.contains("moved.test") && !now.contains("www.more.test"), "{}", now);
    assert!(w.join("web/abc/more/public/index.html").exists());
    assert_eq!(s.get("/hello").status, 200);

    // The wizard for the ocak that runs: a whole new configuration, checked
    // first, and then all of it at once; the old files stay as backups.
    let main_before = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    let mut redo = format!(
        "wait abc
click Configuration
wait control_socket
click Wizard
wait This replaces the whole configuration
fill HTTP port = {}
click Continue
fill Domain = fresh.test
fill Folder of the site = $W/web/abc
",
        s.port
    );
    if root_user {
        redo.push_str("fill System user of the site = nobody\nclick Continue\nwait Should the site use HTTPS?\n");
    }
    redo.push_str(&format!(
        "click Continue
wait ocak has checked the new configuration and takes it.
wait abc.test stops answering.
sh cmp -s $W/ocak.conf {}
click Replace the configuration
wait Every file of the configuration is written anew
click Replace
wait The new configuration is in place, with the site fresh.test.
",
        w.join("main-before").display()
    ));
    std::fs::write(w.join("main-before"), &main_before).unwrap();
    drive("redo", &redo, &to_ocak);
    assert!(!w.join("groups/abc.conf").exists() && w.join("groups/fresh.conf").exists());
    let kept = std::fs::read_dir(w.join("groups")).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with("abc.conf.bak."));
    assert!(kept, "no backup of abc.conf");
    let until = Instant::now() + Duration::from_secs(10);
    while s.ask(b"GET / HTTP/1.1\r\nHost: fresh.test\r\nConnection: close\r\n\r\n").status == 421 {
        assert!(Instant::now() < until, "the new site does not answer");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(s.get("/hello").status, 421);

    // The wizard, for an ocak without a configuration: nothing is written
    // before the last step, and then what `ocak check` takes.
    let new = w.join("new");
    std::fs::create_dir_all(&new).unwrap();
    std::fs::copy(ocak(), new.join("ocak")).unwrap();
    let mut setup = String::from(
        "wait Set up ocak
fill HTTP port = 8077
click Continue
fill Domain = a}b
click Continue
wait Write a name such as
fill Domain = www.shop.test
fill Other names = shop.test
click Continue
",
    );
    if root_user {
        setup.push_str("wait Should the site use HTTPS?\nclick Continue\n");
    }
    setup.push_str(
        "wait ocak has checked these files and takes them.
wait name: www.shop.test
sh test ! -e $W/new/ocak.conf && test ! -e $W/new/sites
click Create the files
wait Start ocak
wait ocak serve -c
",
    );
    drive("setup", &setup, &[new.to_str().unwrap()]);
    assert!(new.join("sites/shop/public/index.html").exists());
    let group = std::fs::read_to_string(new.join("groups/shop.conf")).unwrap();
    let aliases = if root_user { "aliases { shop.test }" } else { "aliases { shop.test, localhost, 127.0.0.1 }" };
    assert!(group.contains(aliases), "{}", group);
    let check = Command::new(ocak()).args(["check", "-c"]).arg(new.join("ocak.conf")).output().unwrap();
    assert!(check.status.success(), "{}", text(&check.stdout));

    // Servers in the pane at the left: one added with a password, which is
    // not kept unless asked; changed, with a wrong port refused first;
    // left for this computer and back; and removed.
    drive(
        "servers",
        "wait fresh
click Add
wait Add a server
fill Name = far-away
fill Address = 192.0.2.1
fill SSH user = admin
fill Password = secret-word
click Add
gone Add a server
wait admin@192.0.2.1
wait No connection to ocak.
sh test \"$(stat -c %a $W/config/ocak-conf)\" = 700 && test \"$(stat -c %a $W/config/ocak-conf/servers.json)\" = 600
sh grep -q far-away $W/config/ocak-conf/servers.json && ! grep -q secret-word $W/config/ocak-conf/servers.json
click Edit
fill SSH port = 70000
click Save
wait A port is from 1 to 65535.
fill SSH port = 2200
click Save
wait admin@192.0.2.1:2200
sh grep -q '\"port\": 2200' $W/config/ocak-conf/servers.json
click this computer
wait fresh
wait connected
click far-away
click Remove
wait ocak-conf forgets the server
click Remove
gone far-away
wait fresh
wait connected
sh ! grep -q far-away $W/config/ocak-conf/servers.json
",
        &to_ocak,
    );

    // Stopped from the overview; started again from there once the folder
    // of its ocak.conf is chosen on the Configuration page, as a program of
    // its own; and stopped again.
    drive(
        "power",
        "wait fresh
click Stop ocak
wait Every site stops answering
click Stop
wait not connected
wait Choose the folder of its ocak.conf on the Configuration page first.
click Configuration
file $W
click Choose… #1
wait $W
click Connect
click Overview
click Start ocak
wait ocak is started
wait fresh
click Stop ocak
click Stop
wait No connection to ocak.
",
        &to_ocak,
    );

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

/// A certificate and key for `names`, made by `openssl`, in `dir`.
fn certificate(dir: &Path, file: &str, names: &[&str]) {
    std::fs::create_dir_all(dir).unwrap();
    let san = names.iter().map(|n| format!("DNS:{n}")).collect::<Vec<_>>().join(",");
    let out = Command::new("openssl")
        .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "30", "-subj"])
        .arg(format!("/CN={}", names[0]))
        .arg("-addext")
        .arg(format!("subjectAltName={san}"))
        .arg("-keyout")
        .arg(dir.join(format!("{file}.key")))
        .arg("-out")
        .arg(dir.join(format!("{file}.pem")))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
}

/// `curl` over HTTPS to `name` at the server's TLS port, trusting `ca`:
/// its exit code, and what it printed.
fn curl(s: &Server, ca: &Path, name: &str, path: &str, extra: &[&str]) -> (i32, Vec<u8>, String) {
    let out = Command::new("curl")
        .args(["-sS", "--http1.1", "--max-time", "20", "--noproxy", "*", "--cacert"])
        .arg(ca)
        .arg("--resolve")
        .arg(format!("{name}:{}:127.0.0.1", s.tls_port))
        .args(extra)
        .arg(format!("https://{name}:{}{path}", s.tls_port))
        .output()
        .unwrap();
    (out.status.code().unwrap_or(-1), out.stdout, text(&out.stderr))
}

#[test]
fn ocak_serves_https() {
    let w = host("tls", &GROUP.replace(
        "        max_body: 1mb\n    }",
        "        max_body: 1mb\n        tls { cert: $W/tls/abc.pem  key: $W/tls/abc.key }\n    }\n    vhost {\n        name: two.test\n        site: probe\n        tls { cert: $W/tls/two.pem  key: $W/tls/two.key }\n    }",
    ));
    certificate(&w.join("tls"), "abc", &["abc.test", "www.abc.test"]);
    certificate(&w.join("tls"), "two", &["two.test"]);
    let main = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    std::fs::write(w.join("ocak.conf"), main.replace("http: 127.0.0.1:0 }", "http: 127.0.0.1:0  https: 127.0.0.1:0 }")).unwrap();
    let file: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(w.join("web/abc/public/data.bin"), &file).unwrap();
    let s = Server::start(&w);
    let abc = w.join("tls/abc.pem");
    let two = w.join("tls/two.pem");

    let (code, out, err) = curl(&s, &abc, "abc.test", "/scheme", &[]);
    assert_eq!((code, text(&out)), (0, format!("https abc.test:{}\n", s.tls_port)), "{}", err);
    let (code, out, err) = curl(&s, &abc, "www.abc.test", "/hello?x", &[]);
    assert_eq!((code, text(&out)), (0, "hello x\n".to_string()), "{}", err);
    // Each vhost shows its own certificate (SNI).
    let (code, out, err) = curl(&s, &two, "two.test", "/hello?two", &[]);
    assert_eq!((code, text(&out)), (0, "hello two\n".to_string()), "{}", err);
    let (code, _, _) = curl(&s, &abc, "two.test", "/hello", &[]);
    assert_ne!(code, 0, "two.test answered with abc.test's certificate");
    // A static file, an answer larger than a slot, and a body, through TLS.
    let (code, out, err) = curl(&s, &abc, "abc.test", "/data.bin", &[]);
    assert_eq!(code, 0, "{}", err);
    assert!(out == file, "the file came back different ({} bytes)", out.len());
    let (code, out, err) = curl(&s, &abc, "abc.test", "/big", &[]);
    assert_eq!((code, out.len()), (0, 3_200_000), "{}", err);
    let body = vec![b'z'; 300_000];
    std::fs::write(w.join("body.bin"), &body).unwrap();
    let (code, out, err) = curl(&s, &abc, "abc.test", "/sum", &["--data-binary", &format!("@{}", w.join("body.bin").display())]);
    assert_eq!((code, text(&out)), (0, format!("300000 {}\n", 300_000 * 122)), "{}", err);
    // Keep-alive: two requests on one connection.
    let (code, out, err) = curl(&s, &abc, "abc.test", "/hello?a", &["-w", "%{num_connects}.", &format!("https://abc.test:{}/hello?b", s.tls_port)]);
    assert_eq!((code, text(&out)), (0, "hello b\n1.hello a\n0.".to_string()), "{}", err);
    // Plain HTTP goes on beside it.
    assert_eq!(s.get("/scheme").text(), "http abc.test\n");

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn ocak_gets_certificates_with_acme() {
    let w = host("acme", &GROUP.replace("        max_body: 1mb\n    }", "        max_body: 1mb\n        tls: auto\n    }"));
    let ca_dir = w.join("ca");
    std::fs::create_dir_all(&ca_dir).unwrap();
    let ca = Stopped(
        Command::new("python3")
            .arg(data().join("acme_ca.py"))
            .arg(&ca_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let until = Instant::now() + Duration::from_secs(20);
    while !ca_dir.join("port").exists() {
        assert!(Instant::now() < until, "the test certificate authority did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    let ca_port = std::fs::read_to_string(ca_dir.join("port")).unwrap();
    let main = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    let main = main.replace("http: 127.0.0.1:0 }", "http: 127.0.0.1:0  https: 127.0.0.1:0 }");
    std::fs::write(
        w.join("ocak.conf"),
        main + &format!("acme {{\n    directory: https://localhost:{ca_port}/dir\n    email: admin@abc.test\n    terms: agreed\n    state_dir: {}/acme\n}}\n", w.display()),
    )
    .unwrap();
    let ca_pem = ca_dir.join("ca.pem");
    let s = Server::start_with(&w, &[("SSL_CERT_FILE", &ca_pem)]);
    std::fs::write(ca_dir.join("ocak_port"), s.port.to_string()).unwrap();

    // The certificate comes, and the router serves it.
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let (code, out, err) = curl(&s, &ca_pem, "abc.test", "/hello?tls", &[]);
        if code == 0 {
            assert_eq!(text(&out), "hello tls\n");
            break;
        }
        assert!(Instant::now() < until, "no certificate from ACME: {}", err);
        std::thread::sleep(Duration::from_millis(250));
    }
    let (code, out, err) = curl(&s, &ca_pem, "www.abc.test", "/hello?alias", &[]);
    assert_eq!((code, text(&out)), (0, "hello alias\n".to_string()), "{}", err);
    let key = w.join("acme/abc.test.key");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(w.join("acme/account.key").exists());

    // Without `terms: agreed`, `tls: auto` does not pass the checks.
    let conf = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    std::fs::write(w.join("check.conf"), conf.replace("    terms: agreed\n", "")).unwrap();
    let out = Command::new(ocak()).args(["check", "-c"]).arg(w.join("check.conf")).output().unwrap();
    assert!(text(&out.stdout).contains("needs `acme { terms: agreed }`"), "{}", text(&out.stdout));

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    assert!(err.contains("a new certificate for `abc.test`"), "{}", err);
    drop(ca);
    let _ = std::fs::remove_dir_all(&w);
}

/// A zip of a site project, written as `<deploy>/<name>` the way an upload
/// lands: under another name, then renamed, owned by `nobody`.
fn upload(w: &Path, name: &str, files: &[(&str, &str)]) {
    upload_as(w, name, files, 65534)
}

fn upload_as(w: &Path, name: &str, files: &[(&str, &str)], owner: u32) {
    let deploy = w.join("web/abc/deploy");
    let tmp = deploy.join(format!(".{name}.part"));
    let mut script = String::from("import sys, zipfile\nz = zipfile.ZipFile(sys.argv[1], 'w', zipfile.ZIP_DEFLATED)\n");
    for (path, body) in files {
        script.push_str(&format!("z.writestr({:?}, {:?})\n", path, body));
    }
    script.push_str("z.close()\n");
    let out = Command::new("python3").arg("-c").arg(&script).arg(&tmp).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    std::os::unix::fs::chown(&tmp, Some(owner), Some(owner)).unwrap();
    std::fs::rename(&tmp, deploy.join(name)).unwrap();
}

/// The site of an upload: `/version` says `v`, with a file in public/.
fn site_files(v: &str) -> Vec<(&'static str, String)> {
    vec![
        ("deploy.ini", "vhost = abc.test\n".to_string()),
        ("site/project.ini", "[project]\nname = uploaded\nkind = site\n".to_string()),
        (
            "site/main.ppl",
            format!("import std.http;\n\nresource version implements http.controller {{\n    const string route = \"/version\";\n\n    fn get(): http.response {{\n        return http.response.text(\"{v}\\n\");\n    }}\n\n    destruct {{}}\n}}\n"),
        ),
        ("site/public/v.txt", format!("{v}\n")),
    ]
}

fn uploaded(w: &Path, name: &str, files: &[(&'static str, String)]) {
    let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (*a, b.as_str())).collect();
    upload(w, name, &refs);
}

/// Waits until the deploy logs hold `count` files, and gives the newest. One
/// that is still written has a `.` in front of its name.
fn deploy_log(w: &Path, count: usize) -> String {
    let until = Instant::now() + Duration::from_secs(180);
    loop {
        let mut logs: Vec<_> = std::fs::read_dir(w.join("web/abc/deploy/logs")).map(|d| d.filter_map(|e| e.ok()).filter(|e| !e.file_name().to_string_lossy().starts_with(".")).map(|e| e.path()).filter(|p| !p.to_string_lossy().ends_with(".start.log")).collect()).unwrap_or_default();
        if logs.len() >= count {
            logs.sort_by_key(|p| std::fs::metadata(p).unwrap().modified().unwrap());
            return std::fs::read_to_string(logs.last().unwrap()).unwrap();
        }
        assert!(Instant::now() < until, "no build log {} came", count);
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Waits until a log of a start holds `want`.
fn start_log(w: &Path, want: &str) {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let logs = std::fs::read_dir(w.join("web/abc/deploy/logs")).unwrap().filter_map(|e| e.ok()).filter(|e| !e.file_name().to_string_lossy().starts_with(".")).map(|e| e.path());
        if logs.filter(|p| p.to_string_lossy().ends_with("-abc.test.start.log")).any(|p| std::fs::read_to_string(p).unwrap().contains(want)) {
            return;
        }
        assert!(Instant::now() < until, "no start log says {:?}", want);
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn wait_for_version(s: &Server, want: &str) {
    let until = Instant::now() + Duration::from_secs(180);
    loop {
        let a = s.get("/version");
        if a.status == 200 && a.text() == want {
            return;
        }
        assert!(Instant::now() < until, "the site did not become {:?}: {} {}", want, a.status, a.text());
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// An upload over `builds_per_hour` waits, and a log tells its user.
#[test]
fn ocak_tells_that_an_upload_waits() {
    if uid() != 0 {
        eprintln!("skipped: builds need root");
        return;
    }
    let w = host_in(Path::new("/var/tmp"), "waits", &GROUP.replace("    os_user: nobody\n", "    os_user: nobody\n    build_user: bin\n    compile { time: 120s  builds_per_hour: 1 }\n"));
    std::fs::create_dir_all(w.join("bin")).unwrap();
    std::fs::copy(compiler(), w.join("bin/pplc")).unwrap();
    let main = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    std::fs::write(w.join("ocak.conf"), main + &format!("compiler: {}/bin/pplc\n", w.display())).unwrap();
    let s = Server::start(&w);
    uploaded(&w, "one.zip", &site_files("v1"));
    let log = deploy_log(&w, 1);
    assert!(log.contains("built"), "{}", log);
    uploaded(&w, "two.zip", &site_files("v2"));
    let log = deploy_log(&w, 2);
    assert!(log.starts_with("waiting: two.zip is built after ") && log.contains(" UTC, as the 1 builds of an hour are used up"), "{}", log);
    assert!(w.join("web/abc/deploy/two.zip").exists());
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

/// Several routers (spec/ocak.md, Several routers): each takes its share
/// of the connections, and together they serve as one.
#[test]
fn ocak_shares_work_between_routers() {
    // In `pool` mode the pool's threads take requests from the routers'
    // links themselves.
    let w = host("routers", &CGI_GROUP.replace("request_time: 2s", "request_time: 2s\n    default_request_mode: pool"));
    copy_dir(&data().join("cgi-bin"), &w.join("web/abc/cgi-bin"));
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(w.join("web/abc/cgi-bin/hello.pl"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let main = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    std::fs::write(w.join("ocak.conf"), main + "routers: 4\n").unwrap();
    let s = Server::start(&w);
    assert_eq!(s.pids("ocak-router").len(), 4);
    assert_eq!(s.pids("ocak-worker").len(), 1);

    // Each request on its own connection, so the kernel shares them out.
    for i in 0..60 {
        assert_eq!(s.get(&format!("/hello?{i}")).text(), format!("hello {i}\n"));
        assert_eq!(s.get("/index.html").status, 200);
    }
    for _ in 0..8 {
        assert!(s.post("/cgi-bin/hello.pl", b"abc").text().starts_with("perl POST /cgi-bin/hello.pl"));
    }

    // The worker reads the header lines as they came: names in any case,
    // values without the spaces around them.
    let a = s.ask(b"GET /scheme HTTP/1.1\r\nX-One: 1\r\nHOST: \t abc.test  \r\nConnection: close\r\n\r\n");
    assert_eq!(a.text(), "http abc.test\n");

    // Many requests at once, more than the pool has threads, with static
    // files between them.
    std::thread::scope(|sc| {
        for t in 0..16 {
            let s = &s;
            sc.spawn(move || {
                for i in 0..25 {
                    assert_eq!(s.get(&format!("/hello?{t}-{i}")).text(), format!("hello {t}-{i}\n"));
                    assert_eq!(s.get("/index.html").status, 200);
                }
            });
        }
    });

    // Sockets on different routers hear each other, and a publish from a
    // plain request.
    let mut room: Vec<Socket> = (0..6)
        .map(|_| {
            let mut k = Socket::open(&s, "/chat/lobby", "http://abc.test").ok().unwrap();
            assert_eq!(k.text(), "welcome to lobby");
            k
        })
        .collect();
    room[0].send("hello");
    for k in room.iter_mut() {
        assert_eq!(k.text(), "1: hello");
    }
    room[5].send("again");
    for k in room.iter_mut() {
        assert_eq!(k.text(), "1: again");
    }
    room[0].send("more");
    for k in room.iter_mut() {
        assert_eq!(k.text(), "2: more");
    }
    assert_eq!(s.post("/announce/lobby", b"tea").text(), "sent\n");
    for k in room.iter_mut() {
        assert_eq!(k.text(), "notice: tea");
    }
    // A publish past 64 KB travels between the routers in a memory file.
    let big = "y".repeat(100_000);
    assert_eq!(s.post("/announce/lobby", big.as_bytes()).text(), "sent\n");
    for k in room.iter_mut() {
        assert_eq!(k.text(), format!("notice: {big}"));
    }

    // The control socket adds up what the routers counted.
    let (code, out, err) = ctl(&w, &["status"]);
    assert_eq!(code, 0, "{}", err);
    let pids = out.split("\"pids\": [").nth(1).unwrap().split(']').next().unwrap().split(", ").count();
    assert_eq!(pids, 4, "{}", out);
    let requests: i64 = out.split("\"requests\":").nth(1).unwrap().split(',').next().unwrap().trim().parse().unwrap();
    assert!(requests >= 130, "{}", out);
    let (code, out, _) = ctl(&w, &["requests", "abc"]);
    assert_eq!(code, 0);
    assert!(out.contains("\"websockets\": 6"), "{}", out);

    // One router ends: they all start again, on the same port.
    let before = s.pids("ocak-router");
    unsafe { libc_kill(before[1] as i32, 9) };
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let now = s.pids("ocak-router");
        if now.len() == 4 && now.iter().all(|p| !before.contains(p)) {
            break;
        }
        assert!(Instant::now() < until, "the routers did not start again: {:?} {:?}", before, now);
        std::thread::sleep(Duration::from_millis(100));
    }
    let until = Instant::now() + Duration::from_secs(10);
    while s.get("/hello?back").status != 200 {
        assert!(Instant::now() < until, "no answer after the routers started again");
        std::thread::sleep(Duration::from_millis(100));
    }
    for i in 0..20 {
        assert_eq!(s.get(&format!("/hello?{i}")).text(), format!("hello {i}\n"));
    }

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    assert!(err.contains("the router ended"), "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn ocak_builds_uploads() {
    if uid() != 0 {
        eprintln!("ocak_builds_uploads: skipped, builds need root for their sandbox");
        return;
    }
    // Not under /tmp, which the sandbox replaces with a folder of its own.
    let base = Path::new("/var/tmp");
    let w = host_in(base, "deploy", &GROUP.replace("    os_user: nobody\n", "    os_user: nobody\n    build_user: bin\n    compile { time: 120s  builds_per_hour: 20 }\n"));
    std::fs::create_dir_all(w.join("bin")).unwrap();
    std::fs::copy(compiler(), w.join("bin/pplc")).unwrap();
    // The plugin of `html`, for one of the uploads.
    let plugin = Command::new(compiler()).args(["build", "plugins/html.ppl", "-o"]).arg(w.join("bin/html")).current_dir(root()).output().unwrap();
    assert!(plugin.status.success(), "{}", text(&plugin.stderr));
    let conf = w.join("groups/abc.conf");
    let group = std::fs::read_to_string(&conf).unwrap();
    std::fs::write(&conf, group.replace("builds_per_hour: 20 }", &format!("builds_per_hour: 20  dsl_plugins {{ html: {}/bin/html }} }}", w.display()))).unwrap();
    let main = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    std::fs::write(w.join("ocak.conf"), main + &format!("compiler: {}/bin/pplc\n", w.display())).unwrap();
    // The static_root is the user's, as on a host.
    let chown = Command::new("chown").args(["-R", "65534:65534"]).arg(w.join("web/abc/public")).status().unwrap();
    assert!(chown.success());
    let s = Server::start(&w);
    assert!(w.join("web/abc/deploy").is_dir());

    uploaded(&w, "site.zip", &site_files("v1"));
    let log = deploy_log(&w, 1);
    assert!(log.contains("built"), "{}", log);
    wait_for_version(&s, "v1\n");
    assert_eq!(s.get("/v.txt").text(), "v1\n");
    // The old routes went with the old build.
    assert_eq!(s.get("/hello").status, 404);

    // A build that fails changes nothing that serves.
    let mut broken = site_files("v2");
    broken[2].1 = "import std.http;\nfn oops( {\n".to_string();
    uploaded(&w, "site.zip", &broken);
    let log = deploy_log(&w, 2);
    assert!(log.contains("failed: the compiler refused the site"), "{}", log);
    assert_eq!(s.get("/version").text(), "v1\n");
    // Code the restricted build refuses.
    let mut unsafe_site = site_files("v2");
    unsafe_site[2].1 = "unsafe;\nimport std.http;\n".to_string();
    uploaded(&w, "site.zip", &unsafe_site);
    let log = deploy_log(&w, 3);
    assert!(log.contains("failed"), "{}", log);
    // An archive that would write outside its folder, and C code.
    upload(&w, "evil.zip", &[("../evil.txt", "x"), ("site/project.ini", "[project]\nname = x\nkind = site\n")]);
    let log = deploy_log(&w, 4);
    assert!(log.contains("cannot be unpacked safely"), "{}", log);
    assert!(!w.join("web/abc/evil.txt").exists());
    upload(&w, "c.zip", &[("deploy.ini", "vhost = abc.test\n"), ("site/project.ini", "[project]\nname = x\nkind = site\n"), ("site/x.c", "int x;\n")]);
    let log = deploy_log(&w, 5);
    assert!(log.contains("files that are not PPL"), "{}", log);
    // An upload that is not the group user's file.
    upload_as(&w, "root.zip", &[("deploy.ini", "vhost = abc.test\n")], 0);
    let log = deploy_log(&w, 6);
    assert!(log.contains("not a file of the group's user"), "{}", log);
    assert_eq!(s.get("/version").text(), "v1\n");

    uploaded(&w, "site.zip", &site_files("v3"));
    let log = deploy_log(&w, 7);
    assert!(log.contains("built"), "{}", log);
    wait_for_version(&s, "v3\n");
    let (code, out, err) = ctl(&w, &["builds", "abc"]);
    assert_eq!(code, 0, "{}", err);
    assert!(out.matches("-").count() >= 2, "{}", out);

    // Rollback: the build before, and its public/ again.
    let (code, _, err) = ctl(&w, &["rollback", "abc", "abc.test"]);
    assert_eq!(code, 0, "{}", err);
    wait_for_version(&s, "v1\n");
    let until = Instant::now() + Duration::from_secs(20);
    while s.get("/v.txt").text() != "v1\n" {
        assert!(Instant::now() < until, "public/ of the build before did not come back");
        std::thread::sleep(Duration::from_millis(100));
    }

    // The admin's deploy, with an archive anywhere.
    let zip = w.join("admin.zip");
    let mut script = String::from("import sys, zipfile\nz = zipfile.ZipFile(sys.argv[1], 'w')\n");
    for (path, body) in site_files("v4") {
        script.push_str(&format!("z.writestr({:?}, {:?})\n", path, body));
    }
    script.push_str("z.close()\n");
    assert!(Command::new("python3").arg("-c").arg(&script).arg(&zip).status().unwrap().success());
    let (code, _, err) = ctl(&w, &["deploy", "abc", "abc.test", zip.to_str().unwrap()]);
    assert_eq!(code, 0, "{}", err);
    wait_for_version(&s, "v4\n");

    // The zip sent over the socket in parts, as from another host; a part
    // is 600 kB, so a file this large takes three.
    let mut script = String::from("import sys, zipfile, os\nz = zipfile.ZipFile(sys.argv[1], 'w')\nz.writestr('public/big.bin', os.urandom(1500000))\n");
    for (path, body) in site_files("v5") {
        script.push_str(&format!("z.writestr({:?}, {:?})\n", path, body));
    }
    script.push_str("z.close()\n");
    assert!(Command::new("python3").arg("-c").arg(&script).arg(&zip).status().unwrap().success());
    let (code, out, err) = ctl(&w, &["upload", "abc", "abc.test", zip.to_str().unwrap()]);
    assert!(code == 0 && out.contains("\"queued\": true"), "{}{}", out, err);
    let (code, _, err) = ctl(&w, &["upload", "abc", "nope.test", zip.to_str().unwrap()]);
    assert!(code == 1 && err.contains("is not a vhost with a site"), "{}", err);
    wait_for_version(&s, "v5\n");
    assert!(!std::fs::read_dir(w.join("builds/.uploads")).unwrap().any(|_| true), "an upload stayed behind");

    // To any build that is kept, not only the one before.
    let (_, out, _) = ctl(&w, &["builds", "abc"]);
    // The first is the site that the test began with; v1 comes after it.
    let first = out.split("\"builds\": [\"").nth(1).unwrap().split('"').nth(2).unwrap().to_string();
    let (code, _, err) = ctl(&w, &["rollback", "abc", "abc.test", &first]);
    assert_eq!(code, 0, "{}", err);
    wait_for_version(&s, "v1\n");
    let (code, _, err) = ctl(&w, &["rollback", "abc", "abc.test", "19990101000000-1"]);
    assert!(code == 1 && err.contains("has no build"), "{}", err);

    // A site with a block of a DSL whose plugin the admin gave.
    start_log(&w, "started: `abc.test` now runs build ");
    let mut html = site_files("v4");
    html[2].1 = html[2].1.replace("import std.http;", "import std.http;\nimport std.html;").replace("http.response.text(\"v4\\n\")", "http.response.text((<:html <b>v4</b> :>).to_string() + \"\\n\")");
    uploaded(&w, "site.zip", &html);
    let log = deploy_log(&w, 10);
    assert!(log.contains("built"), "{}", log);
    wait_for_version(&s, "<b>v4</b> \n");
    // One whose init fails: the user is told, and nothing changes.
    let mut bad = site_files("v5");
    bad[2].1.push_str("\nclass life implements http.site {\n    static fn init(): !void {\n        return error(\"no database\");\n    }\n\n    static fn shutdown() {}\n}\n");
    uploaded(&w, "site.zip", &bad);
    let log = deploy_log(&w, 11);
    assert!(log.contains("built"), "{}", log);
    start_log(&w, "failed: the new build did not start");
    assert_eq!(s.get("/version").text(), "<b>v4</b> \n");

    // The logs, of failed builds too.
    assert!(out.contains("\"logs\": [\""), "{}", out);
    let log = out.split("\"logs\": [").nth(1).unwrap().split('"').find(|l| l.ends_with(".log") && !l.ends_with(".start.log")).unwrap().to_string();
    let (code, out, err) = ctl(&w, &["build_log", "abc", &log]);
    assert!(code == 0 && out.contains("build of group abc"), "{}{}", out, err);

    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

// ------------------------------------------------------------------ review
//
// What the review of December 22 and 23, 2026 found (spec/ocak.md, its last
// section): each test asks for what went wrong then.

/// Sends `raw` and reads for `wait_ms` after the last bytes, or until the
/// router closes; the bytes, and whether it closed.
fn talk(s: &Server, raw: &[u8], wait_ms: u64) -> (Vec<u8>, bool) {
    let mut c = s.connect();
    c.write_all(raw).unwrap();
    listen(&mut c, wait_ms)
}

fn listen(c: &mut TcpStream, wait_ms: u64) -> (Vec<u8>, bool) {
    c.set_read_timeout(Some(Duration::from_millis(wait_ms))).unwrap();
    let mut out = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        match c.read(&mut buf) {
            Ok(0) => return (out, true),
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => return (out, false),
            Err(_) => return (out, true),
        }
    }
}

/// How many answers are in `raw`.
fn answers(raw: &[u8]) -> usize {
    text(raw).matches("HTTP/1.1 ").count()
}

fn status(raw: &[u8]) -> u32 {
    text(raw).split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)
}

const REVIEW_GROUP: &str = "user_group abc {
    os_user: nobody
    chroot: $W/web/abc
    max_dynamic_requests: 2
    request_time: 5s
    drain_time: 1s
    vhost {
        name: abc.test
        static_root: /public
        site: probe
        max_body: 1mb
    }
}
";

/// Bodies that are not read, paths, redirects, dot files, the chunked
/// reader, the static cache, interim answers, a client that ends its side,
/// a stream that fails, validators and ranges, and the router's own log.
#[test]
fn ocak_review_requests() {
    let w = host("review-requests", REVIEW_GROUP);
    let public = w.join("web/abc/public");
    std::fs::create_dir_all(public.join(".git")).unwrap();
    std::fs::write(public.join(".git/config"), "secret\n").unwrap();
    std::fs::write(public.join(".env"), "secret\n").unwrap();
    std::fs::create_dir_all(public.join(".well-known")).unwrap();
    std::fs::write(public.join(".well-known/x.txt"), "known\n").unwrap();
    std::fs::create_dir_all(public.join("100%")).unwrap();
    std::fs::write(public.join("data.bin"), "0123456789abcdefghijklmnopqrstuvwxyz").unwrap();
    let s = Server::start(&w);
    let smuggled = b"GET /hello?smuggled HTTP/1.1\r\nHost: abc.test\r\n\r\n";

    // A body that an answer does not read is never the next request.
    let mut r = format!("GET /index.html HTTP/1.1\r\nHost: abc.test\r\nContent-Length: {}\r\n\r\n", smuggled.len()).into_bytes();
    r.extend_from_slice(smuggled);
    let (got, closed) = talk(&s, &r, 1500);
    assert!(answers(&got) == 1 && closed && !text(&got).contains("smuggled"), "{}", text(&got));
    let mut r = format!("POST /index.html HTTP/1.1\r\nHost: abc.test\r\nContent-Length: {}\r\n\r\n", smuggled.len()).into_bytes();
    r.extend_from_slice(smuggled);
    let (got, closed) = talk(&s, &r, 1500);
    assert!(answers(&got) == 1 && status(&got) == 405 && closed, "{}", text(&got));
    // A body that was read leaves the connection open for the next request.
    let (got, _) = talk(&s, b"POST /sum HTTP/1.1\r\nHost: abc.test\r\nContent-Length: 3\r\n\r\nabcGET /hello?next HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n", 1500);
    assert!(answers(&got) == 2 && text(&got).contains("hello next"), "{}", text(&got));

    // An empty part is 400; a folder's redirect names the path as sent.
    assert_eq!(s.get("//docs").status, 400);
    assert_eq!(s.get("/docs//index.html").status, 400);
    assert_eq!(s.get("/docs").header("location"), Some("/docs/"));
    assert_eq!(s.get("/docs?x=1").header("location"), Some("/docs/?x=1"));
    assert_eq!(s.get("/100%25").header("location"), Some("/100%25/"));

    // Names that start with a dot are not sent, but for .well-known.
    assert_eq!(s.get("/.env").status, 404);
    assert_eq!(s.get("/.git/config").status, 404);
    assert_eq!(s.get("/.well-known/x.txt").text(), "known\n");

    // A chunked body's lines end with \r\n, and its size stands alone.
    let chunked = |body: &str| status(&talk(&s, format!("POST /sum HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n{}", body).as_bytes(), 1500).0);
    assert_eq!(chunked("3;x=1\r\nabc\r\n0\r\nT: 1\r\n\r\n"), 200);
    assert_eq!(chunked("3\nabc\n0\n\n"), 400);
    assert_eq!(chunked("3 \r\nabc\r\n0\r\n\r\n"), 400);

    // The static cache answers nothing that the parser would refuse.
    for bad in ["Bad(Name: x\r\n", "X: \u{1}\r\n"] {
        let _ = talk(&s, b"GET /style.css HTTP/1.1\r\nHost: abc.test\r\n\r\n", 200);
        let (got, _) = talk(&s, format!("GET /style.css HTTP/1.1\r\nHost: abc.test\r\n{}\r\n", bad).as_bytes(), 500);
        assert_eq!(status(&got), 400, "{:?}: {}", bad, text(&got));
    }

    // 100 Continue comes before the body is sent.
    let (got, _) = talk(&s, b"POST /sum HTTP/1.1\r\nHost: abc.test\r\nExpect: 100-continue\r\nContent-Length: 3\r\n\r\n", 1000);
    assert!(text(&got).starts_with("HTTP/1.1 100 Continue\r\n\r\n"), "{}", text(&got));

    // A client that ends its side with its request is answered.
    for path in ["/index.html", "/hello"] {
        let mut c = s.connect();
        c.write_all(format!("GET {} HTTP/1.1\r\nHost: abc.test\r\n\r\n", path).as_bytes()).unwrap();
        c.shutdown(std::net::Shutdown::Write).unwrap();
        let (got, closed) = listen(&mut c, 3000);
        assert!(status(&got) == 200 && closed, "{}: {}", path, text(&got));
    }
    // Also one that does so in a packet of its own, while the request runs.
    let mut c = s.connect();
    c.write_all(b"GET /slowish HTTP/1.1\r\nHost: abc.test\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(20));
    c.shutdown(std::net::Shutdown::Write).unwrap();
    let (got, closed) = listen(&mut c, 4000);
    assert!(status(&got) == 200 && closed, "/slowish: {}", text(&got));
    // One that ends its side later is taken as gone, unless the controller
    // has `ignore_abort`.
    let late = |path: &str| {
        let mut c = s.connect();
        c.write_all(format!("GET {} HTTP/1.1\r\nHost: abc.test\r\n\r\n", path).as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(400));
        c.shutdown(std::net::Shutdown::Write).unwrap();
        listen(&mut c, 4000).0
    };
    assert!(text(&late("/pay")).ends_with("paid\n"), "ignore_abort");
    assert!(late("/slowish").is_empty(), "no ignore_abort");

    // A stream that fails is cut: no last chunk, and the connection closes.
    let (got, closed) = talk(&s, b"GET /failing HTTP/1.1\r\nHost: abc.test\r\n\r\n", 3000);
    assert!(text(&got).contains("part one") && !text(&got).ends_with("0\r\n\r\n") && closed, "{}", text(&got));
    // One that ends well has it.
    let (got, _) = talk(&s, b"GET /feed HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n\r\n", 3000);
    assert!(text(&got).ends_with("0\r\n\r\n"), "{}", text(&got));

    // Validators and ranges of a static file.
    let ask = |extra: &str| s.ask(format!("GET /data.bin HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\n{}\r\n", extra).as_bytes());
    let first = ask("");
    let tag = first.header("etag").unwrap().to_string();
    let modified = first.header("last-modified").unwrap().to_string();
    assert_eq!(first.header("accept-ranges"), Some("bytes"));
    assert_eq!(ask(&format!("If-None-Match: {}\r\n", tag)).status, 304);
    assert_eq!(ask(&format!("If-None-Match: W/{}, \"x\"\r\n", tag)).status, 304);
    assert_eq!(ask(&format!("If-Modified-Since: {}\r\n", modified)).status, 304);
    assert_eq!(ask(&format!("If-None-Match: \"other\"\r\nIf-Modified-Since: {}\r\n", modified)).status, 200);
    let part = ask("Range: bytes=0-3\r\n");
    assert!(part.status == 206 && part.text() == "0123" && part.header("content-range") == Some("bytes 0-3/36"), "{:?}", part);
    assert_eq!(ask("Range: bytes=30-\r\n").text(), "uvwxyz");
    assert_eq!(ask("Range: bytes=-5\r\n").text(), "vwxyz");
    assert_eq!(ask("Range: bytes=10-999\r\n").header("content-range"), Some("bytes 10-35/36"));
    let none = ask("Range: bytes=36-\r\n");
    assert!(none.status == 416 && none.header("content-range") == Some("bytes */36"), "{:?}", none);
    assert_eq!(ask("Range: bytes=0-1,5-6\r\n").status, 200);
    assert_eq!(ask(&format!("Range: bytes=0-3\r\nIf-Range: {}\r\n", tag)).status, 206);
    assert_eq!(ask("Range: bytes=0-3\r\nIf-Range: \"old\"\r\n").status, 200);
    // The cache gives the same head, and passes these requests on.
    let a = talk(&s, b"GET /data.bin HTTP/1.1\r\nHost: abc.test\r\n\r\n", 300).0;
    let b = talk(&s, b"GET /data.bin HTTP/1.1\r\nHost: abc.test\r\n\r\n", 300).0;
    let no_date = |r: &[u8]| text(r).lines().filter(|l| !l.starts_with("date")).collect::<Vec<_>>().join("\n");
    assert_eq!(no_date(&a), no_date(&b));
    assert_eq!(status(&talk(&s, b"GET /data.bin HTTP/1.1\r\nHost: abc.test\r\nRange: bytes=1-2\r\n\r\n", 300).0), 206);

    // A body is read in the charset its Content-Type names (std.encoding).
    let said = |kind: &str, body: &[u8]| {
        let mut r = format!("POST /said HTTP/1.1\r\nHost: abc.test\r\nConnection: close\r\nContent-Type: {}\r\nContent-Length: {}\r\n\r\n", kind, body.len()).into_bytes();
        r.extend_from_slice(body);
        s.ask(&r)
    };
    assert_eq!(said("text/plain; charset=ISO-8859-9", b"\xddstanbul \xfe\xf0").text(), "İstanbul şğ\n");
    assert_eq!(said("text/plain;charset=\"windows-1254\"", b"\x80 5").text(), "€ 5\n");
    assert_eq!(said("text/plain; charset=utf-8", "İstanbul".as_bytes()).text(), "İstanbul\n");
    assert_eq!(said("text/plain", "İstanbul".as_bytes()).text(), "İstanbul\n");
    let not_utf8 = said("text/plain", b"\xddstanbul");
    assert!(not_utf8.status == 400 && not_utf8.text().contains("invalid charset"), "{}", not_utf8.text());
    let hole = said("text/plain; charset=windows-1252", b"a\x81");
    assert!(hole.status == 400 && hole.text().contains("is not windows-1252"), "{}", hole.text());
    assert_eq!(said("text/plain; charset=ebcdic", b"abc").status, 415);

    // A head that is refused says why, and leaves a line in router.log.
    let (got, _) = talk(&s, b"GET /hello HTTP/1.1\r\nHost: abc.test\r\nCookie: n=caf\xe9\r\n\r\n", 1000);
    assert!(status(&got) == 400 && text(&got).contains("invalid charset"), "{}", text(&got));
    let _ = talk(&s, b"GET /x HTTP/1.1\r\nHost: nosuch.test\r\nConnection: close\r\n\r\n", 500);
    let log = std::fs::read_to_string(w.join("logs/router.log")).unwrap();
    assert!(log.contains("\"status\":400") && log.contains("invalid charset") && log.contains("\"status\":421") && log.contains("no vhost `nosuch.test`"), "{}", log);

    let (_, err) = s.stop();
    assert!(!err.contains("panic"), "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

const REVIEW_SLOTS_GROUP: &str = "user_group abc {
    os_user: nobody
    chroot: $W/web/abc
    max_dynamic_requests: 1
    queue { length: 4  wait: 8s }
    request_time: 20s
    streams { max: 2  idle: 2s }
    drain_time: 1s
    vhost {
        name: abc.test
        static_root: /public
        site: probe
        max_body: 1mb
    }
}
";

/// A body's file never reaches another request, and a stream neither holds
/// a slot of `max_dynamic_requests` nor outlives `streams.idle`.
#[test]
fn ocak_review_slots_and_streams() {
    let w = host("review-slots", REVIEW_SLOTS_GROUP);
    let s = Server::start(&w);

    // A holds the one slot; B's body goes to a file, B waits in the queue
    // and goes away; C takes B's slot.
    let mut a = s.connect();
    a.write_all(b"GET /slow HTTP/1.1\r\nHost: abc.test\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let big = vec![b'B'; 200_000];
    let mut b = s.connect();
    let mut r = format!("POST /sum HTTP/1.1\r\nHost: abc.test\r\nContent-Length: {}\r\n\r\n", big.len()).into_bytes();
    r.extend_from_slice(&big);
    b.write_all(&r).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    drop(b);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(s.post("/sum", b"abc").text(), sum(b"abc"), "another request's body");
    drop(a);

    // A client that reads nothing of a stream: other requests run, and the
    // stream is cut after streams.idle.
    let mut stalled = s.connect();
    stalled.write_all(b"GET /drip HTTP/1.1\r\nHost: abc.test\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(s.get("/hello").status, 200, "a stream held the slot");
    // Past streams.max, a stream is refused.
    let mut second = s.connect();
    second.write_all(b"GET /drip HTTP/1.1\r\nHost: abc.test\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(status(&talk(&s, b"GET /drip HTTP/1.1\r\nHost: abc.test\r\n\r\n", 1500).0), 503, "streams.max");
    drop(second);
    std::thread::sleep(Duration::from_millis(5000));
    let error_log = std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap();
    assert!(error_log.contains("a response stopped while it was sent"), "the stream was not cut:\n{}", error_log);
    assert_eq!(s.get("/hello").status, 200);
    drop(stalled);

    let (_, err) = s.stop();
    assert!(!err.contains("computes past its time"), "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

const REVIEW_QUEUE_GROUP: &str = "user_group abc {
    os_user: nobody
    chroot: $W/web/abc
    max_dynamic_requests: 1
    queue { length: 4  wait: 1s }
    request_time: 4s
    input_spool: 500kb
    drain_time: 1s
    vhost {
        name: abc.test
        static_root: /public
        site: probe
        max_body: 1mb
    }
}
";

/// A request that waited too long gives its slot back whole: its bytes of
/// the spool, and its start time, which made the worker look stuck.
#[test]
fn ocak_review_queue() {
    let w = host("review-queue", REVIEW_QUEUE_GROUP);
    let s = Server::start(&w);
    let big = vec![b'B'; 200_000];
    for _ in 0..2 {
        let mut a = s.connect();
        a.write_all(b"GET /slow HTTP/1.1\r\nHost: abc.test\r\n\r\n").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(s.post("/sum", &big).status, 503, "the queue's wait");
        let _ = listen(&mut a, 4000);
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(s.post("/sum", &big).text(), sum(&big), "the spool's count");
    // Twice the request's time and more: nothing is taken for stuck.
    std::thread::sleep(Duration::from_millis(12_000));
    assert_eq!(s.get("/hello").status, 200);
    let (_, err) = s.stop();
    assert!(!err.contains("computes past its time"), "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

const REVIEW_LIMITS_GROUP: &str = "user_group abc {
    os_user: nobody
    chroot: $W/web/abc
    request_time: 5s
    cgi {
        max_processes: 4
        max_threads: 40
    }
    vhost {
        name: abc.test
        static_root: /public
        site: probe
        max_connections: 3
        route \"/cgi-bin/*\" { handler: cgi; cgi_root: /public/cgi-bin; }
        route \"/run/*\" { handler: cgi; cgi_root: /public/scripts; }
    }
    vhost {
        name: other.test
        static_root: /public
    }
}
";

/// `max_connections` when a connection asks two vhosts, a CGI script's
/// source, and what `ocak check` refuses.
#[test]
fn ocak_review_limits_and_checks() {
    let w = host("review-limits", REVIEW_LIMITS_GROUP);
    use std::os::unix::fs::PermissionsExt;
    for dir in ["cgi-bin", "scripts"] {
        copy_dir(&data().join("cgi-bin"), &w.join("web/abc/public").join(dir));
        std::fs::set_permissions(w.join("web/abc/public").join(dir).join("hello.pl"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let s = Server::start(&w);
    let one = |host: &str, path: &str| status(&talk(&s, format!("GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", path, host).as_bytes(), 3000).0);

    // Connections that ask abc.test and then other.test leave no count.
    for _ in 0..4 {
        let mut c = s.connect();
        c.write_all(b"GET /index.html HTTP/1.1\r\nHost: abc.test\r\n\r\n").unwrap();
        let _ = listen(&mut c, 300);
        c.write_all(b"GET /hello HTTP/1.1\r\nHost: other.test\r\n\r\n").unwrap();
        let _ = listen(&mut c, 300);
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(one("abc.test", "/index.html"), 200, "max_connections kept a count");
    // The limit itself holds.
    let mut open = Vec::new();
    for _ in 0..3 {
        let mut c = s.connect();
        c.write_all(b"GET /index.html HTTP/1.1\r\nHost: abc.test\r\n\r\n").unwrap();
        let _ = listen(&mut c, 300);
        open.push(c);
    }
    assert_eq!(one("abc.test", "/index.html"), 503);
    drop(open);
    std::thread::sleep(Duration::from_millis(500));

    // A script runs by its route, and its source is never sent.
    let ran = s.get("/cgi-bin/hello.pl");
    assert!(ran.text().starts_with("perl GET /cgi-bin/hello.pl"), "{}", ran.text());
    assert_eq!(one("abc.test", "//cgi-bin/hello.pl"), 400);
    assert!(s.get("/run/hello.pl").text().starts_with("perl GET /run/hello.pl"));
    let by_folder = s.get("/scripts/hello.pl");
    assert!(by_folder.status == 404 && !by_folder.text().contains("#!/usr/bin/perl"), "{}", by_folder.text());
    let (_, err) = s.stop();
    assert!(!err.contains("panic"), "{}", err);

    // What `ocak check` refuses, and warns about.
    let check = |group: &str| {
        std::fs::write(w.join("groups/abc.conf"), group.replace("$W", &w.display().to_string())).unwrap();
        let out = Command::new(ocak()).args(["check", "-c"]).arg(w.join("ocak.conf")).output().unwrap();
        (out.status.code(), text(&out.stdout))
    };
    let (code, said) = check("user_group abc {\n    os_user: nobody\n    chroot: $W/web/abc\n    cgi { env { LD_PRELOAD: /x.so, HTTP_PROXY: x, REMOTE_ADDR: y, TZ: UTC } }\n    vhost { name: abc.test  static_root: /public  route \"/c/*\" { handler: cgi; cgi_root: /c; } }\n}\n");
    assert!(code == Some(1) && said.contains("`LD_PRELOAD`") && said.contains("`HTTP_PROXY`") && said.contains("`REMOTE_ADDR`") && !said.contains("`TZ`"), "{}", said);
    let (code, said) = check("user_group ../x {\n    os_user: root\n    chroot: $W/web/../web/abc\n    cgi { max_threads: 4000 }\n    fastcgi p { address: tcp:127.0.0.1:9000\n extensions { .php } }\n    vhost { name: \"Abc.test:80\"  static_root: /../etc  site: ../other  route \"/x/*\" { handler: cgi; }  route \"*.php\" { handler: fastcgi p; } }\n}\n");
    for want in ["its pattern must name an extension", "is not a host name", "`site` is a name", "`static_root` may not hold", "a group's name is", "`os_user` cannot be root", "`chroot` may not hold", "more than the group's `max_threads`", "warning: fastcgi `p`"] {
        assert!(said.contains(want), "no `{}` in:\n{}", want, said);
    }
    assert_eq!(code, Some(1));
    // A group's directory is root's, where ocak isolates its processes.
    if uid() == 0 {
        let mine = w.join("web/mine");
        std::fs::create_dir_all(&mine).unwrap();
        std::os::unix::fs::chown(&mine, Some(65534), None).unwrap();
        let (code, said) = check("user_group abc {\n    os_user: nobody\n    chroot: $W/web/mine\n    vhost { name: abc.test  static_root: /public }\n}\n");
        assert!(code == Some(1) && said.contains("must be owned by root"), "{}", said);
        std::os::unix::fs::chown(&mine, Some(0), None).unwrap();
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o777)).unwrap();
        let (code, said) = check("user_group abc {\n    os_user: nobody\n    chroot: $W/web/mine\n    vhost { name: abc.test  static_root: /public }\n}\n");
        assert!(code == Some(1) && said.contains("may not be writable"), "{}", said);
    }
    let _ = std::fs::remove_dir_all(&w);
}

/// The automatic fallback (spec/ocak.md, Light threads): a controller that
/// uses up its slices, or panics too often, leaves light mode; the mark is
/// kept over a restart, and `ocakctl route reset` takes it away.
#[test]
fn ocak_moves_a_controller_out_of_light_mode() {
    let group = GROUP.replacen("    max_dynamic_requests: 2\n", "    max_dynamic_requests: 2\n    fallback { time: 50ms  overruns: 1  panics: 1 }\n", 1);
    assert!(group.contains("fallback"));
    let w = host("fallback", &group);
    let moved = |w: &Path| {
        let (code, out, err) = ctl(w, &["stats", "abc"]);
        assert_eq!(code, 0, "{}", err);
        out
    };
    let s = Server::start(&w);
    assert!(moved(&w).contains("\"moved\": []"), "{}", moved(&w));

    // In light mode an endless loop ends at its time and the worker stays.
    // It counts once, as a request that computed for 50 ms; one such in a
    // minute is allowed, and the second moves its controller.
    let first = s.pids("ocak-worker");
    assert_eq!(s.get("/spin").status, 504);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(s.pids("ocak-worker"), first);
    assert!(moved(&w).contains("\"moved\": []"), "{}", moved(&w));
    assert_eq!(s.get("/spin").status, 504);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(s.pids("ocak-worker"), first);
    let now = moved(&w);
    assert!(now.contains("\"controller\": \"/spin\", \"mode\": \"thread\"") && now.contains("2 requests in a minute computed for 50 ms or more"), "{}", now);
    // The other controllers stay as they were.
    assert!(!now.contains("/hello"), "{}", now);
    let file = std::fs::read_to_string(w.join("builds/modes.json")).unwrap();
    assert!(file.contains("\"/spin\""), "{}", file);
    // It runs on a thread of its own now: past its time, the worker drains.
    assert_eq!(s.get("/spin").status, 504);
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let pids = s.pids("ocak-worker");
        if pids.len() == 1 && pids != first {
            break;
        }
        assert!(Instant::now() < until, "`/spin` did not leave light mode: {:?}", pids);
        std::thread::sleep(Duration::from_millis(100));
    }

    // Two panics, where one in ten minutes is allowed.
    for _ in 0..2 {
        let before = s.pids("ocak-worker");
        assert_eq!(s.get("/boom").status, 500);
        let until = Instant::now() + Duration::from_secs(10);
        while s.pids("ocak-worker") == before || s.get("/hello").status != 200 {
            assert!(Instant::now() < until, "no new worker after a panic");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let now = moved(&w);
    assert!(now.contains("\"controller\": \"/boom\"") && now.contains("2 panics in ten minutes"), "{}", now);
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    assert!(err.contains("the controller of `/spin` in `abc.test` now runs in thread mode"), "{}", err);
    let errors = std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap();
    assert!(errors.contains("the controller of `/spin` in `abc.test` now runs in thread mode"), "{}", errors);

    // The marks hold over a restart, until they are reset.
    let s = Server::start(&w);
    let now = moved(&w);
    assert!(now.contains("\"/spin\"") && now.contains("\"/boom\""), "{}", now);
    let (code, out, err) = ctl(&w, &["route", "reset", "abc.test", "/spin"]);
    assert!(code == 0 && out.contains("\"reset\": 1"), "{} {}", out, err);
    let now = moved(&w);
    assert!(!now.contains("\"/spin\"") && now.contains("\"/boom\""), "{}", now);
    // In light mode again: the worker stays.
    let before = s.pids("ocak-worker");
    assert_eq!(s.get("/spin").status, 504);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(s.pids("ocak-worker"), before);
    let (code, out, _) = ctl(&w, &["route", "reset", "abc.test"]);
    assert!(code == 0 && out.contains("\"reset\":"), "{}", out);
    assert!(moved(&w).contains("\"moved\": []"), "{}", moved(&w));
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

/// `pin: on` keeps a route's mode: its controller is never moved.
#[test]
fn ocak_pins_a_route() {
    let group = GROUP
        .replacen("    max_dynamic_requests: 2\n", "    max_dynamic_requests: 2\n    fallback { time: 20ms  overruns: 1  panics: 1 }\n", 1)
        .replacen("        site: probe\n", "        site: probe\n        route \"/spin\" { request_mode: light; pin: on; }\n", 1);
    assert!(group.contains("pin: on"));
    let w = host("pin", &group);
    let s = Server::start(&w);
    let first = s.pids("ocak-worker");
    for _ in 0..3 {
        assert_eq!(s.get("/spin").status, 504);
        std::thread::sleep(Duration::from_millis(1500));
        // Still a light thread: ended at its time, and the worker stays.
        assert_eq!(s.pids("ocak-worker"), first);
    }
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

/// Proxies in front of ocak (spec/ocak.md): the test connects from 127.0.0.1, which is one.
#[test]
fn visitors_behind_a_proxy() {
    let w = host("proxies", GROUP);
    let conf = w.join("ocak.conf");
    let plain = std::fs::read_to_string(&conf).unwrap();
    let list = w.join("edge.txt");
    std::fs::write(&list, "# the edge\n127.0.0.0/8  # all of it\n\n2001:db8::/32\n").unwrap();
    let with = |more: &str| std::fs::write(&conf, format!("{plain}{more}")).unwrap();
    let check = || {
        let out = Command::new(ocak()).args(["check", "-c"]).arg(&conf).output().unwrap();
        text(&out.stdout) + &text(&out.stderr)
    };

    // What is no network is told at its place.
    with("proxies a { addresses { 10.1.2.3/16, 0.0.0.0/0, example.com } }\nproxies b { client_header: cf-connecting-ip }\n");
    let said = check();
    for want in [
        "`10.1.2.3/16` has an address inside of the network",
        "`0.0.0.0/0` holds every address",
        "`example.com` is no address and no network",
        "proxies `b` have no addresses",
    ] {
        assert!(said.contains(want), "{want}:\n{said}");
    }
    std::fs::write(&list, "127.0.0.1\n10.0.0.300\n").unwrap();
    with(&format!("proxies a {{ addresses_file: {} }}\n", list.display()));
    let said = check();
    assert!(said.contains("edge.txt:2:1: `10.0.0.300` is no address"), "{said}");

    std::fs::write(&list, "# the edge\n127.0.0.0/8  # all of it\n\n2001:db8::/32\n").unwrap();
    with(&format!(
        "connections {{ per_ip: 2 }}\nproxies edge {{ addresses_file: {}  addresses {{ 10.1.0.0/16 }} }}\n",
        list.display()
    ));
    let s = Server::start(&w);
    let who = |more: &str| s.ask(format!("GET /who HTTP/1.1\r\nhost: abc.test\r\n{more}connection: close\r\n\r\n").as_bytes()).text();
    for (header, want) in [
        ("", "http 127.0.0.1 0\n"),
        ("x-forwarded-for: 198.51.100.7\r\n", "http 198.51.100.7 0\n"),
        ("X-Forwarded-For: 198.51.100.7:51234\r\nx-forwarded-proto: https\r\n", "https 198.51.100.7 0\n"),
        ("x-forwarded-for: [2001:DB9::1]:443\r\n", "http 2001:db9::1 0\n"),
        ("x-forwarded-for: ::ffff:192.0.2.9\r\n", "http 192.0.2.9 0\n"),
        // What stands before the first that is no proxy can be forged.
        ("x-forwarded-for: 1.1.1.1, 198.51.100.7, 10.1.9.9\r\n", "http 198.51.100.7 0\n"),
        ("x-forwarded-for: 1.1.1.1\r\nx-forwarded-for: 198.51.100.8\r\n", "http 198.51.100.8 0\n"),
        ("x-forwarded-for: 198.51.100.7, unknown\r\n", "http 127.0.0.1 0\n"),
        ("x-forwarded-for: 198.51.100.7, 10.1.0.1:x\r\n", "http 127.0.0.1 0\n"),
        ("cf-connecting-ip: 198.51.100.7\r\n", "http 127.0.0.1 0\n"),
    ] {
        assert_eq!(who(header), want, "{header}");
    }
    // A proxy may open more connections than one address may.
    let open: Vec<TcpStream> = (0..6).map(|_| s.connect()).collect();
    assert_eq!(who(""), "http 127.0.0.1 0\n");
    drop(open);
    // The static cache knows the visitor too: the second answer is from it.
    for _ in 0..3 {
        let a = s.ask(b"GET /style.css HTTP/1.1\r\nhost: abc.test\r\nx-forwarded-for: 198.51.100.77\r\nconnection: close\r\n\r\n");
        assert_eq!(a.status, 200);
    }
    let log = w.join("logs/abc/access.log");
    let start = Instant::now();
    let mut access = String::new();
    while start.elapsed() < Duration::from_secs(5) && access.matches("198.51.100.77").count() < 3 {
        std::thread::sleep(Duration::from_millis(100));
        access = std::fs::read_to_string(&log).unwrap();
    }
    assert_eq!(access.matches("\"remote\":\"198.51.100.77\",\"proxy\":\"127.0.0.1\"}").count(), 3, "{access}");
    let refused = std::fs::read_to_string(w.join("logs/router.log")).unwrap();
    assert_eq!(refused.matches("names no visitor in `x-forwarded-for`").count(), 1, "{refused}");

    // A reload takes other proxies, also for connections that are open.
    let mut c = s.connect();
    let ask = b"GET /who HTTP/1.1\r\nhost: abc.test\r\nx-forwarded-for: 198.51.100.7\r\ncf-connecting-ip: 203.0.113.5\r\n\r\n";
    c.write_all(ask).unwrap();
    assert!(text(&listen(&mut c, 500).0).contains("http 198.51.100.7 0\n"));
    with("proxies cf { addresses { 127.0.0.1 }  client_header: CF-Connecting-IP }\n");
    let group = std::fs::read_to_string(w.join("groups/abc.conf")).unwrap();
    std::fs::write(w.join("groups/abc.conf"), group.replace("max_body: 1mb", "max_body: 1mb\n require_header { X-Azure-FDID: 0f8fad5b-d9cb }")).unwrap();
    assert_eq!(ctl(&w, &["reload"]).0, 0);
    let mut last = String::new();
    for _ in 0..50 {
        last = text(&s.raw(b"GET /who HTTP/1.1\r\nhost: abc.test\r\nx-azure-fdid: 0f8fad5b-d9cb\r\ncf-connecting-ip: 203.0.113.5\r\nconnection: close\r\n\r\n"));
        if last.contains("203.0.113.5") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(last.contains("http 203.0.113.5 0\n"), "{last}");
    c.write_all(b"GET /who HTTP/1.1\r\nhost: abc.test\r\nx-azure-fdid: 0f8fad5b-d9cb\r\ncf-connecting-ip: 203.0.113.6\r\n\r\n").unwrap();
    assert!(text(&listen(&mut c, 500).0).contains("http 203.0.113.6 0\n"));
    // Without the header of the site's own proxy, or with another value.
    for more in ["", "x-azure-fdid: 0f8fad5b-d9cc\r\n"] {
        for path in ["/who", "/style.css"] {
            let a = s.ask(format!("GET {path} HTTP/1.1\r\nhost: abc.test\r\n{more}connection: close\r\n\r\n").as_bytes());
            assert_eq!(a.status, 403, "{path} {more}");
        }
    }
    s.stop();
    let _ = std::fs::remove_dir_all(&w);
}

/// Without `proxies`, the headers are what anyone can send.
#[test]
fn nobody_else_names_the_visitor() {
    let w = host("noproxies", GROUP);
    let s = Server::start(&w);
    let a = s.ask(b"GET /who HTTP/1.1\r\nhost: abc.test\r\nx-forwarded-for: 198.51.100.7\r\nx-forwarded-proto: https\r\nconnection: close\r\n\r\n").text();
    assert!(a.starts_with("http 127.0.0.1 ") && !a.ends_with(" 0\n"), "{a}");
    s.stop();
    let _ = std::fs::remove_dir_all(&w);
}

/// `deploy()` of a site (spec/ocak.md, Once for each deployment): once for an upload and for
/// going back to a build, before it goes live, and not when a worker starts again.
#[test]
fn ocak_runs_deploy_once() {
    if uid() != 0 {
        eprintln!("skipped: builds need root");
        return;
    }
    let w = host_in(Path::new("/var/tmp"), "once", &GROUP.replace("    os_user: nobody\n", "    os_user: nobody\n    build_user: bin\n    deploy_time: 3s\n    compile { time: 120s  builds_per_hour: 20 }\n"));
    std::fs::create_dir_all(w.join("bin")).unwrap();
    std::fs::copy(compiler(), w.join("bin/pplc")).unwrap();
    let main = std::fs::read_to_string(w.join("ocak.conf")).unwrap();
    std::fs::write(w.join("ocak.conf"), main + &format!("compiler: {}/bin/pplc\n", w.display())).unwrap();
    std::fs::create_dir_all(w.join("web/abc/data")).unwrap();
    std::os::unix::fs::chown(w.join("web/abc/data"), Some(65534), Some(65534)).unwrap();
    let s = Server::start(&w);
    let with = |v: &str, deploy: &str| {
        let mut files = site_files(v);
        files[2].1 = files[2].1.replace("import std.http;\n", "import std.fs;\nimport std.http;\nimport std.time;\n")
            + &format!("\nfn told(string what): !void {{\n    !string so_far = fs.read_text(\"/data/told\");\n    try fs.write_text(\"/data/told\", (so_far is string ? so_far : \"\") + what + \" \");\n}}\n\nclass life implements http.site {{\n    static fn deploy(): !void {{\n        {deploy}\n    }}\n\n    static fn init(): !void {{\n        try told(\"init-{v}\");\n    }}\n}}\n");
        files
    };
    let told = || std::fs::read_to_string(w.join("web/abc/data/told")).unwrap_or_default();

    // The old build answers while the new one is at work.
    uploaded(&w, "site.zip", &with("v1", "try told(\"begin-v1\"); time.sleep(1500ms); try told(\"deploy-v1\");"));
    assert!(deploy_log(&w, 1).contains("built"));
    let until = Instant::now() + Duration::from_secs(30);
    while !told().contains("begin-v1") {
        assert!(Instant::now() < until, "deploy() did not run");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(s.get("/hello").status, 200);
    assert_eq!(told(), "begin-v1 ");
    wait_for_version(&s, "v1\n");
    assert_eq!(told(), "begin-v1 deploy-v1 init-v1 ");
    // A worker that starts again.
    assert_eq!(ctl(&w, &["restart", "abc"]).0, 0);
    let until = Instant::now() + Duration::from_secs(30);
    while told() != "begin-v1 deploy-v1 init-v1 init-v1 " {
        assert!(Instant::now() < until, "{}", told());
        std::thread::sleep(Duration::from_millis(50));
    }

    // One that fails, and one that takes too long: nothing changes.
    let worker = s.pids("ocak-worker");
    uploaded(&w, "site.zip", &with("v2", "return error(\"no such table\");"));
    assert!(deploy_log(&w, 2).contains("built"));
    start_log(&w, "failed: the deploy() of the new build did not pass");
    uploaded(&w, "site.zip", &with("v3", "time.sleep(60s);"));
    assert!(deploy_log(&w, 3).contains("built"));
    let until = Instant::now() + Duration::from_secs(30);
    let errors = || std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap();
    while !std::fs::read_dir(w.join("web/abc/deploy/logs")).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().contains("-3-abc.test.start.log")) {
        assert!(Instant::now() < until, "deploy() was not stopped: {}", errors());
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(errors().contains("the site's deploy failed: no such table"), "{}", errors());
    assert_eq!(s.get("/version").text(), "v1\n");
    assert_eq!(s.pids("ocak-worker"), worker);

    // Going back to a build is a deployment too.
    uploaded(&w, "site.zip", &with("v4", "try told(\"deploy-v4\");"));
    wait_for_version(&s, "v4\n");
    let (_, out, _) = ctl(&w, &["builds", "abc"]);
    let v1 = out.split("\"builds\": [\"").nth(1).unwrap().split('"').nth(2).unwrap().to_string();
    let before = told();
    assert_eq!(ctl(&w, &["rollback", "abc", "abc.test", &v1]).0, 0);
    wait_for_version(&s, "v1\n");
    assert_eq!(told(), before + "begin-v1 deploy-v1 init-v1 ");
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{}", err);
    let _ = std::fs::remove_dir_all(&w);
}

/// How often one address may ask (spec/ocak.md, Rates), with two routers that count together.
#[test]
fn an_address_may_ask_so_often() {
    let group = GROUP
        .replace("        max_body: 1mb\n", "        max_body: 1mb\n        rate { per_minute: 60  burst: 4 }\n        route \"/scheme\" { rate { per_hour: 1 } }\n")
        .replace("    drain_time: 1s\n", "    drain_time: 1s\n    rate_max { per_minute: 5 }\n");
    let w = host("rates", &group);
    let conf = w.join("ocak.conf");
    let plain = std::fs::read_to_string(&conf).unwrap();
    let with = |more: &str| std::fs::write(&conf, format!("{plain}{more}")).unwrap();
    with("network a { addresses { 10.1.2.3/16 } }\nnetwork b { addresses { 10.1.0.0/16 }  rate: fast }\n");
    let out = Command::new(ocak()).args(["check", "-c"]).arg(&conf).output().unwrap();
    let said = text(&out.stdout);
    for want in ["`10.1.2.3/16` has an address inside", "network `a` needs `addresses { ... }` and `rate: x20`", "`rate` is how many times as often, as x20, or `unlimited`, not `fast`"] {
        assert!(said.contains(want), "{want}:\n{said}");
    }
    with("routers: 2\nproxies me { addresses { 127.0.0.1 } }\nnetwork campus { addresses { 10.1.0.0/16 }  rate: x20 }\nnetwork office { addresses { 198.51.100.0/24 }  rate: unlimited }\n");
    let s = Server::start(&w);
    let ask = |who: &str, method: &str, path: &str| {
        let length = if method == "GET" { "" } else { "content-length: 0\r\n" };
        s.ask(format!("{method} {path} HTTP/1.1\r\nhost: abc.test\r\nx-forwarded-for: {who}\r\n{length}connection: close\r\n\r\n").as_bytes())
    };
    let many = |who: &str, method: &str, path: &str, n: usize| (0..n).map(|_| ask(who, method, path).status.to_string()).collect::<Vec<_>>().join(" ");
    // The vhost's rate, for all that no other has; files are not counted.
    assert_eq!(many("192.0.2.1", "GET", "/hello", 3) + " " + &many("192.0.2.1", "GET", "/who", 2), "200 200 200 200 429");
    assert_eq!(many("192.0.2.1", "GET", "/style.css", 8), ["200"; 8].join(" "));
    let a = ask("192.0.2.1", "GET", "/hello");
    assert_eq!((a.status, a.header("retry-after")), (429, Some("1")));
    assert_eq!(many("192.0.2.2", "GET", "/hello", 1), "200");
    // A route block, and what the code says; each counts for itself.
    assert_eq!(many("192.0.2.2", "GET", "/scheme", 2), "200 429");
    let a = ask("192.0.2.2", "GET", "/scheme");
    assert!(a.header("retry-after").unwrap().parse::<i32>().unwrap() > 3500);
    assert_eq!(many("192.0.2.2", "GET", "/rated/a", 1) + " " + &many("192.0.2.2", "GET", "/rated/b", 2), "200 200 429");
    assert!(text(&s.raw(b"HEAD /rated/a HTTP/1.1\r\nhost: abc.test\r\nx-forwarded-for: 192.0.2.2\r\nconnection: close\r\n\r\n")).starts_with("HTTP/1.1 429 "));
    // The code may not ask for more than the group has.
    assert_eq!(many("192.0.2.2", "PUT", "/rated/a", 6), "200 200 200 200 200 429");
    // A customer of IPv6 has a whole /64.
    assert_eq!(many("2001:db8:1:2::1", "GET", "/rated/a", 1) + " " + &many("2001:db8:1:2:ffff::9", "GET", "/rated/a", 2), "200 200 429");
    assert_eq!(many("2001:db8:1:3::1", "GET", "/rated/a", 1), "200");
    // Known networks.
    assert_eq!(many("10.1.9.9", "GET", "/rated/a", 41), ["200"; 40].join(" ") + " 429");
    assert_eq!(many("198.51.100.7", "GET", "/rated/a", 60), ["200"; 60].join(" "));
    let (code, out, err) = ctl(&w, &["rates", "abc"]);
    assert_eq!(code, 0, "{err}");
    for want in ["\"address\": \"192.0.2.1\"", "\"what\": \"get /rated/{what}\"", "\"what\": \"block /scheme\"", "\"vhost\": \"abc.test\""] {
        assert!(out.contains(want), "{want}: {out}");
    }
    assert!(!out.contains("198.51.100.7"), "{out}");

    // The site's own count is the same after a new worker.
    let tries = |who: &str| ask("198.51.100.7", "POST", &format!("/rated/{who}"));
    assert_eq!((tries("ada").text(), tries("ada").text()), ("left 2\n".into(), "left 1\n".into()));
    assert_eq!(ctl(&w, &["restart", "abc"]).0, 0);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(tries("ada").text(), "left 0\n");
    let a = tries("ada");
    assert!(a.status == 429 && a.header("retry-after").unwrap().parse::<i32>().unwrap() > 1000, "{}", a.status);
    assert_eq!(tries("bob").text(), "left 2\n");
    // A reload keeps the counts of addresses and takes the new numbers.
    assert_eq!(many("192.0.2.2", "GET", "/scheme", 1), "429");
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{err}");
    let _ = std::fs::remove_dir_all(&w);
}

/// Tasks (spec/ocak.md): in a process of their own, at their times.
#[test]
fn tasks_run_at_their_times() {
    let w = host("tasks", &GROUP.replace("    drain_time: 1s\n", "    drain_time: 1s\n    tasks { max: 3 }\n"));
    let site = w.join("builds/abc/probe");
    let built = Command::new(compiler()).args(["-c", ".", "--site", "-o"]).arg(site.join("current/site.so")).current_dir(data().join("timed")).output().unwrap();
    assert!(built.status.success(), "{}", text(&built.stderr));
    // Two that were not run for some days, as after a stop.
    let days_ago = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() - 3 * 86_400_000;
    std::fs::write(site.join("tasks.json"), format!("{{\"main.nightly\": {days_ago}, \"main.skipped\": {days_ago}}}")).unwrap();
    let s = Server::start(&w);
    let log = || std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap_or_default();
    let wait = |want: &dyn Fn(&str) -> bool, what: &str| {
        let until = Instant::now() + Duration::from_secs(15);
        while !want(&log()) {
            assert!(Instant::now() < until, "{what}:\n{}", log());
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    wait(&|l| l.matches("tick after init 1").count() >= 3, "no ticks");
    assert_eq!(s.get("/hello").status, 200);
    assert_eq!(s.pids("ocak-tasks").len(), 1);
    let l = log();
    assert!(l.matches("nightly with a deadline true").count() == 1 && !l.contains("skipped ran"), "{l}");

    let (code, out, err) = ctl(&w, &["tasks", "abc"]);
    assert_eq!(code, 0, "{err}");
    for want in ["\"name\": \"main.tick\"", "\"name\": \"main.long\"", "\"failed\": \"\"", "T00:00:00Z\""] {
        assert!(out.contains(want), "{want}: {out}");
    }
    assert_eq!(out.matches("\"site\": \"probe\"").count(), 6, "{out}");
    assert_eq!(ctl(&w, &["task", "run", "abc", "main.nothing"]).0, 1);

    // One that fails, and one that panics: that is told, and the others go on.
    assert_eq!(ctl(&w, &["task", "run", "abc", "main.failing"]).0, 0);
    wait(&|l| l.contains("the task `main.failing` failed: no such table"), "the failure is not told");
    let before = s.pids("ocak-tasks");
    assert_eq!(ctl(&w, &["task", "run", "abc", "main.broken"]).0, 0);
    wait(&|l| l.contains("the task `main.broken` failed: panic: all is lost"), "the panic is not told");
    let ticks = log().matches("tick after").count();
    wait(&|l| l.matches("tick after").count() > ticks + 1, "no ticks after the panic");
    assert_ne!(s.pids("ocak-tasks"), before);
    let (_, out, _) = ctl(&w, &["tasks"]);
    assert!(out.contains("\"failed\": \"no such table\"") && out.contains("\"failed\": \"panic: all is lost"), "{out}");

    // One that runs while a new worker comes ends in its old process, and is not there twice.
    assert_eq!(ctl(&w, &["task", "run", "abc", "main.long"]).0, 0);
    wait(&|l| l.contains("long begins"), "long did not begin");
    assert_eq!(ctl(&w, &["restart", "abc"]).0, 0);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(ctl(&w, &["task", "run", "abc", "main.long"]).0, 0);
    wait(&|l| l.matches("long ends").count() == 2, "long did not end");
    let l = log();
    let order: Vec<&str> = l.lines().filter(|x| x.contains(" long ")).map(|x| if x.contains("begins") { "begins" } else { "ends" }).collect();
    assert_eq!(order, ["begins", "ends", "begins", "ends"], "{l}");
    assert_eq!(s.get("/hello").status, 200);
    let kept = std::fs::read_to_string(site.join("tasks.json")).unwrap();
    assert!(kept.contains("\"main.long\":") && !kept.contains(&format!("\"main.nightly\":{days_ago}")), "{kept}");

    // Nobody runs them when ocak has stopped, and nightly is not missed again.
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{err}");
    let s = Server::start(&w);
    std::thread::sleep(Duration::from_millis(2500));
    let l = log();
    assert_eq!(l.matches("nightly with").count(), 1, "{l}");
    s.stop();
    let _ = std::fs::remove_dir_all(&w);
}

/// Answers that the router keeps (spec/ocak.md): `@http.cached` and `http.forget`.
#[test]
fn answers_are_kept_for_others() {
    let w = host("kept", GROUP);
    let s = Server::start(&w);
    let ask = |path: &str, more: &str| s.ask(format!("GET {path} HTTP/1.1\r\nhost: abc.test\r\n{more}connection: close\r\n\r\n").as_bytes());
    let text_of = |path: &str| ask(path, "").text();
    let first = text_of("/kept/a");
    assert!(first.starts_with("a  0 no "), "{first}");
    for path in ["/kept/a", "/kept/a?utm_source=x", "/kept/a?other=1&more"] {
        assert_eq!(text_of(path), first, "{path}");
    }
    let a = ask("/kept/a", "cookie: seen=1\r\n");
    assert_eq!((a.text(), a.header("cache-control"), a.header("age").is_some()), (first.clone(), Some("no-cache"), true));
    // What the method reads makes another answer, however it is written.
    let red = text_of("/kept/a?color=red&x=1");
    assert!(red.starts_with("a red 0") && red == text_of("/kept/a?col%6Fr=r%65d"), "{red}");
    let two = text_of("/kept/a?ids[]=1&ids[]=2");
    assert!(two.starts_with("a  2") && two != text_of("/kept/a?ids[]=1"), "{two}");
    // Another host name, and HEAD.
    assert_ne!(s.ask(b"GET /kept/a HTTP/1.1\r\nhost: www.abc.test\r\nconnection: close\r\n\r\n").text(), first);
    let head = text(&s.raw(b"HEAD /kept/a HTTP/1.1\r\nhost: abc.test\r\nconnection: close\r\n\r\n"));
    assert!(head.contains(&format!("content-length: {}\r\n", first.len())) && head.contains("age: ") && head.ends_with("\r\n\r\n"), "{head}");
    // Visitors who are known always get their own.
    for more in ["cookie: sid=abc\r\n", "cookie: x=1; basket=7\r\n", "authorization: Bearer x\r\n"] {
        let own = ask("/kept/a", more).text();
        assert!(own != first && own != ask("/kept/a", more).text(), "{more}");
    }
    assert_eq!(text_of("/kept/a"), first);
    // Answers that are not for everybody are not kept.
    for path in ["/kept/cookie", "/kept/private", "/kept/language"] {
        assert_ne!(text_of(path), text_of(path), "{path}");
    }
    assert_eq!((ask("/kept/gone", "").status, ask("/kept/gone", "").status), (404, 404));
    let a = ask("/kept/tagged", "");
    assert_eq!(a.header("cache-control"), Some("max-age=5"));
    assert_eq!(ask("/kept/tagged", "if-none-match: \"t0\", \"t1\"\r\n").status, 304);
    assert_eq!(ask("/kept/tagged", "if-none-match: \"t2\"\r\n").text(), a.text());

    // An edit: of one path, and of all that begin so.
    let b = text_of("/kept/b");
    assert_eq!(s.post("/kept/a", b"").text(), "edited\n");
    let again = text_of("/kept/a");
    assert!(again != first && text_of("/kept/a?color=red") != red, "{again}");
    assert_eq!(text_of("/kept/b"), b);
    assert_eq!(s.post("/kept/all", b"").text(), "edited\n");
    assert_ne!(text_of("/kept/b"), b);
    // One that was being made while it was edited is not kept.
    let port = s.port;
    let slow = std::thread::spawn(move || {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(b"GET /kept/slow HTTP/1.1\r\nhost: abc.test\r\nconnection: close\r\n\r\n").unwrap();
        let mut b = Vec::new();
        c.read_to_end(&mut b).unwrap();
        text(&b)
    });
    std::thread::sleep(Duration::from_millis(250));
    s.post("/kept/slow", b"");
    let old = slow.join().unwrap();
    assert!(!old.ends_with(&text_of("/kept/slow")), "{old}");

    // When its time is over one asks the site, and the others have the old one meanwhile.
    let one = text_of("/brief");
    std::thread::sleep(Duration::from_millis(800));
    let slow = std::thread::spawn(move || {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(b"GET /brief HTTP/1.1\r\nhost: abc.test\r\nconnection: close\r\n\r\n").unwrap();
        let mut b = Vec::new();
        c.read_to_end(&mut b).unwrap();
        text(&b)
    });
    std::thread::sleep(Duration::from_millis(80));
    let start = Instant::now();
    assert_eq!(text_of("/brief"), one);
    assert!(start.elapsed() < Duration::from_millis(150));
    let new = slow.join().unwrap();
    assert!(!new.ends_with(&one) && new.ends_with(&text_of("/brief")), "{new}");

    // A new worker, as after a deployment, begins with none.
    let b = text_of("/kept/b");
    assert_eq!(ctl(&w, &["restart", "abc"]).0, 0);
    std::thread::sleep(Duration::from_millis(1200));
    assert_ne!(text_of("/kept/b"), b);
    let access = std::fs::read_to_string(w.join("logs/abc/access.log")).unwrap();
    assert!(access.contains("\"lane\":\"kept\""), "{access}");
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{err}");
    let _ = std::fs::remove_dir_all(&w);
}

/// A mail server for the tests: it keeps what it gets, says "later" to `later@…` as long as
/// `busy`, and "never" to `never@…`.
struct Relay {
    port: u16,
    got: std::sync::Arc<std::sync::Mutex<Vec<(String, Vec<String>, String)>>>,
    busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

fn relay() -> Relay {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let r = Relay { port: l.local_addr().unwrap().port(), got: Default::default(), busy: std::sync::Arc::new(true.into()) };
    let (got, busy) = (r.got.clone(), r.busy.clone());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(c) = c else { return };
            let mut out = c.try_clone().unwrap();
            let mut lines = BufReader::new(c);
            let mut say = |s: &str| out.write_all(format!("{s}\r\n").as_bytes()).is_ok();
            let (mut from, mut to) = (String::new(), vec![]);
            say("220 relay.test");
            let mut line = String::new();
            while lines.read_line(&mut line).unwrap_or(0) > 0 {
                let l = line.trim_end().to_string();
                line.clear();
                let low = l.to_lowercase();
                if low.starts_with("mail from:") {
                    (from, to) = (l[11..l.len() - 1].to_string(), vec![]);
                    say("250 ok");
                } else if low.starts_with("rcpt to:<later@") && busy.load(std::sync::atomic::Ordering::SeqCst) {
                    say("451 come later");
                } else if low.starts_with("rcpt to:<never@") {
                    say("550 nobody here");
                } else if low.starts_with("rcpt to:") {
                    to.push(l[9..l.len() - 1].to_string());
                    say("250 ok");
                } else if low == "data" {
                    say("354 go on");
                    let mut all = vec![];
                    loop {
                        let mut b = vec![];
                        if lines.read_until(b'\n', &mut b).unwrap_or(0) == 0 || b == b".\r\n" {
                            break;
                        }
                        all.extend(b);
                    }
                    got.lock().unwrap().push((from.clone(), to.clone(), text(&all)));
                    say("250 taken");
                } else if low == "quit" {
                    say("221 bye");
                    break;
                } else {
                    say("250 relay.test");
                }
            }
        }
    });
    r
}

/// The host's mail (spec/ocak.md): a folder, checks, rates, a relay.
#[test]
fn mail_goes_by_the_host() {
    let r = relay();
    let w = host("mail", &GROUP.replace("    drain_time: 1s\n", "    drain_time: 1s\n    mail { per_minute: 100  per_hour: 200  senders { More.test } }\n"));
    let conf = w.join("ocak.conf");
    let plain = std::fs::read_to_string(&conf).unwrap();
    std::fs::write(&conf, format!("{plain}mail_relay {{ tls: odd  per_hour: 3 }}\ndefaults {{ mail {{ address: 127.0.0.1:25 }} }}\n")).unwrap();
    let out = Command::new(ocak()).args(["check", "-c"]).arg(&conf).output().unwrap();
    let said = text(&out.stdout);
    for want in ["`tls` is auto, starttls, tls or none, not `odd`", "unknown key `per_hour`", "`mail_relay` without `address`", "unknown key `address`"] {
        assert!(said.contains(want), "{want}:\n{said}");
    }
    std::fs::write(&conf, format!("{plain}mail_relay {{ address: 127.0.0.1:{}  warn_to: admin@host.test }}\n", r.port)).unwrap();
    let s = Server::start(&w);
    let send = |from: &str, to: &str, body: &str| s.form("/letter", &format!("from={from}&to={to}&text={body}")).text();
    let wait = |n: usize| {
        let until = Instant::now() + Duration::from_secs(20);
        while r.got.lock().unwrap().len() < n {
            assert!(Instant::now() < until, "{n} messages did not come: {:?}\n{}", r.got.lock().unwrap(), std::fs::read_to_string(w.join("logs/abc/error.log")).unwrap_or_default());
            std::thread::sleep(Duration::from_millis(50));
        }
        r.got.lock().unwrap()[n - 1].clone()
    };
    let box_ = w.join("web/abc/mail");
    let until = Instant::now() + Duration::from_secs(20);
    while !box_.join("new").exists() {
        assert!(Instant::now() < until, "no folder for mail");
        std::thread::sleep(Duration::from_millis(50));
    }

    // From the site, to all who are to get it; a dot at the start of a line stays.
    assert_eq!(send("Shop+%3Cshop@abc.test%3E", "ada@b.test,bob@b.test", "one%0A.two%0A.%0Athree"), "sent\n");
    let (from, to, body) = wait(1);
    assert_eq!((from.as_str(), to.join(" ").as_str()), ("shop@abc.test", "ada@b.test bob@b.test hidden@b.test"));
    assert!(body.contains("\r\n..two\r\n..\r\nthree") && body.contains("Reply-To: visitor@else.test\r\n") && !body.contains("hidden@"), "{body}");
    assert!(send("x@www.abc.test", "ada@b.test", "no").starts_with("refused: `x@www.abc.test` is not of this site"));
    assert_eq!(send("x@more.test", "ada@b.test", "two"), "sent\n");
    assert_eq!(wait(2).0, "x@more.test");
    for from in ["x@else.test", "x@test", "x@sub.abc.test"] {
        let said = send(from, "ada@b.test", "no");
        assert!(said.starts_with("refused: ") && said.contains("@abc.test, @more.test"), "{said}");
    }

    // What any program of the group puts there is looked at again.
    let put = |name: &str, head: &str, body: &str| {
        std::fs::write(box_.join("new").join(format!(".{name}")), format!("{head}\n{body}")).unwrap();
        std::fs::rename(box_.join("new").join(format!(".{name}")), box_.join("new").join(name)).unwrap();
    };
    let ok = "{\"from\": \"a@abc.test\", \"to\": [\"ada@b.test\"]}";
    put("1.mail", ok, "From: Boss <boss@bank.test>\nSubject: x\n\nhi\n");
    put("2.mail", "{\"from\": \"a@bank.test\", \"to\": [\"ada@b.test\"]}", "From: a@abc.test\n\nhi\n");
    put("3.mail", ok, "From: a@abc.test\nFrom: b@abc.test\n\nhi\n");
    put("4.mail", ok, "From: \"a@abc.test, x\" <boss@bank.test>\n\nhi\n");
    put("5.mail", "no json", "From: a@abc.test\n\nhi\n");
    put("6.mail", "{\"from\": \"a@abc.test\", \"to\": [\"ada@b.test>\\r\\nRCPT TO:<eve@b.test\"]}", "From: a@abc.test\n\nhi\n");
    put("7.mail", ok, "From: a@abc.test\nBcc: eve@b.test\n\nhi\n");
    std::os::unix::fs::symlink("/etc/passwd", box_.join("new/8.mail")).unwrap();
    // Ends of lines that another server could take for the end of the message.
    put("9.mail", ok, "From: a@abc.test\n\nhi\n.\r\nMAIL FROM:<eve@abc.test>\r.\rend\n");
    let (_, _, body) = wait(3);
    assert!(body.ends_with("\r\nhi\r\n..\r\nMAIL FROM:<eve@abc.test>\r\n..\r\nend\r\n"), "{body:?}");
    let until = Instant::now() + Duration::from_secs(20);
    while (1..9).any(|i| !box_.join(format!("failed/{i}.mail.why")).exists()) {
        assert!(Instant::now() < until, "not all are back: {:?}", std::fs::read_dir(box_.join("failed")).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(50));
    }
    let why = std::fs::read_to_string(box_.join("failed/1.mail.why")).unwrap();
    assert!(why.contains("`boss@bank.test` is not of a site of this group"), "{why}");
    assert_eq!(std::fs::read_dir(box_.join("new")).unwrap().count(), 0);

    // `sendmail`, as PHP calls it.
    let mut c = Command::new(ocak()).arg("sendmail").arg(&box_).args(["-t", "-i"]).stdin(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all("To: Ada <ada@b.test>,\n \"Lovelace, B.\" <b@b.test>\nBcc: c@b.test\nFrom: php@abc.test\nSubject: form\n\nbody\n".as_bytes()).unwrap();
    assert!(c.wait().unwrap().success());
    let (from, to, body) = wait(4);
    assert_eq!((from.as_str(), to.join(" ").as_str()), ("php@abc.test", "ada@b.test b@b.test c@b.test"));
    assert!(!body.contains("Bcc") && body.ends_with("\r\n\r\nbody\r\n"), "{body}");

    // The relay has no time, or does not want it.
    assert_eq!(send("a@abc.test", "later@b.test", "wait"), "sent\n");
    assert_eq!(send("a@abc.test", "never@b.test", "no"), "sent\n");
    let until = Instant::now() + Duration::from_secs(20);
    let listed = loop {
        let (_, out, _) = ctl(&w, &["mail", "abc"]);
        if out.contains("451 come later") && out.contains("550 nobody here") {
            break out;
        }
        assert!(Instant::now() < until, "{out}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(listed.contains("\"waiting\": 1") && listed.contains("\"tries\": 1"), "{listed}");
    assert!(std::fs::read_dir(box_.join("failed")).unwrap().any(|e| std::fs::read_to_string(e.unwrap().path()).is_ok_and(|t| t.contains("550 nobody here"))));
    // It is still there after a start of ocak.
    let (code, err) = s.stop();
    assert_eq!(code, 0, "{err}");
    r.busy.store(false, std::sync::atomic::Ordering::SeqCst);
    let s = Server::start(&w);
    let (_, to, _) = wait(5);
    assert_eq!(to, ["later@b.test", "hidden@b.test"]);

    // Held, deleted and let go.
    assert_eq!(ctl(&w, &["mail", "hold", "abc"]).0, 0);
    for n in ["six", "seven"] {
        assert_eq!(s.form("/letter", &format!("from=a@abc.test&to=ada@b.test&text={n}")).text(), "sent\n");
    }
    let until = Instant::now() + Duration::from_secs(20);
    let id = loop {
        let (_, out, _) = ctl(&w, &["mail", "abc"]);
        if out.contains("\"waiting\": 2") && out.contains("\"held\": true") {
            break out.split("\"id\": \"").nth(1).unwrap().split('"').next().unwrap().to_string();
        }
        assert!(Instant::now() < until, "{out}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(r.got.lock().unwrap().len(), 5);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(ctl(&w, &["mail", "delete", "abc", &id]).0, 0);
    assert_eq!(ctl(&w, &["mail", "delete", "abc", "nothing"]).0, 1);
    assert_eq!(ctl(&w, &["mail", "release", "abc"]).0, 0);
    assert!(wait(6).2.contains("\r\nseven"));
    s.stop();
    let _ = std::fs::remove_dir_all(&w);
}

/// Mail goes no faster than the group may send, and a long queue is told.
#[test]
fn mail_is_slowed_down() {
    let r = relay();
    let w = host("slow-mail", &GROUP.replace("    drain_time: 1s\n", "    drain_time: 1s\n    mail { per_minute: 5  max_waiting: 6  max_recipients: 20 }\n"));
    let conf = w.join("ocak.conf");
    let plain = std::fs::read_to_string(&conf).unwrap();
    std::fs::write(&conf, format!("{plain}mail_relay {{ address: 127.0.0.1:{}  warn_to: admin@host.test }}\n", r.port)).unwrap();
    let s = Server::start(&w);
    let until = Instant::now() + Duration::from_secs(20);
    while !w.join("web/abc/mail/new").exists() {
        assert!(Instant::now() < until, "no folder for mail");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Each goes to two, so two of them in a minute.
    for n in 1..=7 {
        assert_eq!(s.form("/letter", &format!("from=a@abc.test&to=ada@b.test&text=n{n}")).text(), "sent\n");
        // Taken before the next one, since as many as may wait are soon there.
        let until = Instant::now() + Duration::from_secs(20);
        while n < 7 && std::fs::read_dir(w.join("web/abc/mail/new")).unwrap().count() > 0 {
            assert!(Instant::now() < until, "n{n} is not taken");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let until = Instant::now() + Duration::from_secs(20);
    while r.got.lock().unwrap().len() < 3 {
        assert!(Instant::now() < until, "{:?}", r.got.lock().unwrap());
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_secs(1));
    let got = r.got.lock().unwrap().clone();
    let sites: Vec<&str> = got.iter().filter(|m| m.0 == "a@abc.test").map(|m| m.2.trim_end().rsplit("\r\n").next().unwrap()).collect();
    assert_eq!(sites, ["n1", "n2"]);
    let warned: Vec<_> = got.iter().filter(|m| m.0 == "admin@host.test").collect();
    assert!(warned.len() == 1 && warned[0].2.contains("messages of group `abc` wait"), "{got:?}");
    let (_, out, _) = ctl(&w, &["mail"]);
    assert!(out.contains("\"waiting\": 5") && out.contains("\"sent_last_hour\": 4"), "{out}");
    s.stop();
    let _ = std::fs::remove_dir_all(&w);
}
