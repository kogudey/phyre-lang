//! Expressions (section 5 and section 16, "Expressions").

use super::{PResult, Parser};
use crate::ast::*;
use crate::token::*;

fn mk(kind: ExprKind, span: crate::span::Span) -> Expr {
    Expr { kind, span }
}

/// The three forms of `if` with arms.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Branch {
    /// `if { cond: … }`
    Guards,
    /// `if (x ==) { value: … }`
    Values,
    /// `if (x is) { type: … }`
    Types,
}

impl Parser {
    pub(crate) fn expr(&mut self) -> PResult<Expr> {
        self.nested(|p| p.operand(|p| p.ternary()))
    }

    fn ternary(&mut self) -> PResult<Expr> {
        let cond = self.coalesce()?;
        if !self.at_op(Punct::Question) {
            return Ok(cond);
        }
        self.bump();
        let then = self.expr()?;
        self.expect(Punct::Colon)?;
        let otherwise = self.expr()?;
        let span = cond.span.to(otherwise.span);
        Ok(mk(
            ExprKind::Ternary {
                cond: Box::new(cond),
                then: Box::new(then),
                otherwise: Box::new(otherwise),
            },
            span,
        ))
    }

    fn coalesce(&mut self) -> PResult<Expr> {
        let lhs = self.binary_left(0)?;
        if !self.at_op(Punct::QuestionQuestion) {
            return Ok(lhs);
        }
        self.bump();
        let rhs = self.nested(|p| p.coalesce())?; // right-associative
        let span = lhs.span.to(rhs.span);
        Ok(mk(
            ExprKind::Binary {
                op: BinaryOp::Coalesce,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
            span,
        ))
    }

    /// Left-associative and non-associative levels, loosest first:
    /// `||`, `&&`, equality, relational, `|`, `^`, `&`, shifts, `+ -`, `* / %`.
    fn binary_left(&mut self, level: usize) -> PResult<Expr> {
        const LEVELS: usize = 10;
        if level == LEVELS {
            return self.unary();
        }
        let mut lhs = self.binary_left(level + 1)?;
        loop {
            // Relational: `is` takes a type on its right.
            if level == 3 && self.at_is_test() {
                self.bump();
                self.link()?;
                let ty = self.ty()?;
                let span = lhs.span.to(ty.span);
                lhs = mk(
                    ExprKind::Is {
                        expr: Box::new(lhs),
                        ty,
                    },
                    span,
                );
                if self.chained(level) {
                    continue;
                }
                return Ok(lhs);
            }
            if level == 2 && self.at_branch_end(Punct::EqEq) {
                return Ok(lhs);
            }
            let op = match (level, self.peek_op()) {
                (0, TokenKind::Punct(Punct::OrOr)) => BinaryOp::Or,
                (1, TokenKind::Punct(Punct::AndAnd)) => BinaryOp::And,
                (2, TokenKind::Punct(Punct::EqEq)) => BinaryOp::Eq,
                (2, TokenKind::Punct(Punct::NotEq)) => BinaryOp::Ne,
                (2, TokenKind::Punct(Punct::Spaceship)) => BinaryOp::Cmp,
                (3, TokenKind::Punct(Punct::Lt)) => BinaryOp::Lt,
                (3, TokenKind::Punct(Punct::Le)) => BinaryOp::Le,
                (3, TokenKind::Punct(Punct::Gt)) => BinaryOp::Gt,
                (3, TokenKind::Punct(Punct::Ge)) => BinaryOp::Ge,
                (4, TokenKind::Punct(Punct::Pipe)) => BinaryOp::BitOr,
                (5, TokenKind::Punct(Punct::Caret)) => BinaryOp::BitXor,
                (6, TokenKind::Punct(Punct::Amp)) => BinaryOp::BitAnd,
                (7, TokenKind::Punct(Punct::Shl)) => BinaryOp::Shl,
                (7, TokenKind::Punct(Punct::Shr)) => BinaryOp::Shr,
                (8, TokenKind::Punct(Punct::Plus)) => BinaryOp::Add,
                (8, TokenKind::Punct(Punct::Minus)) => BinaryOp::Sub,
                (9, TokenKind::Punct(Punct::Star)) => BinaryOp::Mul,
                (9, TokenKind::Punct(Punct::Slash)) => BinaryOp::Div,
                (9, TokenKind::Punct(Punct::Percent)) => BinaryOp::Rem,
                _ => return Ok(lhs),
            };
            self.bump();
            self.link()?;
            let rhs = self.operand(|p| p.binary_left(level + 1))?;
            let span = lhs.span.to(rhs.span);
            lhs = mk(
                ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            );
            if (level == 2 || level == 3) && !self.chained(level) {
                return Ok(lhs);
            }
        }
    }

    /// Comparisons do not chain: `a < b < c` is a compile error (section 5.1).
    /// The error is reported and parsing goes on as if they were left-associative.
    fn chained(&mut self, level: usize) -> bool {
        if self.at_branch_end(Punct::EqEq) || (self.at_kw(Kw::Is) && !self.at_is_test()) {
            return false;
        }
        let chained = match (level, self.peek_op()) {
            (2, TokenKind::Punct(Punct::EqEq | Punct::NotEq | Punct::Spaceship)) => true,
            (3, TokenKind::Punct(Punct::Lt | Punct::Le | Punct::Gt | Punct::Ge)) => true,
            (3, TokenKind::Keyword(Kw::Is)) => true,
            _ => false,
        };
        if chained {
            self.error_here(
                "comparisons cannot be chained; join them with `&&` or add parentheses",
            );
        }
        chained
    }

    pub(crate) fn unary(&mut self) -> PResult<Expr> {
        let lo = self.span();
        let op = match self.peek() {
            TokenKind::Punct(Punct::Bang) => Some(UnaryOp::Not),
            TokenKind::Punct(Punct::Tilde) => Some(UnaryOp::BitNot),
            TokenKind::Punct(Punct::Minus) => Some(UnaryOp::Neg),
            TokenKind::Punct(Punct::Plus) => Some(UnaryOp::Plus),
            TokenKind::Punct(Punct::PlusPlus) => Some(UnaryOp::PreInc),
            TokenKind::Punct(Punct::MinusMinus) => Some(UnaryOp::PreDec),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            let e = self.nested(|p| p.unary())?;
            return Ok(mk(
                ExprKind::Unary {
                    op,
                    expr: Box::new(e),
                },
                self.since(lo),
            ));
        }
        if self.eat_kw(Kw::Try) {
            let e = self.nested(|p| p.unary())?;
            // `wrap` is a keyword only here; `as` starts a record only
            // when a name and `(` follow, so `foreach (try f() as x)`
            // keeps its meaning (section 8.3).
            let tail = if self.at_word("wrap") {
                self.bump();
                Some(Box::new(TryTail::Wrap(self.nested(|p| p.unary())?)))
            } else if self.at_kw(Kw::As) && self.as_record_follows() {
                self.bump();
                Some(Box::new(TryTail::As(self.nested(|p| p.unary())?)))
            } else {
                None
            };
            if tail.is_some() && (self.at_word("wrap") || self.at_kw(Kw::As) && self.as_record_follows()) {
                self.error_here("a `try` takes `wrap` or `as`, not both, since `as` already gives a message (section 8.3)");
                return Err(());
            }
            return Ok(mk(ExprKind::Try(Box::new(e), tail), self.since(lo)));
        }
        if self.eat_kw(Kw::Move) {
            let e = self.nested(|p| p.unary())?;
            return Ok(mk(ExprKind::Move(Box::new(e)), self.since(lo)));
        }
        if self.eat_kw(Kw::Wait) {
            let e = self.nested(|p| p.unary())?;
            return Ok(mk(ExprKind::Wait(Box::new(e)), self.since(lo)));
        }
        if self.eat_kw(Kw::Spawn) {
            if self.at(Punct::LBrace) {
                let body = self.block()?;
                let captures = if self.eat_kw(Kw::Using) {
                    self.captures()?
                } else {
                    vec![]
                };
                return Ok(mk(ExprKind::SpawnBlock { body, captures }, self.since(lo)));
            }
            let e = self.postfix()?;
            return Ok(mk(ExprKind::Spawn(Box::new(e)), self.since(lo)));
        }
        self.power()
    }

    fn power(&mut self) -> PResult<Expr> {
        let base = self.postfix()?;
        if !self.at_op(Punct::StarStar) {
            return Ok(base);
        }
        self.bump();
        let exp = self.nested(|p| p.unary())?; // right-associative, and `2 ** -1` parses
        let span = base.span.to(exp.span);
        Ok(mk(
            ExprKind::Binary {
                op: BinaryOp::Pow,
                lhs: Box::new(base),
                rhs: Box::new(exp),
            },
            span,
        ))
    }

    /// A slice's bound: an expression, `^` first to count from the end.
    fn bound(&mut self) -> PResult<Bound> {
        let from_end = self.eat(Punct::Caret);
        let expr = self.expr()?;
        Ok(Bound { from_end, expr })
    }

    pub(crate) fn postfix(&mut self) -> PResult<Expr> {
        let lo = self.span();
        let mut e = self.primary()?;
        let mut at = self.pos;
        // The object of the `?.` chain being read: after it, `e` is the
        // chain with `ChainHole` in its place (section 5.8).
        let mut chain: Option<Expr> = None;
        loop {
            // Each round that took something put one more node on top.
            if self.pos != at {
                self.link()?;
                at = self.pos;
            }
            match self.peek_op() {
                TokenKind::Punct(Punct::QuestionDot) => {
                    let q = self.bump().span;
                    let name = self.member_name()?;
                    let object = match chain.take() {
                        None => e,
                        Some(o) => mk(
                            ExprKind::OptChain {
                                object: Box::new(o),
                                rest: Box::new(e),
                            },
                            self.since(lo),
                        ),
                    };
                    chain = Some(object);
                    e = mk(
                        ExprKind::Member {
                            object: Box::new(mk(ExprKind::ChainHole, q)),
                            name,
                        },
                        self.since(lo),
                    );
                }
                TokenKind::Punct(Punct::Dot) => {
                    self.bump();
                    let name = self.member_name()?;
                    if let ExprKind::Ident(m) = &e.kind {
                        if self.module_aliases.contains(m) {
                            let n = format!("{}.{}", m, name.name);
                            e = mk(ExprKind::Ident(n), self.since(lo));
                            continue;
                        }
                    }
                    e = mk(
                        ExprKind::Member {
                            object: Box::new(e),
                            name,
                        },
                        self.since(lo),
                    );
                }
                TokenKind::Punct(Punct::Lt)
                    if matches!(e.kind, ExprKind::Ident(_) | ExprKind::Member { .. }) =>
                {
                    match self.try_type_args() {
                        Some(type_args) if !self.at(Punct::LParen) => {
                            e = mk(
                                ExprKind::Generic {
                                    base: Box::new(e),
                                    type_args,
                                },
                                self.since(lo),
                            );
                        }
                        Some(type_args) => {
                            let args = self.args()?;
                            e = mk(
                                ExprKind::Call {
                                    callee: Box::new(e),
                                    type_args,
                                    args,
                                },
                                self.since(lo),
                            );
                        }
                        None => break,
                    }
                }
                TokenKind::Punct(Punct::LParen) => {
                    let args = self.args()?;
                    e = mk(
                        ExprKind::Call {
                            callee: Box::new(e),
                            type_args: vec![],
                            args,
                        },
                        self.since(lo),
                    );
                }
                TokenKind::Punct(Punct::LBracket) => {
                    self.bump();
                    // `a[i]`, or a slice `a[s..e]` (Numeric work, A1).
                    let start = if self.at(Punct::DotDot) {
                        None
                    } else {
                        Some(self.bound()?)
                    };
                    if self.eat(Punct::DotDot) {
                        let end = if self.at(Punct::RBracket) {
                            None
                        } else {
                            Some(Box::new(self.bound()?))
                        };
                        self.expect(Punct::RBracket)?;
                        e = mk(
                            ExprKind::Slice {
                                object: Box::new(e),
                                start: start.map(Box::new),
                                end,
                            },
                            self.since(lo),
                        );
                        continue;
                    }
                    let Some(b) = start else { unreachable!() };
                    if b.from_end {
                        self.error_at(b.expr.span, "`^` counts from the end only in a slice, such as `a[^3..]` (Numeric work, A1)");
                    }
                    self.expect(Punct::RBracket)?;
                    e = mk(
                        ExprKind::Index {
                            object: Box::new(e),
                            index: Box::new(b.expr),
                        },
                        self.since(lo),
                    );
                }
                TokenKind::Keyword(Kw::With) => {
                    self.bump();
                    let fields =
                        self.comma_list(Punct::LBrace, Punct::RBrace, |p| p.field_init())?;
                    e = mk(
                        ExprKind::With {
                            object: Box::new(e),
                            fields,
                        },
                        self.since(lo),
                    );
                }
                TokenKind::Punct(Punct::PlusPlus) => {
                    self.bump();
                    e = mk(
                        ExprKind::Unary {
                            op: UnaryOp::PostInc,
                            expr: Box::new(e),
                        },
                        self.since(lo),
                    );
                }
                TokenKind::Punct(Punct::MinusMinus) => {
                    self.bump();
                    e = mk(
                        ExprKind::Unary {
                            op: UnaryOp::PostDec,
                            expr: Box::new(e),
                        },
                        self.since(lo),
                    );
                }
                _ => break,
            }
        }
        if let Some(o) = chain {
            e = mk(
                ExprKind::OptChain {
                    object: Box::new(o),
                    rest: Box::new(e),
                },
                self.since(lo),
            );
        }
        Ok(e)
    }

    pub(crate) fn args(&mut self) -> PResult<Vec<Arg>> {
        self.comma_list(Punct::LParen, Punct::RParen, |p| {
            // Any word may name an argument, keywords included, as in
            // `column(default: "x")`; nothing else can start with `word :`.
            let lo = p.span();
            let name = if matches!(p.peek(), TokenKind::Ident(_) | TokenKind::Keyword(_))
                && p.at_n(1, Punct::Colon)
            {
                let n = p.member_name()?;
                p.bump();
                Some(n)
            } else {
                None
            };
            let spread = name.is_none() && p.eat(Punct::Ellipsis);
            let moved = !spread && p.eat_kw(Kw::Move);
            let value = p.for_var(None, |p| p.expr())?;
            Ok(Arg {
                name,
                moved,
                spread,
                value,
                span: p.since(lo),
            })
        })
    }

    pub(crate) fn field_init(&mut self) -> PResult<FieldInit> {
        let name = self.member_name()?;
        self.expect(Punct::Colon)?;
        let value = self.expr()?;
        Ok(FieldInit { name, value })
    }

    pub(crate) fn captures(&mut self) -> PResult<Vec<Capture>> {
        self.comma_list(Punct::LParen, Punct::RParen, |p| {
            let moved = p.eat_kw(Kw::Move);
            let name = p.ident()?;
            Ok(Capture { moved, name })
        })
    }

    fn primary(&mut self) -> PResult<Expr> {
        let lo = self.span();
        let kind = match self.peek().clone() {
            TokenKind::Int { value, suffix } => {
                self.bump();
                ExprKind::Int { value, suffix }
            }
            TokenKind::Float { text, suffix } => {
                self.bump();
                ExprKind::Float { text, suffix }
            }
            TokenKind::Duration { value, unit } => {
                self.bump();
                ExprKind::Duration { value, unit }
            }
            TokenKind::Str(parts) => {
                self.bump();
                ExprKind::Str(parts)
            }
            TokenKind::RawStr(s) => {
                self.bump();
                ExprKind::RawStr(s)
            }
            TokenKind::Bytes(b) => {
                self.bump();
                ExprKind::Bytes(b)
            }
            TokenKind::Dsl(d) => {
                self.bump();
                if d.name == "txt" {
                    ExprKind::Dsl(d)
                } else {
                    self.plugin_block(d, lo)
                }
            }
            TokenKind::Elided => {
                self.bump();
                ExprKind::Elided
            }
            TokenKind::Ident(name) => {
                self.old_branch(&name)?;
                self.bump();
                ExprKind::Ident(name)
            }
            // Keywords that also name things: `error("…")`, `type<T>` values, the `std.test` module.
            TokenKind::Keyword(k @ (Kw::Error | Kw::Test)) => {
                self.bump();
                ExprKind::Ident(k.as_str().to_string())
            }
            TokenKind::Keyword(Kw::True) => {
                self.bump();
                ExprKind::Bool(true)
            }
            TokenKind::Keyword(Kw::False) => {
                self.bump();
                ExprKind::Bool(false)
            }
            TokenKind::Keyword(Kw::Null) => {
                self.bump();
                ExprKind::Null
            }
            TokenKind::Keyword(Kw::Undefined) => {
                self.bump();
                ExprKind::Undefined
            }
            TokenKind::Keyword(Kw::This) => {
                self.bump();
                ExprKind::This
            }
            TokenKind::Punct(Punct::LParen) => {
                self.bump();
                let e = self.expr()?;
                self.expect(Punct::RParen)?;
                ExprKind::Paren(Box::new(e))
            }
            TokenKind::Punct(Punct::LBracket) => self.array_or_map()?,
            TokenKind::Keyword(Kw::New) => self.new_expr()?,
            TokenKind::Keyword(Kw::Fn) => ExprKind::Closure(Box::new(self.closure()?)),
            TokenKind::Keyword(Kw::If) => return self.branch_if(false),
            TokenKind::Keyword(Kw::Lock) => {
                let head = self.lock_head()?;
                let body = self.block()?;
                ExprKind::Lock(Box::new(head), body)
            }
            TokenKind::Keyword(Kw::Async | Kw::Await) => {
                self.error_here(
                    "`async` and `await` are reserved for a later version (section 11.9)",
                );
                return Err(());
            }
            _ => {
                self.error_expected("an expression");
                return Err(());
            }
        };
        Ok(mk(kind, self.since(lo)))
    }

    fn array_or_map(&mut self) -> PResult<ExprKind> {
        self.expect(Punct::LBracket)?;
        if self.eat(Punct::RBracket) {
            return Ok(ExprKind::Array(vec![]));
        }
        let first = self.expr()?;
        if self.eat(Punct::FatArrow) {
            let v = self.expr()?;
            let mut pairs = vec![(first, v)];
            while self.eat(Punct::Comma) {
                if self.at(Punct::RBracket) {
                    break;
                }
                let k = self.expr()?;
                if !self.at(Punct::FatArrow) {
                    self.error_expected("`=>`: every entry of a map literal has a key");
                    return Err(());
                }
                self.bump();
                let v = self.expr()?;
                pairs.push((k, v));
            }
            self.expect(Punct::RBracket)?;
            Ok(ExprKind::Map(pairs))
        } else {
            let mut items = vec![first];
            while self.eat(Punct::Comma) {
                if self.at(Punct::RBracket) {
                    break;
                }
                items.push(self.expr()?);
                if self.at(Punct::FatArrow) {
                    self.error_here("an array literal cannot have keys; a map literal needs `=>` on every entry");
                    return Err(());
                }
            }
            self.expect(Punct::RBracket)?;
            Ok(ExprKind::Array(items))
        }
    }

    /// `new name<args>(…)`. The class is a name or dotted path; postfix
    /// operators after the argument list apply to the new object.
    fn new_expr(&mut self) -> PResult<ExprKind> {
        self.expect_kw(Kw::New)?;
        let lo = self.span();
        let mut class = if self.at_kw(Kw::This) {
            self.bump();
            mk(ExprKind::This, lo)
        } else {
            let id = self.ident()?;
            mk(ExprKind::Ident(id.name), id.span)
        };
        while self.at(Punct::Dot) {
            self.bump();
            let name = self.member_name()?;
            if let ExprKind::Ident(m) = &class.kind {
                if self.module_aliases.contains(m) {
                    class = mk(
                        ExprKind::Ident(format!("{}.{}", m, name.name)),
                        self.since(lo),
                    );
                    continue;
                }
            }
            class = mk(
                ExprKind::Member {
                    object: Box::new(class),
                    name,
                },
                self.since(lo),
            );
        }
        let type_args = if self.at(Punct::Lt) {
            match self.try_type_args() {
                Some(t) if self.at(Punct::LParen) => t,
                _ => {
                    self.error_expected(
                        "type arguments and then `(` with the constructor arguments",
                    );
                    return Err(());
                }
            }
        } else {
            vec![]
        };
        if !self.at(Punct::LParen) {
            self.error_expected("`(` with the constructor arguments");
            return Err(());
        }
        let args = self.args()?;
        Ok(ExprKind::New {
            class: Box::new(class),
            type_args,
            args,
        })
    }

    fn closure(&mut self) -> PResult<Closure> {
        self.expect_kw(Kw::Fn)?;
        let params = self.params()?;
        let ret = if self.eat(Punct::Colon) {
            Some(self.ty()?)
        } else {
            None
        };
        if self.eat(Punct::FatArrow) {
            let e = self.for_var(None, |p| p.expr())?;
            return Ok(Closure {
                params,
                ret,
                body: ClosureBody::Expr(Box::new(e)),
                captures: vec![],
            });
        }
        let body = self.block()?;
        let captures = if self.eat_kw(Kw::Using) {
            self.captures()?
        } else {
            vec![]
        };
        Ok(Closure {
            params,
            ret,
            body: ClosureBody::Block(body),
            captures,
        })
    }

    /// The kind of `if` with arms that starts here, if it is one (sections
    /// 6.6 and 7.4): `if {`, `if (x ==) {` or `if (x is) {`.
    pub(crate) fn branch_kind(&self) -> Option<Branch> {
        if self.at_n(1, Punct::LBrace) {
            return Some(Branch::Guards);
        }
        let close = self.paren_end(1)?;
        match &self.toks[close - 1].kind {
            TokenKind::Punct(Punct::EqEq) => Some(Branch::Values),
            TokenKind::Keyword(Kw::Is) => Some(Branch::Types),
            _ => None,
        }
    }

    /// The index of the `)` that closes the `(` which is `n` tokens ahead.
    fn paren_end(&self, n: usize) -> Option<usize> {
        if !self.at_n(n, Punct::LParen) {
            return None;
        }
        let mut depth = 0usize;
        for (i, t) in self.toks.iter().enumerate().skip(self.pos + n) {
            match t.kind {
                TokenKind::Punct(Punct::LParen) => depth += 1,
                TokenKind::Punct(Punct::RParen) => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// `==` before the `)` of an `if (x ==)`: not an operator.
    fn at_branch_end(&self, p: Punct) -> bool {
        self.at(p) && self.at_n(1, Punct::RParen)
    }

    /// An `is` with a type on its right, not the one that ends `if (x is)`.
    fn at_is_test(&self) -> bool {
        matches!(self.peek_op(), TokenKind::Keyword(Kw::Is)) && !self.at_n(1, Punct::RParen)
    }

    /// `match (x) { … }` and `check (x) { … }` were the older spellings.
    fn old_branch(&mut self, name: &str) -> PResult<()> {
        let new = match name {
            "match" => "if (x ==) { … }",
            "check" => "if (x is) { … }",
            _ => return Ok(()),
        };
        if let Some(close) = self.paren_end(1) {
            if matches!(self.toks[close + 1].kind, TokenKind::Punct(Punct::LBrace)) {
                self.error_here(format!("`{} (x) {{ … }}` is now written `{}`", name, new));
                return Err(());
            }
        }
        Ok(())
    }

    /// `if { … }`, `if (x ==) { … }` or `if ([name =] x is) { … }`.
    /// `stmt_form` makes each arm a statement (section 6.6).
    pub(crate) fn branch_if(&mut self, stmt_form: bool) -> PResult<Expr> {
        let lo = self.span();
        let Some(kind) = self.branch_kind() else {
            self.error_here(
                "`if` gives a value only as `if { … }`, `if (x ==) { … }` or `if (x is) { … }` (section 6.6)",
            );
            return Err(());
        };
        self.bump();
        let mut binding = None;
        let subject = if kind == Branch::Guards {
            // The arms are conditions: the first that equals `true` runs.
            mk(ExprKind::Bool(true), lo)
        } else {
            self.bump();
            if kind == Branch::Types && self.at_ident() && self.at_n(1, Punct::Eq) {
                binding = Some(self.ident()?);
                self.bump();
            }
            // What stands before `==` or `is` binds as tightly as its left side.
            let level = if kind == Branch::Types { 4 } else { 3 };
            let e = self.nested(|p| p.operand(|p| p.binary_left(level)))?;
            if !self.at_n(1, Punct::RParen) {
                self.error_here(format!(
                    "put the value before `{}` in parentheses",
                    if kind == Branch::Types { "is" } else { "==" }
                ));
                return Err(());
            }
            self.bump();
            self.bump();
            e
        };
        self.expect(Punct::LBrace)?;
        let mut arms = vec![];
        self.lax.push(stmt_form);
        while !self.at(Punct::RBrace) && !self.at_eof() {
            let before = self.pos;
            match self.arm(kind == Branch::Types, stmt_form) {
                Ok(a) => arms.push(a),
                Err(()) => {
                    let after_braces = matches!(
                        self.toks[self.pos - 1].kind,
                        TokenKind::Punct(Punct::RBrace | Punct::Semi)
                    );
                    if self.pos == before || !after_braces {
                        self.recover_arm();
                    }
                }
            }
            if self.pos == before {
                self.bump();
            }
        }
        self.lax.pop();
        self.expect(Punct::RBrace)?;
        let span = self.since(lo);
        if !stmt_form {
            self.no_operator_after_branch();
            self.branch_end = self.pos;
        }
        let kind = if kind == Branch::Types {
            ExprKind::Check {
                binding,
                subject: Box::new(subject),
                arms,
            }
        } else {
            ExprKind::Match {
                subject: Box::new(subject),
                arms,
            }
        };
        Ok(mk(kind, span))
    }

    /// `?` and `??` after the `}` could also start the type of the next arm,
    /// so they need the whole `if` in parentheses.
    fn no_operator_after_branch(&mut self) {
        if let TokenKind::Punct(p @ (Punct::Question | Punct::QuestionQuestion)) = self.peek() {
            let op = p.as_str();
            self.error_here(format!("put the whole `if` in parentheses before `{}`", op));
        }
    }

    fn arm(&mut self, is_check: bool, stmt_form: bool) -> PResult<Arm> {
        let lo = self.span();
        let labels = if self.eat_kw(Kw::Default) {
            ArmLabels::Default
        } else if is_check {
            let mut tys = vec![self.ty()?];
            while self.eat(Punct::Comma) {
                tys.push(self.ty()?);
            }
            ArmLabels::Types(tys)
        } else {
            let mut vals = vec![self.expr()?];
            while self.eat(Punct::Comma) {
                vals.push(self.expr()?);
            }
            ArmLabels::Values(vals)
        };
        self.expect(Punct::Colon)?;
        let body = if stmt_form {
            ArmBody::Stmt(Box::new(self.arm_stmt()?))
        } else {
            ArmBody::Expr(self.arm_value()?)
        };
        Ok(Arm {
            labels,
            body,
            span: self.since(lo),
        })
    }

    /// One statement. A `;` may follow its `}`, and the last one in a
    /// `{ }` needs none.
    fn arm_stmt(&mut self) -> PResult<Stmt> {
        let lo = self.span();
        let s = if self.at(Punct::LBrace) {
            let b = self.nested(|p| p.block_in(true))?;
            Stmt {
                kind: StmtKind::Block(b),
                span: self.since(lo),
            }
        } else {
            self.stmt()?
        };
        if self.pos > 0 && matches!(self.toks[self.pos - 1].kind, TokenKind::Punct(Punct::RBrace)) {
            self.eat(Punct::Semi);
        }
        Ok(s)
    }

    /// `value;` or `{ value }`, with an optional `;` after the `}` and after
    /// the last arm.
    fn arm_value(&mut self) -> PResult<Expr> {
        if self.eat(Punct::LBrace) {
            let e = self.expr();
            self.eat(Punct::Semi);
            if e.is_ok() && !self.at(Punct::RBrace) {
                self.error_expected("`}`: an arm that gives a value holds one expression");
            }
            if !self.at(Punct::RBrace) {
                self.skip_braces();
            }
            self.eat(Punct::RBrace);
            self.eat(Punct::Semi);
            return e;
        }
        let e = self.expr()?;
        if !self.eat(Punct::Semi)
            && !self.at(Punct::RBrace)
            && self.pos != self.branch_end
        {
            self.error_expected("`;` or `}` after the value of an arm");
            return Err(());
        }
        Ok(e)
    }

    /// Skips to the `}` that closes the braces around the current token.
    fn skip_braces(&mut self) {
        let mut depth = 0usize;
        while !self.at_eof() {
            if self.at(Punct::LBrace) {
                depth += 1;
            } else if self.at(Punct::RBrace) {
                if depth == 0 {
                    return;
                }
                depth -= 1;
            }
            self.bump();
        }
    }

    /// Skips to the end of a broken arm: past a `,` or `;`, or before `}`.
    fn recover_arm(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                TokenKind::Eof => return,
                TokenKind::Punct(Punct::LBrace | Punct::LParen | Punct::LBracket) => depth += 1,
                TokenKind::Punct(Punct::RBrace | Punct::RParen | Punct::RBracket) => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                }
                TokenKind::Punct(Punct::Comma | Punct::Semi) if depth == 0 => {
                    self.bump();
                    return;
                }
                _ => {}
            }
            self.bump();
        }
    }
}
