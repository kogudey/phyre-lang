//! Keeps the programs in `examples/` working: each one must type-check,
//! the test blocks in `testing.ppl` must pass, and the to-do app must run
//! through a short session. Programs that use SQLite are skipped, with a
//! note, when the C compiler cannot find `sqlite3.h`. When valgrind is
//! installed, each example must also end with no memory left in use.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn has_sqlite() -> bool {
    let probe = std::env::temp_dir().join(format!("ppl-sqlite-probe-{}.c", std::process::id()));
    std::fs::write(&probe, "#include <sqlite3.h>\n").unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let ok = Command::new(cc)
        .arg("-E")
        .arg(&probe)
        .output()
        .is_ok_and(|o| o.status.success());
    let _ = std::fs::remove_file(&probe);
    ok
}

fn pplc(args: &[&str], dir: &Path) -> (bool, String) {
    let out = Command::new(common::pplc_bin())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
fn every_example_type_checks() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(examples())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ppl"))
        .collect();
    files.sort();
    assert!(files.len() >= 10, "examples are missing");
    let mut failed = Vec::new();
    for f in &files {
        let (ok, text) = pplc(&["check", f.to_str().unwrap()], &examples());
        if !ok {
            failed.push(format!("{}:\n{}", f.display(), text));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn example_tests_pass() {
    let (ok, text) = pplc(&["test", "testing.ppl"], &examples());
    assert!(ok, "{}", text);
    assert!(text.contains("4 passed, 0 failed"), "{}", text);
}

#[test]
fn todo_app_session() {
    if !has_sqlite() {
        eprintln!("note: sqlite3.h not found, todo_app_session skipped");
        return;
    }
    let work = std::env::temp_dir().join(format!("ppl-todo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let exe = work.join("todo");
    let src = examples().join("todo.ppl");
    let (ok, text) = pplc(
        &["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap()],
        &work,
    );
    assert!(ok, "{}", text);
    let run = |args: &[&str]| {
        let out = Command::new(&exe)
            .args(args)
            .current_dir(&work)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).to_string(),
        )
    };
    assert_eq!(
        run(&["add", "Buy milk"]),
        (Some(0), "added task 1\n".into())
    );
    assert_eq!(
        run(&["add", "Old bill", "2020-01-01"]),
        (Some(0), "added task 2\n".into())
    );
    assert_eq!(run(&["add", "Bad", "2026-02-30"]).0, Some(1));
    assert_eq!(run(&["done", "1"]), (Some(0), "task 1 done\n".into()));
    assert_eq!(
        run(&["done", "9"]),
        (Some(1), "there is no task 9\n".into())
    );
    let (code, list) = run(&["list"]);
    assert_eq!(code, Some(0));
    let lines: Vec<&str> = list.lines().collect();
    assert_eq!(lines.len(), 2, "{}", list);
    assert!(
        lines[0].starts_with("[ ] 2. Old bill  (late by "),
        "{}",
        list
    );
    assert_eq!(lines[1], "[x] 1. Buy milk");
    assert_eq!(
        run(&["export", "out.json"]),
        (Some(0), "wrote out.json\n".into())
    );
    let json = std::fs::read_to_string(work.join("out.json")).unwrap();
    assert!(json.contains("\"title\": \"Old bill\""), "{}", json);
    assert!(json.contains("\"done\": true"), "{}", json);
    let _ = std::fs::remove_dir_all(&work);
}

/// The shop: the rules of its library, the website as a host builds it, and the desktop
/// program with keys and clicks. `examples/shop_walk/test.sh` walks through the running site.
#[test]
fn the_shop_works() {
    if !has_sqlite() {
        eprintln!("note: sqlite3.h not found, the_shop_works skipped");
        return;
    }
    let bin = common::pplc_bin();
    let bin = Path::new(&bin);
    let has = |plugin: &str| bin.parent().unwrap().join("../libexec/pplc/dsl").join(plugin).exists();
    if !["sql", "html", "css", "ui"].iter().all(|p| has(p)) {
        eprintln!("note: the plugins are not installed beside pplc, the_shop_works skipped");
        return;
    }
    let (ok, text) = pplc(&["test", "."], &examples().join("shop/data"));
    assert!(ok && text.contains("6 passed, 0 failed"), "{}", text);
    let site = std::env::temp_dir().join(format!("ppl-shop-{}.so", std::process::id()));
    let (ok, text) = pplc(&["-c", ".", "--site", "-o", site.to_str().unwrap()], &examples().join("shop"));
    let _ = std::fs::remove_file(&site);
    assert!(ok && text.is_empty(), "{}", text);
    let sdl = Command::new("pkg-config").args(["--exists", "sdl3"]).status().is_ok_and(|s| s.success());
    if !sdl || std::env::var("SDL_VIDEODRIVER").is_err() {
        eprintln!("note: no SDL3, or SDL_VIDEODRIVER=offscreen is not set, so the desk of the shop was not tried");
        return;
    }
    let (ok, text) = pplc(&["test", "."], &examples().join("shop_desk"));
    assert!(ok && text.contains("1 passed, 0 failed"), "{}", text);
}

#[test]
fn sqlite_examples_run() {
    if !has_sqlite() {
        eprintln!("note: sqlite3.h not found, sqlite_examples_run skipped");
        return;
    }
    let (ok, text) = pplc(&["run", "sqlite_records.ppl"], &examples());
    assert!(ok, "{}", text);
    assert!(text.contains("refused: no account 99"), "{}", text);
    assert!(
        text.contains("SQLite error 19: CHECK constraint failed"),
        "{}",
        text
    );
    assert_eq!(text.matches("  total 920").count(), 3, "{}", text);
    let (ok, text) = pplc(&["run", "sqlite_basics.ppl"], &examples());
    assert!(ok, "{}", text);
    assert!(
        text.contains("average rating 4.37 over 4 books"),
        "{}",
        text
    );
}

fn has_valgrind() -> bool {
    Command::new("valgrind")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Every example program, run under valgrind, frees all it allocated and
/// makes no bad reads or writes. The to-do app runs a short session.
#[test]
fn examples_leave_no_memory_in_use() {
    if !has_valgrind() {
        eprintln!("note: valgrind not found, examples_leave_no_memory_in_use skipped");
        return;
    }
    let sqlite = has_sqlite();
    let work = std::env::temp_dir().join(format!("ppl-valgrind-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let mut files: Vec<PathBuf> = std::fs::read_dir(examples())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ppl"))
        .collect();
    files.sort();
    let mut failed = Vec::new();
    for f in &files {
        let name = f.file_stem().unwrap().to_str().unwrap().to_string();
        if name == "testing" || (!sqlite && (name.starts_with("sqlite") || name == "todo")) {
            continue;
        }
        let exe = work.join(&name);
        let (ok, text) = pplc(
            &["build", f.to_str().unwrap(), "-o", exe.to_str().unwrap()],
            &work,
        );
        assert!(ok, "{}: {}", name, text);
        let runs: Vec<Vec<&str>> = if name == "todo" {
            vec![
                vec!["add", "Buy milk"],
                vec!["add", "Write the report", "2026-12-18"],
                vec!["done", "1"],
                vec!["list"],
                vec!["export", "todo.json"],
            ]
        } else {
            vec![vec![]]
        };
        for args in runs {
            let out = Command::new("valgrind")
                .args([
                    "--leak-check=full",
                    "--show-leak-kinds=all",
                    "--child-silent-after-fork=yes",
                ])
                .arg(&exe)
                .args(&args)
                .current_dir(&work)
                .output()
                .unwrap();
            let report = String::from_utf8_lossy(&out.stderr).to_string();
            if !report.contains("in use at exit: 0 bytes in 0 blocks")
                || !report.contains("ERROR SUMMARY: 0 errors")
            {
                failed.push(format!("{} {:?}:\n{}", name, args, report));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
