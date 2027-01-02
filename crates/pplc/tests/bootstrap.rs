//! The first build, from C (tools/bootstrap.sh): the C in `bootstrap/`, which pplc made of its
//! own source at the last release, still builds `selfhost/` as it is now, and what comes out is
//! the same program that the compiler under test makes of it. When `selfhost/` uses something
//! that the snapshot does not know, `tools/snapshot.sh` makes a new one.

mod common;

use std::path::Path;
use std::process::Command;

#[test]
fn a_c_compiler_is_enough() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bootstrap");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let out = Command::new("sh").arg("tools/bootstrap.sh").arg("-o").arg(work.join("from-c")).current_dir(&root).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the first build from C failed; `sh tools/snapshot.sh` makes its C anew:\n{said}");
    if std::env::var("PPLC_TEST_BIN").is_err() {
        // The one in Rust makes other C.
        return;
    }
    let out = Command::new(common::pplc_bin()).args(["-c", ".", "--release", "-o"]).arg(work.join("usual")).current_dir(root.join("selfhost")).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(std::fs::read(work.join("from-c")).unwrap() == std::fs::read(work.join("usual")).unwrap(), "the two builds of the compiler differ");
}
