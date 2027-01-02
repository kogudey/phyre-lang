//! Types (section 16, "Types").

use super::{PResult, Parser};
use crate::ast::*;
use crate::token::*;

impl Parser {
    /// True if the current token can start a type.
    pub(crate) fn at_type_start(&self) -> bool {
        match self.peek() {
            TokenKind::Ident(_) => true,
            TokenKind::Keyword(k) => {
                matches!(k, Kw::Null | Kw::Undefined | Kw::Error | Kw::Type | Kw::Fn)
            }
            TokenKind::Punct(p) => matches!(
                p,
                Punct::Question
                    | Punct::QuestionQuestion
                    | Punct::Bang
                    | Punct::Tilde
                    | Punct::LParen
            ),
            _ => false,
        }
    }

    /// `type = prefixed { "|" prefixed }`
    pub(crate) fn ty(&mut self) -> PResult<Type> {
        let first = self.prefixed_type()?;
        if !self.at(Punct::Pipe) {
            return Ok(first);
        }
        let lo = first.span;
        let mut members = vec![first];
        while self.eat(Punct::Pipe) {
            members.push(self.prefixed_type()?);
        }
        Ok(Type {
            span: self.since(lo),
            kind: TypeKind::Union(members),
        })
    }

    fn prefixed_type(&mut self) -> PResult<Type> {
        self.nested(|p| p.prefixed_type_inner())
    }

    fn prefixed_type_inner(&mut self) -> PResult<Type> {
        let lo = self.span();
        let prefix = match self.peek() {
            TokenKind::Punct(Punct::Question) => Some(TypePrefix::Nullable),
            TokenKind::Punct(Punct::QuestionQuestion) => Some(TypePrefix::Optional),
            TokenKind::Punct(Punct::Bang) => Some(TypePrefix::Fallible),
            TokenKind::Punct(Punct::Tilde) => Some(TypePrefix::Any),
            _ => None,
        };
        match prefix {
            Some(pre) => {
                self.bump();
                // Prefixes stack, each applying to the type after it:
                // `!?T` is `T|null|error`, as the standard library uses it.
                let inner = self.prefixed_type()?;
                Ok(Type {
                    span: self.since(lo),
                    kind: TypeKind::Prefixed(pre, Box::new(inner)),
                })
            }
            None => self.base_type(),
        }
    }

    fn base_type(&mut self) -> PResult<Type> {
        let lo = self.span();
        let kind = match self.peek().clone() {
            TokenKind::Keyword(Kw::Null) => {
                self.bump();
                TypeKind::Null
            }
            TokenKind::Keyword(Kw::Undefined) => {
                self.bump();
                TypeKind::Undefined
            }
            TokenKind::Keyword(Kw::Error) => {
                self.bump();
                TypeKind::Error
            }
            TokenKind::Ident(ref s) if s == "void" => {
                self.bump();
                TypeKind::Void
            }
            TokenKind::Elided => {
                self.bump();
                TypeKind::Elided
            }
            TokenKind::Punct(Punct::LParen) => {
                self.bump();
                let inner = self.ty()?;
                self.expect(Punct::RParen)?;
                TypeKind::Paren(Box::new(inner))
            }
            TokenKind::Keyword(Kw::Fn) => {
                self.bump();
                let params = self.comma_list(Punct::LParen, Punct::RParen, |p| p.ty())?;
                self.expect(Punct::Colon)?;
                let ret = self.ty()?;
                TypeKind::Fn {
                    params,
                    ret: Box::new(ret),
                }
            }
            TokenKind::Ident(_) | TokenKind::Keyword(Kw::Type) => {
                let first = if self.at_kw(Kw::Type) {
                    let span = self.bump().span;
                    Ident {
                        name: "type".into(),
                        span,
                    }
                } else {
                    self.ident()?
                };
                let name = self.qualified_rest(first)?;
                let mut args = vec![];
                if self.at(Punct::Lt) {
                    self.bump();
                    loop {
                        args.push(self.ty()?);
                        if !self.eat(Punct::Comma) {
                            break;
                        }
                    }
                    if !self.eat_gt() {
                        self.error_expected("`>` to close the type arguments");
                        return Err(());
                    }
                }
                TypeKind::Named { name, args }
            }
            _ => {
                self.error_expected("a type");
                return Err(());
            }
        };
        let mut t = Type {
            span: self.since(lo),
            kind,
        };
        // `T[N]`: a fixed-size array.
        while self.at(Punct::LBracket) {
            let len = match self.peek_at(1).clone() {
                TokenKind::Int {
                    value,
                    suffix: None,
                } if self.at_n(2, Punct::RBracket) => {
                    self.bump();
                    self.bump();
                    ArrayLen::Int(value)
                }
                TokenKind::Ident(_) => {
                    self.bump();
                    let q = self.qualified()?;
                    if !self.at(Punct::RBracket) {
                        self.error_expected("`]`");
                        return Err(());
                    }
                    ArrayLen::Const(q)
                }
                _ => break,
            };
            self.expect(Punct::RBracket)?;
            t = Type {
                span: self.since(lo),
                kind: TypeKind::Fixed {
                    elem: Box::new(t),
                    len,
                },
            };
        }
        Ok(t)
    }

    /// `<T, K is comparable>` after a declaration name.
    pub(crate) fn type_params(&mut self) -> PResult<Vec<TypeParam>> {
        if !self.at(Punct::Lt) {
            return Ok(vec![]);
        }
        self.bump();
        let mut out = vec![];
        loop {
            let name = self.ident()?;
            let bound = if self.eat_kw(Kw::Is) {
                Some(self.ty()?)
            } else {
                None
            };
            out.push(TypeParam { name, bound });
            if !self.eat(Punct::Comma) {
                break;
            }
        }
        if !self.eat_gt() {
            self.error_expected("`>`");
            return Err(());
        }
        Ok(out)
    }

    /// Type arguments in an expression, `<int, string>`, tried speculatively.
    pub(crate) fn try_type_args(&mut self) -> Option<Vec<Type>> {
        if !self.at(Punct::Lt) {
            return None;
        }
        self.attempt(|p| {
            p.bump();
            let mut out = vec![];
            loop {
                out.push(p.ty()?);
                if !p.eat(Punct::Comma) {
                    break;
                }
            }
            if !p.eat_gt() {
                return Err(());
            }
            // Type arguments are only taken directly before a call's `(`
            // (section 16), before a `.` as in `stmt<_>.prepare(…)`, or
            // before `;`, `,` or `)` as in `id<int>` used as a value, where
            // `>` cannot have been a comparison.
            if !p.at(Punct::LParen)
                && !p.at(Punct::Dot)
                && !p.at(Punct::Semi)
                && !p.at(Punct::Comma)
                && !p.at(Punct::RParen)
            {
                return Err(());
            }
            Ok(out)
        })
    }
}
