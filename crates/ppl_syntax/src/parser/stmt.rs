//! Statements (section 6 and section 16, "Statements").

use super::{PResult, Parser};
use crate::ast::*;
use crate::token::*;

impl Parser {
    pub(crate) fn block(&mut self) -> PResult<Block> {
        self.block_in(false)
    }

    /// A block; with `lax`, its last statement needs no `;`.
    pub(crate) fn block_in(&mut self, lax: bool) -> PResult<Block> {
        self.lax.push(lax);
        let b = self.for_var(None, |p| p.block_inner());
        self.lax.pop();
        b
    }

    fn block_inner(&mut self) -> PResult<Block> {
        let lo = self.span();
        if !self.at(Punct::LBrace) {
            self.error_expected("`{`");
            return Err(());
        }
        self.bump();
        let mut stmts = vec![];
        while !self.at(Punct::RBrace) && !self.at_eof() {
            let before = self.pos;
            match self.stmt() {
                Ok(s) => stmts.push(s),
                Err(()) => self.recover_stmt(),
            }
            if self.pos == before {
                self.error_expected("a statement");
                self.bump();
            }
        }
        self.expect(Punct::RBrace)?;
        Ok(Block {
            stmts,
            span: self.since(lo),
        })
    }

    /// A block where braces are required, with a clear message when they are missing.
    fn braced(&mut self, after: &str) -> PResult<Block> {
        if !self.at(Punct::LBrace) {
            self.error_here(format!(
                "expected `{{` after {}: braces are required around every branch and loop body",
                after
            ));
            return Err(());
        }
        self.block()
    }

    pub(crate) fn stmt(&mut self) -> PResult<Stmt> {
        self.nested(|p| p.stmt_inner())
    }

    fn stmt_inner(&mut self) -> PResult<Stmt> {
        let lo = self.span();
        let kind = match self.peek().clone() {
            TokenKind::Punct(Punct::LBrace) => StmtKind::Block(self.block()?),
            TokenKind::Elided => {
                self.bump();
                self.eat(Punct::Semi);
                StmtKind::Elided
            }
            TokenKind::Keyword(Kw::If) if self.branch_kind().is_some() => {
                // Statement form: each arm is a statement.
                let e = self.branch_if(true)?;
                if self.goes_on() {
                    let op = match self.peek() {
                        TokenKind::Punct(p) => p.as_str(),
                        TokenKind::Keyword(k) => k.as_str(),
                        _ => "",
                    };
                    self.error_here(format!(
                        "an `if` that starts a statement gives no value; put the whole `if` in parentheses before `{}`",
                        op
                    ));
                    return Err(());
                }
                self.eat(Punct::Semi);
                StmtKind::Expr(e)
            }
            TokenKind::Keyword(Kw::If) => self.if_stmt()?,
            TokenKind::Keyword(Kw::While) => {
                self.bump();
                let cond = self.cond_expr()?;
                let body = self.braced("the `while` condition")?;
                StmtKind::While { cond, body }
            }
            TokenKind::Keyword(Kw::Do) => {
                self.bump();
                let body = self.braced("`do`")?;
                self.expect_kw(Kw::While)?;
                let cond = self.cond_expr()?;
                self.expect_semi()?;
                StmtKind::DoWhile { body, cond }
            }
            TokenKind::Keyword(Kw::For) => self.for_stmt()?,
            TokenKind::Keyword(Kw::Foreach) => self.foreach_stmt()?,
            TokenKind::Keyword(Kw::Return) => {
                self.bump();
                let value = if self.at(Punct::Semi) {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.expect_semi()?;
                StmtKind::Return(value)
            }
            TokenKind::Keyword(k @ (Kw::Break | Kw::Continue)) => {
                self.bump();
                let mut depth = None;
                if let TokenKind::Int {
                    value,
                    suffix: None,
                } = *self.peek()
                {
                    let sp = self.bump().span;
                    if value == 0 || value > u32::MAX as u128 {
                        self.error_at(sp, "the loop count must be 1 or more");
                    }
                    depth = Some(value as u32);
                }
                self.expect_semi()?;
                if k == Kw::Break {
                    StmtKind::Break(depth)
                } else {
                    StmtKind::Continue(depth)
                }
            }
            TokenKind::Keyword(Kw::Echo) => {
                self.bump();
                let mut values = vec![self.expr()?];
                while self.eat(Punct::Comma) {
                    values.push(self.expr()?);
                }
                self.expect_semi()?;
                StmtKind::Echo(values)
            }
            TokenKind::Keyword(Kw::Discard) => {
                self.bump();
                let k = self.simple_stmt()?;
                self.expect_semi()?;
                match k {
                    StmtKind::Assign { place, op, value } => {
                        StmtKind::DiscardAssign { place, op, value }
                    }
                    StmtKind::Expr(e) => StmtKind::Discard(e),
                    other => other,
                }
            }
            TokenKind::Keyword(Kw::Wait) => {
                self.bump();
                let mut values = vec![self.expr()?];
                while self.eat(Punct::Comma) {
                    values.push(self.expr()?);
                }
                self.expect_semi()?;
                StmtKind::Wait(values)
            }
            TokenKind::Keyword(Kw::Const) => StmtKind::Const(self.const_decl()?),
            TokenKind::Keyword(Kw::Lock) => {
                let head = self.lock_head()?;
                let body = self.braced("the lock target")?;
                if head.attempt {
                    // `lock nowait … { };` is reported as an unused result, not a stray `;`.
                    self.eat(Punct::Semi);
                }
                StmtKind::Lock(head, body)
            }
            TokenKind::Keyword(Kw::Select) => self.select_stmt()?,
            TokenKind::Keyword(Kw::Shared | Kw::Auto) => StmtKind::Var(self.var_decl()?),
            TokenKind::Ident(ref w)
                if w == "close"
                    && matches!(self.peek_at(1), TokenKind::Ident(_))
                    && self.at_n(2, Punct::Semi) =>
            {
                self.bump();
                let name = self.ident()?;
                self.bump();
                StmtKind::Close(name)
            }
            TokenKind::Keyword(Kw::Else | Kw::Elseif) => {
                self.error_here("`else` without a matching `if`");
                return Err(());
            }
            _ => {
                if let Some(v) = self.try_var_decl() {
                    StmtKind::Var(v)
                } else {
                    let s = self.simple_stmt()?;
                    self.expect_semi()?;
                    s
                }
            }
        };
        Ok(Stmt {
            kind,
            span: self.since(lo),
        })
    }

    /// An assignment or expression statement, without its `;`.
    pub(crate) fn simple_stmt(&mut self) -> PResult<StmtKind> {
        let e = self.expr()?;
        let op = match self.peek_op() {
            TokenKind::Punct(p) => match p {
                Punct::Eq => Some(AssignOp::Assign),
                Punct::PlusEq => Some(AssignOp::Add),
                Punct::MinusEq => Some(AssignOp::Sub),
                Punct::StarEq => Some(AssignOp::Mul),
                Punct::SlashEq => Some(AssignOp::Div),
                Punct::PercentEq => Some(AssignOp::Rem),
                Punct::StarStarEq => Some(AssignOp::Pow),
                Punct::AmpEq => Some(AssignOp::BitAnd),
                Punct::PipeEq => Some(AssignOp::BitOr),
                Punct::CaretEq => Some(AssignOp::BitXor),
                Punct::ShlEq => Some(AssignOp::Shl),
                Punct::ShrEq => Some(AssignOp::Shr),
                _ => None,
            },
            _ => None,
        };
        match op {
            Some(op) => {
                self.bump();
                let name = match &e.kind {
                    ExprKind::Ident(n) => Some(n.clone()),
                    ExprKind::Member { name, .. } => Some(name.name.clone()),
                    _ => None,
                };
                let value = self.for_var(name, |p| p.expr())?;
                Ok(StmtKind::Assign {
                    place: e,
                    op,
                    value,
                })
            }
            None => Ok(StmtKind::Expr(e)),
        }
    }

    /// `[shared] (type | auto) name [= expr];`
    pub(crate) fn var_decl(&mut self) -> PResult<VarDecl> {
        let lo = self.span();
        let shared = self.eat_kw(Kw::Shared);
        let ty = if self.eat_kw(Kw::Auto) {
            None
        } else {
            Some(self.ty()?)
        };
        let name = self.ident()?;
        if self.at(Punct::Comma) {
            self.error_here("declare one variable per statement");
            return Err(());
        }
        let init = if self.eat(Punct::Eq) {
            Some(self.for_var(Some(name.name.clone()), |p| p.expr())?)
        } else {
            None
        };
        if ty.is_none() && init.is_none() {
            self.error_at(
                name.span,
                "`auto` needs an initializer to take its type from",
            );
        }
        self.expect_semi()?;
        Ok(VarDecl {
            shared,
            ty,
            name,
            init,
            span: self.since(lo),
        })
    }

    /// A declaration starts with a type followed by a name; anything else is
    /// an expression. This tries the declaration reading first.
    pub(crate) fn try_var_decl(&mut self) -> Option<VarDecl> {
        if !self.at_type_start() {
            return None;
        }
        let s = self.snapshot();
        let looks_like_decl = self.ty().is_ok()
            && matches!(self.peek(), TokenKind::Ident(_))
            && matches!(
                self.peek_at(1),
                TokenKind::Punct(Punct::Eq | Punct::Semi | Punct::Comma)
            );
        self.rewind(s);
        if looks_like_decl {
            self.var_decl().ok()
        } else {
            None
        }
    }

    pub(crate) fn const_decl(&mut self) -> PResult<ConstDecl> {
        let lo = self.expect_kw(Kw::Const)?;
        let ty = self.ty()?;
        let name = self.ident()?;
        // `@embed(path) const T name;` takes its value from a file; the
        // checker reports a `const` with neither (section 13.1).
        let value = if self.at(Punct::Semi) {
            None
        } else {
            self.expect(Punct::Eq)?;
            Some(self.for_var(Some(name.name.clone()), |p| p.expr())?)
        };
        self.expect_semi()?;
        Ok(ConstDecl {
            ty,
            name,
            value,
            span: self.since(lo),
        })
    }

    /// The parenthesized condition of `if`, `elseif`, `while` and `do`.
    /// Without the parentheses it reports an error and reads the condition
    /// anyway, so the rest of the statement is still checked.
    fn cond_expr(&mut self) -> PResult<Expr> {
        if !self.at(Punct::LParen) {
            self.error_expected("`(`; a condition goes in parentheses");
            return self.expr();
        }
        self.paren_expr()
    }

    fn paren_expr(&mut self) -> PResult<Expr> {
        self.expect(Punct::LParen)?;
        let e = self.expr()?;
        self.expect(Punct::RParen)?;
        Ok(e)
    }

    fn if_stmt(&mut self) -> PResult<StmtKind> {
        self.expect_kw(Kw::If)?;
        let cond = self.cond_expr()?;
        let body = self.braced("the `if` condition")?;
        let mut branches = vec![(cond, body)];
        let mut else_block = None;
        loop {
            if self.at_kw(Kw::Elseif) || (self.at_kw(Kw::Else) && self.at_kw_n(1, Kw::If)) {
                if self.bump().kind == TokenKind::Keyword(Kw::Else) {
                    self.bump();
                }
                let c = self.cond_expr()?;
                let b = self.braced("the `elseif` condition")?;
                branches.push((c, b));
            } else if self.eat_kw(Kw::Else) {
                else_block = Some(self.braced("`else`")?);
                break;
            } else {
                break;
            }
        }
        Ok(StmtKind::If {
            branches,
            else_block,
        })
    }

    fn for_stmt(&mut self) -> PResult<StmtKind> {
        self.expect_kw(Kw::For)?;
        self.expect(Punct::LParen)?;
        let init = if self.at(Punct::Semi) {
            self.bump();
            None
        } else {
            let lo = self.span();
            let kind = if self.at_kw(Kw::Auto) || self.try_var_decl_peek() {
                StmtKind::Var(self.var_decl()?)
            } else {
                let k = self.simple_stmt()?;
                self.expect(Punct::Semi)?;
                k
            };
            Some(Box::new(Stmt {
                kind,
                span: self.since(lo),
            }))
        };
        let cond = if self.at(Punct::Semi) {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect(Punct::Semi)?;
        let step = if self.at(Punct::RParen) {
            None
        } else {
            let lo = self.span();
            let kind = self.simple_stmt()?;
            Some(Box::new(Stmt {
                kind,
                span: self.since(lo),
            }))
        };
        self.expect(Punct::RParen)?;
        let body = self.braced("the `for` header")?;
        Ok(StmtKind::For {
            init,
            cond,
            step,
            body,
        })
    }

    /// Like [`Parser::try_var_decl`] but only answers whether one starts here.
    fn try_var_decl_peek(&mut self) -> bool {
        if !self.at_type_start() {
            return false;
        }
        let s = self.snapshot();
        let yes = self.ty().is_ok()
            && matches!(self.peek(), TokenKind::Ident(_))
            && self.at_n(1, Punct::Eq);
        self.rewind(s);
        yes
    }

    fn foreach_stmt(&mut self) -> PResult<StmtKind> {
        self.expect_kw(Kw::Foreach)?;
        self.expect(Punct::LParen)?;
        let iter = self.expr()?;
        self.expect_kw(Kw::As)?;
        let first = self.ident()?;
        let (key, value) = if self.eat(Punct::FatArrow) {
            (Some(first), self.ident()?)
        } else {
            (None, first)
        };
        self.expect(Punct::RParen)?;
        let body = self.braced("the `foreach` header")?;
        Ok(StmtKind::Foreach {
            iter,
            key,
            value,
            body,
        })
    }

    /// `lock [nowait | wait d] [read] (place | (place, …))` (section 11.5).
    pub(crate) fn lock_head(&mut self) -> PResult<LockHead> {
        let lo = self.expect_kw(Kw::Lock)?;
        let mut attempt = false;
        let mut timeout = None;
        if self.at_kw(Kw::Try) {
            self.error_here("`lock try` is now `lock nowait`, and `lock try timeout: d` is `lock wait d` (section 11.5)");
            return Err(());
        }
        // `nowait` is a keyword only here; `lock nowait { }` locks a value named so.
        if self.at_word("nowait") && !self.at_n(1, Punct::LBrace) {
            self.bump();
            attempt = true;
        } else if self.eat_kw(Kw::Wait) {
            attempt = true;
            timeout = Some(Box::new(self.unary()?));
        }
        let read = if self.at_word("read") && !self.at_n(1, Punct::LBrace) {
            self.bump();
            true
        } else {
            false
        };
        let mut targets = vec![];
        let parenthesized = self.at(Punct::LParen);
        if parenthesized {
            targets = self.comma_list(Punct::LParen, Punct::RParen, |p| p.place())?;
        } else {
            targets.push(self.place()?);
        }
        Ok(LockHead {
            attempt,
            timeout,
            read,
            targets,
            parenthesized,
            span: self.since(lo),
        })
    }

    /// `name {.name | [expr]}` or `this …`.
    pub(crate) fn place(&mut self) -> PResult<Expr> {
        let lo = self.span();
        let mut e = if self.at_kw(Kw::This) {
            self.bump();
            Expr {
                kind: ExprKind::This,
                span: lo,
            }
        } else {
            let id = self.ident()?;
            Expr {
                span: id.span,
                kind: ExprKind::Ident(id.name),
            }
        };
        loop {
            if self.eat(Punct::Dot) {
                self.link()?;
                let name = self.member_name()?;
                e = Expr {
                    span: self.since(lo),
                    kind: ExprKind::Member {
                        object: Box::new(e),
                        name,
                    },
                };
            } else if self.at(Punct::LBracket) {
                self.link()?;
                self.bump();
                let index = self.expr()?;
                self.expect(Punct::RBracket)?;
                e = Expr {
                    span: self.since(lo),
                    kind: ExprKind::Index {
                        object: Box::new(e),
                        index: Box::new(index),
                    },
                };
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn select_stmt(&mut self) -> PResult<StmtKind> {
        self.expect_kw(Kw::Select)?;
        self.expect(Punct::LBrace)?;
        let mut arms = vec![];
        while !self.at(Punct::RBrace) && !self.at_eof() {
            match self.select_arm() {
                Ok(a) => arms.push(a),
                Err(()) => self.recover_stmt(),
            }
        }
        self.expect(Punct::RBrace)?;
        Ok(StmtKind::Select(arms))
    }

    fn select_arm(&mut self) -> PResult<SelectArm> {
        let lo = self.span();
        let kind = if self.eat_kw(Kw::Default) {
            SelectArmKind::Default
        } else if self.at_word("timeout")
            && !self.at_n(1, Punct::Dot)
            && !self.at_n(1, Punct::LParen)
        {
            self.bump();
            SelectArmKind::Timeout(self.expr()?)
        } else {
            let guard = if self.eat_kw(Kw::If) {
                Some(self.paren_expr()?)
            } else {
                None
            };
            let mut bind = None;
            if self.eat_kw(Kw::Auto) {
                let name = self.ident()?;
                self.expect(Punct::Eq)?;
                bind = Some((None, name));
            } else if self.at_type_start() {
                let s = self.snapshot();
                let is_bind = self.ty().is_ok() && self.at_ident() && self.at_n(1, Punct::Eq);
                self.rewind(s);
                if is_bind {
                    let ty = self.ty()?;
                    let name = self.ident()?;
                    self.expect(Punct::Eq)?;
                    bind = Some((Some(ty), name));
                }
            }
            let op = self.postfix()?;
            SelectArmKind::Op { guard, bind, op }
        };
        self.expect(Punct::Colon)?;
        let body = self.stmt()?;
        Ok(SelectArm {
            kind,
            body: Box::new(body),
            span: self.since(lo),
        })
    }
}
