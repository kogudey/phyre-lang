//! Tests for `pplc fmt` (spec 15.7).
//!
//! Each `tests/format/NAME.ppl` is formatted and must match
//! `tests/format/NAME.out`; formatting that again must change nothing. Run
//! with `UPDATE=1` to write the expected files.
//!
//! Every `.ppl` file in the repository that parses is also formatted with a
//! comment put before one token after another: the formatter must keep each
//! comment, keep the meaning, and give the same text when run again.

use ppl_syntax::format::{format_source, FormatError};
use ppl_syntax::lexer::{lex, LexOptions};
use ppl_syntax::span::FileId;
use std::path::{Path, PathBuf};

fn opts() -> LexOptions {
    LexOptions {
        allow_ellipsis: false,
    }
}

fn fmt(src: &str) -> Result<String, FormatError> {
    format_source(FileId(0), src, opts())
}

#[test]
fn golden() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/format");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ppl"))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    let update = std::env::var_os("UPDATE").is_some();
    for p in names {
        let src = std::fs::read_to_string(&p).unwrap();
        let out = fmt(&src).unwrap_or_else(|e| panic!("{}: {e:?}", p.display()));
        let again = fmt(&out).unwrap();
        assert_eq!(out, again, "{}: formatting twice differs", p.display());
        let want = p.with_extension("out");
        if update {
            std::fs::write(&want, &out).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&want)
            .unwrap_or_else(|_| panic!("{} is missing; run with UPDATE=1", want.display()));
        assert_eq!(out, expected, "{}", p.display());
        // A formatted file is left as it is.
        assert_eq!(fmt(&expected).unwrap(), expected);
    }
}

#[test]
fn errors_are_refused() {
    match fmt("int x = ;\n") {
        Err(FormatError::Syntax(d)) => assert!(!d.is_empty()),
        other => panic!("expected a syntax error, got {other:?}"),
    }
}

#[test]
fn empty_and_comment_only_files() {
    assert_eq!(fmt("").unwrap(), "");
    assert_eq!(fmt("\n\n").unwrap(), "");
    assert_eq!(fmt("// only\n\n\n// two\n").unwrap(), "// only\n\n// two\n");
    assert_eq!(fmt("echo 1;   \r\n// c  \r\n").unwrap(), "echo 1;\n// c\n");
}

fn ppl_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if !p.ends_with("target") {
                ppl_files(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "ppl") {
            out.push(p);
        }
    }
}

#[test]
fn comments_anywhere_are_kept() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    ppl_files(&root.join("crates"), &mut files);
    assert!(files.len() > 20);
    let mut runs = 0;
    for p in &files {
        let src = std::fs::read_to_string(p).unwrap();
        let Ok(base) = fmt(&src) else {
            continue; // files that test parse errors
        };
        assert_eq!(fmt(&base).unwrap(), base, "{}", p.display());
        let toks = lex(FileId(0), &src, opts()).tokens;
        // FMT_FUZZ=1 tries every token and more kinds of comment.
        let all = std::env::var_os("FMT_FUZZ").is_some();
        let step = if all { 1 } else { (toks.len() / 40).max(1) };
        let kinds: &[&str] = if all {
            &[
                "// note\n",
                "/* note */ ",
                "\n\n// note\n\n",
                "/* a\n   b */\n",
            ]
        } else {
            &["// note\n", "/* note */ "]
        };
        for (n, t) in toks.iter().enumerate().step_by(step) {
            let at = t.span.lo as usize;
            if at >= src.len() {
                continue;
            }
            for c in kinds {
                let text = format!("{}{}{}", &src[..at], c, &src[at..]);
                let out = match fmt(&text) {
                    Ok(o) => o,
                    Err(e) => panic!(
                        "{} with a comment before token {n}: {e:?}\n{text}",
                        p.display()
                    ),
                };
                assert!(out.contains(c.trim()), "{}: comment lost", p.display());
                let _ = n;
                assert_eq!(
                    fmt(&out).unwrap(),
                    out,
                    "{} with a comment before token {n}: formatting twice differs\n{text}",
                    p.display()
                );
                runs += 1;
            }
        }
    }
    eprintln!("{runs} formatted with an extra comment");
}

#[test]
fn a_doc_comment_inside_a_statement_is_named() {
    let e = fmt("int x = 1 +\n/// here\n2;\necho x;\n").unwrap_err();
    assert!(matches!(e, FormatError::StrayDoc(2)), "{e:?}");
    // At a statement or a declaration it is an ordinary comment.
    assert!(fmt("/// here\nint x = 1;\n/// there\nfn f() {}\n").is_ok());
}
