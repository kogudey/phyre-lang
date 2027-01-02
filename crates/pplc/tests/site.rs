//! Site libraries (spec/ocak.md, Site as a shared library):
//! `pplc -c . --site` for projects of `kind = site` and `kind = pages`.
//!
//! - `tests/site/shop` (controllers) and `tests/site/blog` (pages) are
//!   built with two different memory managers each time, and the C program
//!   `tests/site/host.c` loads both into one process and sends them the
//!   requests of `requests.txt`, also from eight threads at once: it must
//!   print `host.out`;
//! - the projects in `tests/site/errors` must fail with the messages in
//!   `errors.txt`.
//!
//! `--site` is in the compiler written in PPL only, so these tests use that
//! compiler: the one that `PPLC_TEST_BIN` names, or one built from
//! `selfhost/` when that is not set.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/site")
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
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-site");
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

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pplc-site-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Builds the site in `tests/site/<name>` with a memory manager.
fn site(name: &str, memory: &str, work: &Path) -> PathBuf {
    let lib = work.join(format!("{}-{}.so", name, memory));
    let built = Command::new(compiler())
        .args(["-c", ".", "--site", &format!("--memory={}", memory), "-o"])
        .arg(&lib)
        .current_dir(data().join(name))
        .output()
        .unwrap();
    assert!(built.status.success(), "{} with {}:\n{}", name, memory, text(&built.stderr));
    lib
}

#[test]
fn one_host_serves_two_sites() {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let want = std::fs::read_to_string(data().join("host.out")).unwrap();
    let requests = std::fs::read(data().join("requests.txt")).unwrap();
    for (shop, blog) in [("rc", "tiered"), ("tiered", "check"), ("check", "rc")] {
        let work = work_dir(&format!("{}-{}", shop, blog));
        let host = work.join("host");
        let linked = Command::new(&cc)
            .args(["-Wall", "-Wextra", "-Werror", "-o"])
            .arg(&host)
            .arg(data().join("host.c"))
            .args(["-ldl", "-pthread"])
            .output()
            .unwrap();
        assert!(linked.status.success(), "{}", text(&linked.stderr));
        let a = site("shop", shop, &work);
        let b = site("blog", blog, &work);
        let mut child = Command::new(&host)
            .arg(&a)
            .arg(&b)
            .current_dir(data().join("shop"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(&requests).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        let _ = std::fs::remove_dir_all(&work);
        let err = text(&out.stderr);
        assert!(out.status.success(), "shop with {}, blog with {}: {}\n{}", shop, blog, out.status, err);
        // std.log writes to the descriptor that the host gives.
        assert!(err.contains(" info shop starts"), "{}", err);
        assert!(err.contains(" info shop stops"), "{}", err);
        assert!(err.contains(" error http: GET /post.ppl: post 2 is missing"), "{}", err);
        // The version of the compiler, whichever tests are run with, is `0.1.0` there.
        let version = text(&Command::new(compiler()).arg("--version").output().unwrap().stdout);
        let version = version.split_whitespace().nth(1).unwrap().to_string();
        let got = text(&out.stdout).replace(&format!("pplc {}", version), "pplc 0.1.0").replace(&format!("ppl {}", version), "ppl 0.1.0");
        assert!(got == want, "shop with {}, blog with {}\n--- want\n{}\n--- got\n{}", shop, blog, want, got);
    }
}

#[test]
fn mistakes_in_sites_are_told() {
    let mut got = String::new();
    for name in ["both", "mixed", "late", "two"] {
        let out = Command::new(compiler())
            .args(["-c", ".", "--site", "-o", "/dev/null"])
            .current_dir(data().join("errors").join(name))
            .output()
            .unwrap();
        assert!(!out.status.success(), "{} was built", name);
        got += &format!("== {}\n{}", name, text(&out.stderr));
    }
    let want = std::fs::read_to_string(data().join("errors.txt")).unwrap();
    assert!(got == want, "--- want\n{}\n--- got\n{}", want, got);
}
