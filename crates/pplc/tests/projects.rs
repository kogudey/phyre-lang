//! Builds each project in tests/projects with the `pplc` binary and checks
//! what happens, the way a user runs it.
//!
//! Each project folder holds:
//!   cmd            the pplc arguments, run in the folder (default `-c main.ppl .`)
//!   expected.txt   `exit: N` on the first line, then what the program prints
//!                  to standard output; for `pplc run` and `pplc test`, what
//!                  pplc itself prints
//!   stderr.txt     optional: text the program's standard error must contain
//!   errors.txt     instead of expected.txt: pplc must fail and print exactly this
//!   requires       optional: C headers the project needs, one a line; the
//!                  project is skipped, with a note, when the C compiler
//!                  cannot find one (for libraries such as SQLite)
//!   requires_env   optional: environment variables the project needs, one
//!                  a line; the project is skipped, with a note, when one
//!                  is not set (for a server to test against, such as
//!                  `PPL_TEST_MYSQL` of std_mysql)
//!   ppl_compiler_only  optional, a line that says why: the project uses what only the
//!                  compiler written in PPL has (such as `decimal`), so it
//!                  runs only when `PPLC_TEST_BIN` names that compiler
//!
//! The generated C files are also compiled one by one with warnings turned
//! on, so C that a compiler frowns at shows up here first.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

const WARN: &[&str] = &[
    "-std=gnu11",
    "-pthread",
    "-O1",
    "-Wall",
    "-Wextra",
    "-Wno-unused-label",
    "-Wno-unused-variable",
    "-Wno-missing-field-initializers",
    "-Wno-unused-but-set-variable",
    "-Wno-unused-value",
    "-Wno-missing-braces",
    "-Wno-type-limits",
    "-Wno-parentheses-equality",
    "-Werror",
];

/// The first header in the project's `requires` file that the C compiler
/// cannot find.
fn missing_header(dir: &Path, work: &Path) -> Option<String> {
    let list = std::fs::read_to_string(dir.join("requires")).ok()?;
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    for h in list.lines().map(str::trim).filter(|h| !h.is_empty()) {
        let probe = work.join("probe.c");
        std::fs::write(&probe, format!("#include <{}>\n", h)).ok()?;
        let ok = Command::new(&cc)
            .arg("-E")
            .arg(&probe)
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok {
            return Some(h.to_string());
        }
    }
    None
}

/// The first variable in the project's `requires_env` file that is not set.
fn missing_env(dir: &Path) -> Option<String> {
    let list = std::fs::read_to_string(dir.join("requires_env")).ok()?;
    list.lines()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .find(|v| std::env::var(v).map_or(true, |x| x.is_empty()))
        .map(String::from)
}

fn run_one(dir: &Path, work: &Path) -> Result<(), String> {
    let pplc = common::pplc_bin();
    let cmd = std::fs::read_to_string(dir.join("cmd")).unwrap_or_else(|_| "-c main.ppl .".into());
    let mut args: Vec<String> = cmd.split_whitespace().map(String::from).collect();
    let exe = work.join("program");
    let cdir = work.join("c");
    if args[0] == "-c" || args[0] == "build" {
        args.extend(["-o".into(), exe.display().to_string()]);
    }
    if args[0] != "run" {
        args.extend(["--emit-c".into(), cdir.display().to_string()]);
    }
    let is_test = args[0] == "test";
    let out = Command::new(pplc)
        .args(&args)
        .current_dir(dir)
        .output()
        .map_err(|e| e.to_string())?;
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if let Ok(want) = std::fs::read_to_string(dir.join("errors.txt")) {
        if out.status.success() {
            return Err("pplc succeeded, but errors were expected".into());
        }
        if stderr != want {
            return Err(format!(
                "errors differ.\n--- want\n{}--- got\n{}",
                want, stderr
            ));
        }
        return Ok(());
    }
    if !out.status.success() && !is_test {
        return Err(format!("pplc failed:\n{}", stderr));
    }
    let (want_exit, want_out) = {
        let t = std::fs::read_to_string(dir.join("expected.txt")).map_err(|e| e.to_string())?;
        let (first, rest) = t.split_once('\n').unwrap_or((&t, ""));
        let code: i32 = first
            .strip_prefix("exit: ")
            .and_then(|n| n.trim().parse().ok())
            .ok_or("expected.txt must start with `exit: N`")?;
        (code, rest.to_string())
    };
    let program = if args[0] == "run" {
        out.clone()
    } else {
        // Each C file on its own, with warnings as errors.
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let mut files: Vec<PathBuf> = std::fs::read_dir(&cdir)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "c"))
            .collect();
        files.sort();
        if files.is_empty() {
            return Err("no C files were written".into());
        }
        // The project's folders, where `extern c` headers live.
        let mut includes = vec![dir.to_path_buf()];
        let mut i = 0;
        while i < includes.len() {
            if let Ok(rd) = std::fs::read_dir(&includes[i]) {
                for e in rd.flatten() {
                    if e.path().is_dir() {
                        includes.push(e.path());
                    }
                }
            }
            i += 1;
        }
        for f in &files {
            let mut cmd = Command::new(&cc);
            for d in &includes {
                cmd.arg("-I").arg(d);
            }
            let o = cmd
                .args(WARN)
                .arg("-I")
                .arg(&cdir)
                .arg("-c")
                .arg(f)
                .arg("-o")
                .arg(work.join("check.o"))
                .output()
                .map_err(|e| e.to_string())?;
            if !o.status.success() {
                return Err(format!(
                    "{} has C warnings:\n{}",
                    f.display(),
                    String::from_utf8_lossy(&o.stderr)
                ));
            }
        }
        if is_test {
            out.clone()
        } else {
            in_its_network(dir, &exe)
                .current_dir(dir)
                .output()
                .map_err(|e| e.to_string())?
        }
    };
    let got_out = String::from_utf8_lossy(&program.stdout);
    let got_err = String::from_utf8_lossy(&program.stderr);
    let code = program.status.code().unwrap_or(-1);
    if code != want_exit {
        return Err(format!(
            "exit code {} (want {})\nstderr:\n{}",
            code, want_exit, got_err
        ));
    }
    if got_out != want_out {
        return Err(format!(
            "output differs.\n--- want\n{}--- got\n{}",
            want_out, got_out
        ));
    }
    if let Ok(want) = std::fs::read_to_string(dir.join("stderr.txt")) {
        if !got_err.contains(want.trim_end()) {
            return Err(format!("stderr lacks {:?}:\n{}", want.trim_end(), got_err));
        }
    }
    Ok(())
}

/// The program of a project with a file `own_network` runs in a network of its own with one card,
/// where the system lets a user make one: no firewall is in its way, and nobody else hears it.
fn in_its_network(dir: &Path, exe: &Path) -> Command {
    const CARD: &str = "ip link set lo up && ip link add d0 type dummy && ip addr add 10.9.8.7/24 brd + dev d0 && ip link set d0 up multicast on";
    let own = |then: &str| {
        let mut c = Command::new("unshare");
        c.args(["--user", "--map-root-user", "--net", "sh", "-c"]).arg(format!("{}{}", CARD, then)).arg("sh");
        c
    };
    if dir.join("own_network").exists() && own("").output().is_ok_and(|o| o.status.success()) {
        let mut c = own(" && exec \"$1\"");
        c.arg(exe);
        return c;
    }
    Command::new(exe)
}

#[test]
fn projects() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/projects");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty());
    let base = std::env::temp_dir().join(format!("pplc-projects-{}", std::process::id()));
    // Four at a time: each has a folder of its own, and most of the time goes to the C compiler.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(d) = dirs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let work = base.join(d.file_name().unwrap());
                    std::fs::create_dir_all(&work).unwrap();
                    if let Some(h) = missing_header(d, &work) {
                        eprintln!("skipping {}: <{}> is not installed", d.display(), h);
                        continue;
                    }
                    if let Some(v) = missing_env(d) {
                        eprintln!("skipping {}: {} is not set", d.display(), v);
                        continue;
                    }
                    if d.join("ppl_compiler_only").exists() && std::env::var("PPLC_TEST_BIN").is_err() {
                        eprintln!(
                            "skipping {}: it needs the compiler written in PPL",
                            d.display()
                        );
                        continue;
                    }
                    if let Err(e) = run_one(d, &work) {
                        failed.lock().unwrap().push(format!("{}: {}", d.display(), e));
                    }
                }
            });
        }
    });
    let mut failed = failed.into_inner().unwrap();
    failed.sort();
    let _ = std::fs::remove_dir_all(&base);
    if !failed.is_empty() {
        panic!(
            "{} of {} projects failed:\n\n{}",
            failed.len(),
            dirs.len(),
            failed.join("\n\n")
        );
    }
}
