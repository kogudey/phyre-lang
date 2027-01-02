//! Declarations (section 4 and section 16, "Declarations").

use super::{PResult, Parser};
use crate::ast::*;
use crate::token::*;

impl Parser {
    pub(crate) fn annotations(&mut self) -> PResult<Vec<Annotation>> {
        let mut out = vec![];
        while self.at(Punct::At) {
            let lo = self.bump().span;
            let name = self.qualified()?;
            let mut names = vec![];
            let mut value = None;
            let args = if self.at(Punct::LParen) && name.to_string() == "holds" {
                // `@holds(target, method, …)` names things instead of
                // setting fields (section 9.6).
                names = self.comma_list(Punct::LParen, Punct::RParen, |p| p.member_name())?;
                None
            } else if self.at(Punct::LParen)
                && matches!(self.peek_at(1), TokenKind::Str(_) | TokenKind::RawStr(_))
            {
                // A value first, then any named arguments:
                // `@embed("/assets/app.ico", max: 1024)` (section 13.1).
                self.bump();
                value = Some(self.expr()?);
                let mut rest = vec![];
                while self.at(Punct::Comma) {
                    self.bump();
                    if self.at(Punct::RParen) {
                        break;
                    }
                    rest.push(self.field_init()?);
                }
                self.expect(Punct::RParen)?;
                Some(rest)
            } else if self.at(Punct::LParen) {
                Some(self.comma_list(Punct::LParen, Punct::RParen, |p| p.field_init())?)
            } else {
                None
            };
            out.push(Annotation {
                name,
                value,
                args,
                names,
                span: self.since(lo),
            });
        }
        Ok(out)
    }

    pub(crate) fn item(&mut self) -> PResult<Item> {
        let lo = self.span();
        let doc = self.tok().doc.clone();
        let annotations = self.annotations()?;
        let public = self.at_kw(Kw::Public);
        if public {
            self.bump();
        }
        // `export c fn` (section 15.6).
        let mut export_c = None;
        if self.at_kw(Kw::Export) {
            let elo = self.span();
            self.bump();
            if matches!(self.peek(), TokenKind::Ident(w) if w == "c") {
                self.bump();
                export_c = Some(self.since(elo));
                if !self.at_kw(Kw::Fn) || self.at_n(1, Punct::LParen) {
                    self.error_expected("`fn` after `export c`");
                    return Err(());
                }
            } else {
                self.error_at(
                    self.since(elo),
                    "`export` is written `export c fn`, to make a function callable from C",
                );
                return Err(());
            }
        }
        let kind = match self.peek().clone() {
            TokenKind::Keyword(Kw::Static) if !self.at_n(1, Punct::LBrace) => {
                ItemKind::Static(self.module_var()?)
            }
            TokenKind::Keyword(Kw::Fn) if !self.at_n(1, Punct::LParen) => {
                ItemKind::Fn(self.fn_decl(true)?)
            }
            TokenKind::Keyword(Kw::Const) => ItemKind::Const(self.const_decl()?),
            TokenKind::Keyword(Kw::Record) => {
                ItemKind::Record(self.record_decl(RecordKind::Plain)?)
            }
            TokenKind::Keyword(Kw::Error) if self.at_kw_n(1, Kw::Record) => {
                self.bump();
                ItemKind::Record(self.record_decl(RecordKind::Error)?)
            }
            TokenKind::Ident(ref w) if w == "attribute" && self.at_kw_n(1, Kw::Record) => {
                self.bump();
                ItemKind::Record(self.record_decl(RecordKind::Attribute)?)
            }
            TokenKind::Keyword(Kw::Abstract | Kw::Final | Kw::Class | Kw::Resource) => {
                ItemKind::Class(self.class_decl()?)
            }
            TokenKind::Keyword(Kw::Interface) => self.interface_decl()?,
            TokenKind::Keyword(Kw::Enum) => ItemKind::Enum(self.enum_decl()?),
            TokenKind::Keyword(Kw::Type)
                if matches!(self.peek_at(1), TokenKind::Ident(_)) && self.at_n(2, Punct::Eq) =>
            {
                self.bump();
                let name = self.ident()?;
                self.expect(Punct::Eq)?;
                let ty = self.ty()?;
                self.expect_semi()?;
                ItemKind::TypeAlias(TypeAlias {
                    name,
                    ty,
                    span: self.since(lo),
                })
            }
            TokenKind::Keyword(Kw::Extern) => ItemKind::Extern(self.extern_block()?),
            TokenKind::Keyword(Kw::Extend) => ItemKind::Extend(self.extend_decl()?),
            TokenKind::Keyword(Kw::Test)
                if matches!(self.peek_at(1), TokenKind::Str(_) | TokenKind::RawStr(_)) =>
            {
                self.bump();
                let name = match self.bump().kind {
                    TokenKind::Str(parts) => {
                        if parts.iter().any(|p| matches!(p, StrPart::Interp(_))) {
                            self.error_at(
                                self.prev_span(),
                                "a test name cannot interpolate values",
                            );
                        }
                        parts
                            .into_iter()
                            .map(|p| match p {
                                StrPart::Text(t) => t,
                                StrPart::Interp(_) => String::new(),
                            })
                            .collect()
                    }
                    TokenKind::RawStr(s) => s,
                    _ => unreachable!(),
                };
                let body = self.block()?;
                ItemKind::Test(TestDecl { name, body })
            }
            _ => {
                // Variables are declarations too, so `public shared int n;`
                // and annotated variables are items; other statements are not.
                let marked = !annotations.is_empty() || public;
                if marked
                    && !(self.at_kw(Kw::Shared) || self.at_kw(Kw::Auto) || self.at_type_start())
                {
                    self.error_expected("a declaration after the annotation or `public`");
                    return Err(());
                }
                let s = self.stmt()?;
                if marked && !matches!(s.kind, StmtKind::Var(_)) {
                    self.error_at(s.span, "only a declaration can be `public` or annotated");
                }
                ItemKind::Stmt(s)
            }
        };
        Ok(Item {
            doc,
            annotations,
            public,
            export_c,
            kind,
            span: self.since(lo),
        })
    }

    pub(crate) fn params(&mut self) -> PResult<Vec<Param>> {
        self.comma_list(Punct::LParen, Punct::RParen, |p| p.param())
    }

    pub(crate) fn modifiers(&mut self, allow_extern: bool) -> Modifiers {
        let mut out = vec![];
        loop {
            if self.at_kw(Kw::Weak) {
                self.error_here("`weak` is a reserved word with no meaning; leave it out");
                self.bump();
                continue;
            }
            // `private(set)` and `protected(set)`; `set` is a keyword only
            // here (section 9.2).
            let set_form = self.at_n(1, Punct::LParen)
                && matches!(self.peek_at(2), TokenKind::Ident(w) if w == "set")
                && self.at_n(3, Punct::RParen);
            if set_form && self.at_kw(Kw::Public) {
                self.error_here("`public(set)` says nothing, since a property anyone may read may also be set by anyone unless it says `private(set)` or `protected(set)` (section 9.2)");
            }
            if set_form && (self.at_kw(Kw::Private) || self.at_kw(Kw::Protected) || self.at_kw(Kw::Public)) {
                let m = if self.at_kw(Kw::Private) {
                    Some(Modifier::PrivateSet)
                } else if self.at_kw(Kw::Protected) {
                    Some(Modifier::ProtectedSet)
                } else {
                    None
                };
                let lo = self.bump().span;
                self.bump();
                self.bump();
                let hi = self.bump().span;
                if let Some(m) = m {
                    let sp = lo.to(hi);
                    if out.iter().any(|(x, _)| matches!(x, Modifier::PrivateSet | Modifier::ProtectedSet)) {
                        self.error_at(sp, "a property has one `private(set)` or `protected(set)`");
                    }
                    out.push((m, sp));
                }
                continue;
            }
            let m = match self.peek() {
                TokenKind::Keyword(Kw::Public) => Modifier::Public,
                TokenKind::Keyword(Kw::Protected) => Modifier::Protected,
                TokenKind::Keyword(Kw::Private) => Modifier::Private,
                TokenKind::Keyword(Kw::Static) if !self.at_n(1, Punct::LBrace) => Modifier::Static,
                TokenKind::Keyword(Kw::Readonly) => Modifier::Readonly,
                TokenKind::Keyword(Kw::Abstract) => Modifier::Abstract,
                TokenKind::Keyword(Kw::Final) => Modifier::Final,
                TokenKind::Keyword(Kw::Shared) => Modifier::Shared,
                TokenKind::Keyword(Kw::Move) => Modifier::Move,
                // Contextual, and only when a type and a name follow.
                // `out int x` and `keeps list<int> xs` use the modifier;
                // in `out x` the word is the parameter's type.
                TokenKind::Ident(w)
                    if allow_extern
                        && matches!(w.as_str(), "mutates" | "out" | "keeps")
                        && self.contextual_modifier_follows() =>
                {
                    match w.as_str() {
                        "mutates" => Modifier::Mutates,
                        "out" => Modifier::Out,
                        _ => Modifier::Keeps,
                    }
                }
                _ => break,
            };
            let sp = self.bump().span;
            if out.iter().any(|(x, _)| *x == m) {
                self.error_at(sp, format!("`{}` is written twice", m.as_str()));
            }
            out.push((m, sp));
        }
        Modifiers(out)
    }

    fn contextual_modifier_follows(&self) -> bool {
        let starts_type = matches!(
            self.peek_at(1),
            TokenKind::Ident(_)
                | TokenKind::Punct(
                    Punct::Question
                        | Punct::QuestionQuestion
                        | Punct::Bang
                        | Punct::Tilde
                        | Punct::LParen
                )
                | TokenKind::Keyword(Kw::Fn | Kw::Null | Kw::Undefined | Kw::Error)
        );
        let word_is_type = matches!(self.peek_at(1), TokenKind::Ident(_))
            && matches!(
                self.peek_at(2),
                TokenKind::Punct(Punct::Comma | Punct::RParen | Punct::Eq | Punct::Ellipsis)
            );
        starts_type && !word_is_type
    }

    /// `{modifier} type [...] name [= default]`
    fn param(&mut self) -> PResult<Param> {
        let lo = self.span();
        let modifiers = self.modifiers(true);
        let ty = self.ty()?;
        let variadic = self.eat(Punct::Ellipsis);
        let name = self.ident()?;
        let default = if self.eat(Punct::Eq) {
            Some(self.expr()?)
        } else {
            None
        };
        Ok(Param {
            modifiers,
            ty,
            variadic,
            name,
            default,
            span: self.since(lo),
        })
    }

    /// `fn name<T>(params): type { body }`; with `allow_signature`, a `;`
    /// may stand in place of the body.
    pub(crate) fn fn_decl(&mut self, require_body: bool) -> PResult<FnDecl> {
        self.fn_decl_named(require_body, false)
    }

    /// A function; a method (`member`) may be named with a keyword, since
    /// it is only ever reached after `.`, as in `child.wait()`.
    pub(crate) fn fn_decl_named(&mut self, require_body: bool, member: bool) -> PResult<FnDecl> {
        let lo = self.expect_kw(Kw::Fn)?;
        let name = if member {
            self.member_name()?
        } else {
            self.ident()?
        };
        let type_params = self.type_params()?;
        let params = self.params()?;
        let ret = if self.eat(Punct::Colon) {
            Some(self.ty()?)
        } else {
            None
        };
        let body = if self.at(Punct::Semi) && !require_body {
            self.bump();
            None
        } else {
            Some(self.for_fn(&name.name, |p| p.block())?)
        };
        Ok(FnDecl {
            name,
            type_params,
            params,
            ret,
            body,
            span: self.since(lo),
        })
    }

    fn record_decl(&mut self, kind: RecordKind) -> PResult<RecordDecl> {
        let lo = self.expect_kw(Kw::Record)?;
        let name = self.ident()?;
        let type_params = self.type_params()?;
        let members = self.members_of(&name)?;
        Ok(RecordDecl {
            kind,
            name,
            type_params,
            members,
            span: self.since(lo),
        })
    }

    fn class_decl(&mut self) -> PResult<ClassDecl> {
        let lo = self.span();
        let mut is_abstract = false;
        let mut is_final = false;
        loop {
            if self.eat_kw(Kw::Abstract) {
                is_abstract = true;
            } else if self.eat_kw(Kw::Final) {
                is_final = true;
            } else {
                break;
            }
        }
        let kind = if self.eat_kw(Kw::Resource) {
            ClassKind::Resource
        } else {
            self.expect_kw(Kw::Class)?;
            ClassKind::Class
        };
        let name = self.ident()?;
        let type_params = self.type_params()?;
        let extends = if self.eat_kw(Kw::Extends) {
            Some(self.ty()?)
        } else {
            None
        };
        let mut implements = vec![];
        if self.eat_kw(Kw::Implements) {
            implements.push(self.ty()?);
            while self.eat(Punct::Comma) {
                implements.push(self.ty()?);
            }
        }
        let members = self.members_of(&name)?;
        Ok(ClassDecl {
            kind,
            is_abstract,
            is_final,
            name,
            type_params,
            extends,
            implements,
            members,
            span: self.since(lo),
        })
    }

    fn interface_decl(&mut self) -> PResult<ItemKind> {
        let lo = self.expect_kw(Kw::Interface)?;
        let name = self.ident()?;
        let type_params = self.type_params()?;
        if self.at(Punct::LParen) {
            let params = self.params()?;
            let ret = if self.eat(Punct::Colon) {
                Some(self.ty()?)
            } else {
                None
            };
            self.expect_semi()?;
            return Ok(ItemKind::FnInterface(FnInterfaceDecl {
                name,
                type_params,
                params,
                ret,
                span: self.since(lo),
            }));
        }
        let methods = self.members()?;
        Ok(ItemKind::Interface(InterfaceDecl {
            name,
            type_params,
            methods,
            span: self.since(lo),
        }))
    }

    fn enum_decl(&mut self) -> PResult<EnumDecl> {
        let lo = self.expect_kw(Kw::Enum)?;
        let name = self.ident()?;
        let backing = if self.eat(Punct::Colon) {
            Some(self.ty()?)
        } else {
            None
        };
        self.expect(Punct::LBrace)?;
        let mut cases = vec![];
        while !self.at(Punct::RBrace) && !self.at_eof() {
            if self.at_elided() {
                self.bump();
                continue;
            }
            let r: PResult<EnumCase> = (|| {
                let name = self.member_name()?;
                let value = if self.eat(Punct::Eq) {
                    Some(self.expr()?)
                } else {
                    None
                };
                self.expect_semi()?;
                Ok(EnumCase { name, value })
            })();
            match r {
                Ok(c) => cases.push(c),
                Err(()) => self.recover_stmt(),
            }
        }
        self.expect(Punct::RBrace)?;
        Ok(EnumDecl {
            name,
            backing,
            cases,
            span: self.since(lo),
        })
    }

    fn extern_block(&mut self) -> PResult<ExternBlock> {
        let lo = self.expect_kw(Kw::Extern)?;
        if !self.at_word("c") {
            self.error_expected("`c` after `extern`");
            return Err(());
        }
        self.bump();
        let mut library = None;
        let mut header = None;
        loop {
            let which = if self.at_word("library") {
                1
            } else if self.at_word("header") {
                2
            } else {
                break;
            };
            self.bump();
            let s = match self.bump().kind {
                TokenKind::Str(parts) if parts.iter().all(|p| matches!(p, StrPart::Text(_))) => {
                    parts
                        .into_iter()
                        .map(|p| {
                            if let StrPart::Text(t) = p {
                                t
                            } else {
                                String::new()
                            }
                        })
                        .collect()
                }
                TokenKind::RawStr(s) => s,
                _ => {
                    self.error_at(self.prev_span(), "expected a plain string");
                    return Err(());
                }
            };
            if which == 1 {
                library = Some(s);
            } else {
                header = Some(s);
            }
        }
        self.expect(Punct::LBrace)?;
        let mut fns = vec![];
        while !self.at(Punct::RBrace) && !self.at_eof() {
            let r: PResult<ExternFn> = (|| {
                let flo = self.span();
                let noresource = if self.at_word("noresource") {
                    self.bump();
                    true
                } else {
                    false
                };
                self.expect_kw(Kw::Fn)?;
                let name = self.ident()?;
                let params = self.params()?;
                let ret = if self.eat(Punct::Colon) {
                    Some(self.ty()?)
                } else {
                    None
                };
                self.expect_semi()?;
                let span = self.since(flo);
                Ok(ExternFn {
                    noresource,
                    decl: FnDecl {
                        name,
                        type_params: vec![],
                        params,
                        ret,
                        body: None,
                        span,
                    },
                    span,
                })
            })();
            match r {
                Ok(f) => fns.push(f),
                Err(()) => self.recover_stmt(),
            }
        }
        self.expect(Punct::RBrace)?;
        Ok(ExternBlock {
            library,
            header,
            fns,
            span: self.since(lo),
        })
    }

    fn extend_decl(&mut self) -> PResult<ExtendDecl> {
        let lo = self.expect_kw(Kw::Extend)?;
        let type_params = self.type_params()?;
        let target = self.ty()?;
        let methods = self.members()?;
        Ok(ExtendDecl {
            type_params,
            target,
            methods,
            span: self.since(lo),
        })
    }

    /// The members of the class or record `name`.
    fn members_of(&mut self, name: &Ident) -> PResult<Vec<Member>> {
        let old = self.in_class.replace(name.name.clone());
        let out = self.members();
        self.in_class = old;
        out
    }

    /// `{ member* }` of a record, class, resource, interface or extension.
    pub(crate) fn members(&mut self) -> PResult<Vec<Member>> {
        self.expect(Punct::LBrace)?;
        let mut out = vec![];
        while !self.at(Punct::RBrace) && !self.at_eof() {
            if self.at_elided() {
                self.bump();
                self.eat(Punct::Semi);
                continue;
            }
            let before = self.pos;
            match self.member() {
                Ok(m) => out.push(m),
                Err(()) => self.recover_stmt(),
            }
            if self.pos == before {
                self.error_expected("a member");
                self.bump();
            }
        }
        self.expect(Punct::RBrace)?;
        Ok(out)
    }

    /// `static T name = init;` or `static readonly …` at top level.
    fn module_var(&mut self) -> PResult<Member> {
        let lo = self.span();
        let mut modifiers = vec![(Modifier::Static, self.bump().span)];
        if self.at_kw(Kw::Readonly) {
            modifiers.push((Modifier::Readonly, self.bump().span));
        }
        if self.at_kw(Kw::Fn) && !self.at_n(1, Punct::LParen) {
            self.error_at(
                self.span(),
                "a top-level function needs no `static`; `static` at top level declares a module variable (section 15.3)",
            );
            return Err(());
        }
        let ty = self.ty()?;
        let name = self.ident()?;
        let init = if self.eat(Punct::Eq) {
            Some(self.for_var(Some(name.name.clone()), |p| p.expr())?)
        } else {
            None
        };
        self.expect_semi()?;
        Ok(Member {
            doc: None,
            annotations: vec![],
            modifiers: Modifiers(modifiers),
            kind: MemberKind::Field { ty, name, init },
            span: self.since(lo),
        })
    }

    fn member(&mut self) -> PResult<Member> {
        let lo = self.span();
        let doc = self.tok().doc.clone();
        let annotations = self.annotations()?;
        let modifiers = self.modifiers(false);
        let kind = match self.peek().clone() {
            // `fn(int): int name;` is a property whose type is a function type.
            TokenKind::Keyword(Kw::Fn) if !self.at_n(1, Punct::LParen) => {
                MemberKind::Method(self.fn_decl_named(false, true)?)
            }
            TokenKind::Keyword(Kw::Construct) => {
                self.bump();
                let params = self.params()?;
                let body = self.for_fn("construct", |p| p.block())?;
                MemberKind::Construct { params, body }
            }
            TokenKind::Keyword(Kw::Init) => {
                self.bump();
                MemberKind::Init(self.for_fn("init", |p| p.block())?)
            }
            TokenKind::Keyword(Kw::Static) => {
                self.bump();
                MemberKind::StaticBlock(self.for_fn("static", |p| p.block())?)
            }
            TokenKind::Keyword(Kw::Destruct) => {
                self.bump();
                MemberKind::Destruct(self.for_fn("destruct", |p| p.block())?)
            }
            TokenKind::Keyword(Kw::Const) => MemberKind::Const(self.const_decl()?),
            TokenKind::Keyword(Kw::Use) => {
                self.bump();
                let d = match self.bump().kind {
                    TokenKind::Dsl(d) => d,
                    _ => {
                        self.error_at(
                            self.prev_span(),
                            "expected a `<:name … :>` block after `use`",
                        );
                        return Err(());
                    }
                };
                self.expect_semi()?;
                MemberKind::Use(d)
            }
            _ => {
                let ty = self.ty()?;
                let name = self.ident()?;
                let init = if self.eat(Punct::Eq) {
                    Some(self.for_var(Some(name.name.clone()), |p| p.expr())?)
                } else {
                    None
                };
                self.expect_semi()?;
                MemberKind::Field { ty, name, init }
            }
        };
        Ok(Member {
            doc,
            annotations,
            modifiers,
            kind,
            span: self.since(lo),
        })
    }
}
