//! A hand-written recursive-descent parser for the grammar in section 16.
//!
//! The parser never stops at the first error: it records a diagnostic, skips to
//! the next `;` or `}` and goes on, so an editor gets a tree for broken code.

mod expr;
mod item;
mod stmt;
mod types;

use crate::ast::*;
use crate::diag::Diagnostic;
use crate::lexer::{lex, LexOptions};
use crate::made::{Block as DslBlock, Made, MadeCode};
use crate::span::{FileId, Span};
use crate::token::*;

pub struct Parsed {
    pub file: File,
    pub diagnostics: Vec<Diagnostic>,
    /// Every comment, in source order (see [`crate::lexer::Lexed::comments`]).
    pub comments: Vec<Span>,
    /// The DSL blocks in value position that need a plugin, in source order.
    pub blocks: Vec<DslBlock>,
}

/// Lexes and parses one source file.
pub fn parse_file(file: FileId, src: &str, opts: LexOptions) -> Parsed {
    parse_made(file, src, opts, Made::default())
}

/// Lexes and parses one source file with the code of its DSL blocks in
/// their places.
pub fn parse_made(file: FileId, src: &str, opts: LexOptions, made: Made) -> Parsed {
    let lexed = lex(file, src, opts);
    let comments = lexed.comments;
    let mut p = Parser::new(file, lexed.tokens);
    for i in &made.imports {
        if let Some(a) = &i.alias {
            p.module_aliases.insert(a.name.clone());
        }
    }
    let imports = made.imports.clone();
    p.made = made;
    let mut f = p.file();
    f.imports.extend(imports);
    f.items.extend(p.declared.into_iter().flat_map(|(_, items)| items));
    f.made = p.made_blocks;
    f.failed = p.failed;
    let mut diagnostics = lexed.diagnostics;
    diagnostics.extend(p.diags);
    diagnostics.sort_by_key(|d| (d.span.lo, d.span.hi));
    Parsed {
        file: f,
        diagnostics,
        comments,
        blocks: p.blocks,
    }
}

/// How deep blocks, parentheses, types and the like may nest. Every later
/// step walks the tree with recursion, so the parser keeps its height down.
pub const MAX_NEST: u32 = 1000;

/// How many operators, calls and member accesses may follow one another on
/// the longest path of one expression, as in `a + b + c`: each makes the
/// tree one level higher.
pub const MAX_CHAIN: u32 = 5000;

/// The error has already been reported when this is `Err`.
pub(crate) type PResult<T> = Result<T, ()>;

pub(crate) struct Parser {
    #[allow(dead_code)]
    file: FileId,
    toks: Vec<Token>,
    pos: usize,
    diags: Vec<Diagnostic>,
    /// Tokens changed by [`Parser::eat_gt`], so speculation can undo them.
    undo: Vec<(usize, Token)>,
    /// Depth of speculative parses; errors are still recorded and dropped on rewind.
    speculating: u32,
    /// Names of modules this file imports whole (`import a.b;` makes `b`):
    /// `b.x` parses as the one name `b.x` (section 15.1).
    module_aliases: std::collections::HashSet<String>,
    /// How many nested constructs are being parsed (at most [`MAX_NEST`]).
    nest: u32,
    /// The longest chain in the expression being parsed (at most
    /// [`MAX_CHAIN`]).
    chain: u32,
    /// The file went over one of the limits: the rest is not read, and the
    /// errors that would follow from that are left out.
    gave_up: bool,
    /// The position just after an `if` that gives a value: nothing goes on
    /// from its `}`, so no operator is read there and no `;` is needed.
    branch_end: usize,
    /// For each block being parsed, the innermost last, whether the `;`
    /// after its last statement may be left out (section 6.6).
    lax: Vec<bool>,
    /// The DSL blocks met so far.
    blocks: Vec<DslBlock>,
    /// The code for the blocks, and what was read from it.
    made: Made,
    made_blocks: Vec<MadeBlock>,
    failed: Vec<Span>,
    /// The declarations for the block that starts at the number.
    declared: Vec<(u32, Vec<Item>)>,
    /// The name each block gave its types, by where it starts.
    block_names: Vec<(u32, String)>,
    /// Where the parser is, for those names: in which class, function and
    /// initializer or assignment.
    in_class: Option<String>,
    in_fn: Option<String>,
    in_var: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct Snapshot {
    pos: usize,
    diags: usize,
    undo: usize,
}

impl Parser {
    pub(crate) fn new(file: FileId, toks: Vec<Token>) -> Parser {
        Parser {
            file,
            toks,
            pos: 0,
            diags: vec![],
            undo: vec![],
            speculating: 0,
            module_aliases: Default::default(),
            nest: 0,
            chain: 0,
            gave_up: false,
            branch_end: usize::MAX,
            lax: vec![],
            blocks: vec![],
            made: Made::default(),
            made_blocks: vec![],
            failed: vec![],
            declared: vec![],
            block_names: vec![],
            in_class: None,
            in_fn: None,
            in_var: None,
        }
    }

    // ------------------------------------------------------------ plugins

    /// A DSL block in value position that a plugin handles: its code, when
    /// there is an answer for it.
    pub(crate) fn plugin_block(&mut self, d: Box<DslToken>, span: Span) -> ExprKind {
        // The same block comes by twice when the parser looks again.
        if self.blocks.iter().all(|b| b.span != span) {
            self.blocks.push(DslBlock {
                token: d.clone(),
                span,
            });
        }
        let value = match self.made.blocks.get(&span.lo) {
            None => return ExprKind::Dsl(d),
            Some(None) => Err(()),
            Some(Some(m)) => {
                let m = m.clone();
                self.made_value(m, span)
            }
        };
        match value {
            Ok(e) => ExprKind::Paren(Box::new(e)),
            Err(()) => {
                if !self.failed.contains(&span) {
                    self.failed.push(span);
                }
                ExprKind::Dsl(d)
            }
        }
    }

    fn made_value(&mut self, m: MadeCode, span: Span) -> PResult<Expr> {
        let base = self.block_name(span.lo);
        let named = |t: &[Token]| crate::made::name_types(t, &m.names, &base);
        if !m.names.is_empty() && self.declared.iter().all(|(lo, _)| *lo != span.lo) {
            let items = self.inside(named(&m.declares), |p| {
                let mut out = vec![];
                while !p.at_eof() {
                    out.push(p.item()?);
                }
                Ok(out)
            })?;
            self.declared.push((span.lo, items));
        }
        let code = self.inside(named(&m.code), |p| p.expr())?;
        let mode_type = self.inside(named(&m.mode_type), |p| p.ty())?;
        let own_type = match &m.own_type {
            Some(t) => Some(self.inside(named(t), |p| p.ty())?),
            None => None,
        };
        if self.made_blocks.iter().all(|b| b.span != span) {
            self.made_blocks.push(MadeBlock {
                span,
                plugin: m.plugin,
                mode_type,
                own_type,
            });
        }
        Ok(code)
    }

    /// Reads other tokens, all of them, and then goes on with its own.
    fn inside<T>(
        &mut self,
        toks: Vec<Token>,
        f: impl FnOnce(&mut Parser) -> PResult<T>,
    ) -> PResult<T> {
        let toks = std::mem::replace(&mut self.toks, toks);
        let pos = std::mem::replace(&mut self.pos, 0);
        let branch_end = std::mem::replace(&mut self.branch_end, usize::MAX);
        let place = (self.in_class.take(), self.in_fn.take(), self.in_var.take());
        let undo = self.undo.len();
        let mut out = f(self);
        if out.is_ok() && !self.at_eof() {
            self.error_expected("the end of the code");
            out = Err(());
        }
        self.toks = toks;
        self.pos = pos;
        self.branch_end = branch_end;
        (self.in_class, self.in_fn, self.in_var) = place;
        self.undo.truncate(undo);
        out
    }

    /// The name for the types of the block that starts at `lo` (section
    /// 14.8): the file, the function and the variable it is for.
    fn block_name(&mut self, lo: u32) -> String {
        if let Some((_, n)) = self.block_names.iter().find(|(b, _)| *b == lo) {
            return n.clone();
        }
        let mut parts = vec![self.made.stem.clone()];
        parts.extend(self.in_class.clone());
        parts.extend(self.in_fn.clone());
        parts.push(self.in_var.clone().unwrap_or_else(|| "block".into()));
        let plain: String = parts
            .join("_")
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let mut name = plain.clone();
        let mut n = 1;
        while self.block_names.iter().any(|(_, x)| *x == name) {
            n += 1;
            name = format!("{}_{}", plain, n);
        }
        self.block_names.push((lo, name.clone()));
        name
    }

    /// Runs `f` for the initializer or the new value of `name`; without a
    /// name for an argument or a body.
    pub(crate) fn for_var<T>(
        &mut self,
        name: Option<String>,
        f: impl FnOnce(&mut Parser) -> T,
    ) -> T {
        let old = std::mem::replace(&mut self.in_var, name);
        let out = f(self);
        self.in_var = old;
        out
    }

    /// Runs `f` for the body of the function `name`.
    pub(crate) fn for_fn<T>(&mut self, name: &str, f: impl FnOnce(&mut Parser) -> T) -> T {
        let old = self.in_fn.replace(name.to_string());
        let out = f(self);
        self.in_fn = old;
        out
    }

    // ------------------------------------------------------------ tokens

    pub(crate) fn tok(&self) -> &Token {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }

    pub(crate) fn peek(&self) -> &TokenKind {
        &self.tok().kind
    }

    /// The token an operator could be: none right after the `}` of an `if`
    /// that gives a value.
    pub(crate) fn peek_op(&self) -> &TokenKind {
        if self.pos == self.branch_end && !self.goes_on() {
            return &TokenKind::Eof;
        }
        self.peek()
    }

    /// An operator that goes on with the `if` whose `}` is just before it
    /// (section 6.6): one that nothing else starts with. The `;` after such
    /// an `if` may be left out, so `(`, `[`, `+`, `-`, `++` and `--` may
    /// start the next statement or arm, and `?` and `??` the type of the
    /// next arm.
    pub(crate) fn goes_on(&self) -> bool {
        matches!(
            self.peek(),
            TokenKind::Punct(
                Punct::Dot
                    | Punct::OrOr
                    | Punct::AndAnd
                    | Punct::EqEq
                    | Punct::NotEq
                    | Punct::Spaceship
                    | Punct::Lt
                    | Punct::Le
                    | Punct::Gt
                    | Punct::Ge
                    | Punct::Pipe
                    | Punct::Caret
                    | Punct::Amp
                    | Punct::Shl
                    | Punct::Shr
                    | Punct::Star
                    | Punct::Slash
                    | Punct::Percent
                    | Punct::StarStar
            ) | TokenKind::Keyword(Kw::Is | Kw::With)
        )
    }

    pub(crate) fn at_op(&self, p: Punct) -> bool {
        matches!(self.peek_op(), TokenKind::Punct(q) if *q == p)
    }

    pub(crate) fn peek_at(&self, n: usize) -> &TokenKind {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].kind
    }

    pub(crate) fn span(&self) -> Span {
        self.tok().span
    }

    /// The span of the token before the current one.
    pub(crate) fn prev_span(&self) -> Span {
        if self.pos == 0 {
            self.span()
        } else {
            self.toks[self.pos - 1].span
        }
    }

    /// Span from `lo` to the end of the previous token.
    pub(crate) fn since(&self, lo: Span) -> Span {
        let end = self.prev_span();
        if end.hi < lo.lo {
            lo
        } else {
            lo.to(end)
        }
    }

    pub(crate) fn bump(&mut self) -> Token {
        let t = self.tok().clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    pub(crate) fn at_eof(&self) -> bool {
        matches!(self.peek(), TokenKind::Eof)
    }

    pub(crate) fn at(&self, p: Punct) -> bool {
        matches!(self.peek(), TokenKind::Punct(q) if *q == p)
    }

    pub(crate) fn at_n(&self, n: usize, p: Punct) -> bool {
        matches!(self.peek_at(n), TokenKind::Punct(q) if *q == p)
    }

    pub(crate) fn eat(&mut self, p: Punct) -> bool {
        if self.at(p) {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(crate) fn expect(&mut self, p: Punct) -> PResult<Span> {
        if self.at(p) {
            Ok(self.bump().span)
        } else {
            self.error_expected(&format!("`{}`", p.as_str()));
            Err(())
        }
    }

    pub(crate) fn at_kw(&self, k: Kw) -> bool {
        matches!(self.peek(), TokenKind::Keyword(x) if *x == k)
    }

    pub(crate) fn at_kw_n(&self, n: usize, k: Kw) -> bool {
        matches!(self.peek_at(n), TokenKind::Keyword(x) if *x == k)
    }

    pub(crate) fn eat_kw(&mut self, k: Kw) -> bool {
        if self.at_kw(k) {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(crate) fn expect_kw(&mut self, k: Kw) -> PResult<Span> {
        if self.at_kw(k) {
            Ok(self.bump().span)
        } else {
            self.error_expected(&format!("`{}`", k.as_str()));
            Err(())
        }
    }

    /// A contextual keyword: a plain name with a special meaning in one place.
    pub(crate) fn at_word(&self, w: &str) -> bool {
        matches!(self.peek(), TokenKind::Ident(s) if s == w)
    }

    /// At `as` followed by a name, maybe qualified, and `(`: the record
    /// of `try e as R(fields)` (section 8.3).
    pub(crate) fn as_record_follows(&self) -> bool {
        let mut n = 1;
        loop {
            if !matches!(self.peek_at(n), TokenKind::Ident(_)) {
                return false;
            }
            n += 1;
            if self.at_n(n, Punct::Dot) {
                n += 1;
                continue;
            }
            return self.at_n(n, Punct::LParen);
        }
    }

    pub(crate) fn at_ident(&self) -> bool {
        matches!(self.peek(), TokenKind::Ident(_))
    }

    pub(crate) fn at_elided(&self) -> bool {
        matches!(self.peek(), TokenKind::Elided)
    }

    pub(crate) fn ident(&mut self) -> PResult<Ident> {
        match self.peek().clone() {
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                Ok(Ident { name, span })
            }
            TokenKind::Keyword(k) => {
                self.error_here(format!(
                    "`{}` is a reserved keyword and cannot be used as a name",
                    k.as_str()
                ));
                Err(())
            }
            _ => {
                self.error_expected("a name");
                Err(())
            }
        }
    }

    /// A name after `.`: keywords are allowed there, as in `info.type`.
    pub(crate) fn member_name(&mut self) -> PResult<Ident> {
        match self.peek().clone() {
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                Ok(Ident { name, span })
            }
            TokenKind::Keyword(k) => {
                let span = self.bump().span;
                Ok(Ident {
                    name: k.as_str().to_string(),
                    span,
                })
            }
            _ => {
                self.error_expected("a member name");
                Err(())
            }
        }
    }

    /// `a.b.c`. Later parts may be keywords, as in `std.test`.
    pub(crate) fn qualified(&mut self) -> PResult<QualName> {
        let first = self.ident()?;
        self.qualified_rest(first)
    }

    pub(crate) fn qualified_rest(&mut self, first: Ident) -> PResult<QualName> {
        let lo = first.span;
        let mut parts = vec![first];
        while self.at(Punct::Dot)
            && matches!(self.peek_at(1), TokenKind::Ident(_) | TokenKind::Keyword(_))
        {
            self.bump();
            parts.push(self.member_name()?);
        }
        Ok(QualName {
            span: self.since(lo),
            parts,
        })
    }

    /// Takes one `>` in a type argument list, splitting `>>`, `>=` and `>>=`.
    pub(crate) fn eat_gt(&mut self) -> bool {
        let rest = match self.peek() {
            TokenKind::Punct(Punct::Gt) => {
                self.bump();
                return true;
            }
            TokenKind::Punct(Punct::Shr) => Punct::Gt,
            TokenKind::Punct(Punct::Ge) => Punct::Eq,
            TokenKind::Punct(Punct::ShrEq) => Punct::Ge,
            _ => return false,
        };
        let idx = self.pos;
        let old = self.toks[idx].clone();
        self.undo.push((idx, old.clone()));
        self.toks[idx] = Token {
            kind: TokenKind::Punct(rest),
            span: Span {
                lo: old.span.lo + 1,
                ..old.span
            },
            doc: None,
        };
        true
    }

    // ------------------------------------------------------------ speculation

    pub(crate) fn snapshot(&mut self) -> Snapshot {
        self.speculating += 1;
        Snapshot {
            pos: self.pos,
            diags: self.diags.len(),
            undo: self.undo.len(),
        }
    }

    pub(crate) fn rewind(&mut self, s: Snapshot) {
        self.speculating -= 1;
        self.pos = s.pos;
        self.gave_up = false;
        self.diags.truncate(s.diags);
        while self.undo.len() > s.undo {
            let (i, t) = self.undo.pop().unwrap();
            self.toks[i] = t;
        }
    }

    pub(crate) fn commit(&mut self, _s: Snapshot) {
        self.speculating -= 1;
    }

    /// Runs `f`; keeps its work only if it succeeds without new errors.
    pub(crate) fn attempt<T>(&mut self, f: impl FnOnce(&mut Parser) -> PResult<T>) -> Option<T> {
        let s = self.snapshot();
        match f(self) {
            Ok(v) if self.diags.len() == s.diags => {
                self.commit(s);
                Some(v)
            }
            _ => {
                self.rewind(s);
                None
            }
        }
    }

    // ------------------------------------------------------------ depth

    /// Runs `f` one level deeper.
    pub(crate) fn nested<T>(
        &mut self,
        f: impl FnOnce(&mut Parser) -> PResult<T>,
    ) -> PResult<T> {
        if self.nest >= MAX_NEST {
            return self.give_up(format!(
                "this is nested more than {} levels deep; split it into smaller parts",
                MAX_NEST
            ));
        }
        self.nest += 1;
        let r = f(self);
        self.nest -= 1;
        r
    }

    /// Runs `f`, which parses a part of an expression, counting its chain on
    /// its own; the longer of the two counts afterwards.
    pub(crate) fn operand<T>(
        &mut self,
        f: impl FnOnce(&mut Parser) -> PResult<T>,
    ) -> PResult<T> {
        let before = std::mem::take(&mut self.chain);
        let r = f(self);
        self.chain = self.chain.max(before);
        r
    }

    /// Counts one more link of a chain such as `a + b + c` or `a.b().c()`.
    pub(crate) fn link(&mut self) -> PResult<()> {
        self.chain += 1;
        if self.chain > MAX_CHAIN {
            return self.give_up(format!(
                "this expression chains more than {} operators or calls; split it into smaller parts",
                MAX_CHAIN
            ));
        }
        Ok(())
    }

    /// Reports `msg` and skips the rest of the file.
    fn give_up<T>(&mut self, msg: String) -> PResult<T> {
        self.error_here(msg);
        self.gave_up = true;
        self.pos = self.toks.len() - 1;
        Err(())
    }

    // ------------------------------------------------------------ errors

    pub(crate) fn error_at(&mut self, span: Span, msg: impl Into<String>) {
        if self.gave_up {
            return;
        }
        // One error per position: a second one there is nearly always a
        // consequence of the first.
        if self.diags.last().map_or(false, |d| d.span.lo == span.lo) {
            return;
        }
        self.diags.push(Diagnostic::error(span, msg));
    }

    /// Expects the `;` that ends a statement. When it is missing, the error
    /// points just after the previous token and parsing goes on as if it
    /// were there, so the statement itself is kept. After an `if` that gives
    /// a value, and before the `}` of an arm, it may be left out.
    pub(crate) fn expect_semi(&mut self) -> PResult<Span> {
        if self.at(Punct::Semi) {
            return Ok(self.bump().span);
        }
        let prev = self.prev_span();
        if self.pos == self.branch_end
            || (self.at(Punct::RBrace) && self.lax.last() == Some(&true))
        {
            return Ok(prev);
        }
        let found = self.tok().kind.to_string();
        let at = Span {
            file: prev.file,
            lo: prev.hi,
            hi: prev.hi,
        };
        self.error_at(at, format!("expected `;`, found {}", found));
        Ok(at)
    }

    pub(crate) fn error_here(&mut self, msg: impl Into<String>) {
        let span = self.span();
        self.error_at(span, msg);
    }

    pub(crate) fn error_expected(&mut self, what: &str) {
        let found = self.peek().to_string();
        self.error_here(format!("expected {}, found {}", what, found));
    }

    /// Skips to the end of the current statement: past the next `;` at this
    /// nesting depth, or up to (not past) a closing `}`.
    pub(crate) fn recover_stmt(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                TokenKind::Eof => return,
                TokenKind::Punct(Punct::LBrace) => depth += 1,
                TokenKind::Punct(Punct::RBrace) => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                    if depth == 0 {
                        self.bump();
                        // A `}` that closes a block we skipped ends a statement
                        // unless an `else`, `;` or `)` follows it.
                        if !self.at(Punct::Semi)
                            && !self.at(Punct::RParen)
                            && !self.at_kw(Kw::Else)
                            && !self.at_kw(Kw::Elseif)
                            && !self.at_kw(Kw::While)
                        {
                            return;
                        }
                        continue;
                    }
                }
                TokenKind::Punct(Punct::Semi) if depth == 0 => {
                    self.bump();
                    return;
                }
                _ => {}
            }
            self.bump();
        }
    }

    // ------------------------------------------------------------ lists

    /// `open item {, item} [,] close`, with a trailing comma allowed.
    pub(crate) fn comma_list<T>(
        &mut self,
        open: Punct,
        close: Punct,
        mut item: impl FnMut(&mut Parser) -> PResult<T>,
    ) -> PResult<Vec<T>> {
        self.expect(open)?;
        let mut out = vec![];
        while !self.at(close) && !self.at_eof() {
            if self.at_elided() {
                self.bump();
            } else {
                out.push(item(self)?);
            }
            if !self.eat(Punct::Comma) {
                break;
            }
        }
        self.expect(close)?;
        Ok(out)
    }

    // ------------------------------------------------------------ file

    pub(crate) fn file(&mut self) -> File {
        let mut f = File::default();
        if self.at_kw(Kw::Namespace) {
            let lo = self.bump().span;
            match self.qualified() {
                Ok(q) => f.namespace = Some(q),
                Err(()) => {}
            }
            if self.expect(Punct::Semi).is_err() {
                self.recover_stmt();
            }
            let _ = lo;
        }
        if self.at_kw(Kw::Unsafe) && self.at_n(1, Punct::Semi) {
            let sp = self.bump().span;
            self.bump();
            f.unsafe_mod = Some(sp);
        }
        while self.at_kw(Kw::Import) {
            match self.import() {
                Ok(i) => {
                    if i.names.is_none() {
                        let alias = i.alias.as_ref().unwrap_or(i.path.parts.last().unwrap());
                        self.module_aliases.insert(alias.name.clone());
                    }
                    f.imports.push(i)
                }
                Err(()) => self.recover_stmt(),
            }
        }
        while !self.at_eof() {
            if self.at_kw(Kw::Import) {
                self.error_here("imports come before all other declarations in a file");
                if self.import().is_err() {
                    self.recover_stmt();
                }
                continue;
            }
            if self.at_kw(Kw::Unsafe) && self.at_n(1, Punct::Semi) {
                self.error_here("`unsafe;` comes before the imports, after any `namespace`");
                self.bump();
                self.bump();
                continue;
            }
            if self.at_kw(Kw::Namespace) {
                self.error_here("`namespace` must be the first line of a file");
                self.recover_stmt();
                continue;
            }
            let before = self.pos;
            match self.item() {
                Ok(i) => f.items.push(i),
                Err(()) => self.recover_item(),
            }
            if self.pos == before {
                // Never loop without progress: a stray `}` and the like.
                self.error_expected("a declaration or statement");
                self.bump();
            }
        }
        f
    }

    fn recover_item(&mut self) {
        self.recover_stmt();
        if self.at(Punct::RBrace) {
            self.error_here("unexpected `}`");
            self.bump();
        }
    }

    fn import(&mut self) -> PResult<Import> {
        let lo = self.expect_kw(Kw::Import)?;
        let first = self.ident()?;
        let mut parts = vec![first];
        let mut names = None;
        while self.eat(Punct::Dot) {
            if self.at(Punct::LBrace) {
                let list = self.comma_list(Punct::LBrace, Punct::RBrace, |p| {
                    let name = p.ident()?;
                    let alias = if p.eat_kw(Kw::As) {
                        Some(p.ident()?)
                    } else {
                        None
                    };
                    Ok(ImportName { name, alias })
                })?;
                names = Some(list);
                break;
            }
            parts.push(self.member_name()?);
        }
        let span = parts[0].span.to(parts.last().unwrap().span);
        let path = QualName { parts, span };
        let alias = if self.eat_kw(Kw::As) {
            Some(self.ident()?)
        } else {
            None
        };
        self.expect_semi()?;
        Ok(Import {
            path,
            names,
            alias,
            span: self.since(lo),
        })
    }
}
