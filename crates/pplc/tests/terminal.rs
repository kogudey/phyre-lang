//! `std.terminal` (section 19.21):
//!
//! - `tests/terminal/cells.ppl`: drawing, and what is sent for a change;
//! - `tests/terminal/keys.ppl`: what the bytes from terminals say;
//! - `tests/terminal/screen.ppl`: the screen itself, on a pseudo-terminal that
//!   `drive.py` opens, with the ways that a program can end.
//!
//! The first two run with each memory manager and must leave nothing in
//! memory. The module is in the standard library of the compiler written in PPL
//! only, so these tests use that compiler: the one that `PPLC_TEST_BIN` names,
//! or one built from `selfhost/` when that is not set.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/terminal")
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
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl-terminal");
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

fn build(source: &Path, memory: &str) -> PathBuf {
    let name = source.file_stem().unwrap().to_string_lossy().into_owned();
    let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("terminal-{}-{}", name, memory));
    let built = Command::new(compiler())
        .arg("build")
        .arg(source)
        .args([&format!("--memory={}", memory), "-o"])
        .arg(&exe)
        .output()
        .unwrap();
    assert!(built.status.success(), "{} with {}:\n{}", name, memory, text(&built.stderr));
    exe
}

fn same_with_each_manager(name: &str) {
    let want = std::fs::read_to_string(data().join(format!("{}.out", name))).unwrap();
    for memory in ["rc", "check", "tiered"] {
        let exe = build(&data().join(format!("{}.ppl", name)), memory);
        let out = Command::new(&exe).env("PPL_LEAKCHECK", "1").stdin(Stdio::null()).output().unwrap();
        let (got, err) = (text(&out.stdout), text(&out.stderr));
        assert!(out.status.success(), "{} with {}: {}\n{}", name, memory, out.status, err);
        assert!(got == want, "{} with {}\n--- want\n{}\n--- got\n{}", name, memory, want, got);
        assert!(err.contains("ppl leak check: 0 live"), "{} with {}:\n{}", name, memory, err);
    }
}

#[test]
fn cells_are_drawn_and_only_changes_are_sent() {
    same_with_each_manager("cells");
}

#[test]
fn keys_and_the_mouse_are_read() {
    same_with_each_manager("keys");
}

#[test]
fn the_terminal_goes_back_to_how_it_was() {
    let exe = build(&data().join("screen.ppl"), "rc");
    let out = Command::new("python3").arg(data().join("drive.py")).arg(&exe).output().unwrap();
    let want = std::fs::read_to_string(data().join("screen.out")).unwrap();
    let got = text(&out.stdout);
    assert!(out.status.success() && got == want, "--- want\n{}\n--- got\n{}\n{}", want, got, text(&out.stderr));
}

#[test]
fn the_example_builds() {
    build(&root().join("examples/terminal/main.ppl"), "rc");
}
