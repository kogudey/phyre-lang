//! Expressions (section 5) and the narrowing that conditions give (section 7).

use super::facts::merge_seq;
use super::{BodyCx, Checker, Fact, Facts, Global, Owner, Slot};
use crate::hir::{self, Builtin, ExprKind, InterpPart, LocalId, Place};
use crate::types::{FloatTy, Handle, IntTy, Ty, TyId, Types};
use ppl_syntax::ast::{self, BinaryOp, UnaryOp};
use ppl_syntax::span::Span;
use ppl_syntax::token::{FloatSuffix, IntSuffix, StrPart};

pub(crate) fn mk(kind: ExprKind, ty: TyId, span: Span) -> hir::Expr {
    hir::Expr { kind, ty, span }
}

pub(crate) fn unknown(span: Span) -> hir::Expr {
    mk(ExprKind::Bool(false), Types::UNKNOWN, span)
}

/// Strips parentheses.
pub(crate) fn unparen(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(x) => unparen(x),
        _ => e,
    }
}

/// An integer or float literal with no suffix, possibly negated, whose type
/// the context decides.
pub(crate) fn untyped_literal(e: &ast::Expr) -> bool {
    match &unparen(e).kind {
        ast::ExprKind::Int { suffix: None, .. } | ast::ExprKind::Float { suffix: None, .. } => true,
        ast::ExprKind::Unary {
            op: UnaryOp::Neg | UnaryOp::Plus,
            expr,
        } => untyped_literal(expr),
        _ => false,
    }
}

fn int_suffix_ty(s: IntSuffix) -> IntTy {
    match s {
        IntSuffix::I8 => IntTy::I8,
        IntSuffix::I16 => IntTy::I16,
        IntSuffix::I32 => IntTy::I32,
        IntSuffix::I64 => IntTy::I64,
        IntSuffix::U8 => IntTy::U8,
        IntSuffix::U16 => IntTy::U16,
        IntSuffix::U32 => IntTy::U32,
        IntSuffix::U64 => IntTy::U64,
    }
}

/// The path in a string's `{a.b.c}` as an expression.
pub(crate) fn interp_expr(path: &[(String, Span)]) -> ast::Expr {
    let first = if path[0].0 == "this" {
        ast::ExprKind::This
    } else {
        ast::ExprKind::Ident(path[0].0.clone())
    };
    let mut e = ast::Expr {
        kind: first,
        span: path[0].1,
    };
    for (name, sp) in &path[1..] {
        let whole = e.span.to(*sp);
        e = ast::Expr {
            kind: ast::ExprKind::Member {
                object: Box::new(e),
                name: ast::Ident {
                    name: name.clone(),
                    span: *sp,
                },
            },
            span: whole,
        };
    }
    e
}

impl<'a> Checker<'a> {
    /// Converts `x` to type `to`, reporting an error when it does not fit.
    pub(crate) fn coerce(&mut self, x: hir::Expr, to: TyId) -> hir::Expr {
        if x.ty == to || to == Types::UNKNOWN || x.ty == Types::UNKNOWN {
            return x;
        }
        if self.types.assignable(x.ty, to) {
            let span = x.span;
            return mk(ExprKind::Coerce(Box::new(x)), to, span);
        }
        let (from_s, to_s) = (self.types.show(x.ty), self.types.show(to));
        let mut d = ppl_syntax::diag::Diagnostic::error(
            x.span,
            format!("expected `{}`, found `{}`", to_s, from_s),
        );
        if x.ty == Types::VOID {
            d = ppl_syntax::diag::Diagnostic::error(
                x.span,
                "this has no value; its type is `void`",
            );
        } else if self.types.is_union(x.ty)
            && self
                .types
                .members(x.ty)
                .iter()
                .any(|&m| self.types.assignable(m, to))
        {
            d = d.note("narrow it first with `is` or `try` (section 7)");
        } else if self.types.is_numeric(x.ty) && self.types.is_numeric(to) {
            d = d.note(format!(
                "only lossless widening is implicit; write `{}(…)` to convert (section 3.11)",
                to_s
            ));
        }
        self.diags.push(d);
        mk(
            ExprKind::Coerce(Box::new(x)),
            Types::UNKNOWN,
            Span::default(),
        )
    }

    /// Checks an expression; `expected` guides literals, `[]`, `null` and
    /// the branches of `?:` and `if`, but does not convert.
    pub(crate) fn expr(
        &mut self,
        cx: &mut BodyCx,
        e: &ast::Expr,
        expected: Option<TyId>,
    ) -> hir::Expr {
        let old = self.enter_mod(e.span);
        let mut out = self.expr_here(cx, e, expected);
        self.c_pointer_seen(&mut out);
        self.cur_mod = old;
        if out.ty != Types::UNKNOWN {
            self.index.types.entry(e.span).or_insert(out.ty);
        }
        out
    }

    /// An operand of a unary operator: `expected` guides its literals, but
    /// does not widen it, since `~x` and `-x` have the type of `x`
    /// (section 5.7).
    fn unary_operand(
        &mut self,
        cx: &mut BodyCx,
        e: &ast::Expr,
        expected: Option<TyId>,
    ) -> hir::Expr {
        cx.own_type = true;
        self.expr(cx, e, expected)
    }

    fn expr_here(&mut self, cx: &mut BodyCx, e: &ast::Expr, expected: Option<TyId>) -> hir::Expr {
        use ast::ExprKind as A;
        let span = e.span;
        let own_type = std::mem::take(&mut cx.own_type);
        // A `shared` variable passed to a `shared` parameter is passed
        // itself, not its data (section 11.4).
        if let (A::Ident(n), Some(t)) = (&e.kind, expected) {
            if matches!(self.types.handle_of(t), Some((Handle::Shared, _))) {
                if let Some(l) = cx.lookup(n) {
                    if matches!(
                        self.types.handle_of(cx.declared_ty(l)),
                        Some((Handle::Shared, _))
                    ) {
                        return self.read_local(cx, l, span);
                    }
                }
            }
        }
        match &e.kind {
            A::Paren(x) if self.made.contains_key(&span) => self.made_value(cx, x, span),
            A::Paren(x) => {
                cx.own_type = own_type;
                self.expr(cx, x, expected)
            }
            A::Int { value, suffix } => self.int_literal(*value, *suffix, false, expected, span),
            A::Float { text, suffix } => self.float_literal(text, *suffix, false, expected, span),
            A::Duration { value, unit } => match value.checked_mul(unit.nanos()) {
                Some(n) if n <= i64::MAX as u128 => {
                    mk(ExprKind::Duration(n as i64), Types::DURATION, span)
                }
                _ => {
                    self.error(
                        span,
                        "this duration is too long; the limit is about 292 years",
                    );
                    unknown(span)
                }
            },
            A::Bool(b) => mk(ExprKind::Bool(*b), Types::BOOL, span),
            A::Null => mk(ExprKind::Null, Types::NULL, span),
            A::Undefined => mk(ExprKind::Undefined, Types::UNDEFINED, span),
            A::Str(parts) => self.string_literal(cx, parts, span),
            A::RawStr(s) => mk(ExprKind::Str(s.clone()), Types::STRING, span),
            A::Bytes(b) => mk(ExprKind::Bytes(b.clone()), Types::BYTES, span),
            A::Ident(name) => self.ident(cx, name, span),
            A::Unary { op, expr } => self.unary(cx, *op, expr, expected, span),
            A::Binary {
                op: BinaryOp::And | BinaryOp::Or,
                ..
            } => self.cond(cx, e).0,
            A::Binary {
                op: BinaryOp::Coalesce,
                lhs,
                rhs,
            } => self.coalesce(cx, lhs, rhs, span),
            A::Binary { op, lhs, rhs } => self.binary(cx, *op, lhs, rhs, span),
            A::Is { .. } => self.cond(cx, e).0,
            A::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let (c, t_facts, f_facts) = self.cond(cx, cond);
                let c = self.need_bool(c);
                let start = cx.flow.clone();
                self.apply(cx, &t_facts);
                cx.own_type = own_type;
                let a = self.expr(cx, then, expected);
                let end = std::mem::replace(&mut cx.flow, start.clone());
                self.apply(cx, &f_facts);
                cx.own_type = own_type;
                let b = self.expr(cx, otherwise, expected);
                // What a branch ends stays ended after the `?:`.
                self.may_have_run(cx, start.clone());
                let other = std::mem::replace(&mut cx.flow, end);
                self.may_have_run(cx, start);
                let end = std::mem::take(&mut cx.flow);
                cx.flow = self.join(end, other);
                let wanted = if own_type {
                    self.types.common(a.ty, b.ty).or(expected)
                } else {
                    expected
                };
                let ty = match wanted
                    .filter(|&x| self.types.assignable(a.ty, x) && self.types.assignable(b.ty, x))
                {
                    Some(x) => x,
                    None => match self.types.common(a.ty, b.ty) {
                        Some(t) => t,
                        None => {
                            let (sa, sb) = (self.types.show(a.ty), self.types.show(b.ty));
                            self.error(
                                span,
                                format!(
                                    "the branches of `?:` have different types, `{}` and `{}`",
                                    sa, sb
                                ),
                            );
                            Types::UNKNOWN
                        }
                    },
                };
                let a = self.coerce(a, ty);
                let b = self.coerce(b, ty);
                mk(
                    ExprKind::Ternary(Box::new(c), Box::new(a), Box::new(b)),
                    ty,
                    span,
                )
            }
            A::Member { object, name } => self.member(cx, object, name, span),
            A::Call {
                callee,
                type_args,
                args,
            } => self.call(cx, callee, type_args, args, expected, span),
            A::Index { object, index } => {
                let o = self.expr(cx, object, None);
                if o.ty == Types::UNKNOWN {
                    return unknown(span);
                }
                if o.ty == Types::BYTES {
                    // `b[i]` is a byte, and panics out of range (section 3.2).
                    let i = self.expr(cx, index, Some(Types::INT));
                    let i = self.coerce(i, Types::INT);
                    let byte = self.types.int(crate::types::IntTy::U8);
                    return mk(
                        ExprKind::Builtin(Builtin::Prim(hir::PrimOp::ByteAt), vec![o, i]),
                        byte,
                        span,
                    );
                }
                if o.ty != Types::STRING {
                    return self.index_expr(cx, o, index, span);
                }
                let i = self.expr(cx, index, Some(Types::INT));
                let i = self.coerce(i, Types::INT);
                mk(
                    ExprKind::Builtin(Builtin::StrIndex, vec![o, i]),
                    Types::STRING,
                    span,
                )
            }
            A::With { object, fields } => self.with(cx, object, fields, span),
            A::Try(x, tail) => self.try_expr(cx, x, tail.as_deref(), span),
            A::OptChain { object, rest } => self.opt_chain(cx, object, rest, span),
            A::ChainHole => match self.chain_hole.last() {
                Some(h) => h.clone(),
                None => unknown(span),
            },
            A::Slice { object, start, end } => {
                self.slice_expr(cx, object, start.as_deref(), end.as_deref(), span)
            }
            A::Move(x) => {
                let v = self.expr(cx, x, expected);
                let t = v.ty;
                mk(ExprKind::Move(Box::new(v)), t, span)
            }
            A::Match { subject, arms } => {
                let m = self.match_(cx, subject, arms, expected, own_type, false, span);
                let ty = m.1;
                mk(ExprKind::Match(Box::new(m.0)), ty, span)
            }
            A::Check {
                binding,
                subject,
                arms,
            } => {
                let c = self.check_(
                    cx,
                    binding.as_ref(),
                    subject,
                    arms,
                    expected,
                    own_type,
                    false,
                    span,
                );
                let ty = c.1;
                mk(ExprKind::Check(Box::new(c.0)), ty, span)
            }
            A::Array(items) => self.array_lit(cx, items, expected, span),
            A::Map(entries) => self.map_lit(cx, entries, expected, span),
            A::This => self.this_expr(cx, span),
            A::Parent => {
                self.error(
                    span,
                    "`parent` can only be used to call a method, as in `parent.name(…)`",
                );
                unknown(span)
            }
            A::New {
                class,
                type_args,
                args,
            } => self.new_expr(cx, class, type_args, args, expected, span),
            A::Closure(c) => {
                let x = self.closure(cx, c, expected, span);
                self.closure_captures_ok(&x);
                x
            }
            A::Spawn(inner) => self.spawn_call(cx, inner, span),
            A::SpawnBlock { body, captures } => self.spawn_block(cx, body, captures, span),
            A::Wait(inner) => self.wait_expr(cx, inner, span),
            A::Lock(h, body) => self.lock_try(cx, h, body, span),
            A::Dsl(d) => self.dsl_value(d, span),
            A::Generic { base, type_args } => {
                if let A::Ident(n) = &unparen(base).kind {
                    if cx.lookup(n).is_none() {
                        match self.global(n) {
                            Some(Global::Generic(g)) => {
                                return self.generic_ref(cx, g, type_args, span);
                            }
                            Some(Global::GenericClass(g)) => {
                                // A mistake in the type arguments is
                                // reported by the use itself.
                                if self.generic_class_use(g, type_args, span).is_some() {
                                    self.unsupported(span, "class values (`type<T>`)");
                                }
                                return unknown(span);
                            }
                            _ => {}
                        }
                    }
                }
                self.unsupported(span, "generic types");
                unknown(span)
            }
            A::Elided | A::Error => unknown(span),
        }
    }

    // ------------------------------------------------------------ literals

    fn int_literal(
        &mut self,
        value: u128,
        suffix: Option<IntSuffix>,
        negative: bool,
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        // An unsuffixed literal takes the integer or float type the context
        // expects when its value fits; otherwise it is an `int`.
        let ty = match suffix {
            Some(s) => self.types.int(int_suffix_ty(s)),
            None => match expected.map(|t| self.literal_target(t, true)) {
                Some(Some(t)) => t,
                _ => Types::INT,
            },
        };
        if let Ty::Float(_) = self.types.get(ty) {
            let v = value as f64;
            let v = if negative && value != 0 { -v } else { v };
            return mk(ExprKind::Float(v), ty, span);
        }
        let it = self.types.int_ty(ty).unwrap();
        // A literal has up to 128 bits, so it may not fit an `i128`.
        let v = i128::try_from(value)
            .ok()
            .map(|v| if negative { -v } else { v });
        match v.filter(|v| (it.min()..=it.max()).contains(v)) {
            Some(v) => mk(ExprKind::Int(v), ty, span),
            None => {
                let s = self.types.show(ty);
                let sign = if negative && value != 0 { "-" } else { "" };
                self.error(span, format!("{}{} does not fit in `{}`", sign, value, s));
                unknown(span)
            }
        }
    }

    fn float_literal(
        &mut self,
        text: &str,
        suffix: Option<FloatSuffix>,
        negative: bool,
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let ty = match suffix {
            Some(FloatSuffix::F32) => self.types.float(FloatTy::F32),
            Some(FloatSuffix::F64) => Types::FLOAT,
            None => match expected.map(|t| self.literal_target(t, false)) {
                Some(Some(t)) => t,
                _ => Types::FLOAT,
            },
        };
        // Read as the type it has, so a `float32` is rounded once.
        let text = text.replace('_', "");
        let single = self.types.get(ty) == &Ty::Float(FloatTy::F32);
        let mut v: f64 = if single {
            text.parse::<f32>().unwrap_or(0.0) as f64
        } else {
            text.parse().unwrap_or(0.0)
        };
        if negative {
            v = -v;
        }
        if v.is_infinite() {
            let name = if single { "float32" } else { "float" };
            self.error(span, format!("this number is too large for a {}", name));
        }
        mk(ExprKind::Float(v), ty, span)
    }

    /// The type an unsuffixed literal takes when `t` is expected: `t` itself
    /// when it is numeric, or the one numeric member of a union such as `?int8`.
    fn literal_target(&self, t: TyId, is_int: bool) -> Option<TyId> {
        let fits = |m: TyId| match self.types.get(m) {
            Ty::Int(_) => is_int,
            Ty::Float(_) => true,
            _ => false,
        };
        let ms: Vec<TyId> = self
            .types
            .members(t)
            .into_iter()
            .filter(|&m| fits(m))
            .collect();
        if ms.len() == 1 {
            Some(ms[0])
        } else {
            None
        }
    }

    /// The code that a plugin returned for a DSL block. It must have the
    /// type that the block's mode or the block itself gives (section 14.9);
    /// if not, the mistake is the plugin's.
    fn made_value(&mut self, cx: &mut BodyCx, x: &ast::Expr, span: Span) -> hir::Expr {
        let b = self.made[&span];
        let mode = self.resolve_ty(&b.mode_type);
        let ty = match &b.own_type {
            Some(t) => self.resolve_ty(t),
            None => mode,
        };
        let known = mode != Types::UNKNOWN && ty != Types::UNKNOWN;
        if known && ty != mode && !self.types.assignable(ty, mode) {
            let (t, m) = (self.types.show(ty), self.types.show(mode));
            self.error(
                span,
                format!(
                    "the plugin `{}` gave this block the type `{}`, which is not the `{}` of its mode; this is a mistake in the plugin (section 14.9)",
                    b.plugin, t, m
                ),
            );
            return unknown(span);
        }
        let x = self.expr(cx, x, Some(ty));
        if known && x.ty != Types::UNKNOWN && x.ty != ty && !self.types.assignable(x.ty, ty) {
            let (got, t) = (self.types.show(x.ty), self.types.show(ty));
            self.error(
                span,
                format!(
                    "the plugin `{}` returned code of type `{}` for a block of type `{}`; this is a mistake in the plugin (section 14.9)",
                    b.plugin, got, t
                ),
            );
            return unknown(span);
        }
        // What is wrong with its use is said about the block.
        let mut x = self.coerce(x, ty);
        x.span = span;
        x
    }

    /// A DSL block in value position that has no code from a plugin: a
    /// `txt` block, which the compiler handles itself (section 14.6), or
    /// one that was not or could not be handled.
    fn dsl_value(&mut self, d: &ppl_syntax::token::DslToken, span: Span) -> hir::Expr {
        if d.name != "txt" {
            // A plugin that failed has said so.
            if !self.failed_blocks.contains(&span) {
                let what = if ["css", "html", "regex", "shell", "sql", "ui"].contains(&d.name.as_str()) {
                    "its plugin: install it with `tools/install.sh` of pplc's sources, or name one"
                } else {
                    "a plugin: name one"
                };
                self.error(
                    span,
                    format!(
                        "the `{}` DSL needs {} with `-dsl:{} <path>`, or under `[dsl]` in project.ini (section 14.4)",
                        d.name, what, d.name
                    ),
                );
            }
            return unknown(span);
        }
        if d.modes.len() == 1 && d.modes[0] == "src" {
            // The file's text as it is (section 14.1).
            return match self.txt_src(d, span) {
                Some(text) => mk(ExprKind::Str(text), Types::STRING, span),
                None => unknown(span),
            };
        }
        if !d.modes.is_empty() {
            self.error(span, "a `txt` block takes no modes but `src` (sections 14.1 and 14.6)");
            return unknown(span);
        }
        match d.txt_value() {
            Ok(text) => mk(ExprKind::Str(text), Types::STRING, span),
            Err(at) => {
                let lo = d.text_span.lo as usize + at;
                let hi = d.text_span.hi as usize;
                let line_end = d.text[at..].find('\n').map_or(hi, |n| lo + n);
                self.error(
                    Span::new(d.text_span.file, lo, line_end.max(lo + 1).min(hi)),
                    "this line starts left of the closing `:>`; each line of a `txt` block starts with the closing line's indentation, which is then removed (section 14.6)",
                );
                unknown(span)
            }
        }
    }

    fn string_literal(&mut self, cx: &mut BodyCx, parts: &[StrPart], span: Span) -> hir::Expr {
        if parts.iter().all(|p| matches!(p, StrPart::Text(_))) {
            let s: String = parts
                .iter()
                .map(|p| {
                    if let StrPart::Text(t) = p {
                        t.as_str()
                    } else {
                        ""
                    }
                })
                .collect();
            return mk(ExprKind::Str(s), Types::STRING, span);
        }
        let mut out = vec![];
        for p in parts {
            match p {
                StrPart::Text(t) => out.push(InterpPart::Text(t.clone())),
                StrPart::Interp(path) => {
                    let e = interp_expr(path);
                    let x = self.expr(cx, &e, None);
                    let x = self.as_text(x);
                    if x.ty != Types::UNKNOWN && !self.types.is_printable(x.ty) {
                        let s = self.types.show(x.ty);
                        if self.types.is_union(x.ty) {
                            self.error(
                                e.span,
                                format!("`{}` must be narrowed before it is interpolated", s),
                            );
                        } else {
                            self.error(e.span, format!("a `{}` cannot be interpolated; only primitives can (section 3.2)", s));
                        }
                    }
                    out.push(InterpPart::Value(x));
                }
            }
        }
        mk(ExprKind::Interp(out), Types::STRING, span)
    }

    // ------------------------------------------------------------ names

    fn ident(&mut self, cx: &mut BodyCx, name: &str, span: Span) -> hir::Expr {
        if let Some(l) = cx.lookup(name) {
            if matches!(
                self.types.handle_of(cx.declared_ty(l)),
                Some((Handle::Shared, _))
            ) {
                return self.shared_read(cx, l, span);
            }
            return self.read_local(cx, l, span);
        }
        if name.starts_with("__") && self.modules[self.cur_mod].name == "std.reflect" {
            if let Some(e) = self.reflect_name(name, span) {
                return e;
            }
        }
        if (name.starts_with("__fdefault_") || name.starts_with("__pdefault_"))
            && self.modules[self.cur_mod].name.starts_with("std.")
        {
            if let Some(e) = self.json_default(name, span) {
                return e;
            }
        }
        match self.global(name) {
            Some(Global::Const(c)) => {
                let ty = self.consts[c.0 as usize].ty;
                mk(ExprKind::Const(c), ty, span)
            }
            Some(Global::ModVar(i)) => {
                let (c, n) = self.modvars[i].clone();
                let n = ast::Ident { name: n.name, span };
                self.static_member(cx, c, &n, span)
            }
            Some(Global::Fn(f)) => self.fn_ref(f, span),
            Some(Global::Generic(g)) => self.generic_value_error(g, span),
            Some(Global::Iface(i)) => {
                // An interface named as a value: `type<I>`, for
                // `reflect.implementors` (section 13.3).
                let t = self.types.iface_ty(i);
                let ty = self.types.type_of(t);
                mk(ExprKind::Int(0), ty, span)
            }
            Some(
                g @ (Global::Record(_) | Global::Enum(_) | Global::Alias(_) | Global::Class(_)),
            ) => {
                // A class, record or enum named as a value: `type<T>`
                // (section 3.9). It holds nothing at run time.
                let t = match g {
                    Global::Record(r) => self.types.record_ty(r),
                    Global::Enum(e) => self.types.enum_ty(e),
                    Global::Class(c) => self.types.class_ty(c),
                    Global::Alias(a) => self.resolve_alias(a, span),
                    _ => unreachable!(),
                };
                if t == Types::UNKNOWN {
                    return unknown(span);
                }
                let ty = self.types.type_of(t);
                mk(ExprKind::Int(0), ty, span)
            }
            Some(Global::GenericClass(_)) | Some(Global::GenericIface(_)) => {
                self.unsupported(span, "generic classes and interfaces as values (`type<T>`)");
                unknown(span)
            }
            None => {
                if let Some((m, n)) = name.split_once('.') {
                    self.error(span, format!("module `{}` has no `{}`", m, n));
                } else if self.is_module_alias(name) {
                    self.error(
                        span,
                        format!(
                            "`{}` is a module; name one of its declarations, as in `{}.name`",
                            name, name
                        ),
                    );
                } else if cx.in_const {
                    self.error(span, format!("unknown constant `{}`", name));
                } else {
                    self.error(span, format!("unknown name `{}`", name));
                }
                unknown(span)
            }
        }
    }

    pub(crate) fn read_local(&mut self, cx: &mut BodyCx, l: LocalId, span: Span) -> hir::Expr {
        cx.used.insert(l);
        self.note_local(cx, l, span);
        if cx.forbidden.remove(&l) {
            let name = cx.locals[l.0 as usize].name.clone();
            self.error(span, format!("`{}` is not listed in this closure's `using (…)`, so it cannot be used here (section 10.4)", name));
        }
        if !cx.flow.assigned.contains(&l) && cx.flow.reachable {
            let name = cx.locals[l.0 as usize].name.clone();
            self.error(
                span,
                format!("`{}` may be read before it is assigned (section 4.1)", name),
            );
            // Report it once.
            cx.flow.assigned.insert(l);
        }
        let declared = cx.declared_ty(l);
        let base = mk(ExprKind::Local(l), declared, span);
        let current = cx.current_ty(l);
        if current != declared {
            mk(ExprKind::Narrow(Box::new(base)), current, span)
        } else {
            base
        }
    }

    /// Notes for editors that the name at `span` is local `l`.
    pub(crate) fn note_local(&mut self, cx: &BodyCx, l: LocalId, span: Span) {
        let local = &cx.locals[l.0 as usize];
        if local.span != Span::default()
            && local.span != span
            && local.name != "this"
            && !local.name.starts_with("_tmp")
            && !self.index.refs.iter().rev().take(4).any(|r| r.0 == span)
        {
            self.index.refs.push((span, local.span));
        }
    }

    // ------------------------------------------------------------ operators

    fn unary(
        &mut self,
        cx: &mut BodyCx,
        op: UnaryOp,
        inner: &ast::Expr,
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        match op {
            UnaryOp::Not => {
                self.cond(
                    cx,
                    &ast::Expr {
                        kind: ast::ExprKind::Unary {
                            op,
                            expr: Box::new(inner.clone()),
                        },
                        span,
                    },
                )
                .0
            }
            UnaryOp::Neg | UnaryOp::Plus => {
                let neg = op == UnaryOp::Neg;
                // Fold `-5` and `-2.5` into one literal so `-128i8` fits.
                match &unparen(inner).kind {
                    ast::ExprKind::Int { value, suffix } => {
                        return self.int_literal(*value, *suffix, neg, expected, span)
                    }
                    ast::ExprKind::Float { text, suffix } => {
                        return self.float_literal(text, *suffix, neg, expected, span)
                    }
                    _ => {}
                }
                let x = self.unary_operand(cx, inner, expected);
                if x.ty == Types::UNKNOWN {
                    return x;
                }
                if neg && self.num_elem(x.ty).is_some() {
                    return self.vec_neg(x, span);
                }
                let ok = match self.types.get(x.ty) {
                    Ty::Int(i) => i.signed() || !neg,
                    Ty::Float(_) | Ty::Duration => true,
                    _ => false,
                };
                if !ok {
                    let s = self.types.show(x.ty);
                    self.error(
                        span,
                        format!(
                            "unary `{}` does not apply to `{}`",
                            if neg { "-" } else { "+" },
                            s
                        ),
                    );
                    return unknown(span);
                }
                if !neg {
                    return x;
                }
                let ty = x.ty;
                mk(ExprKind::Unary(op, Box::new(x)), ty, span)
            }
            UnaryOp::BitNot => {
                let x = self.unary_operand(cx, inner, expected);
                if x.ty != Types::UNKNOWN && self.types.int_ty(x.ty).is_none() {
                    let s = self.types.show(x.ty);
                    self.error(span, format!("`~` needs an integer, found `{}`", s));
                    return unknown(span);
                }
                let ty = x.ty;
                mk(ExprKind::Unary(op, Box::new(x)), ty, span)
            }
            UnaryOp::PreInc | UnaryOp::PreDec | UnaryOp::PostInc | UnaryOp::PostDec => {
                let Some((place, ty)) = self.place(cx, inner, true) else {
                    return unknown(span);
                };
                if ty != Types::UNKNOWN && self.types.int_ty(ty).is_none() {
                    let s = self.types.show(ty);
                    self.error(
                        span,
                        format!("`++` and `--` need an integer, found `{}`", s),
                    );
                    return unknown(span);
                }
                if super::collections::place_has_unproven(&place) {
                    self.error(inner.span, "this index is not proven in range; prove it first, or write `try a[i] += 1;` (section 7.8)");
                    return unknown(span);
                }
                match &place {
                    Place::Local(l) if matches!(op, UnaryOp::PreInc | UnaryOp::PostInc) => {
                        self.after_increase(cx, *l)
                    }
                    Place::Local(l) => {
                        let l = *l;
                        self.forget_local(cx, l);
                    }
                    p => {
                        let p = p.clone();
                        self.after_place_write(cx, &p, ty);
                    }
                }
                mk(ExprKind::IncDec { op, place }, ty, span)
            }
        }
    }

    /// Checks two operands that must end up with one type, letting an
    /// unsuffixed literal take the other side's type.
    fn operands(
        &mut self,
        cx: &mut BodyCx,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
    ) -> (hir::Expr, hir::Expr) {
        // A literal beside an array of numbers takes the element type
        // (Numeric work, B3).
        if untyped_literal(lhs) && !untyped_literal(rhs) {
            let b = self.expr(cx, rhs, None);
            let want = self.num_elem(b.ty).unwrap_or(b.ty);
            let a = self.expr(cx, lhs, Some(want));
            (a, b)
        } else {
            let a = self.expr(cx, lhs, None);
            let want = match self.num_elem(a.ty) {
                Some(e) if untyped_literal(rhs) => e,
                _ => a.ty,
            };
            let b = self.expr(cx, rhs, Some(want));
            (a, b)
        }
    }

    fn binary(
        &mut self,
        cx: &mut BodyCx,
        op: BinaryOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let (mut a, mut b) = self.operands(cx, lhs, rhs);
        if a.ty == Types::UNKNOWN || b.ty == Types::UNKNOWN {
            return unknown(span);
        }
        if op == BinaryOp::Add {
            if a.ty == Types::STRING {
                b = self.as_text(b);
            } else if b.ty == Types::STRING {
                a = self.as_text(a);
            }
        }
        for x in [&a, &b] {
            if self.types.is_union(x.ty) {
                let s = self.types.show(x.ty);
                self.error(x.span, format!("`{}` must be narrowed with `is` or `try` before `{}` (section 7.1)", s, op.as_str()));
                return unknown(span);
            }
        }
        if self.is_vec_binary(op, a.ty, b.ty) {
            return self.vec_binary(op, a, b, span);
        }
        let (sa, sb) = (self.types.show(a.ty), self.types.show(b.ty));
        let mismatch = |c: &mut Checker| {
            c.error(
                span,
                format!("`{}` does not apply to `{}` and `{}`", op.as_str(), sa, sb),
            );
            unknown(span)
        };
        use BinaryOp::*;
        // `+` with a string on either side joins text (section 3.2).
        if op == Add && (a.ty == Types::STRING || b.ty == Types::STRING) {
            let other = if a.ty == Types::STRING { &b } else { &a };
            if !(other.ty == Types::STRING
                || matches!(
                    self.types.get(other.ty),
                    Ty::Int(_) | Ty::Float(_) | Ty::Bool
                ))
            {
                return mismatch(self);
            }
            return mk(
                ExprKind::Concat(Box::new(a), Box::new(b)),
                Types::STRING,
                span,
            );
        }
        if op == Add && a.ty == Types::BYTES && b.ty == Types::BYTES {
            return mk(
                ExprKind::Binary {
                    op,
                    operand: Types::BYTES,
                    lhs: Box::new(a),
                    rhs: Box::new(b),
                },
                Types::BYTES,
                span,
            );
        }
        // Durations: added, subtracted, scaled by an integer, compared.
        if a.ty == Types::DURATION || b.ty == Types::DURATION {
            return match op {
                Add | Sub if a.ty == b.ty => mk(
                    ExprKind::Binary {
                        op,
                        operand: Types::DURATION,
                        lhs: Box::new(a),
                        rhs: Box::new(b),
                    },
                    Types::DURATION,
                    span,
                ),
                Lt | Le | Gt | Ge | Eq | Ne | Cmp if a.ty == b.ty => {
                    let ty = if op == Cmp { Types::INT } else { Types::BOOL };
                    mk(
                        ExprKind::Binary {
                            op,
                            operand: Types::DURATION,
                            lhs: Box::new(a),
                            rhs: Box::new(b),
                        },
                        ty,
                        span,
                    )
                }
                Mul | Div if a.ty == Types::DURATION && self.types.int_ty(b.ty).is_some() => {
                    let b = self.coerce(b, Types::INT);
                    mk(
                        ExprKind::Binary {
                            op,
                            operand: Types::DURATION,
                            lhs: Box::new(a),
                            rhs: Box::new(b),
                        },
                        Types::DURATION,
                        span,
                    )
                }
                Mul if b.ty == Types::DURATION && self.types.int_ty(a.ty).is_some() => {
                    let a = self.coerce(a, Types::INT);
                    mk(
                        ExprKind::Binary {
                            op,
                            operand: Types::DURATION,
                            lhs: Box::new(b),
                            rhs: Box::new(a),
                        },
                        Types::DURATION,
                        span,
                    )
                }
                _ => mismatch(self),
            };
        }
        // Shifts keep the left side's type; the amount is any integer.
        if matches!(op, Shl | Shr) {
            if self.types.int_ty(a.ty).is_none() || self.types.int_ty(b.ty).is_none() {
                return mismatch(self);
            }
            let ty = a.ty;
            let b = self.coerce_int_amount(b);
            return mk(
                ExprKind::Binary {
                    op,
                    operand: ty,
                    lhs: Box::new(a),
                    rhs: Box::new(b),
                },
                ty,
                span,
            );
        }
        // A record with `fn compare(R other): int` is ordered by it.
        if matches!(op, Lt | Le | Gt | Ge | Cmp) && a.ty == b.ty {
            if let Ty::Record(r) = *self.types.get(a.ty) {
                if let Some(f) = self.records[r.0 as usize].compare {
                    if cx.in_const {
                        self.error(span, "a method cannot be called in a constant expression");
                    }
                    let cmp = mk(ExprKind::Call(f, vec![a, b]), Types::INT, span);
                    if op == Cmp {
                        return cmp;
                    }
                    return mk(
                        ExprKind::Binary {
                            op,
                            operand: Types::INT,
                            lhs: Box::new(cmp),
                            rhs: Box::new(mk(ExprKind::Int(0), Types::INT, span)),
                        },
                        Types::BOOL,
                        span,
                    );
                }
                let name = self.types.show(a.ty);
                self.error(
                    span,
                    format!(
                        "`{}` does not apply to `{}` and `{}`; a record is ordered when it has a method `fn compare({} other): int` (section 19.5)",
                        op.as_str(),
                        name,
                        name,
                        name
                    ),
                );
                return unknown(span);
            }
        }
        // Everything else works on one type after widening.
        let Some(t) = self.types.common(a.ty, b.ty) else {
            return mismatch(self);
        };
        let a = self.coerce(a, t);
        let b = self.coerce(b, t);
        let numeric = self.types.is_numeric(t);
        let is_int = self.types.int_ty(t).is_some();
        let result = match op {
            Pow | Mul | Div | Rem | Add | Sub if numeric => t,
            BitAnd | BitOr | BitXor if is_int => t,
            Lt | Le | Gt | Ge | Cmp if numeric || t == Types::STRING || self.is_backed_enum(t) => {
                if op == Cmp {
                    Types::INT
                } else {
                    Types::BOOL
                }
            }
            Eq | Ne if self.equatable(t) => Types::BOOL,
            _ => return mismatch(self),
        };
        mk(
            ExprKind::Binary {
                op,
                operand: t,
                lhs: Box::new(a),
                rhs: Box::new(b),
            },
            result,
            span,
        )
    }

    fn coerce_int_amount(&mut self, b: hir::Expr) -> hir::Expr {
        if b.ty == Types::INT || self.types.widens(b.ty, Types::INT) {
            self.coerce(b, Types::INT)
        } else {
            b
        }
    }

    fn is_backed_enum(&self, t: TyId) -> bool {
        matches!(self.types.get(t), Ty::Enum(e) if self.enums[e.0 as usize].backing.is_some())
    }

    /// Types `==` compares (section 5.5): not unions, not `error`.
    pub(crate) fn equatable(&self, t: TyId) -> bool {
        match self.types.get(t) {
            Ty::Union(_) | Ty::Error | Ty::Void | Ty::Never | Ty::Func(..) => false,
            Ty::Array(e) | Ty::Fixed(e, _) => self.equatable(*e),
            Ty::Map(_, v) => self.equatable(*v),
            _ => true,
        }
    }

    fn coalesce(
        &mut self,
        cx: &mut BodyCx,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let mut a = self.expr(cx, lhs, None);
        if a.ty == Types::UNKNOWN {
            return unknown(span);
        }
        // A variable narrowed by an earlier assignment is read at its
        // declared type here, so `?string s = null; s ?? ""` works.
        if let ExprKind::Narrow(inner) = &a.kind {
            if self.types.nullable_inner(a.ty).is_none()
                && self.types.nullable_inner(inner.ty).is_some()
            {
                a = (**inner).clone();
            }
        }
        let Some(inner) = self.types.nullable_inner(a.ty) else {
            let s = self.types.show(a.ty);
            self.error(
                lhs.span,
                format!(
                    "`??` needs a left side of type `?T`, found `{}` (section 5.8)",
                    s
                ),
            );
            return unknown(span);
        };
        if self.types.is_union(inner) {
            let s = self.types.show(a.ty);
            self.error(
                lhs.span,
                format!("`??` needs `T|null` where `T` is one type, found `{}`", s),
            );
            return unknown(span);
        }
        let start = cx.flow.clone();
        let b = self.expr(cx, rhs, Some(inner));
        self.may_have_run(cx, start);
        let b = self.coerce(b, inner);
        mk(ExprKind::Coalesce(Box::new(a), Box::new(b)), inner, span)
    }

    fn try_expr(
        &mut self,
        cx: &mut BodyCx,
        x: &ast::Expr,
        tail: Option<&ast::TryTail>,
        span: Span,
    ) -> hir::Expr {
        let v = self.expr(cx, x, None);
        if v.ty == Types::UNKNOWN {
            return unknown(span);
        }
        if cx.in_const {
            self.error(span, "`try` cannot be used in a constant expression");
            return unknown(span);
        }
        if !self.types.has_error(v.ty) {
            let s = self.types.show(v.ty);
            if let Some(ast::TryTail::As(_)) = tail {
                self.error(
                    span,
                    format!("`try … as` has nothing to convert: this is `{}`, which cannot be an error (section 8.3)", s),
                );
            } else {
                self.error(
                    span,
                    format!("`try` needs a value that may be an error; this is `{}`", s),
                );
            }
            return v;
        }
        let errs = self.types.error_members(v.ty);
        let ty = self.types.without_errors(v.ty);
        let Some(tail) = tail else {
            if !cx.is_main {
                self.try_fits(cx, errs, span);
            }
            return mk(ExprKind::Try(Box::new(v)), ty, span);
        };
        // `try e wrap t` and `try e as R(…)` are `try` of an `if (x is)`
        // whose error arm makes the error to pass up (section 8.3).
        let l = self.hidden_local(cx, v.ty, span);
        cx.flow.assigned.insert(l);
        let start = cx.flow.clone();
        cx.flow.narrow.insert(Slot::Local(l), errs);
        let err = mk(
            ExprKind::Narrow(Box::new(mk(ExprKind::Local(l), v.ty, span))),
            errs,
            span,
        );
        let made = match tail {
            ast::TryTail::Wrap(text) => {
                let mut ok = true;
                for m in self.types.members(errs) {
                    if let Ty::Record(r) = *self.types.get(m) {
                        if self.records[r.0 as usize].fields[1].ty != Types::STRING {
                            let n = self.records[r.0 as usize].name.clone();
                            self.error(x.span, format!("`try … wrap` needs errors whose `cause` is a string, but this can give `{}`, which declares its own `cause`; use `as` or `if (x is)` (section 8.3)", n));
                            ok = false;
                        }
                    }
                }
                let m = self.expr(cx, text, Some(Types::STRING));
                let m = self.coerce(m, Types::STRING);
                if !ok {
                    cx.flow = start;
                    return unknown(span);
                }
                let line = self.line_of(span);
                let file = self.file_name(span).to_string();
                let func = cx.fn_name.clone();
                let xs = vec![
                    err,
                    m,
                    mk(ExprKind::Str(file), Types::STRING, span),
                    mk(ExprKind::Int(line), Types::INT, span),
                    mk(ExprKind::Str(func), Types::STRING, span),
                ];
                mk(ExprKind::Builtin(Builtin::Wrap, xs), errs, span)
            }
            ast::TryTail::As(rec) => {
                // `record_new` puts the error in the record's `cause`.
                self.as_err = Some((err, x.span));
                let made = self.expr(cx, rec, None);
                let unused = self.as_err.take().is_some();
                if made.ty != Types::UNKNOWN && (unused || !matches!(made.kind, ExprKind::Record(..))) {
                    self.error(rec.span, "`try … as` needs an error record to make, such as `db_error(message: \"…\")` (section 8.3)");
                }
                if unused || made.ty == Types::UNKNOWN {
                    cx.flow = start;
                    return unknown(span);
                }
                made
            }
        };
        // The text or the record runs only when `e` gave an error.
        let err_end = std::mem::replace(&mut cx.flow, start.clone());
        let made_ty = made.ty;
        let passed = if made_ty == Types::UNKNOWN { Types::UNKNOWN } else { made_ty };
        if !cx.is_main && passed != Types::UNKNOWN {
            self.try_fits(cx, passed, span);
        }
        cx.flow.narrow.insert(Slot::Local(l), ty);
        let okv = mk(
            ExprKind::Narrow(Box::new(mk(ExprKind::Local(l), v.ty, span))),
            ty,
            span,
        );
        let all = if passed == Types::UNKNOWN {
            Types::UNKNOWN
        } else {
            self.types.union(&[ty, passed])
        };
        cx.flow = self.join(err_end, start);
        cx.flow.narrow.remove(&Slot::Local(l));
        let made = self.coerce(made, all);
        let okv = self.coerce(okv, all);
        let check = hir::Check {
            local: l,
            init: Some(v),
            arms: vec![
                hir::CheckArm { ty: errs, body: hir::ArmBody::Expr(made) },
                hir::CheckArm { ty, body: hir::ArmBody::Expr(okv) },
            ],
        };
        let c = mk(ExprKind::Check(Box::new(check)), all, span);
        mk(ExprKind::Try(Box::new(c)), ty, span)
    }

    /// `a?.b…`: the chain after `?.` runs only when `a` holds a value, and
    /// the whole gives `null` otherwise (section 5.8).
    fn opt_chain(
        &mut self,
        cx: &mut BodyCx,
        object: &ast::Expr,
        rest: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let v = self.expr(cx, object, None);
        if v.ty == Types::UNKNOWN {
            return unknown(span);
        }
        if self.types.has_error(v.ty) {
            let s = self.types.show(v.ty);
            self.error(object.span, format!("`?.` needs a value that cannot be an error, but this is `{}`; `try` the part that can fail first, as in `(try f())?.name` (section 5.8)", s));
            return unknown(span);
        }
        let none = self.types.union(&[Types::NULL, Types::UNDEFINED]);
        let absent = self.types.intersect(v.ty, none);
        let present = self.types.minus(v.ty, none);
        if self.types.is_union(present) || present == Types::NEVER {
            let s = self.types.show(v.ty);
            self.error(object.span, format!("`?.` needs one type besides `null` and `undefined`, but this is `{}`; narrow it with `is` first (section 5.8)", s));
            return unknown(span);
        }
        let start = cx.flow.clone();
        let l = (absent != Types::NEVER).then(|| {
            let l = self.hidden_local(cx, v.ty, object.span);
            cx.flow.assigned.insert(l);
            cx.flow.narrow.insert(Slot::Local(l), present);
            l
        });
        let hole = match l {
            Some(l) => mk(
                ExprKind::Narrow(Box::new(mk(ExprKind::Local(l), v.ty, object.span))),
                present,
                object.span,
            ),
            None => v.clone(),
        };
        self.chain_hole.push(hole);
        let r = self.expr(cx, rest, None);
        self.chain_hole.pop();
        if r.ty == Types::UNKNOWN {
            return unknown(span);
        }
        let Some(l) = l else {
            // Never absent: the chain always runs.
            if r.ty == Types::VOID {
                return r;
            }
            let base = self.types.minus(r.ty, none);
            let ty = self.types.union(&[base, Types::NULL]);
            return self.coerce(r, ty);
        };
        let after = std::mem::replace(&mut cx.flow, start.clone());
        cx.flow = self.join(after, start);
        cx.flow.narrow.remove(&Slot::Local(l));
        let (ty, none_arm, some_arm) = if r.ty == Types::VOID {
            let some = hir::Block { stmts: vec![hir::Stmt { kind: hir::StmtKind::Expr(r), span }] };
            (
                Types::VOID,
                hir::ArmBody::Block(hir::Block { stmts: vec![] }),
                hir::ArmBody::Block(some),
            )
        } else {
            let base = self.types.minus(r.ty, none);
            let ty = self.types.union(&[base, Types::NULL]);
            let null = self.coerce(mk(ExprKind::Null, Types::NULL, span), ty);
            let r = self.coerce(r, ty);
            (ty, hir::ArmBody::Expr(null), hir::ArmBody::Expr(r))
        };
        let check = hir::Check {
            local: l,
            init: Some(v),
            arms: vec![
                hir::CheckArm { ty: absent, body: none_arm },
                hir::CheckArm { ty: present, body: some_arm },
            ],
        };
        mk(ExprKind::Check(Box::new(check)), ty, span)
    }

    /// `a[start..end]` on an array, a string or `bytes`: `slice` with
    /// a bound counted from the end marked for the code generator (Numeric
    /// work, A1).
    fn slice_expr(
        &mut self,
        cx: &mut BodyCx,
        object: &ast::Expr,
        start: Option<&ast::Bound>,
        end: Option<&ast::Bound>,
        span: Span,
    ) -> hir::Expr {
        let o = self.expr(cx, object, None);
        let ot = o.ty;
        if ot == Types::UNKNOWN {
            return unknown(span);
        }
        let is_array = matches!(self.types.get(ot), Ty::Array(_));
        if !(is_array || ot == Types::STRING || ot == Types::BYTES) {
            let s = self.types.show(ot);
            self.error(span, format!("a slice `a[s..e]` takes an array, a `string` or `bytes`, not `{}` (Numeric work, A1)", s));
            return unknown(span);
        }
        let opt_int = self.types.union(&[Types::INT, Types::NULL]);
        let start = match start {
            None => mk(ExprKind::Int(0), Types::INT, span),
            Some(b) => {
                let x = self.expr(cx, &b.expr, Some(Types::INT));
                let x = self.coerce(x, Types::INT);
                if b.from_end {
                    let sp = x.span;
                    mk(ExprKind::Builtin(Builtin::FromEnd, vec![x]), Types::INT, sp)
                } else {
                    x
                }
            }
        };
        let end = match end {
            None => {
                let n = mk(ExprKind::Null, Types::NULL, span);
                self.coerce(n, opt_int)
            }
            Some(b) => {
                let x = self.expr(cx, &b.expr, Some(opt_int));
                let x = self.coerce(x, Types::INT);
                if b.from_end {
                    let sp = x.span;
                    mk(ExprKind::Builtin(Builtin::FromEnd, vec![x]), Types::INT, sp)
                } else {
                    self.coerce(x, opt_int)
                }
            }
        };
        let xs = vec![o, start, end];
        if is_array {
            mk(ExprKind::Coll(hir::CollOp::Slice, xs), ot, span)
        } else {
            mk(ExprKind::Builtin(Builtin::Prim(hir::PrimOp::Slice), xs), ot, span)
        }
    }

    /// Reports a `try` whose errors the function cannot return.
    pub(crate) fn try_fits(&mut self, cx: &BodyCx, errs: TyId, span: Span) {
        if cx.static_of.is_some() {
            self.error(
                span,
                "`try` cannot be used in a static initializer or `static` block; handle the error there with `is` or `??` (section 13.2)",
            );
        } else if !self.types.assignable(errs, cx.ret) {
            let (se, sr) = (self.types.show(errs), self.types.show(cx.ret));
            self.error(
                span,
                format!(
                    "`try` would return `{}`, but the function returns `{}` (section 8.3)",
                    se, sr
                ),
            );
        }
    }

    // ------------------------------------------------------------ conditions

    /// Checks a `bool` condition and returns the narrowings that hold where
    /// it is true and where it is false (section 7.3).
    pub(crate) fn cond(&mut self, cx: &mut BodyCx, e: &ast::Expr) -> (hir::Expr, Facts, Facts) {
        use ast::ExprKind as A;
        let span = e.span;
        match &e.kind {
            A::Paren(x) => self.cond(cx, x),
            A::Unary {
                op: UnaryOp::Not,
                expr,
            } => {
                let (x, t, f) = self.cond(cx, expr);
                let x = self.need_bool(x);
                (
                    mk(
                        ExprKind::Unary(UnaryOp::Not, Box::new(x)),
                        Types::BOOL,
                        span,
                    ),
                    f,
                    t,
                )
            }
            A::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                lhs,
                rhs,
            } => {
                let and = *op == BinaryOp::And;
                let (a, at, af) = self.cond(cx, lhs);
                let a = self.need_bool(a);
                let start = cx.flow.clone();
                // `a && b`: b sees a's true facts; `a || b`: b sees a's false facts.
                self.apply(cx, if and { &at } else { &af });
                let (b, bt, bf) = self.cond(cx, rhs);
                let b = self.need_bool(b);
                // Where both ran, only what `b` did not end still holds.
                let left = self.still_known(cx, if and { &at } else { &af });
                self.may_have_run(cx, start);
                let (t, f) = if and {
                    (
                        merge_seq(&left, &bt),
                        self.join_facts(&af, &merge_seq(&left, &bf)),
                    )
                } else {
                    (
                        self.join_facts(&at, &merge_seq(&left, &bt)),
                        merge_seq(&left, &bf),
                    )
                };
                let x = mk(
                    ExprKind::Binary {
                        op: *op,
                        operand: Types::BOOL,
                        lhs: Box::new(a),
                        rhs: Box::new(b),
                    },
                    Types::BOOL,
                    span,
                );
                (x, t, f)
            }
            A::Is { expr, ty } => {
                let test = self.resolve_ty(ty);
                let x = self.expr(cx, expr, None);
                if x.ty == Types::UNKNOWN || test == Types::UNKNOWN {
                    return (mk(ExprKind::Bool(false), Types::BOOL, span), vec![], vec![]);
                }
                let yes = self.types.intersect(x.ty, test);
                if yes == Types::NEVER {
                    let (sx, st) = (self.types.show(x.ty), self.types.show(test));
                    self.error(
                        ty.span,
                        format!(
                            "`{}` can never be `{}`, so this test is always false",
                            sx, st
                        ),
                    );
                }
                let no = self.types.minus(x.ty, test);
                let (mut t, mut f) = (vec![], vec![]);
                // Only stable places narrow (section 7.2): here, locals.
                // An always-false test is reported above; its branch keeps
                // the old type rather than `never`, to avoid follow-on errors.
                if let Some(l) = local_of(&x).filter(|_| yes != Types::NEVER && no != Types::NEVER)
                {
                    t.push(Fact::Ty(Slot::Local(l), yes));
                    f.push(Fact::Ty(Slot::Local(l), no));
                } else if let Some(s) = self
                    .elem_slot(&x)
                    .filter(|_| yes != Types::NEVER && no != Types::NEVER)
                {
                    // `a[i] is T` narrows the element place (section 7.8),
                    // on a side where the index cannot have missed.
                    if !self.has_miss(yes) {
                        t.push(Fact::Ty(s.clone(), yes));
                    }
                    if !self.has_miss(no) {
                        f.push(Fact::Ty(s, no));
                    }
                }
                (mk(ExprKind::Is(Box::new(x), test), Types::BOOL, span), t, f)
            }
            _ => {
                let x = self.expr(cx, e, Some(Types::BOOL));
                let (t, f) = self.coll_facts(&x);
                (x, t, f)
            }
        }
    }

    pub(crate) fn need_bool(&mut self, x: hir::Expr) -> hir::Expr {
        if x.ty != Types::BOOL && x.ty != Types::UNKNOWN {
            let s = self.types.show(x.ty);
            self.error(
                x.span,
                format!("a condition must be `bool`, found `{}` (section 5.6)", s),
            );
        }
        x
    }

    // ------------------------------------------------------------ members

    fn member(
        &mut self,
        cx: &mut BodyCx,
        object: &ast::Expr,
        name: &ast::Ident,
        span: Span,
    ) -> hir::Expr {
        // `status.active`: a case of an enum.
        if let ast::ExprKind::Ident(n) = &unparen(object).kind {
            if cx.lookup(n).is_none() {
                if let Some(Global::Enum(en)) = self.global(n) {
                    let cases = &self.enums[en.0 as usize].cases;
                    return match cases.iter().position(|c| c.name == name.name) {
                        Some(i) => {
                            let ty = self.types.enum_ty(en);
                            mk(ExprKind::EnumCase(en, i), ty, span)
                        }
                        None => {
                            self.error(
                                name.span,
                                format!("enum `{}` has no case `{}`", n, name.name),
                            );
                            unknown(span)
                        }
                    };
                }
            }
        }
        if let Some(Owner::Class(c)) = self.type_owner(cx, object) {
            return self.static_member(cx, c, name, span);
        }
        let o = self.expr(cx, object, None);
        if self.types.is_object(o.ty) {
            return self.object_member(cx, o, name, span);
        }
        self.member_of(o, name, span)
    }

    pub(crate) fn member_of(&mut self, o: hir::Expr, name: &ast::Ident, span: Span) -> hir::Expr {
        if o.ty == Types::UNKNOWN {
            return unknown(span);
        }
        let ty = o.ty;
        match self.types.get(ty).clone() {
            Ty::Record(r) => {
                let rec = &self.records[r.0 as usize];
                match rec.fields.iter().position(|f| f.name == name.name) {
                    Some(i) => {
                        let fty = rec.fields[i].ty;
                        mk(ExprKind::Field(Box::new(o), i), fty, span)
                    }
                    None => {
                        let rn = rec.name.clone();
                        self.error(
                            name.span,
                            format!("record `{}` has no field `{}`", rn, name.name),
                        );
                        unknown(span)
                    }
                }
            }
            Ty::Error => {
                // On `error`, the fields every error record has can be read
                // without narrowing, except `cause` (section 8.1).
                let i = match name.name.as_str() {
                    "message" => 0,
                    "file" => 2,
                    "line" => 3,
                    "function" => 4,
                    "cause" => {
                        self.error(name.span, "`cause` can be read only after narrowing to a specific error record (section 8.1)");
                        return unknown(span);
                    }
                    _ => {
                        self.error(
                            name.span,
                            format!(
                                "`error` has no field `{}`; narrow it to an error record first",
                                name.name
                            ),
                        );
                        return unknown(span);
                    }
                };
                let fty = if i == 3 { Types::INT } else { Types::STRING };
                mk(ExprKind::Field(Box::new(o), i), fty, span)
            }
            Ty::Array(_) | Ty::Map(..) | Ty::Set(_) | Ty::Fixed(..) if name.name == "length" => {
                mk(ExprKind::Coll(hir::CollOp::Len, vec![o]), Types::INT, span)
            }
            Ty::String if name.name == "length" => mk(
                ExprKind::Builtin(Builtin::StrLen, vec![o]),
                Types::INT,
                span,
            ),
            Ty::Bytes if name.name == "length" => mk(
                ExprKind::Builtin(Builtin::Prim(hir::PrimOp::ByteLen), vec![o]),
                Types::INT,
                span,
            ),
            Ty::Enum(e) if name.name == "value" => match self.enums[e.0 as usize].backing {
                Some(b) => mk(ExprKind::Builtin(Builtin::EnumValue, vec![o]), b, span),
                None => {
                    let n = self.enums[e.0 as usize].name.clone();
                    self.error(
                        name.span,
                        format!(
                            "enum `{}` has no values; only a backed enum has `.value`",
                            n
                        ),
                    );
                    unknown(span)
                }
            },
            Ty::Union(_) => {
                let s = self.types.show(ty);
                self.error(o.span, format!("`{}` must be narrowed with `is` or `try` before `.{}` (section 7.1)", s, name.name));
                unknown(span)
            }
            _ => {
                let s = self.types.show(ty);
                self.error(name.span, format!("`{}` has no member `{}`", s, name.name));
                unknown(span)
            }
        }
    }

    fn with(
        &mut self,
        cx: &mut BodyCx,
        object: &ast::Expr,
        fields: &[ast::FieldInit],
        span: Span,
    ) -> hir::Expr {
        let o = self.expr(cx, object, None);
        let Ty::Record(r) = *self.types.get(o.ty) else {
            if o.ty != Types::UNKNOWN {
                let s = self.types.show(o.ty);
                self.error(
                    o.span,
                    format!("`with` copies a record, but this is `{}`", s),
                );
            }
            return unknown(span);
        };
        let mut changes: Vec<(usize, hir::Expr)> = vec![];
        for f in fields {
            let pos = self.records[r.0 as usize]
                .fields
                .iter()
                .position(|x| x.name == f.name.name);
            let Some(i) = pos else {
                let rn = self.records[r.0 as usize].name.clone();
                self.error(
                    f.name.span,
                    format!("record `{}` has no field `{}`", rn, f.name.name),
                );
                continue;
            };
            if changes.iter().any(|(j, _)| *j == i) {
                self.error(
                    f.name.span,
                    format!("field `{}` is given twice", f.name.name),
                );
                continue;
            }
            let fty = self.records[r.0 as usize].fields[i].ty;
            let v = self.expr(cx, &f.value, Some(fty));
            let v = self.coerce(v, fty);
            changes.push((i, v));
        }
        let ty = o.ty;
        mk(ExprKind::With(Box::new(o), changes), ty, span)
    }

    // ------------------------------------------------------------ places

    /// Something that can be assigned: a local, or a field of a record held
    /// in a local. Returns the place and its type.
    pub(crate) fn place(
        &mut self,
        cx: &mut BodyCx,
        e: &ast::Expr,
        reads: bool,
    ) -> Option<(Place, TyId)> {
        match &unparen(e).kind {
            ast::ExprKind::OptChain { .. } | ast::ExprKind::ChainHole => {
                self.error(e.span, "nothing can be assigned through `?.`; test the value with `is` first (section 5.8)");
                return None;
            }
            ast::ExprKind::Member { object, .. } if matches!(object.kind, ast::ExprKind::ChainHole) => {
                self.error(e.span, "nothing can be assigned through `?.`; test the value with `is` first (section 5.8)");
                return None;
            }
            ast::ExprKind::Slice { .. } => {
                self.error(e.span, "a slice `a[s..e]` cannot be assigned to (Numeric work, A1)");
                return None;
            }
            _ => {}
        }
        match &unparen(e).kind {
            ast::ExprKind::Ident(n) => {
                let Some(l) = cx.lookup(n) else {
                    match self.global(n) {
                        Some(Global::ModVar(i)) => {
                            let (c, v) = self.modvars[i].clone();
                            let v = ast::Ident {
                                name: v.name,
                                span: e.span,
                            };
                            return self.static_place(cx, c, &v);
                        }
                        Some(Global::Const(_)) => self.error(
                            e.span,
                            format!("`{}` is a constant and cannot be assigned", n),
                        ),
                        Some(_) => self.error(e.span, format!("`{}` cannot be assigned", n)),
                        None => self.error(e.span, format!("unknown name `{}`", n)),
                    }
                    return None;
                };
                match self.types.handle_of(cx.declared_ty(l)) {
                    Some((Handle::Shared, _)) => return self.shared_place(cx, l, e.span),
                    Some((Handle::Atomic, _)) => {
                        self.error(
                            e.span,
                            format!("`{}` is an atomic; change it with `{}.store(v)` or `{}.add(n)` (section 11.6)", n, n, n),
                        );
                        return None;
                    }
                    _ => {}
                }
                if cx.captured.contains(&l) {
                    self.error(e.span, format!("`{}` is captured by this closure, and a closure cannot assign to a captured variable (section 10.4)", n));
                    return None;
                }
                // A parameter is the function's own copy, so it may be
                // assigned, except `this` and one that holds a
                // resource, which is only lent for the call.
                if cx.params.contains(&l) && cx.this_local == Some(l) {
                    self.error(e.span, "`this` cannot be assigned");
                    return None;
                }
                if cx.params.contains(&l) && self.types.holds_resource(cx.declared_ty(l)) {
                    self.error(
                        e.span,
                        format!("parameter `{}` holds a resource, which is lent for the call, so it cannot be assigned (section 10.2)", n),
                    );
                    return None;
                }
                if cx.readonly.contains(&l) {
                    self.error(
                        e.span,
                        format!("`{}` is a constant and cannot be assigned", n),
                    );
                    return None;
                }
                if reads {
                    let _ = self.read_local(cx, l, e.span);
                } else {
                    self.note_local(cx, l, e.span);
                }
                Some((Place::Local(l), cx.declared_ty(l)))
            }
            ast::ExprKind::Member { object, name } => {
                if let Some(Owner::Class(c)) = self.type_owner(cx, object) {
                    return self.static_place(cx, c, name);
                }
                let ot = self.peek_ty(cx, object);
                if self.types.is_object(ot) {
                    let o = self.expr(cx, object, None);
                    return self.object_field_place(cx, o, name);
                }
                let (p, t) = self.place(cx, object, true)?;
                let Ty::Record(r) = *self.types.get(t) else {
                    if t == Types::UNKNOWN {
                        return None;
                    }
                    if self.types.is_union(t) {
                        self.error(object.span, "a field of a union value cannot be assigned; assign a whole new value instead");
                    } else {
                        let s = self.types.show(t);
                        self.error(
                            name.span,
                            format!("`{}` has no field `{}` to assign", s, name.name),
                        );
                    }
                    return None;
                };
                let rec = &self.records[r.0 as usize];
                let Some(i) = rec.fields.iter().position(|f| f.name == name.name) else {
                    let rn = rec.name.clone();
                    self.error(
                        name.span,
                        format!("record `{}` has no field `{}`", rn, name.name),
                    );
                    return None;
                };
                if rec.fields[i].readonly {
                    self.error(name.span, format!("field `{}` is `readonly`", name.name));
                    return None;
                }
                let fty = rec.fields[i].ty;
                Some((Place::Field(Box::new(p), i), fty))
            }
            ast::ExprKind::Index { object, index } => self.index_place(cx, object, index, !reads),
            ast::ExprKind::This => {
                let rec = cx.this_local.is_some_and(|l| {
                    matches!(self.types.get(cx.locals[l.0 as usize].ty), Ty::Record(_))
                });
                if cx.in_ext && rec {
                    self.error(e.span, "an extension of a record cannot change `this`; records are values, so return a changed copy made with `with` (section 10.8)");
                } else if cx.in_ext {
                    self.error(e.span, "an extension cannot change `this`; strings, numbers and collections are values, so return a changed copy (section 10.8)");
                } else if rec {
                    self.error(e.span, "a record method cannot change `this`; records are values, so return a changed copy made with `with`");
                } else {
                    self.error(e.span, "`this` cannot be assigned");
                }
                None
            }
            _ => {
                self.error(
                    e.span,
                    "only a variable, a record field or an element can be assigned here",
                );
                None
            }
        }
    }
}

/// The local an expression reads, seen through a narrowing.
pub(crate) fn local_of(x: &hir::Expr) -> Option<LocalId> {
    match &x.kind {
        ExprKind::Local(l) => Some(*l),
        ExprKind::Narrow(inner) => local_of(inner),
        _ => None,
    }
}

#[allow(dead_code)]
fn is_signed_int(t: &Ty) -> bool {
    matches!(t, Ty::Int(i) if i.signed())
}
