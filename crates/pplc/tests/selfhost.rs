//! Builds the compiler written in PPL (the `selfhost` folder) with this
//! pplc and checks that it does exactly what the one written in Rust does:
//!
//! - the dumps `tokens`, `ast`, `lex`, `parse`, `tree`, `decls`, `bodies`
//!   and `names`, the formatter and every message of `check` and `c` are
//!   the same, byte for byte, for every `.ppl` file in the repository, every code block in the spec (with `…` allowed) and
//!   programs as deep as the parser allows and one step deeper; with
//!   plugins, also for the programs with DSL blocks in `dsl_edge`;
//! - it compiles itself, with each memory manager, and the compilers made
//!   that way give the same C again;
//! - the runtime and the library it holds are the ones in `lib/`.
//!
//! The compiler in Rust only serves to build the one in PPL, and changes
//! only where that needs it. Where the one in PPL goes on, a comparison here
//! ends, as that of the C code did (`goes_on`, and the files in
//! `selfhost_ahead.txt`); what its programs do is tested in `programs.rs`.
//!
//! `tools/test-selfhost.sh` also runs the tests of the command line, the
//! projects, the formatter and the language server with it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

fn ppl_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            ppl_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "ppl") {
            out.push(p);
        }
    }
}

fn spec_blocks(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur: Option<Vec<&str>> = None;
    for line in text.lines() {
        if line.starts_with("```") {
            match cur.take() {
                Some(lines) => out.push(lines.join("\n") + "\n"),
                None => cur = Some(vec![]),
            }
        } else if let Some(lines) = cur.as_mut() {
            lines.push(line);
        }
    }
    out
}

/// What a command printed, in both places, and its exit code. `fmt` reads
/// the file from standard input, so it changes nothing. `plugins` are the
/// options for DSL plugins.
fn run(exe: &str, cmd: &str, file: &Path, ellipsis: bool, plugins: &[String]) -> Output {
    let mut c = Command::new(exe);
    c.args(plugins).arg(cmd);
    if cmd == "fmt" {
        c.arg("-").stdin(Stdio::piped());
    } else {
        c.arg(file).stdin(Stdio::null());
    }
    if ellipsis {
        c.env("PPL_ALLOW_ELLIPSIS", "1");
    } else {
        c.env_remove("PPL_ALLOW_ELLIPSIS");
    }
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    if let Some(mut input) = child.stdin.take() {
        let text = std::fs::read(file).unwrap();
        std::thread::spawn(move || {
            let _ = input.write_all(&text);
        });
    }
    child.wait_with_output().unwrap()
}

/// Whether the compiler in PPL knows more here than the one in Rust: it has a
/// library that the other does not, takes a program that the other refuses,
/// or tells of what is in a newer file of the library.
fn goes_on(cmd: &str, rust: &Output, ppl: &Output) -> bool {
    let has = |o: &[u8], s: &str| o.windows(s.len()).any(|w| w == s.as_bytes());
    let in_library = |o: &Output| has(&o.stdout, "\"std/");
    has(&rust.stderr, "is not in this compiler's standard library yet")
        || !rust.status.success() && ppl.status.success()
        // One that extends another needs none (section 9.6).
        || has(&rust.stderr, "must declare `destruct") && !has(&ppl.stderr, "must declare `destruct")
        || ["decls", "bodies", "names"].contains(&cmd) && (in_library(rust) || in_library(ppl))
}

/// What the compiler in PPL says without where the library has a name that is not known, which the
/// one in Rust does not say: up to the end of the line, or of the text in a dump.
fn without_hints(out: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(out);
    let mut lines = vec![];
    let mut below = false;
    for line in text.split('\n') {
        // The warnings about names (sections 2.2 and 4.9), with the lines of
        // the source under them: only the compiler in PPL has them.
        let own = line.contains("(section 4.9)") || line.contains("(section 2.2)") && line.contains("warning");
        if own || below && line.starts_with("    ") {
            below = true;
            continue;
        }
        below = false;
        let mut line = line.to_string();
        if line.contains("unknown ") {
            for hint in ["`; `std.", "`; there is one in `std.", "`; in PPL it is ", "`; it is a module of the library"] {
                if let Some(at) = line.find(hint) {
                    let end = line[at..].find('"').map_or(line.len(), |n| at + n);
                    line.replace_range(at + 1..end, "");
                }
            }
        }
        lines.push(line);
    }
    lines.join("\n").into_bytes()
}

/// What a comparison gave: the same, that the one in PPL goes on, or where
/// the two first differ.
enum Found {
    Same,
    Ahead,
    Differs(String),
}

/// Compares what both compilers do. The C code of `c` only counts with
/// `same_c`, which is for two compilers that have to be the same in all.
fn same(
    rust: &str,
    ppl: &str,
    cmd: &str,
    file: &Path,
    ellipsis: bool,
    plugins: &[String],
    same_c: bool,
) -> Found {
    let mut a = run(rust, cmd, file, ellipsis, plugins);
    let mut b = run(ppl, cmd, file, ellipsis, plugins);
    if cmd == "c" && !same_c {
        for o in [&mut a, &mut b] {
            let any = !o.stdout.is_empty();
            o.stdout = if any { b"C code".into() } else { vec![] };
        }
    }
    if a == b {
        return Found::Same;
    }
    if !same_c {
        b.stdout = without_hints(&b.stdout);
        b.stderr = without_hints(&b.stderr);
        if a == b {
            return Found::Same;
        }
    }
    if !same_c && goes_on(cmd, &a, &b) {
        return Found::Ahead;
    }
    let mut first = String::new();
    for (x, y) in [(&a.stdout, &b.stdout), (&a.stderr, &b.stderr)] {
        let (x, y) = (String::from_utf8_lossy(x), String::from_utf8_lossy(y));
        let (mut x, mut y) = (x.lines(), y.lines());
        loop {
            let (p, q) = (x.next(), y.next());
            if p != q {
                let cut = |l: Option<&str>| match l {
                    Some(l) => l.chars().take(300).collect(),
                    None => "(nothing more)".to_string(),
                };
                first += &format!("\n    rust: {}\n    ppl:  {}", cut(p), cut(q));
                break;
            }
            if p.is_none() {
                break;
            }
        }
    }
    Found::Differs(format!(
        "{} {} (exit {:?} vs {:?}){}",
        cmd,
        file.display(),
        a.status.code(),
        b.status.code(),
        first
    ))
}

/// One comparison: the command, the file, and whether `…` is allowed.
type Job = (&'static str, PathBuf, bool);

/// Runs the comparisons on all cores and gives those that differ, in order,
/// each with its file, and how many were the same.
fn compare(rust: &str, ppl: &str, jobs: &[Job], plugins: &[String]) -> (Vec<(PathBuf, String)>, usize) {
    let next = AtomicUsize::new(0);
    let equal = AtomicUsize::new(0);
    let bad = Mutex::new(vec![]);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((cmd, file, ellipsis)) = jobs.get(i) else {
                    break;
                };
                match same(rust, ppl, cmd, file, *ellipsis, plugins, false) {
                    Found::Same => {
                        equal.fetch_add(1, Ordering::Relaxed);
                    }
                    Found::Ahead => {}
                    Found::Differs(d) => bad.lock().unwrap().push((i, d)),
                }
            });
        }
    });
    let mut bad = bad.into_inner().unwrap();
    bad.sort();
    let bad = bad.into_iter().map(|(i, d)| (jobs[i].1.clone(), d)).collect();
    (bad, equal.into_inner())
}

/// The files of `selfhost_ahead.txt`: a path, or `spec` with a part of the first
/// line of a block.
fn listed() -> Vec<String> {
    include_str!("selfhost_ahead.txt")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.rsplit_once(" | ").expect("an entry needs a reason").0.to_string())
        .collect()
}

/// The entry for a file, if there is one.
fn entry_for(entries: &[String], root: &Path, file: &Path) -> Option<usize> {
    let own = file.strip_prefix(root).ok().map(|p| p.display().to_string());
    let is_spec = file.file_name().is_some_and(|n| n.to_string_lossy().starts_with("spec")) && own.is_none();
    let first = if is_spec {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_string()
    } else {
        String::new()
    };
    entries.iter().position(|e| match e.strip_prefix("spec ") {
        Some(part) => is_spec && first.contains(part),
        None => own.as_deref() == Some(e.as_str()),
    })
}

/// Builds `selfhost/` with the compiler `with`.
fn build(with: &str, options: &[&str], root: &Path, exe: &Path) {
    let built = Command::new(with)
        .args(["-c", ".", "-o"])
        .arg(exe)
        .args(options)
        .current_dir(root.join("selfhost"))
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "building selfhost with {} failed:\n{}",
        with,
        String::from_utf8_lossy(&built.stderr)
    );
}

/// Builds the plugins in `plugins/` and the odd one of the tests into
/// `work`; the options that name them.
fn plugins(pplc: &str, root: &Path, work: &Path) -> Vec<String> {
    let mut out = vec![];
    for (name, file) in [
        ("regex", "plugins/regex.ppl"),
        ("shell", "plugins/shell.ppl"),
        ("g", "crates/pplc/tests/dsl_edge/odd.ppl"),
    ] {
        let exe = work.join(format!("plugin-{}", name));
        let built = Command::new(pplc)
            .arg("build")
            .arg(root.join(file))
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "building {} failed:\n{}",
            file,
            String::from_utf8_lossy(&built.stderr)
        );
        out.push(format!("-dsl:{}", name));
        out.push(exe.display().to_string());
    }
    out
}

/// Programs at the parser's limits (1,000 levels, 5,000 links in one
/// expression) and just over them: a name and the source.
fn deep_programs() -> Vec<(String, String)> {
    let mut out = vec![];
    for n in [990, 1001] {
        let r = |s: &str| s.repeat(n);
        for (name, src) in [
            ("paren", format!("int x = {}1{}; echo x;", r("("), r(")"))),
            (
                "if",
                format!("int x = 1; {}echo x;{}", r("if (x == 1) { "), r(" }")),
            ),
            (
                "match",
                format!(
                    "int a = 1; int x = {}1{}; echo x;",
                    r("match (a) { 1: "),
                    r(", default: 2 }")
                ),
            ),
        ] {
            out.push((format!("{}{}", name, n), src));
        }
    }
    for n in [4990, 5001] {
        let sum = format!("int x = 1{}; echo x;", " + 1".repeat(n));
        let calls = format!("string x = \"a\"{}; echo x;", ".trim()".repeat(n));
        let methods = format!(
            "class c {{ fn add(int n): c {{ return this; }} }} c x = new c(){};",
            ".add(1)".repeat(n)
        );
        out.push((format!("sum{}", n), sum));
        out.push((format!("methods{}", n), methods));
        out.push((format!("calls{}", n), calls));
    }
    out
}

#[test]
fn the_compiler_in_ppl_does_what_the_one_in_rust_does() {
    let pplc = env!("CARGO_BIN_EXE_pplc");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let work = std::env::temp_dir().join(format!("pplc-selfhost-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let exe = work.join("pplc-ppl");
    build(pplc, &[], &root, &exe);
    let ppl = exe.to_str().unwrap();

    const TEXT: [&str; 6] = ["tokens", "ast", "lex", "parse", "tree", "fmt"];
    const PROGRAM: [&str; 5] = ["decls", "bodies", "names", "check", "c"];
    let mut jobs: Vec<Job> = vec![];

    let mut files = vec![];
    for d in ["crates", "examples", "plugins", "selfhost", "tools"] {
        ppl_files(&root.join(d), &mut files);
    }
    files.sort();
    assert!(files.len() > 100, "found only {} .ppl files", files.len());
    let selfhost = root.join("selfhost");
    // The library of the compiler in Rust is for that one alone.
    let old_library = root.join("crates/pplc/std");
    for f in &files {
        jobs.extend(TEXT.map(|c| (c, f.clone(), false)));
        // A part of the compiler is a program of its own only as the start
        // file; `main.ppl` brings all the others with it.
        if !(f.starts_with(&selfhost) || f.starts_with(&old_library)) || f.ends_with("main.ppl") {
            jobs.extend(PROGRAM.map(|c| (c, f.clone(), false)));
        }
    }
    for d in ["lexer_edge", "parser_edge"] {
        let dir = root.join("crates/pplc/tests").join(d);
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            jobs.extend(TEXT.map(|c| (c, e.path(), false)));
        }
    }
    for (name, src) in deep_programs() {
        let f = work.join(format!("deep_{}.ppl", name));
        std::fs::write(&f, src).unwrap();
        jobs.extend(["ast", "bodies", "c"].map(|c| (c, f.clone(), false)));
    }
    let spec = 
        ["language", "library", "dsl", "ui", "tools"]
            .map(|d| std::fs::read_to_string(root.join(format!("spec/{d}.md"))).unwrap())
            .concat();
    for (i, block) in spec_blocks(&spec).iter().enumerate() {
        let f = work.join(format!("spec{:03}.ppl", i));
        std::fs::write(&f, block).unwrap();
        jobs.extend(TEXT.map(|c| (c, f.clone(), true)));
        jobs.push(("check", f, true));
    }
    let (mut differ, equal) = compare(pplc, ppl, &jobs, &[]);
    // Of 8,900 comparisons 7,700 were the same on December 31, 2026. When far fewer are,
    // `goes_on` takes too much for progress.
    assert!(equal * 5 >= jobs.len() * 4, "only {} of {} comparisons are the same", equal, jobs.len());

    let mut blocks = vec![];
    ppl_files(&root.join("crates/pplc/tests/dsl_edge"), &mut blocks);
    let blocks: Vec<Job> = blocks
        .iter()
        .flat_map(|f| PROGRAM.map(|c| (c, f.clone(), false)))
        .collect();
    assert!(blocks.len() >= 25, "programs with DSL blocks are missing");
    differ.extend(compare(pplc, ppl, &blocks, &plugins(pplc, &root, &work)).0);

    let entries = listed();
    let mut used = vec![false; entries.len()];
    let mut bad = vec![];
    for (file, text) in differ {
        match entry_for(&entries, &root, &file) {
            Some(i) => used[i] = true,
            None => bad.push(text),
        }
    }
    for (e, _) in entries.iter().zip(&used).filter(|(_, u)| !**u) {
        bad.push(format!("`{}` is the same now: take it out of selfhost_ahead.txt", e));
    }

    // The compilers made by the compiler written in PPL.
    let main = selfhost.join("main.ppl");
    for memory in ["--memory=rc", "--memory=check", "--memory=tiered"] {
        let second = work.join("pplc-ppl-2");
        build(ppl, &[memory], &root, &second);
        let second = second.to_str().unwrap();
        if let Found::Differs(d) = same(ppl, second, "c", &main, false, &[], true) {
            bad.push(d);
        }
    }

    // The tool uses more of the library than the compiler in Rust has.
    let held = Command::new(ppl)
        .args(["run", "tools/embed.ppl", "--check"])
        .current_dir(&root)
        .output()
        .unwrap();
    if !held.status.success() {
        bad.push("selfhost/embed.ppl is old; run `pplc run tools/embed.ppl`".into());
    }

    let _ = std::fs::remove_dir_all(&work);
    assert!(
        bad.is_empty(),
        "{} comparisons of {} differ:\n{}",
        bad.len(),
        jobs.len() + blocks.len(),
        bad.join("\n")
    );
}
