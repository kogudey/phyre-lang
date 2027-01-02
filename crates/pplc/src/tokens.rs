//! `pplc tokens <file>`: every token, comment and lexer error in one plain
//! form, so the lexer of pplc written in PPL (`selfhost/`) can be checked
//! against this one byte for byte. `--count` lexes only and prints the
//! number of tokens, for timing the two lexers.

use ppl_syntax::lexer::{lex, Lexed};
use ppl_syntax::span::FileId;
use ppl_syntax::token::{DslForm, DslToken, FloatSuffix, StrPart, TokenKind};
use std::fmt::Write;
use std::process::ExitCode;

/// Text in double quotes: `\\`, `\"`, `\n`, `\r`, `\t`, other control
/// bytes as `\xNN`, everything else as it is.
pub(crate) fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The parts of a double-quoted string, each after a space: `t"text"` or
/// `ia@1-2.b@3-4` for a `{a.b}` path.
pub(crate) fn str_parts(out: &mut String, parts: &[StrPart]) {
    for p in parts {
        match p {
            StrPart::Text(s) => {
                out.push_str(" t");
                quote(out, s);
            }
            StrPart::Interp(path) => {
                out.push_str(" i");
                for (i, (name, sp)) in path.iter().enumerate() {
                    if i > 0 {
                        out.push('.');
                    }
                    let _ = write!(out, "{}@{}-{}", name, sp.lo, sp.hi);
                }
            }
        }
    }
}

/// A DSL block: name, modes, form, separator, text span and text.
pub(crate) fn dsl(out: &mut String, d: &DslToken) {
    let form = match d.form {
        DslForm::Plain => "plain",
        DslForm::Bracket => "bracket",
        DslForm::Brace => "brace",
    };
    if d.bare {
        out.push_str("bare ");
    }
    let _ = write!(out, "{} [{}] {} ", d.name, d.modes.join(","), form);
    quote(out, &d.sep);
    let _ = write!(out, " {}-{} ", d.text_span.lo, d.text_span.hi);
    quote(out, &d.text);
}

pub fn dump(lexed: &Lexed) -> String {
    let mut out = String::new();
    for t in &lexed.tokens {
        let _ = write!(out, "{} {} ", t.span.lo, t.span.hi);
        match &t.kind {
            TokenKind::Ident(s) => {
                let _ = write!(out, "ident {}", s);
            }
            TokenKind::Keyword(k) => {
                let _ = write!(out, "kw {}", k.as_str());
            }
            TokenKind::Punct(p) => {
                let _ = write!(out, "punct {}", p.as_str());
            }
            TokenKind::Int { value, suffix } => {
                let _ = write!(
                    out,
                    "int {} {}",
                    value,
                    suffix.map(|s| s.as_str()).unwrap_or("-")
                );
            }
            TokenKind::Float { text, suffix } => {
                let s = match suffix {
                    Some(FloatSuffix::F32) => "f32",
                    Some(FloatSuffix::F64) => "f64",
                    None => "-",
                };
                let _ = write!(out, "float {} {}", text, s);
            }
            TokenKind::Duration { value, unit } => {
                let _ = write!(out, "dur {} {}", value, unit.as_str());
            }
            TokenKind::Str(parts) => {
                out.push_str("str");
                str_parts(&mut out, parts);
            }
            TokenKind::RawStr(s) => {
                out.push_str("raw ");
                quote(&mut out, s);
            }
            TokenKind::Bytes(b) => {
                out.push_str("bytes ");
                if b.is_empty() {
                    out.push('-');
                }
                for x in b {
                    let _ = write!(out, "{:02x}", x);
                }
            }
            TokenKind::Dsl(d) => {
                out.push_str("dsl ");
                dsl(&mut out, d);
            }
            TokenKind::Elided => out.push_str("elided"),
            TokenKind::Eof => out.push_str("eof"),
        }
        out.push('\n');
        if let Some(doc) = &t.doc {
            out.push_str("  doc ");
            quote(&mut out, doc);
            out.push('\n');
        }
    }
    for c in &lexed.comments {
        let _ = writeln!(out, "comment {} {}", c.lo, c.hi);
    }
    for d in &lexed.diagnostics {
        let _ = write!(out, "error {} {} ", d.span.lo, d.span.hi);
        quote(&mut out, &d.message);
        out.push('\n');
    }
    out
}

pub fn main(rest: &[String]) -> ExitCode {
    let (count, path) = match rest {
        [p] => (false, p),
        [flag, p] if flag == "--count" => (true, p),
        _ => return crate::usage(),
    };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("pplc: cannot read {}: {}", path, e);
            return ExitCode::from(1);
        }
    };
    let lexed = lex(FileId(0), &text, crate::lex_options());
    if count {
        println!("{} tokens", lexed.tokens.len());
    } else {
        print!("{}", dump(&lexed));
    }
    if lexed.diagnostics.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
