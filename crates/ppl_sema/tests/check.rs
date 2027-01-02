//! Runs the checker over tests/check/*.ppl.
//!
//! A line ending in `//~ text` expects an error on that line whose message
//! contains `text`. A file must produce exactly the errors it expects.

use ppl_syntax::diag::Severity;
use ppl_syntax::lexer::LexOptions;
use ppl_syntax::span::SourceMap;
use std::path::Path;

#[test]
fn check_files() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/check");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ppl"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    let mut failures = vec![];
    for path in paths {
        let text = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let mut map = SourceMap::new();
        let file = map.add(name.clone(), text.clone());
        let parsed = ppl_syntax::parse_file(file, &text, LexOptions::default());
        let mut diags = parsed.diagnostics;
        let (_, more) = ppl_sema::check_file(&parsed.file, &map);
        diags.extend(more);
        let mut expected: Vec<(usize, String)> = text
            .lines()
            .enumerate()
            .filter_map(|(i, l)| {
                l.find("//~")
                    .map(|p| (i + 1, l[p + 3..].trim().to_string()))
            })
            .collect();
        for d in diags.iter().filter(|d| d.severity == Severity::Error) {
            let (line, _) = map.get(file).line_col(d.span.lo);
            match expected
                .iter()
                .position(|(l, t)| *l == line && d.message.contains(t.as_str()))
            {
                Some(i) => {
                    expected.remove(i);
                }
                None => failures.push(format!(
                    "{}:{}: unexpected error: {}",
                    name, line, d.message
                )),
            }
        }
        for (l, t) in expected {
            failures.push(format!(
                "{}:{}: expected an error containing: {}",
                name, l, t
            ));
        }
    }
    if !failures.is_empty() {
        panic!("\n{}\n", failures.join("\n"));
    }
}
