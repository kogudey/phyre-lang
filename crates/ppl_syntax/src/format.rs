//! `pplc fmt`: one style with no options (spec 15.7).
//!
//! The style is the one of the spec's examples: four spaces per level,
//! braces on the line that opens them, one statement per line, a blank line
//! between top-level declarations. Comments are kept, and so are single
//! blank lines between statements and members. A list (arguments,
//! parameters, array and map literals) stays one element per line, with a
//! trailing comma, when its first element began a line in the source.
//! Literals keep their spelling. Long lines are not wrapped.
//!
//! Every result is checked before it is used: it must parse to the same tree
//! with the same comments in the same order, or formatting is refused.

use crate::diag::{has_errors, Diagnostic};
use crate::lexer::LexOptions;
use crate::parser::parse_file;
use crate::printer::{comment_text, format_file, print_file, PrintOptions};
use crate::span::FileId;

#[derive(Debug)]
pub enum FormatError {
    /// The file does not parse; nothing is formatted.
    Syntax(Vec<Diagnostic>),
    /// The formatter would have changed what the file means. This is a bug
    /// in the formatter; the file is left as it was.
    Unsafe(String),
    /// A `///` comment inside a statement, on this line. It documents
    /// nothing there, and moved it would document something else.
    StrayDoc(usize),
}

impl FormatError {
    /// Why the file was not formatted, for one that parses.
    pub fn reason(&self) -> String {
        match self {
            FormatError::Syntax(_) => "it does not parse".into(),
            FormatError::Unsafe(why) => format!("{} (this is a bug in pplc fmt)", why),
            FormatError::StrayDoc(line) => format!(
                "the `///` comment on line {} is inside a statement, where it documents nothing; write it with `//`",
                line
            ),
        }
    }
}

/// Formats one file's text. `file` names it in diagnostics.
pub fn format_source(file: FileId, src: &str, opts: LexOptions) -> Result<String, FormatError> {
    let mut out = format_once(file, src, opts)?;
    // A comment in an odd place can move in one step and settle in the
    // next; the result is the text that formatting leaves as it is.
    for _ in 0..4 {
        match format_once(file, &out, opts) {
            Ok(next) if next != out => out = next,
            _ => break,
        }
    }
    Ok(out)
}

/// The line of the first `///` comment that stands inside a statement,
/// where it documents nothing.
fn stray_doc(file: FileId, src: &str, opts: LexOptions) -> Option<usize> {
    let lexed = crate::lexer::lex(file, src, opts);
    let stray = lexed.comments.iter().find(|c| {
        let text = &src[c.lo as usize..c.hi as usize];
        let before = lexed.tokens.iter().rfind(|t| t.span.hi <= c.lo);
        text.starts_with("///")
            && before.is_some_and(|t| {
                let t = &src[t.span.lo as usize..t.span.hi as usize];
                !matches!(t, ";" | "{" | "}")
            })
    })?;
    Some(src[..stray.lo as usize].matches('\n').count() + 1)
}

fn format_once(file: FileId, src: &str, opts: LexOptions) -> Result<String, FormatError> {
    let before = parse_file(file, src, opts);
    if has_errors(&before.diagnostics) {
        return Err(FormatError::Syntax(before.diagnostics));
    }
    let out = format_file(&before.file, src, &before.comments);
    let after = parse_file(file, &out, opts);
    if has_errors(&after.diagnostics) {
        return Err(FormatError::Unsafe(format!(
            "the formatted text would not parse: {}",
            after.diagnostics[0].message
        )));
    }
    let plain = || PrintOptions {
        explicit_parens: true,
    };
    if print_file(&before.file, plain()) != print_file(&after.file, plain()) {
        if let Some(line) = stray_doc(file, src, opts) {
            return Err(FormatError::StrayDoc(line));
        }
        return Err(FormatError::Unsafe(
            "formatting would change what the code means".into(),
        ));
    }
    let texts = |s: &str, cs: &[crate::span::Span]| -> Vec<String> {
        cs.iter().map(|c| comment_text(s, c.lo, c.hi)).collect()
    };
    if texts(src, &before.comments) != texts(&out, &after.comments) {
        return Err(FormatError::Unsafe(
            "formatting would lose or change a comment".into(),
        ));
    }
    Ok(out)
}
