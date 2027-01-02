//! Runs programs built by the compiler written in PPL, which has a C runtime
//! of its own in `lib/runtime`:
//!
//! - every program in `crates/ppl_codegen_c/tests/run`, with the output,
//!   exit code and messages stated there, and nothing left in memory, with
//!   each memory manager;
//! - the programs in `tests/memory`, which also check how much memory they
//!   used (Linux only), and a C library there, called from threads of a C
//!   program;
//! - the programs in `tests/ownership`, where a comment after each `new`
//!   says which tier `--memory-report` must give it, and which print the
//!   same with each memory manager;
//! - the library in `tests/library_end`, which the C program there ends;
//! - the programs in `tests/run_ppl`, like those in `run` but using what
//!   only the compiler written in PPL has (the work before ocak);
//! - the library in `tests/panic_boundary`, whose calls from four threads of
//!   the C program there may panic: with a panic hook, only that call ends;
//! - the program in `tests/process`, which starts programs that are not there;
//! - the program in `tests/process_groups`, whose programs and theirs are
//!   stopped with it by a time limit, also with /proc hidden (Linux only);
//! - the library in `tests/allocator`, which takes its memory from the C
//!   program there.
//!
//! It uses the compiler that `PPLC_TEST_BIN` names, and builds it from
//! `selfhost/` when that is not set.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// The memory managers (section 12.7).
const MANAGERS: [&str; 3] = ["rc", "check", "tiered"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pplc-programs-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The compiler written in PPL.
fn compiler() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        if let Ok(exe) = std::env::var("PPLC_TEST_BIN") {
            return exe.into();
        }
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pplc-ppl");
        let out = Command::new(env!("CARGO_BIN_EXE_pplc"))
            .args(["-c", ".", "-o"])
            .arg(&exe)
            .current_dir(root().join("selfhost"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "building selfhost failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        exe
    })
}

/// Builds and runs one program, and compares it with what its first lines
/// and its `.out` file say.
fn run_one(path: &Path, memory: &str, work: &Path) -> Result<(), String> {
    let name = path.file_stem().unwrap().to_string_lossy().to_string();
    let exe = work.join(&name);
    let built = Command::new(compiler())
        .arg("build")
        .arg(path.file_name().unwrap())
        .current_dir(path.parent().unwrap())
        .arg(format!("--memory={}", memory))
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    if !built.status.success() {
        let text = String::from_utf8_lossy(&built.stderr).to_string();
        return Err(format!("{} does not build:\n{}", name, text));
    }
    let out = Command::new(&exe)
        .env("PPL_LEAKCHECK", "1")
        .output()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&exe);
    let mut want_exit = 0;
    let mut want_err = vec![];
    let text = std::fs::read_to_string(path).unwrap();
    for line in text.lines().take_while(|l| l.starts_with("//!")) {
        let l = line.trim_start_matches("//!").trim();
        if let Some(v) = l.strip_prefix("exit:") {
            want_exit = v.trim().parse().unwrap();
        } else if let Some(v) = l.strip_prefix("stderr:") {
            want_err.push(v.trim().to_string());
        }
    }
    if want_exit == 0 {
        want_err.push("ppl leak check: 0 live".into());
    }
    let want = std::fs::read_to_string(path.with_extension("out")).unwrap_or_default();
    let got = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    let mut bad = vec![];
    if got != want {
        bad.push(format!("stdout differs\n--- want\n{}\n--- got\n{}", want, got));
    }
    if out.status.code() != Some(want_exit) {
        bad.push(format!("{}, want exit code {}", out.status, want_exit));
    }
    for w in &want_err {
        if !err.contains(w.as_str()) {
            bad.push(format!("stderr lacks {:?}; it was:\n{}", w, err));
        }
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("{}: {}", name, bad.join("\n")))
    }
}

/// Runs the `.ppl` files of a folder on all cores, without those in `skip`.
fn run_all(dir: &Path, skip: &[&str], memory: &str, name: &str) -> usize {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ppl"))
        .filter(|p| !skip.iter().any(|s| p.ends_with(s)))
        .collect();
    files.sort();
    compiler();
    let work = work_dir(&format!("{}-{}", name, memory));
    let next = AtomicUsize::new(0);
    let bad = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| {
                while let Some(f) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = run_one(f, memory, &work) {
                        bad.lock().unwrap().push(e);
                    }
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&work);
    let bad = bad.into_inner().unwrap();
    assert!(
        bad.is_empty(),
        "{} of {} programs failed with {}:\n\n{}",
        bad.len(),
        files.len(),
        memory,
        bad.join("\n\n")
    );
    files.len()
}

#[test]
fn programs_run_as_expected() {
    for memory in MANAGERS {
        let dir = root().join("crates/ppl_codegen_c/tests/run");
        let n = run_all(&dir, &[], memory, "run");
        assert!(n > 80, "found only {} programs", n);
    }
}

#[test]
fn programs_of_the_ppl_compiler_run_as_expected() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/run_ppl");
    for memory in MANAGERS {
        let n = run_all(&dir, &[], memory, "run_ppl");
        assert!(n >= 1, "found only {} programs", n);
    }
}

/// The limits in the programs leave room for a busy machine, where threads
/// take longer to stop.
#[test]
#[cfg(target_os = "linux")]
fn dead_cycles_do_not_pile_up() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/memory");
    for memory in MANAGERS {
        assert_eq!(run_all(&dir, &["library.ppl"], memory, "memory"), 6);
    }
}

#[test]
fn a_library_called_from_several_threads() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/memory");
    let work = work_dir("library");
    let lib = work.join("librings.a");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let steps = [
        Command::new(compiler())
            .arg("build")
            .arg(dir.join("library.ppl"))
            .args(["--lib=static", "-o"])
            .arg(&lib)
            .output()
            .unwrap(),
        Command::new(cc)
            .args(["-Wall", "-Wextra", "-Werror", "-o"])
            .arg(work.join("app"))
            .arg(dir.join("library.c"))
            .arg(&lib)
            .args(["-pthread", "-lm"])
            .output()
            .unwrap(),
    ];
    for s in steps {
        assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stderr));
    }
    let out = Command::new(work.join("app")).output().unwrap();
    assert!(out.status.success(), "the C program ended with {}", out.status);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "3300000\n".repeat(4)
    );
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn a_panic_with_a_hook_ends_only_its_call() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/panic_boundary");
    let want = std::fs::read_to_string(dir.join("host.out")).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    for memory in MANAGERS {
        let work = work_dir(&format!("panic-{}", memory));
        let lib = work.join("libsteps.a");
        // A small limit, so the cycle check runs while threads have panicked.
        let built = Command::new(compiler())
            .arg("build")
            .arg(dir.join("steps.ppl"))
            .args(["--lib=static", "--cycle-pass", "4096"])
            .arg(format!("--memory={}", memory))
            .arg("-o")
            .arg(&lib)
            .output()
            .unwrap();
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        let linked = Command::new(&cc)
            .args(["-Wall", "-Wextra", "-Werror", "-o"])
            .arg(work.join("host"))
            .arg(dir.join("host.c"))
            .arg(&lib)
            .args(["-pthread", "-lm"])
            .output()
            .unwrap();
        assert!(linked.status.success(), "{}", String::from_utf8_lossy(&linked.stderr));
        let out = Command::new(work.join("host")).output().unwrap();
        assert!(out.status.success(), "the C program ended with {} with {}", out.status, memory);
        assert_eq!(String::from_utf8_lossy(&out.stdout), want, "with {}", memory);
        let _ = std::fs::remove_dir_all(&work);
    }
}

/// Builds a program with `--memory-report` in some form, or without it, and
/// gives what it printed.
fn report_of(dir: &Path, file: &str, option: &[&str], work: &Path, c: &str) -> String {
    let out = Command::new(compiler())
        .arg("build")
        .arg(file)
        .args(option)
        .arg("-o")
        .arg(work.join("program"))
        .arg("--emit-c")
        .arg(work.join(c))
        .current_dir(dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && !err.contains(" error:") && !err.contains("pplc:"), "{}: {}", file, err);
    String::from_utf8(out.stdout).unwrap()
}

/// The tier of each `new` in a full report, as line, column and word.
fn tiers(report: &str, file: &str) -> Vec<(usize, usize, &'static str)> {
    let mut found = vec![];
    for l in report.lines() {
        let Some((at, rest)) = l
            .trim_start()
            .strip_prefix(&format!("{}:", file))
            .and_then(|l| l.split_once(": `new "))
        else {
            continue;
        };
        let (line, col) = at.split_once(':').unwrap();
        let how = rest.split_once("`: ").unwrap().1;
        let tier = match how.split_once(", together with ").map_or(how, |x| x.0) {
            "on the stack" => "stack",
            "in an arena" => "arena",
            "freed at a known point" => "point",
            "counted" => "counted",
            "counted, and checked for cycles" => "cycle",
            other => panic!("unknown tier {:?} in {:?}", other, l),
        };
        found.push((line.parse().unwrap(), col.parse().unwrap(), tier));
    }
    found.sort();
    found
}

#[test]
fn the_memory_report_gives_the_tiers() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ownership");
    let work = work_dir("ownership");
    let mut files = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let name = e.unwrap().file_name().to_string_lossy().to_string();
        let text = std::fs::read_to_string(dir.join(&name)).unwrap();
        let report = report_of(&dir, &name, &["--memory-report=all"], &work, "c");
        let found = tiers(&report, &name);
        for (i, l) in text.lines().enumerate() {
            let got: Vec<&str> = found.iter().filter(|d| d.0 == i + 1).map(|d| d.2).collect();
            let want: Vec<&str> = match l.split_once("// ") {
                Some((code, words)) if code.contains("new ") => words.split(' ').collect(),
                _ => vec![],
            };
            assert_eq!(got, want, "{}:{}: {}", name, i + 1, l);
        }
        files += 1;
    }
    assert_eq!(files, 9);
    let _ = std::fs::remove_dir_all(&work);
}

/// The choice of the manager changes nothing that a program does.
#[test]
fn each_memory_manager_gives_the_same_output() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ownership");
    let work = work_dir("managers");
    for e in std::fs::read_dir(&dir).unwrap() {
        let name = e.unwrap().file_name().to_string_lossy().to_string();
        let run = |memory: &str| {
            report_of(&dir, &name, &[memory], &work, "c");
            let out = Command::new(work.join("program"))
                .env("PPL_LEAKCHECK", "1")
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&out.stderr).to_string();
            assert!(out.status.success(), "{} {}: {}", name, memory, err);
            assert!(err.contains("ppl leak check: 0 live"), "{} {}: {}", name, memory, err);
            String::from_utf8(out.stdout).unwrap()
        };
        let want = run("--memory=rc");
        assert!(!want.is_empty(), "{} printed nothing", name);
        assert_eq!(run("--memory=check"), want, "{} with check", name);
        assert_eq!(run("--memory=tiered"), want, "{} with tiered", name);
    }
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn the_memory_report_is_advice_only() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ownership");
    let work = work_dir("advice");
    let file = "arena.ppl";
    assert_eq!(report_of(&dir, file, &[], &work, "plain"), "");
    let short = report_of(&dir, file, &["--memory-report"], &work, "short");
    let full = report_of(&dir, file, &["--memory-report=all"], &work, "full");
    assert!(short.contains("\n    to avoid it: "), "{}", short);
    assert!(short.contains("\n    because of this:\n        arena.ppl:"), "{}", short);
    assert!(short.contains("\nmemory: 7 places with `new`: "), "{}", short);
    for how in ["`: in an arena", "`: freed at a known point"] {
        assert!(!short.contains(how), "{}", short);
        assert!(full.contains(how), "{}", full);
    }
    // The same C code with and without the report.
    let mut names: Vec<_> = std::fs::read_dir(work.join("plain"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert!(names.len() > 2);
    for n in names {
        let read = |d: &str| std::fs::read(work.join(d).join(&n)).unwrap();
        assert!(read("plain") == read("short"), "{:?} differs", n);
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// `pplc check` gives the report without making a program, for one file and
/// for a project, and `json` gives it as data.
#[test]
fn the_memory_report_without_a_build() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ownership");
    let work = work_dir("report");
    let file = "arena.ppl";
    let text = std::fs::read_to_string(dir.join(file)).unwrap();
    std::fs::write(work.join(file), text).unwrap();
    let check = |of: &str, option: &str| -> String {
        let out = Command::new(compiler())
            .args(["check", of, option])
            .current_dir(&work)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && err.is_empty(), "{} {}: {}", of, option, err);
        String::from_utf8(out.stdout).unwrap()
    };
    let full = report_of(&dir, file, &["--memory-report=all"], &work, "full");
    assert_eq!(check(file, "--memory-report=all"), full);
    let data = check(file, "--memory-report=all,json");
    assert_eq!(check(file, "--memory-report=json,all"), data);
    assert!(data.starts_with('{') && data.ends_with("}\n") && data.lines().count() == 1, "{}", data);
    // Each `new` is in it, with the same place and tier.
    for (line, col, tier) in tiers(&full, file) {
        let tier = if tier == "cycle" { "cycles" } else { tier };
        let place = format!("\"column\":{},\"file\":\"{}\",\"line\":{},\"std\":false,\"tier\":\"{}\"", col, file, line, tier);
        assert!(data.contains(&place), "{} in {}", place, data);
    }
    let short = check(file, "--memory-report=json");
    assert!(short.contains("\"totals\":{\"all\":7,"), "{}", short);
    assert!(short.contains("\"avoid\":\"use it before this line"), "{}", short);
    assert!(data.contains("\"others\":[") && !short.contains("\"others\""), "{}", short);
    // A project, by its folder and by its file; nothing new is there after it.
    let ini = "[project]\nname = trees\nstart = arena.ppl\nlanguage = 2027\n";
    std::fs::write(work.join("project.ini"), ini).unwrap();
    let names = || {
        let mut all: Vec<_> = std::fs::read_dir(&work).unwrap().map(|e| e.unwrap().file_name()).collect();
        all.sort();
        all
    };
    let before = names();
    assert_eq!(check(".", "--memory-report=json"), short);
    assert_eq!(check("project.ini", "--memory-report=json"), short);
    assert_eq!(check(".", "--release"), "");
    assert_eq!(names(), before);
    let out = Command::new(compiler())
        .args(["check", ".", "--memory-report=xml"])
        .current_dir(&work)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2));
    assert!(err.contains("`--memory-report=` needs `all`, `json` or `all,json`, not `xml`"), "{}", err);
    let _ = std::fs::remove_dir_all(&work);
}

/// With a small limit the cycle pass runs sooner, so dead cycles that fit
/// under the usual limit take less memory.
#[test]
#[cfg(target_os = "linux")]
fn the_limit_of_the_cycle_pass() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cycle_pass");
    let work = work_dir("cycle-pass");
    let peak = |option: &[&str]| -> i64 {
        report_of(&dir, "rings.ppl", option, &work, "c");
        done(&mut Command::new(work.join("program"))).trim().parse().unwrap()
    };
    let (usual, small) = (peak(&[]), peak(&["--cycle-pass", "64k"]));
    assert!(small + 4096 < usual, "{} kB with 64k, {} kB without", small, usual);
    let out = Command::new(compiler())
        .args(["build", "rings.ppl", "--cycle-pass", "lots"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--cycle-pass"), "{}", err);
    let _ = std::fs::remove_dir_all(&work);
}

/// Static resources of a library stay open until the C program ends it.
#[test]
fn a_c_program_ends_a_library() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/library_end");
    let work = work_dir("library-end");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    for memory in MANAGERS {
        done(
            Command::new(compiler())
                .arg("build")
                .arg(dir.join("notes.ppl"))
                .args([&format!("--memory={}", memory), "--lib=static", "-o"])
                .arg(work.join("libnotes.a")),
        );
        let app = work.join("app");
        done(
            Command::new(&cc)
                .args(["-std=gnu11", "-Wall", "-Wextra", "-Werror", "-I"])
                .arg(&work)
                .arg(dir.join("app.c"))
                .arg(work.join("libnotes.a"))
                .args(["-pthread", "-lm", "-o"])
                .arg(&app),
        );
        // The program counts what the library took and gave back.
        assert_eq!(
            done(&mut Command::new(&app)),
            "open second\nopen first\nstarted\n1\n2\nending\nclose first\nclose second\n0 blocks left\n",
            "{}",
            memory
        );
        let late = Command::new(&app).arg("late").output().unwrap();
        assert_eq!(late.status.code(), Some(101));
        let err = String::from_utf8_lossy(&late.stderr);
        assert!(err.contains("after ending it"), "{}", err);
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// `--release` uses `tiered` (section 12.7). `--memory` and the setting in
/// project.ini come first, in that order.
#[test]
fn the_memory_manager_of_a_build() {
    let work = work_dir("choice");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ownership");
    std::fs::copy(dir.join("arena.ppl"), work.join("main.ppl")).unwrap();
    let ini = work.join("project.ini");
    let code = |setting: &str, options: &[&str]| {
        std::fs::write(&ini, format!("[project]\nstart = main.ppl\n[build]\n{}", setting)).unwrap();
        done(
            Command::new(compiler())
                .args(["-c", ".", "-o", "program", "--emit-c", "c"])
                .args(options)
                .current_dir(&work),
        );
        std::fs::read_to_string(work.join("c/main.c")).unwrap()
    };
    let rc = code("", &["--memory=rc"]);
    let tiered = code("", &["--memory=tiered"]);
    assert!(rc != tiered);
    for options in [&[][..], &["--debug"]] {
        assert!(code("", options) == rc, "{:?}", options);
        assert!(code("memory = tiered\n", options) == tiered, "{:?}", options);
    }
    assert!(code("", &["--release"]) == tiered);
    assert!(code("", &["--memory=rc", "--release"]) == rc);
    assert!(code("memory = rc\n", &["--release"]) == rc);
    assert!(code("memory = rc\n", &["--release", "--memory=tiered"]) == tiered);
    std::fs::write(&ini, "[project]\nstart = main.ppl\n[build]\nmemory = some\n").unwrap();
    let out = Command::new(compiler()).args(["-c", "."]).current_dir(&work).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("`memory` must be `rc`, `tiered` or `check`"), "{}", err);
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn a_failed_start_of_a_program_is_an_error() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/process");
    assert_eq!(run_all(&dir, &[], "rc", "process"), 1);
}

/// The program, then the same with /proc hidden in a mount namespace of its
/// own when the system lets this test make one.
#[test]
#[cfg(target_os = "linux")]
fn a_time_limit_stops_the_programs_a_program_started() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/process_groups");
    let work = work_dir("groups");
    let exe = work.join("groups");
    done(
        Command::new(compiler())
            .arg("build")
            .arg(dir.join("groups.ppl"))
            .arg("-o")
            .arg(&exe),
    );
    let stopped = "stopped by the time limit: true\nnone of its programs wrote\n";
    assert_eq!(done(&mut Command::new(&exe)), stopped);
    assert_eq!(done(Command::new(&exe).arg("left")), stopped);
    let hidden = |extra: &str| {
        Command::new("unshare")
            .args(["--mount", "--fork", "sh", "-c"])
            .arg(format!("mount -t tmpfs none /proc && exec '{}' {}", exe.display(), extra))
            .output()
    };
    match hidden("") {
        Ok(out) if out.status.success() => {
            assert_eq!(String::from_utf8_lossy(&out.stdout), stopped);
            // A program that left the group is found only through /proc.
            let out = hidden("left").unwrap();
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                "stopped by the time limit: true\nwritten: left\n"
            );
        }
        _ => eprintln!("skipping the run without /proc: no mount namespace here"),
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// Runs a command that must succeed and gives what it printed.
fn done(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{:?}: {}\n{}",
        cmd,
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_library_takes_the_allocator_of_its_program() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/allocator");
    let work = work_dir("allocator");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let text = std::fs::read_to_string(dir.join("words.ppl")).unwrap();
    for name in ["words", "other"] {
        let source = work.join(format!("{}.ppl", name));
        std::fs::write(&source, text.replace("words_", &format!("{}_", name))).unwrap();
        done(
            Command::new(compiler())
                .arg("build")
                .arg(&source)
                .args(["--lib=static,shared", "-o"])
                .arg(work.join(format!("lib{}", name))),
        );
    }
    for kind in ["a", "so"] {
        let app = work.join(format!("app-{}", kind));
        done(
            Command::new(&cc)
                .args(["-std=gnu11", "-Wall", "-Wextra", "-Werror", "-I"])
                .arg(&work)
                .arg(dir.join("app.c"))
                .arg(work.join(format!("libwords.{}", kind)))
                .arg(work.join(format!("libother.{}", kind)))
                .args(["-pthread", "-lm", "-o"])
                .arg(&app),
        );
        assert_eq!(done(&mut Command::new(&app)), "ok\n", "{}", kind);
    }
    if cfg!(target_os = "linux") {
        let app = work.join("unload");
        done(
            Command::new(&cc)
                .args(["-std=gnu11", "-Wall", "-Wextra", "-Werror"])
                .arg(dir.join("unload.c"))
                .args(["-pthread", "-ldl", "-o"])
                .arg(&app),
        );
        let said = done(Command::new(&app).arg(work.join("libwords.so")));
        assert_eq!(said, "gone\n");
    }
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn the_name_of_the_allocator_function() {
    let work = work_dir("allocator-name");
    let source = work.join("geo.ppl");
    let build = |text: &str, out: &str| {
        std::fs::write(&source, text).unwrap();
        Command::new(compiler())
            .args(["build", "geo.ppl", "--lib", "-o", out])
            .current_dir(&work)
            .output()
            .unwrap()
    };
    for (out, header, name) in [
        ("libgeo.a", "libgeo.h", "geo"),
        ("x.a", "x.h", "x"),
        ("libgeo-2.a", "libgeo-2.h", "geo_2"),
        ("lib3d.a", "lib3d.h", "lib3d"),
        ("libpplx.a", "libpplx.h", "libpplx"),
    ] {
        let o = build("export c fn one(): int32 { return 1; }\n", out);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let text = std::fs::read_to_string(work.join(header)).unwrap();
        let want = format!("\nbool {}_set_allocator(", name);
        assert!(text.contains(&want), "{}: {}", out, text);
    }
    let clash = "export c fn geo_set_allocator(): int32 { return 1; }\n";
    let o = build(clash, "libgeo.a");
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("the library already has a function `geo_set_allocator`"),
        "{}",
        err
    );
    assert!(build(clash, "libmap.a").status.success());
    let _ = std::fs::remove_dir_all(&work);
}
