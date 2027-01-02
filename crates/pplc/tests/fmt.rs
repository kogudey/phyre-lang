//! `pplc fmt` on the command line (spec 15.7).

mod common;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn pplc(args: &[&str], dir: &PathBuf) -> Output {
    Command::new(common::pplc_bin())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn check_then_format() {
    let dir = std::env::temp_dir().join(format!("pplc-fmt-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::create_dir_all(dir.join(".hidden")).unwrap();
    let good = "fn f(): int {\n    return 1;\n}\n";
    std::fs::write(dir.join("good.ppl"), good).unwrap();
    std::fs::write(
        dir.join("lib/messy.ppl"),
        "fn g(): int { return 2; } // two\n",
    )
    .unwrap();
    std::fs::write(dir.join(".hidden/skip.ppl"), "fn   h() {}\n").unwrap();
    std::fs::write(dir.join("notes.txt"), "not ppl {\n").unwrap();

    // --check changes nothing and fails while a file is not formatted.
    let o = pplc(&["fmt", "--check"], &dir);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(out.contains("not formatted: ./lib/messy.ppl"), "{}", out);
    assert!(
        !out.contains("good.ppl") && !out.contains("skip.ppl"),
        "{}",
        out
    );
    let messy = std::fs::read_to_string(dir.join("lib/messy.ppl")).unwrap();
    assert_eq!(messy, "fn g(): int { return 2; } // two\n");

    // Formatting rewrites only that file; then --check passes.
    let o = pplc(&["fmt", "-j", "2"], &dir);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert!(text(&o.stdout).contains("formatted ./lib/messy.ppl"));
    let messy = std::fs::read_to_string(dir.join("lib/messy.ppl")).unwrap();
    assert_eq!(messy, "fn g(): int {\n    return 2;\n} // two\n");
    assert_eq!(std::fs::read_to_string(dir.join("good.ppl")).unwrap(), good);
    assert_eq!(
        std::fs::read_to_string(dir.join(".hidden/skip.ppl")).unwrap(),
        "fn   h() {}\n"
    );
    let o = pplc(&["fmt", "--check", "good.ppl", "lib"], &dir);
    assert!(o.status.success(), "{}", text(&o.stdout));

    // A file with a syntax error is reported and left alone.
    std::fs::write(dir.join("bad.ppl"), "int x = ;\n").unwrap();
    let o = pplc(&["fmt", "bad.ppl"], &dir);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        text(&o.stderr).contains("expected an expression"),
        "{}",
        text(&o.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("bad.ppl")).unwrap(),
        "int x = ;\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standard_input() {
    let mut child = Command::new(common::pplc_bin())
        .args(["fmt", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"echo  1+2 ;   // sum\n")
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(o.status.success());
    assert_eq!(text(&o.stdout), "echo 1 + 2; // sum\n");
}

/// The `;` after an `if` that gives a value stays before a type with `?`.
/// Only in the compiler written in PPL.
#[test]
fn if_value_before_an_optional() {
    if std::env::var("PPLC_TEST_BIN").is_err() {
        return;
    }
    let source = "fn f(int x, ?int y) {\n    int z = if (x ==) {\n        1: 2;\n        default: 3;\n    }; // two\n\n    ?int q = y;\n    z = if (x ==) {\n        default: 3;\n    };\n    z += 1;\n}\n";
    let mut child = Command::new(common::pplc_bin())
        .args(["fmt", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(o.status.success());
    assert_eq!(
        text(&o.stdout),
        source.replace("    };\n    z +=", "    }\n    z +=")
    );
}

#[cfg(unix)]
#[test]
fn rewriting_keeps_links_and_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("pplc-fmt-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("real.ppl");
    std::fs::write(&file, "echo   1;\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    std::os::unix::fs::symlink("real.ppl", dir.join("link.ppl")).unwrap();
    // A hidden file, such as an editor's lock, is left out.
    std::os::unix::fs::symlink("nowhere", dir.join(".#real.ppl")).unwrap();
    let o = pplc(&["fmt", "link.ppl"], &dir);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert!(dir.join("link.ppl").is_symlink());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "echo 1;\n");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    let o = pplc(&["fmt", "--check"], &dir);
    assert!(o.status.success(), "{}", text(&o.stderr));
    // The file has two names in the folder and is formatted once.
    std::fs::write(&file, "echo   2;\n").unwrap();
    let o = pplc(&["fmt", "."], &dir);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(text(&o.stdout).lines().count(), 1, "{}", text(&o.stdout));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "echo 2;\n");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}
