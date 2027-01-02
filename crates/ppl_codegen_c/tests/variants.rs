//! Every version of the test programs with one line removed that still
//! checks without errors must give C that the C compiler accepts. This
//! finds code paths in the generator that the whole programs miss, such as
//! an unused `try` result or a variable that is never narrowed.

use ppl_syntax::span::SourceMap;
use std::path::Path;
use std::process::Command;

/// The C for a program, or `None` when it does not check cleanly.
fn generate(src: &str) -> Option<String> {
    let mut map = SourceMap::default();
    let id = map.add("variant.ppl", src);
    let p = ppl_syntax::parse_file(id, src, Default::default());
    if ppl_syntax::diag::has_errors(&p.diagnostics) {
        return None;
    }
    let (program, diags) = ppl_sema::check_file(&p.file, &map);
    if ppl_syntax::diag::has_errors(&diags) {
        return None;
    }
    Some(ppl_codegen_c::generate(&program, &map))
}

#[test]
fn line_removed_variants_compile() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = vec![];
    for dir in [root.join("tests/run"), root.join("../ppl_sema/tests/check")] {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_some_and(|x| x == "ppl") {
                sources.push(std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut programs = vec![];
    for src in &sources {
        let lines: Vec<&str> = src.lines().collect();
        for skip in 0..lines.len() {
            let s: Vec<&str> = lines
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != skip)
                .map(|(_, l)| *l)
                .collect();
            if let Some(c) = generate(&(s.join("\n") + "\n")) {
                programs.push(c);
            }
        }
    }
    assert!(
        programs.len() > 100,
        "only {} variants checked cleanly",
        programs.len()
    );
    let dir = std::env::temp_dir().join(format!("ppl-variants-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let failures: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let (programs, dir, cc) = (&programs, &dir, &cc);
                s.spawn(move || {
                    let mut bad = vec![];
                    for (i, c) in programs.iter().enumerate().skip(t).step_by(threads) {
                        let path = dir.join(format!("v{}.c", i));
                        std::fs::write(&path, c).unwrap();
                        let out = Command::new(cc)
                            .args(["-std=gnu11", "-fsyntax-only", "-w"])
                            .arg(&path)
                            .output()
                            .unwrap();
                        if !out.status.success() {
                            bad.push(format!(
                                "{}:\n{}",
                                path.display(),
                                String::from_utf8_lossy(&out.stderr)
                            ));
                        } else {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                    bad
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    assert!(
        failures.is_empty(),
        "{} of {} variants gave bad C (kept in {}):\n{}",
        failures.len(),
        programs.len(),
        dir.display(),
        failures
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
