//! Compiles each program in tests/run with the system C compiler, runs it
//! and compares what it prints with `name.out`.
//!
//! A program can state what else to expect in its first lines:
//!   //! exit: 101            the exit code (0 when not given)
//!   //! stderr: some text    text that standard error must contain
//!
//! Each program is also compiled with warnings turned on, so generated C
//! that a compiler frowns at shows up here first.
//!
//! Each program runs with PPL_LEAKCHECK set, so one that ends normally
//! reports how many blocks it still holds; that must be none.

use std::path::{Path, PathBuf};
use std::process::Command;

fn compile(c: &str, dir: &Path, name: &str) -> Result<PathBuf, String> {
    let src = dir.join(format!("{}.c", name));
    std::fs::write(&src, c).unwrap();
    let exe = dir.join(name);
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let out = Command::new(&cc)
        .args([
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
            "-o",
        ])
        .arg(&exe)
        .arg(&src)
        .arg("-lm")
        .output()
        .map_err(|e| format!("cannot run {}: {}", cc, e))?;
    if !out.status.success() {
        return Err(format!(
            "C compiler failed for {}:\n{}",
            src.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(exe)
}

fn run_one(path: &Path, dir: &Path) -> Result<(), String> {
    let name = path.file_stem().unwrap().to_string_lossy().to_string();
    let text = std::fs::read_to_string(path).unwrap();
    let mut map = ppl_syntax::span::SourceMap::default();
    let shown = format!("{}.ppl", name);
    let file = map.add(shown, text.clone());
    let parsed = ppl_syntax::parse_file(file, &text, Default::default());
    let (program, diags) = ppl_sema::check_file(&parsed.file, &map);
    let all: Vec<_> = parsed.diagnostics.iter().chain(diags.iter()).collect();
    if !all.is_empty() {
        let msgs: String = all.iter().map(|d| d.render(&map)).collect();
        return Err(format!("{} does not check cleanly:\n{}", name, msgs));
    }
    let c = ppl_codegen_c::generate(&program, &map);
    let exe = compile(&c, dir, &name)?;
    let out = Command::new(&exe)
        .env("PPL_LEAKCHECK", "1")
        .output()
        .map_err(|e| e.to_string())?;
    let mut want_exit = 0;
    let mut want_err = vec![];
    for line in text.lines().take_while(|l| l.starts_with("//!")) {
        let l = line.trim_start_matches("//!").trim();
        if let Some(v) = l.strip_prefix("exit:") {
            want_exit = v.trim().parse().unwrap();
        } else if let Some(v) = l.strip_prefix("stderr:") {
            want_err.push(v.trim().to_string());
        }
    }
    let want_out =
        std::fs::read_to_string(dir_of_outs().join(format!("{}.out", name))).unwrap_or_default();
    let got_out = String::from_utf8_lossy(&out.stdout);
    let got_err = String::from_utf8_lossy(&out.stderr);
    let mut problems = vec![];
    if got_out != want_out {
        problems.push(format!(
            "stdout differs\n--- want\n{}\n--- got\n{}",
            want_out, got_out
        ));
    }
    if out.status.code() != Some(want_exit) {
        problems.push(format!(
            "exit code {:?}, want {}",
            out.status.code(),
            want_exit
        ));
    }
    if want_exit == 0 {
        want_err.push("ppl leak check: 0 live".into());
    }
    for w in &want_err {
        if !got_err.contains(w.as_str()) {
            problems.push(format!("stderr lacks {:?}; it was:\n{}", w, got_err));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("{}: {}", name, problems.join("\n")))
    }
}

fn dir_of_outs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/run")
}

#[test]
fn programs_run_as_expected() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::temp_dir().join(format!("ppl-run-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("tests/run"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ppl"))
        .collect();
    // The type-checker's sample programs must run too.
    for f in ["ok_basics", "ok_unions"] {
        files.push(root.join(format!("../ppl_sema/tests/check/{}.ppl", f)));
    }
    files.sort();
    // Compile in parallel: the C compiler is the slow part.
    let results: Vec<Result<(), String>> = std::thread::scope(|s| {
        let handles: Vec<_> = files.iter().map(|f| s.spawn(|| run_one(f, &dir))).collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let failures: Vec<String> = results.into_iter().filter_map(|r| r.err()).collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        failures.is_empty(),
        "{} of {} programs failed:\n\n{}",
        failures.len(),
        files.len(),
        failures.join("\n\n")
    );
}
