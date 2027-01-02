//! The code plugins return for DSL blocks (section 14.8).
//!
//! It is kept after the end of the file's own text, so every token of it
//! has a place of its own, and [`SourceFile::real`] gives the place in the
//! block that a piece of it came from.

use crate::ast::{Ident, Import, QualName};
use crate::diag::Diagnostic;
use crate::lexer::{lex_part, LexOptions};
use crate::span::{FileId, MadeLine, SourceMap, Span};
use crate::token::*;
use std::collections::{BTreeMap, HashMap};

/// A block in value position that needs a plugin.
#[derive(Clone, Debug)]
pub struct Block {
    pub token: Box<DslToken>,
    pub span: Span,
}

/// What a plugin returned for a block.
#[derive(Clone, Debug)]
pub struct Answer {
    pub plugin: String,
    pub code: String,
    /// The type the block's mode gives.
    pub mode_type: String,
    /// The block's own type, when the plugin gave one.
    pub own_type: Option<String>,
    pub declares: String,
}

/// An answer as tokens, each list ending with `Eof`.
#[derive(Clone, Debug)]
pub struct MadeCode {
    pub plugin: String,
    pub code: Vec<Token>,
    pub mode_type: Vec<Token>,
    pub own_type: Option<Vec<Token>>,
    pub declares: Vec<Token>,
    /// The names that `declares` declares, each starting with `_`.
    pub names: Vec<String>,
}

/// The answers for one file, for [`crate::parser::parse_made`].
#[derive(Default)]
pub struct Made {
    /// The file's name without its ending, the start of the names that the
    /// compiler gives.
    pub stem: String,
    /// By where the block starts; `None` for one whose plugin failed.
    pub blocks: HashMap<u32, Option<MadeCode>>,
    /// The modules the code names in full, imported under a hidden name.
    pub imports: Vec<Import>,
}

/// The hidden name a module has in a file whose blocks use it.
fn hidden_name(module: &str) -> String {
    format!("__{}", module.replace('.', "_"))
}

/// Lexes the answers for the blocks of one file and adds their text to
/// `map`. `is_module` tells the modules that code may name in full.
pub fn lex_answers(
    map: &mut SourceMap,
    file: FileId,
    stem: &str,
    blocks: &[Block],
    answers: Vec<Option<Answer>>,
    is_module: &dyn Fn(&str) -> bool,
    opts: LexOptions,
) -> (Made, Vec<Diagnostic>) {
    let mut w = Writer {
        base: map.get(file).text.len() + 1,
        text: String::new(),
        lines: vec![],
    };
    let mut parts = vec![];
    for (b, a) in blocks.iter().zip(answers) {
        let Some(a) = a else {
            parts.push((b, None));
            continue;
        };
        let code = w.add(b, &a.plugin, &a.code);
        let mode_type = w.add(b, &a.plugin, &a.mode_type);
        let own_type = a.own_type.as_ref().map(|t| w.add(b, &a.plugin, t));
        let declares = w.add(b, &a.plugin, &a.declares);
        parts.push((b, Some((a.plugin, code, mode_type, own_type, declares))));
    }
    map.add_made(file, w.text, w.lines);
    let src = map.get(file).with_made();
    let mut diags = vec![];
    let mut used: BTreeMap<String, Import> = BTreeMap::new();
    let mut made = Made {
        stem: stem.to_string(),
        ..Made::default()
    };
    for (b, p) in parts {
        let Some((plugin, code, mode_type, own_type, declares)) = p else {
            made.blocks.insert(b.span.lo, None);
            continue;
        };
        let mut tokens = |(lo, hi): (usize, usize)| {
            let lexed = lex_part(file, &src[..hi], lo, opts);
            diags.extend(lexed.diagnostics);
            hide_modules(lexed.tokens, is_module, &mut used)
        };
        let declares = without_namespace(tokens(declares));
        let x = MadeCode {
            plugin,
            code: tokens(code),
            mode_type: tokens(mode_type),
            own_type: own_type.map(&mut tokens),
            names: declared(&declares),
            declares,
        };
        if let Some(n) = x.names.iter().find(|n| !n.starts_with('_')) {
            diags.push(Diagnostic::error(
                b.span,
                format!(
                    "the plugin `{}` declared the type `{}`; this compiler takes only declarations whose names start with `_` yet (section 14.8)",
                    x.plugin, n
                ),
            ));
            made.blocks.insert(b.span.lo, None);
            continue;
        }
        made.blocks.insert(b.span.lo, Some(x));
    }
    made.imports = used.into_values().collect();
    (made, diags)
}

struct Writer {
    /// Where the text starts in the file's numbering.
    base: usize,
    text: String,
    lines: Vec<MadeLine>,
}

impl Writer {
    /// Adds a piece of code; where it starts and ends. `#line N` gives the
    /// line of the block that the lines after it came from, and
    /// `#line N C` says that the next line is a copy of the block's text
    /// from line N, column C on.
    fn add(&mut self, b: &Block, plugin: &str, code: &str) -> (usize, usize) {
        let start = self.base + self.text.len();
        let mut from = line_of(b, 1);
        let mut copy = None;
        for line in code.split('\n') {
            let lo = self.base + self.text.len();
            if let Some((n, c)) = line_mark(line) {
                from = line_of(b, n);
                copy = c.and_then(|c| place_in(b, n, c));
                // The same length, so the places of the rest stay right.
                self.text.extend(std::iter::repeat_n(' ', line.len()));
            } else {
                self.text.push_str(line);
                let exact = copy.take();
                let (real_lo, real_hi) = match exact {
                    Some(at) => (at, (at + line.len() as u32).min(b.token.text_span.hi)),
                    None => from,
                };
                self.lines.push(MadeLine {
                    lo: lo as u32,
                    hi: (lo + line.len()) as u32,
                    real_lo,
                    real_hi,
                    exact: exact.is_some(),
                    plugin: plugin.to_string(),
                });
            }
            self.text.push('\n');
        }
        // Without the newline, so the end of the code is on its last line.
        (start, self.base + self.text.len() - 1)
    }
}

/// `#line N` or `#line N C`.
fn line_mark(line: &str) -> Option<(usize, Option<usize>)> {
    let mut words = line.trim().strip_prefix("#line ")?.split_whitespace();
    let n = words.next()?.parse().ok()?;
    let c = match words.next() {
        Some(w) => Some(w.parse().ok()?),
        None => None,
    };
    if words.next().is_some() {
        return None;
    }
    Some((n, c))
}

/// Where line `n` of the block, from 1, has its text; its last line when
/// there is no such line, and the whole block for an empty one.
fn line_of(b: &Block, n: usize) -> (u32, u32) {
    let text = &b.token.text;
    let mut at = 0;
    let mut found = (0, text.len());
    for (i, l) in text.split('\n').enumerate() {
        found = (at, at + l.len());
        if i + 1 == n {
            break;
        }
        at += l.len() + 1;
    }
    let line = &text[found.0..found.1];
    let lo = found.0 + (line.len() - line.trim_start().len());
    let hi = found.0 + line.trim_end().len();
    if lo >= hi {
        return (b.span.lo, b.span.hi);
    }
    let base = b.token.text_span.lo;
    (base + lo as u32, base + hi as u32)
}

/// Where column `c` of line `n` of the block is, both from 1; the end of
/// the line is a column too.
pub fn place_in(b: &Block, n: usize, c: usize) -> Option<u32> {
    let mut at = 0;
    for (i, l) in b.token.text.split('\n').enumerate() {
        if i + 1 == n {
            let col = c.checked_sub(1)?;
            let off = match l.char_indices().nth(col) {
                Some((o, _)) => o,
                None if l.chars().count() == col => l.len(),
                None => return None,
            };
            return Some(b.token.text_span.lo + (at + off) as u32);
        }
        at += l.len() + 1;
    }
    None
}

fn word(k: &TokenKind) -> Option<&str> {
    match k {
        TokenKind::Ident(s) => Some(s),
        TokenKind::Keyword(k) => Some(k.as_str()),
        _ => None,
    }
}

/// Writes every module that is named in full, as in `std.shell.quote`, as
/// its hidden name, and notes the import for it.
fn hide_modules(
    toks: Vec<Token>,
    is_module: &dyn Fn(&str) -> bool,
    used: &mut BTreeMap<String, Import>,
) -> Vec<Token> {
    let dot = |t: Option<&Token>| t.is_some_and(|t| t.kind == TokenKind::Punct(Punct::Dot));
    let mut out: Vec<Token> = vec![];
    let mut i = 0;
    while i < toks.len() {
        if !matches!(toks[i].kind, TokenKind::Ident(_)) || dot(out.last()) {
            out.push(toks[i].clone());
            i += 1;
            continue;
        }
        // The longest part that is a module with something after it. One
        // without a dot may just as well be a variable.
        let mut path = word(&toks[i].kind).unwrap_or("").to_string();
        let mut best = None;
        let mut j = i;
        while dot(toks.get(j + 1)) {
            let Some(w) = toks.get(j + 2).and_then(|t| word(&t.kind)) else {
                break;
            };
            if j > i && is_module(&path) {
                best = Some((j, path.clone()));
            }
            path.push('.');
            path.push_str(w);
            j += 2;
        }
        let Some((last, module)) = best else {
            out.push(toks[i].clone());
            i += 1;
            continue;
        };
        let span = toks[i].span.to(toks[last].span);
        let name = hidden_name(&module);
        used.entry(module.clone()).or_insert_with(|| Import {
            path: QualName {
                parts: module
                    .split('.')
                    .map(|p| Ident {
                        name: p.to_string(),
                        span,
                    })
                    .collect(),
                span,
            },
            names: None,
            alias: Some(Ident {
                name: name.clone(),
                span,
            }),
            span,
        });
        out.push(Token {
            kind: TokenKind::Ident(name),
            span,
            doc: toks[i].doc.clone(),
        });
        i = last + 1;
    }
    out
}

/// The declarations without a `namespace` line before them: names that
/// start with `_` go into the namespace of the block's file.
fn without_namespace(toks: Vec<Token>) -> Vec<Token> {
    if toks[0].kind != TokenKind::Keyword(Kw::Namespace) {
        return toks;
    }
    let end = toks
        .iter()
        .position(|t| t.kind == TokenKind::Punct(Punct::Semi));
    match end {
        Some(i) => toks[i + 1..].to_vec(),
        None => toks,
    }
}

/// The names of the types that the tokens declare.
fn declared(toks: &[Token]) -> Vec<String> {
    let mut out = vec![];
    let mut depth = 0;
    for w in toks.windows(2) {
        match (&w[0].kind, &w[1].kind) {
            (TokenKind::Punct(Punct::LBrace), _) => depth += 1,
            (TokenKind::Punct(Punct::RBrace), _) => depth -= 1,
            (
                TokenKind::Keyword(Kw::Class | Kw::Record | Kw::Resource | Kw::Enum | Kw::Interface),
                TokenKind::Ident(n),
            ) if depth == 0 => out.push(n.clone()),
            _ => {}
        }
    }
    out
}

/// Gives the names in `names` the one the compiler chose: `_` becomes
/// `base`, and `_part` becomes `base_part`.
pub(crate) fn name_types(toks: &[Token], names: &[String], base: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(toks.len());
    for t in toks {
        let mut t = t.clone();
        let after_dot = out
            .last()
            .is_some_and(|p: &Token| p.kind == TokenKind::Punct(Punct::Dot));
        let change = |n: &mut String| {
            if names.contains(n) {
                *n = match n.as_str() {
                    "_" => base.to_string(),
                    _ => format!("{}{}", base, n),
                };
            }
        };
        match &mut t.kind {
            TokenKind::Ident(n) if !after_dot => change(n),
            TokenKind::Str(parts) => {
                for p in parts {
                    if let StrPart::Interp(path) = p {
                        if let Some(first) = path.first_mut() {
                            change(&mut first.0);
                        }
                    }
                }
            }
            _ => {}
        }
        out.push(t);
    }
    out
}
