//! The checker must never panic, whatever it is given: every example in
//! the specification, and every prefix and one-line-removed version of the
//! test programs in tests/check.

use ppl_syntax::lexer::LexOptions;
use ppl_syntax::span::SourceMap;
use std::path::Path;

fn check(name: &str, src: &str, allow_ellipsis: bool) -> usize {
    let mut map = SourceMap::new();
    let id = map.add(name, src);
    let p = ppl_syntax::parse_file(id, src, LexOptions { allow_ellipsis });
    let (_, diags) = ppl_sema::check_file(&p.file, &map);
    diags.len()
}

fn spec_blocks(text: &str) -> Vec<(usize, String)> {
    let mut out = vec![];
    let mut cur: Option<(usize, Vec<&str>)> = None;
    for (i, line) in text.lines().enumerate() {
        if line.starts_with("```") {
            match cur.take() {
                Some((start, lines)) => out.push((start, lines.join("\n") + "\n")),
                None => cur = Some((i + 2, vec![])),
            }
        } else if let Some((_, lines)) = cur.as_mut() {
            lines.push(line);
        }
    }
    out
}

#[test]
fn spec_examples_do_not_panic() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = 
        ["language", "library", "dsl", "ui", "tools"]
            .map(|d| std::fs::read_to_string(root.join(format!("spec/{d}.md"))).unwrap())
            .concat();
    let blocks = spec_blocks(&text);
    for (line, src) in &blocks {
        check(&format!("spec line {line}"), src, true);
    }
    assert!(blocks.len() > 60);
}

#[test]
fn broken_programs_do_not_panic() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/check");
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let src = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = src.lines().collect();
        for n in 0..=lines.len() {
            check("prefix", &(lines[..n].join("\n") + "\n"), false);
        }
        for skip in 0..lines.len() {
            let s: Vec<&str> = lines
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != skip)
                .map(|(_, l)| *l)
                .collect();
            check("removed", &(s.join("\n") + "\n"), false);
        }
    }
}
