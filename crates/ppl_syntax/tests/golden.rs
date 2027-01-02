//! Golden parse tests.
//!
//! Each `tests/parse/NAME.ppl` is parsed, then printed with every expression
//! in parentheses, followed by the diagnostics. The result must match
//! `tests/parse/NAME.out`. Run with `UPDATE=1` to write the expected files.
//!
//! Every file that parses without errors is also checked for round trips:
//! printing it normally and parsing that again must give the same tree.

use ppl_syntax::lexer::LexOptions;
use ppl_syntax::printer::{print_file, PrintOptions};
use ppl_syntax::span::FileId;
use std::path::Path;

fn render(src: &str) -> (String, bool) {
    let parsed = ppl_syntax::parse_file(
        FileId(0),
        src,
        LexOptions {
            allow_ellipsis: false,
        },
    );
    let mut out = print_file(
        &parsed.file,
        PrintOptions {
            explicit_parens: true,
        },
    );
    let mut map = ppl_syntax::span::SourceMap::default();
    let id = map.add("test.ppl", src);
    assert_eq!(id, FileId(0));
    if !parsed.diagnostics.is_empty() {
        out.push_str("\n---- diagnostics\n");
        for d in &parsed.diagnostics {
            out.push_str(&d.short(&map));
            out.push('\n');
        }
    }
    (out, ppl_syntax::diag::has_errors(&parsed.diagnostics))
}

fn round_trip(name: &str, src: &str) {
    let opts = || LexOptions {
        allow_ellipsis: false,
    };
    let first = ppl_syntax::parse_file(FileId(0), src, opts());
    let plain = print_file(
        &first.file,
        PrintOptions {
            explicit_parens: false,
        },
    );
    let second = ppl_syntax::parse_file(FileId(0), &plain, opts());
    assert!(
        second.diagnostics.is_empty(),
        "{name}: printed program does not parse again:\n{plain}\n{:?}",
        second
            .diagnostics
            .iter()
            .map(|d| &d.message)
            .collect::<Vec<_>>()
    );
    let a = print_file(
        &first.file,
        PrintOptions {
            explicit_parens: true,
        },
    );
    let b = print_file(
        &second.file,
        PrintOptions {
            explicit_parens: true,
        },
    );
    assert_eq!(a, b, "{name}: round trip changed the tree");
    let again = print_file(
        &second.file,
        PrintOptions {
            explicit_parens: false,
        },
    );
    assert_eq!(plain, again, "{name}: printing is not stable");
}

#[test]
fn golden_parse() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/parse");
    let update = std::env::var_os("UPDATE").is_some();
    let mut failures = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    let mut count = 0;
    for path in entries {
        if path.extension().map_or(true, |e| e != "ppl") {
            continue;
        }
        count += 1;
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(&path).unwrap();
        let (got, errors) = render(&src);
        if !errors {
            round_trip(&name, &src);
        }
        let expected_path = path.with_extension("out");
        if update {
            std::fs::write(&expected_path, &got).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_default();
        if expected != got {
            failures.push(format!(
                "==== {name}\n--- expected\n{expected}\n--- got\n{got}"
            ));
        }
    }
    assert!(count > 0, "no golden files found");
    assert!(
        failures.is_empty(),
        "{} golden files differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The parser must finish without panicking on broken input. Every prefix of
/// every golden file is parsed, and so is each file with one line removed.
#[test]
fn broken_input_does_not_panic() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/parse");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().map_or(true, |e| e != "ppl") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        let opts = || LexOptions {
            allow_ellipsis: false,
        };
        for (i, _) in src.char_indices() {
            let _ = ppl_syntax::parse_file(FileId(0), &src[..i], opts());
        }
        let lines: Vec<&str> = src.lines().collect();
        for skip in 0..lines.len() {
            let cut: Vec<&str> = lines
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != skip)
                .map(|(_, l)| *l)
                .collect();
            let _ = ppl_syntax::parse_file(FileId(0), &cut.join("\n"), opts());
        }
    }
}
