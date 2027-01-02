//! Calls: functions, record creation, conversions and the built-ins
//! (sections 3.11, 8, 9.1 and 10.3).

use super::expr::{mk, unparen};
use super::{primitive, BodyCx, Checker, Global, Prim};
use crate::hir::{self, Builtin, ExprKind, FnId};
use crate::types::{EnumId, Handle, RecordId, Ty, TyId, Types};
use ppl_syntax::ast;
use ppl_syntax::span::Span;
use std::borrow::Borrow;

fn unknown(span: Span) -> hir::Expr {
    mk(ExprKind::Bool(false), Types::UNKNOWN, span)
}

/// One parameter or field a call fills: its name, type, and what to use
/// when the caller leaves it out.
pub(crate) struct Slot {
    pub name: String,
    pub ty: TyId,
    pub default: Option<hir::Expr>,
    /// Set by the compiler; the caller may not give it.
    pub fixed: bool,
}

/// Whether a starting value is all zero bytes in memory, so an array of it
/// can be cleared at once.
fn is_zero(e: &hir::Expr) -> bool {
    match &e.kind {
        ExprKind::Int(0) | ExprKind::Bool(false) | ExprKind::Duration(0) | ExprKind::Zero => true,
        ExprKind::Float(f) => f.to_bits() == 0,
        ExprKind::Str(s) => s.is_empty(),
        ExprKind::Bytes(b) => b.is_empty(),
        ExprKind::Array(xs) | ExprKind::Set(xs) => xs.is_empty(),
        ExprKind::Map(xs) => xs.is_empty(),
        ExprKind::Record(_, xs) => xs.iter().all(is_zero),
        _ => false,
    }
}

impl<'a> Checker<'a> {
    pub(crate) fn call(
        &mut self,
        cx: &mut BodyCx,
        callee: &ast::Expr,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let callee = unparen(callee);
        if let ast::ExprKind::Ident(name) = &callee.kind {
            if (name == "__json_out" || name == "__json_in")
                && self.modules[self.cur_mod].name.starts_with("std.")
            {
                return self.json_intrinsic(cx, name, type_args, args, span);
            }
            if name == "__sql_in" && self.modules[self.cur_mod].name == "std.sql" {
                return self.sql_intrinsic(cx, args, span);
            }
            if name.starts_with("__reflect_") && self.modules[self.cur_mod].name == "std.reflect" {
                return self.reflect_intrinsic(cx, name, type_args, args, span);
            }
            if cx.lookup(name).is_none() {
                if let Some(Global::Generic(g)) = self.global(name) {
                    return self.generic_call(cx, g, type_args, args, span);
                }
            }
        }
        if let ast::ExprKind::Ident(name) = &callee.kind {
            if name == "channel" && cx.lookup(name).is_none() && self.global(name).is_none() {
                return self.new_channel(cx, type_args, args, span);
            }
        }
        let unknown_name = matches!(&callee.kind, ast::ExprKind::Ident(n)
            if cx.lookup(n).is_none() && self.global(n).is_none() && primitive(n).is_none());
        let on_member = matches!(&callee.kind, ast::ExprKind::Member { .. });
        if !type_args.is_empty() && !unknown_name && !on_member {
            self.error(
                span,
                "only a generic function takes type arguments in `<…>` (section 10.6)",
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        }
        let callee = unparen(callee);
        match &callee.kind {
            ast::ExprKind::Ident(name) => {
                if let Some(l) = cx.lookup(name) {
                    let f = self.read_local(cx, l, callee.span);
                    return self.call_value(cx, f, args, span);
                }
                if let Some(p) = primitive(name) {
                    let to = match p {
                        Prim::Int(i) => self.types.int(i),
                        Prim::Float(f) => self.types.float(f),
                        Prim::Other(t) => t,
                    };
                    return self.convert(cx, name, to, args, span);
                }
                if matches!(name.as_str(), "cint" | "csize" | "cstring" | "cpointer")
                    && self.global(name).is_none()
                {
                    // `cint(x)`: a C integer type is an integer type.
                    self.c_type_named(name, callee.span);
                    let to = self.c_type_id(name).unwrap();
                    return self.convert(cx, name, to, args, span);
                }
                if let Some(f) = self.std_test_fn(name) {
                    return self.std_test_call(cx, f, args, span);
                }
                match name.as_str() {
                    "assert" => return self.assert(cx, args, span),
                    "panic" => {
                        let xs = self.builtin_args(cx, name, args, &[Types::STRING], 1, span);
                        return mk(ExprKind::Builtin(Builtin::Panic, xs), Types::NEVER, span);
                    }
                    "error" => {
                        let xs = self.builtin_args(cx, name, args, &[Types::STRING], 1, span);
                        return mk(
                            ExprKind::Builtin(Builtin::PlainError, xs),
                            Types::ERROR,
                            span,
                        );
                    }
                    "wrap" => return self.wrap(cx, args, span),
                    "__identity" if self.modules[self.cur_mod].name.starts_with("std.") => {
                        let xs = self.builtin_args(cx, name, args, &[Types::UNKNOWN], 1, span);
                        if let Some(x) = xs.first() {
                            if !matches!(self.types.get(x.ty), Ty::Class(_) | Ty::Unknown) {
                                self.error(span, "`__identity` takes an object");
                            }
                        }
                        return mk(ExprKind::Builtin(Builtin::Identity, xs), Types::INT, span);
                    }
                    "set" if self.global(name).is_none() => {
                        return self.set_lit(cx, args, expected, span)
                    }
                    "range" => {
                        self.error(span, "`range(a, b)` can only be used in `foreach`");
                        return unknown(span);
                    }
                    _ => {}
                }
                match self.global(name) {
                    Some(Global::Fn(f)) => self.fn_call(cx, f, args, span),
                    Some(Global::Record(r)) => self.record_new(cx, r, args, span),
                    Some(Global::Alias(_)) => {
                        // An alias of a record type creates that record.
                        let t = self.resolve_ty(&ast::Type {
                            kind: ast::TypeKind::Named {
                                name: ast::QualName {
                                    parts: vec![ast::Ident {
                                        name: name.clone(),
                                        span: callee.span,
                                    }],
                                    span: callee.span,
                                },
                                args: vec![],
                            },
                            span: callee.span,
                        });
                        match *self.types.get(t) {
                            Ty::Record(r) => self.record_new(cx, r, args, span),
                            _ => {
                                let s = self.types.show(t);
                                self.error(
                                    callee.span,
                                    format!(
                                        "`{}` names the type `{}`, which cannot be called",
                                        name, s
                                    ),
                                );
                                unknown(span)
                            }
                        }
                    }
                    Some(Global::Enum(_)) => {
                        self.error(
                            callee.span,
                            format!(
                                "an enum cannot be called; write `{}.case` or `{}.from(…)`",
                                name, name
                            ),
                        );
                        unknown(span)
                    }
                    Some(Global::Const(_)) => {
                        self.error(
                            callee.span,
                            format!("`{}` is a constant, not a function", name),
                        );
                        unknown(span)
                    }
                    Some(Global::Class(_) | Global::GenericClass(_)) => {
                        self.error(
                            callee.span,
                            format!("`{}` is a class; create one with `new {}(…)`", name, name),
                        );
                        unknown(span)
                    }
                    Some(Global::Iface(_) | Global::GenericIface(_)) => {
                        self.error(
                            callee.span,
                            format!("`{}` is an interface, not a function", name),
                        );
                        unknown(span)
                    }
                    Some(Global::Generic(g)) => self.generic_call(cx, g, &[], args, span),
                    Some(Global::ModVar(i)) => {
                        // A module variable that holds a function value.
                        let (c, n) = self.modvars[i].clone();
                        let n = ast::Ident {
                            name: n.name,
                            span: callee.span,
                        };
                        let f = self.static_member(cx, c, &n, callee.span);
                        self.call_value(cx, f, args, span)
                    }
                    None if name == "__" => self.as_written(cx, args, span),
                    None => {
                        let msg = match name.split_once('.') {
                            Some((m, n)) => format!("module `{}` has no `{}`", m, n),
                            None => format!("unknown function `{}`", name),
                        };
                        self.error(callee.span, msg);
                        unknown(span)
                    }
                }
            }
            ast::ExprKind::Member { object, name } => {
                if let ast::ExprKind::Ident(n) = &unparen(object).kind {
                    if cx.lookup(n).is_none() {
                        if let Some(Global::Enum(e)) = self.global(n) {
                            if name.name == "from" {
                                return self.enum_from(cx, e, args, span);
                            }
                        }
                        // `int.parse(s)` and `float.parse(s)` (section 19.1).
                        if self.global(n).is_none() && n == "string" && name.name == "from_utf8" {
                            return self.from_utf8_call(cx, args, span);
                        }
                        if self.global(n).is_none()
                            && n == "string"
                            && name.name == "from_code_point"
                        {
                            return self.from_code_point_call(cx, args, span);
                        }
                        if self.global(n).is_none() && n == "bytes" && name.name == "of" {
                            return self.bytes_of_call(cx, args, span);
                        }
                        if self.global(n).is_none() {
                            if let Some(Prim::Int(_) | Prim::Float(_)) = primitive(n) {
                                if name.name == "parse" {
                                    return self.parse_call(cx, n, args, span);
                                }
                            }
                        }
                    }
                }
                if self.is_parent(cx, object) {
                    return self.parent_call(cx, name, type_args, args, span);
                }
                if let Some(owner) = self.type_owner(cx, object) {
                    return self.static_call(cx, owner, name, type_args, args, span);
                }
                if let Some(x) = self.try_ext_call(cx, object, name, type_args, args, span) {
                    return x;
                }
                let t = self.peek_ty(cx, object);
                if matches!(
                    self.types.handle_of(t),
                    Some((Handle::Atomic | Handle::Channel, _))
                ) {
                    return self.sync_method(cx, object, name, args, span);
                }
                if !type_args.is_empty()
                    && !matches!(self.types.get(t), Ty::Class(_) | Ty::Record(_))
                {
                    self.error(
                        span,
                        "only a generic function or method takes type arguments in `<…>` (section 10.6)",
                    );
                    for a in args {
                        let _ = self.expr(cx, &a.value, None);
                    }
                    return unknown(span);
                }
                if Self::is_mutating_method(&name.name) {
                    let t = self.peek_ty(cx, object);
                    if !matches!(
                        self.types.get(t),
                        Ty::Class(_) | Ty::Iface(_) | Ty::Record(_)
                    ) {
                        return self.coll_mut_method(cx, object, name, args, span);
                    }
                }
                let o = self.expr(cx, object, None);
                if matches!(self.types.get(o.ty), Ty::CStr | Ty::CPtr) {
                    return self.c_method(cx, o, name, args, span);
                }
                if self.types.members(o.ty).iter().any(|&t| {
                    self.types.is_collection(t) || matches!(self.types.get(t), Ty::Fixed(..))
                }) {
                    return self.coll_method(cx, o, name, args, span);
                }
                if matches!(
                    self.types.get(o.ty),
                    Ty::Class(_) | Ty::Iface(_) | Ty::Record(_)
                ) {
                    return self.method_call(cx, o, name, type_args, args, span);
                }
                if self.types.is_union(o.ty) {
                    let s = self.types.show(o.ty);
                    self.error(o.span, format!("`{}` must be narrowed with `is` or `try` before `.{}(…)` (section 7.1)", s, name.name));
                    return unknown(span);
                }
                if matches!(
                    self.types.get(o.ty),
                    Ty::String | Ty::Bytes | Ty::Int(_) | Ty::Float(_) | Ty::Duration
                ) {
                    return self.prim_method(cx, o, name, args, span);
                }
                if o.ty != Types::UNKNOWN {
                    let s = self.types.show(o.ty);
                    self.error(name.span, format!("`{}` has no method `{}`", s, name.name));
                }
                unknown(span)
            }
            _ => {
                let f = self.expr(cx, callee, None);
                self.call_value(cx, f, args, span)
            }
        }
    }

    // ------------------------------------------------------------ arguments

    /// Matches arguments to slots: positional ones first, then named ones
    /// (section 10.3). Returns one expression per slot, in slot order.
    /// The arguments of a call to a function with a variadic parameter:
    /// those for the other parameters, and the variadic array made from
    /// the single values and `...` spreads past them (section 10.3). The
    /// variadic slot is left out of `kept`, and empty when nothing fills it.
    pub(crate) fn variadic_args<'b>(
        &mut self,
        cx: &mut BodyCx,
        slots: &mut [Slot],
        args: &'b [ast::Arg],
        span: Span,
    ) -> (Vec<&'b ast::Arg>, Option<(usize, hir::Expr)>) {
        let at = slots.len() - 1;
        let arr_ty = slots[at].ty;
        let elem = match self.types.get(arr_ty) {
            Ty::Array(e) => *e,
            _ => Types::UNKNOWN,
        };
        slots[at].default = Some(mk(ExprKind::Array(vec![]), arr_ty, span));
        if let Some(n) = args
            .iter()
            .filter_map(|a| a.name.as_ref())
            .find(|n| n.name == slots[at].name)
        {
            let fname = slots[at].name.clone();
            self.error(n.span, format!("a named argument cannot fill the variadic part; give the values one by one, or an array as `...{}` (section 10.3)", fname));
        }
        // Positional arguments past the fixed parameters, and every spread.
        let mut pos = 0;
        let mut extra = vec![];
        for (i, a) in args.iter().enumerate() {
            if a.name.is_some() {
                continue;
            }
            if a.spread || pos >= at {
                extra.push(i);
            }
            pos += 1;
        }
        if extra.is_empty() {
            let kept = args.iter().filter(|a| a.name.as_ref().is_none_or(|n| n.name != slots[at].name)).collect();
            return (kept, None);
        }
        let first_spread = extra.iter().find(|&&i| args[i].spread).copied();
        if let Some(i) = first_spread {
            let before = args[..i].iter().filter(|a| a.name.is_none()).count();
            if before < at {
                self.error(args[i].value.span, "`...` gives values only to the variadic parameter, so it comes after the arguments for the others (section 10.3)");
            }
        }
        // Single values in a row make one array; each spread is its own part.
        let mut parts: Vec<hir::Expr> = vec![];
        let mut run: Vec<hir::Expr> = vec![];
        let mut run_lo = None;
        let mut run_hi = span.hi;
        for &i in &extra {
            let a = &args[i];
            if a.spread {
                if !run.is_empty() {
                    let sp = Span { lo: run_lo.unwrap_or(span.lo), hi: run_hi, ..span };
                    parts.push(mk(ExprKind::Array(std::mem::take(&mut run)), arr_ty, sp));
                    run_lo = None;
                }
                let v = self.expr(cx, &a.value, Some(arr_ty));
                if v.ty != Types::UNKNOWN && !matches!(self.types.get(v.ty), Ty::Array(_)) {
                    let s = self.types.show(v.ty);
                    self.error(a.value.span, format!("`...` takes an array, not `{}` (section 10.3)", s));
                    parts.push(mk(ExprKind::Array(vec![]), arr_ty, a.value.span));
                    continue;
                }
                parts.push(self.coerce(v, arr_ty));
            } else {
                let v = self.expr(cx, &a.value, Some(elem));
                run.push(self.coerce(v, elem));
                run_lo.get_or_insert(a.span.lo);
                run_hi = a.span.hi;
            }
        }
        if !run.is_empty() {
            let sp = Span { lo: run_lo.unwrap_or(span.lo), hi: run_hi, ..span };
            parts.push(mk(ExprKind::Array(run), arr_ty, sp));
        }
        let lo = args[extra[0]].span.lo;
        let hi = args[*extra.last().unwrap()].span.hi;
        let aspan = Span { lo, hi, ..span };
        let arr = if parts.len() == 1 {
            parts.pop().unwrap()
        } else {
            mk(ExprKind::Builtin(Builtin::Concat, parts), arr_ty, aspan)
        };
        let kept = args
            .iter()
            .enumerate()
            .filter(|(i, a)| !extra.contains(i) && a.name.as_ref().is_none_or(|n| n.name != slots[at].name))
            .map(|(_, a)| a)
            .collect();
        (kept, Some((at, arr)))
    }

    pub(crate) fn bind_args<A: Borrow<ast::Arg>>(
        &mut self,
        cx: &mut BodyCx,
        what: &str,
        slots: &[Slot],
        args: &[A],
        positional_ok: bool,
        span: Span,
    ) -> Option<Vec<hir::Expr>> {
        let mut given: Vec<Option<hir::Expr>> = vec![None; slots.len()];
        let mut ok = true;
        let mut seen_named = false;
        let mut next = 0;
        for a in args {
            let a = a.borrow();
            if a.spread {
                self.error(a.value.span, format!("`...` gives the elements of an array to a variadic parameter, and {} has none here (section 10.3)", what));
                ok = false;
                continue;
            }
            let idx = match &a.name {
                None => {
                    if seen_named {
                        self.error(
                            a.value.span,
                            "positional arguments must come before named ones",
                        );
                        ok = false;
                        continue;
                    }
                    if !positional_ok {
                        if !ok {
                            continue;
                        }
                        self.error(
                            a.value.span,
                            format!(
                                "{} takes named fields, as in `{}(name: value)`",
                                what,
                                what.trim_start_matches("record ").trim_matches('`')
                            ),
                        );
                        ok = false;
                        continue;
                    }
                    while next < slots.len() && slots[next].fixed {
                        next += 1;
                    }
                    if next >= slots.len() {
                        self.error(a.value.span, format!("too many arguments to {}", what));
                        ok = false;
                        continue;
                    }
                    next += 1;
                    next - 1
                }
                Some(n) => {
                    seen_named = true;
                    match slots.iter().position(|s| s.name == n.name) {
                        Some(i) if slots[i].fixed => {
                            self.error(
                                n.span,
                                format!("`{}` is set by the compiler and cannot be given", n.name),
                            );
                            ok = false;
                            continue;
                        }
                        Some(i) => i,
                        None => {
                            self.error(
                                n.span,
                                format!(
                                    "{} has no {} `{}`",
                                    what,
                                    if positional_ok { "parameter" } else { "field" },
                                    n.name
                                ),
                            );
                            ok = false;
                            continue;
                        }
                    }
                }
            };
            let ty = slots[idx].ty;
            let v = self.expr(cx, &a.value, Some(ty));
            let v = if a.moved {
                let (t, sp) = (v.ty, v.span);
                mk(ExprKind::Move(Box::new(v)), t, sp)
            } else {
                v
            };
            let v = self.coerce(v, ty);
            if given[idx].is_some() {
                let n = a.name.as_ref().map(|n| n.span).unwrap_or(a.value.span);
                self.error(n, format!("`{}` is given twice", slots[idx].name));
                ok = false;
                continue;
            }
            given[idx] = Some(v);
        }
        let mut out = vec![];
        let mut missing = vec![];
        for (i, s) in slots.iter().enumerate() {
            match given[i].take() {
                Some(v) => out.push(v),
                None => match &s.default {
                    Some(d) => {
                        let mut d = d.clone();
                        d.span = span;
                        out.push(d)
                    }
                    None if self.types.contains(s.ty, Types::UNDEFINED) => {
                        let u = mk(ExprKind::Undefined, Types::UNDEFINED, span);
                        let u = self.coerce(u, s.ty);
                        out.push(u);
                    }
                    None => {
                        if !s.fixed {
                            missing.push(format!("`{}`", s.name));
                        }
                        out.push(unknown(span));
                    }
                },
            }
        }
        if !missing.is_empty() && ok {
            let kind = if positional_ok { "argument" } else { "field" };
            let plural = if missing.len() > 1 { "s" } else { "" };
            self.error(
                span,
                format!(
                    "{} needs the {}{} {}",
                    what,
                    kind,
                    plural,
                    missing.join(", ")
                ),
            );
            ok = false;
        }
        if ok {
            Some(out)
        } else {
            None
        }
    }

    pub(crate) fn fn_call(
        &mut self,
        cx: &mut BodyCx,
        f: FnId,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        if self.c_imports.contains_key(&(f.0 as usize)) {
            return self.c_call(cx, f, args, span);
        }
        let sig = &self.sigs[f.0 as usize];
        let slots: Vec<Slot> = sig
            .params
            .iter()
            .map(|p| Slot {
                name: p.name.clone(),
                ty: p.ty,
                default: p.default.clone(),
                fixed: false,
            })
            .collect();
        let what = format!("`{}`", sig.name);
        let ret = sig.ret;
        if cx.in_const {
            self.error(span, "a function cannot be called in a constant expression");
        }
        let mut slots = slots;
        let mut kept: Vec<&ast::Arg> = args.iter().collect();
        let mut spread: Option<(usize, hir::Expr)> = None;
        if self.variadic.contains(&(f.0 as usize)) {
            (kept, spread) = self.variadic_args(cx, &mut slots, args, span);
        }
        match self.bind_args(cx, &what, &slots, &kept, true, span) {
            Some(mut xs) => {
                if let Some((at, arr)) = spread {
                    xs[at] = arr;
                }
                mk(ExprKind::Call(f, xs), ret, span)
            }
            None => mk(
                ExprKind::Call(f, vec![]),
                if ret == Types::UNKNOWN {
                    ret
                } else {
                    Types::UNKNOWN
                },
                span,
            ),
        }
    }

    fn record_new(
        &mut self,
        cx: &mut BodyCx,
        r: RecordId,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let rec = &self.records[r.0 as usize];
        let is_error = rec.is_error;
        let what = format!("record `{}`", rec.name);
        let mut slots: Vec<Slot> = rec
            .fields
            .iter()
            .map(|f| {
                // A fixed-size array field needs no initializer when its
                // elements have a starting value (section 9.1).
                let default = f.default.clone().or_else(|| {
                    matches!(self.types.get(f.ty), Ty::Fixed(..))
                        .then(|| self.start_value(f.ty, span))
                        .flatten()
                });
                Slot {
                    name: f.name.clone(),
                    ty: f.ty,
                    default,
                    fixed: false,
                }
            })
            .collect();
        if is_error {
            // `message` is required, `cause` starts as "" when it is a string,
            // and the compiler fills in where the error was made (section 8.1).
            if slots[1].ty == Types::STRING {
                slots[1].default = Some(mk(ExprKind::Str(String::new()), Types::STRING, span));
            }
            let line = self.line_of(span);
            let file = self.file_name(span).to_string();
            let func = cx.fn_name.clone();
            slots[2].default = Some(mk(ExprKind::Str(file), Types::STRING, span));
            slots[3].default = Some(mk(ExprKind::Int(line), Types::INT, span));
            slots[4].default = Some(mk(ExprKind::Str(func), Types::STRING, span));
            for s in &mut slots[2..5] {
                s.fixed = true;
            }
            // `try e as R(…)`: the error of `e` is the cause (section 8.3).
            if let Some((err, at)) = self.as_err.take() {
                let errs = err.ty;
                let cause = if slots[1].ty == Types::STRING {
                    Some(mk(ExprKind::Builtin(Builtin::CauseText, vec![err]), Types::STRING, span))
                } else if self.types.assignable(errs, slots[1].ty) {
                    Some(self.coerce(err, slots[1].ty))
                } else {
                    let (se, sc) = (self.types.show(errs), self.types.show(slots[1].ty));
                    let n = self.records[r.0 as usize].name.clone();
                    self.error(at, format!("`try … as {}` puts the error in `cause`, which is `{}`, but this can give `{}` (section 8.3)", n, sc, se));
                    None
                };
                slots[1].default = cause;
                slots[1].fixed = true;
            }
        }
        let ty = self.types.record_ty(r);
        match self.bind_args(cx, &what, &slots, args, false, span) {
            Some(xs) => mk(ExprKind::Record(r, xs), ty, span),
            None => unknown(span),
        }
    }

    /// What an element of a fixed-size array with no initializer starts as
    /// (section 9.1): `0`, `0.0`, `false` or `""` for its type, and a
    /// record whose fields have their initializers or start the same way.
    /// `None` for a type with no such value, such as a class: then the
    /// array needs an initializer.
    pub(crate) fn start_value(&self, t: TyId, span: Span) -> Option<hir::Expr> {
        self.start_value_in(t, span, &mut vec![])
    }

    /// `start_value` inside the records in `open`: a record that contains
    /// itself, which is an error of its own, has no starting value.
    fn start_value_in(
        &self,
        t: TyId,
        span: Span,
        open: &mut Vec<RecordId>,
    ) -> Option<hir::Expr> {
        let kind = match self.types.get(t).clone() {
            Ty::Int(_) => ExprKind::Int(0),
            Ty::Float(_) => ExprKind::Float(0.0),
            Ty::Bool => ExprKind::Bool(false),
            Ty::String => ExprKind::Str(String::new()),
            Ty::Bytes => ExprKind::Bytes(vec![]),
            Ty::Duration => ExprKind::Duration(0),
            Ty::CStr | Ty::CPtr => ExprKind::Zero,
            Ty::Array(_) => ExprKind::Array(vec![]),
            Ty::Map(..) => ExprKind::Map(vec![]),
            Ty::Set(_) => ExprKind::Set(vec![]),
            Ty::Fixed(e, _) => {
                let x = self.start_value_in(e, span, open)?;
                if is_zero(&x) {
                    ExprKind::Zero
                } else {
                    ExprKind::Fill(Box::new(x))
                }
            }
            Ty::Record(r) if !self.records[r.0 as usize].is_error => {
                let fields: Vec<_> = self.records[r.0 as usize]
                    .fields
                    .iter()
                    .map(|f| (f.default.clone(), f.ty))
                    .collect();
                if open.contains(&r) {
                    return None;
                }
                open.push(r);
                let mut xs = vec![];
                for (default, ty) in fields {
                    xs.push(match default {
                        Some(d) => d,
                        None => self.start_value_in(ty, span, open)?,
                    });
                }
                open.pop();
                ExprKind::Record(r, xs)
            }
            // A union starts as `undefined` or `null` when it holds it.
            _ if self.types.contains(t, Types::UNDEFINED) => {
                let u = mk(ExprKind::Undefined, Types::UNDEFINED, span);
                return Some(mk(ExprKind::Coerce(Box::new(u)), t, span));
            }
            _ if self.types.contains(t, Types::NULL) => {
                let n = mk(ExprKind::Null, Types::NULL, span);
                return Some(mk(ExprKind::Coerce(Box::new(n)), t, span));
            }
            _ => return None,
        };
        Some(mk(kind, t, span))
    }

    /// Checks a built-in's arguments, all positional: `min` of them are
    /// required, the rest of `tys` optional.
    pub(crate) fn builtin_args(
        &mut self,
        cx: &mut BodyCx,
        name: &str,
        args: &[ast::Arg],
        tys: &[TyId],
        min: usize,
        span: Span,
    ) -> Vec<hir::Expr> {
        if let Some(a) = args.iter().find(|a| a.name.is_some()) {
            self.error(
                a.name.as_ref().unwrap().span,
                format!("`{}` takes no named arguments", name),
            );
        }
        if tys.is_empty() && !args.is_empty() {
            self.error(
                span,
                format!("`{}` takes no arguments, found {}", name, args.len()),
            );
        } else if args.len() < min || args.len() > tys.len() {
            let n = if min == tys.len() {
                format!("{}", min)
            } else {
                format!("{} or {}", min, tys.len())
            };
            self.error(
                span,
                format!(
                    "`{}` takes {} argument{}, found {}",
                    name,
                    n,
                    if tys.len() == 1 { "" } else { "s" },
                    args.len()
                ),
            );
        }
        let mut out = vec![];
        for (i, a) in args.iter().enumerate().take(tys.len()) {
            let v = self.expr(cx, &a.value, Some(tys[i]));
            out.push(self.coerce(v, tys[i]));
        }
        out
    }

    fn assert(&mut self, cx: &mut BodyCx, args: &[ast::Arg], span: Span) -> hir::Expr {
        if args.is_empty() || args.len() > 2 || args.iter().any(|a| a.name.is_some()) {
            self.error(span, "`assert` takes a condition and an optional message: `assert(cond)` or `assert(cond, \"message\")`");
            return unknown(span);
        }
        let (c, t, _) = self.cond(cx, &args[0].value);
        let c = self.need_bool(c);
        let mut xs = vec![c];
        if let Some(m) = args.get(1) {
            let v = self.expr(cx, &m.value, Some(Types::STRING));
            xs.push(self.coerce(v, Types::STRING));
        }
        // After `assert(x is T)`, `x` is a `T`: the program stops otherwise.
        self.apply(cx, &t);
        mk(ExprKind::Builtin(Builtin::Assert, xs), Types::VOID, span)
    }

    fn wrap(&mut self, cx: &mut BodyCx, args: &[ast::Arg], span: Span) -> hir::Expr {
        if args.len() != 2 || args.iter().any(|a| a.name.is_some()) {
            self.error(
                span,
                "`wrap` takes an error and a message: `wrap(e, \"text\")`",
            );
            return unknown(span);
        }
        let e = self.expr(cx, &args[0].value, None);
        let ty = e.ty;
        if ty != Types::UNKNOWN {
            let ms = self.types.members(ty);
            if !ms.iter().all(|&m| self.types.is_error_member(m)) {
                let s = self.types.show(ty);
                self.error(
                    args[0].value.span,
                    format!("`wrap` needs an error; this is `{}`, so narrow it first", s),
                );
                return unknown(span);
            }
            for m in ms {
                if let Ty::Record(r) = *self.types.get(m) {
                    if self.records[r.0 as usize].fields[1].ty != Types::STRING {
                        let n = self.records[r.0 as usize].name.clone();
                        self.error(args[0].value.span, format!("`wrap` needs an error whose `cause` is a string, but `{}` declares its own `cause` (section 8.4)", n));
                    }
                }
            }
        }
        let m = self.expr(cx, &args[1].value, Some(Types::STRING));
        let m = self.coerce(m, Types::STRING);
        let line = self.line_of(span);
        let file = self.file_name(span).to_string();
        let func = cx.fn_name.clone();
        let xs = vec![
            e,
            m,
            mk(ExprKind::Str(file), Types::STRING, span),
            mk(ExprKind::Int(line), Types::INT, span),
            mk(ExprKind::Str(func), Types::STRING, span),
        ];
        mk(ExprKind::Builtin(Builtin::Wrap, xs), ty, span)
    }

    /// `int(x)`, `float(x)`, `string(x)` and the sized forms (section 3.11).
    fn convert(
        &mut self,
        cx: &mut BodyCx,
        name: &str,
        to: TyId,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        if args.len() != 1 || args[0].name.is_some() {
            self.error(span, format!("`{}(…)` converts one value", name));
            return unknown(span);
        }
        let x = self.expr(cx, &args[0].value, None);
        if x.ty == Types::UNKNOWN || to == Types::UNKNOWN {
            return unknown(span);
        }
        let from = x.ty;
        if from == Types::CSTRING && to == Types::STRING {
            return self.c_string_convert(x, span);
        }
        if matches!(
            (self.types.get(from), self.types.get(to)),
            (Ty::CStr | Ty::CPtr, Ty::CStr | Ty::CPtr)
        ) {
            // `cstring(p)` and `cpointer(s)` (section 15.6).
            if from == to {
                return x;
            }
            return mk(ExprKind::Builtin(Builtin::Convert, vec![x]), to, span);
        }
        // An address as a number and back, as C's `(intptr_t)p` (section
        // 15.6): `cpointer(0)` is the null pointer.
        let addr = |t: &Ty| {
            matches!(
                t,
                Ty::Int(crate::types::IntTy::I64 | crate::types::IntTy::U64)
            )
        };
        if matches!(
            (self.types.get(from), self.types.get(to)),
            (Ty::CPtr, t) if addr(t)
        ) || matches!(
            (self.types.get(from), self.types.get(to)),
            (t, Ty::CPtr) if addr(t)
        ) {
            return mk(ExprKind::Builtin(Builtin::Convert, vec![x]), to, span);
        }
        let (fs, ts) = (self.types.show(from), self.types.show(to));
        if self.types.is_union(from) {
            self.error(
                x.span,
                format!("`{}` must be narrowed before it is converted", fs),
            );
            return unknown(span);
        }
        let numeric = |t: &Ty| matches!(t, Ty::Int(_) | Ty::Float(_));
        let (f, t) = (self.types.get(from).clone(), self.types.get(to).clone());
        if numeric(&f) && numeric(&t)
            || (to == Types::STRING
                && matches!(
                    f,
                    Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::String | Ty::Duration
                ))
        {
            if from == to {
                return x;
            }
            return mk(ExprKind::Builtin(Builtin::Convert, vec![x]), to, span);
        }
        if from == Types::STRING && numeric(&t) {
            // Parsing may fail, so the result holds `error`.
            let rt = self.types.union(&[to, Types::ERROR]);
            return mk(ExprKind::Builtin(Builtin::Parse, vec![x]), rt, span);
        }
        self.error(
            span,
            format!("there is no conversion from `{}` to `{}`", fs, ts),
        );
        unknown(span)
    }

    fn enum_from(
        &mut self,
        cx: &mut BodyCx,
        e: EnumId,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let Some(b) = self.enums[e.0 as usize].backing else {
            let n = self.enums[e.0 as usize].name.clone();
            self.error(
                span,
                format!(
                    "enum `{}` has no values; only a backed enum has `.from(…)`",
                    n
                ),
            );
            return unknown(span);
        };
        let n = format!("{}.from", self.enums[e.0 as usize].name);
        let xs = self.builtin_args(cx, &n, args, &[b], 1, span);
        let et = self.types.enum_ty(e);
        let ty = self.types.union(&[et, Types::NULL]);
        mk(ExprKind::Builtin(Builtin::EnumFrom(e), xs), ty, span)
    }
}

impl<'a> Checker<'a> {
    /// `test.equal(…)` and the other `std.test` checks (section 19.8).
    fn std_test_call(
        &mut self,
        cx: &mut BodyCx,
        f: &str,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let name = format!("test.{}", f);
        if !cx.in_test {
            self.error(
                span,
                "`std.test` checks can only be used inside `test` blocks (section 19.8)",
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        }
        match f {
            "equal" | "not_equal" => self.test_equal(cx, &name, f == "not_equal", args, span),
            "near" => {
                // `within` may be given by name (section 19.8).
                let mut args = args.to_vec();
                if let Some(w) = args.get_mut(2) {
                    if w.name.as_ref().is_some_and(|n| n.name == "within") {
                        w.name = None;
                    }
                }
                let mut xs = self.builtin_args(
                    cx,
                    &name,
                    &args,
                    &[Types::FLOAT, Types::FLOAT, Types::FLOAT],
                    2,
                    span,
                );
                if xs.len() == 2 {
                    xs.push(mk(ExprKind::Float(0.000000001), Types::FLOAT, span));
                }
                mk(ExprKind::Builtin(Builtin::TestNear, xs), Types::VOID, span)
            }
            "is_error" => self.test_is_error(cx, &name, args, span),
            "fail" | "skip" => {
                let xs = self.builtin_args(cx, &name, args, &[Types::STRING], 1, span);
                let b = if f == "fail" {
                    Builtin::TestFail
                } else {
                    Builtin::TestSkip
                };
                mk(ExprKind::Builtin(b, xs), Types::NEVER, span)
            }
            "temp_dir" => {
                let xs = self.builtin_args(cx, &name, args, &[], 0, span);
                mk(
                    ExprKind::Builtin(Builtin::TestTempDir, xs),
                    Types::STRING,
                    span,
                )
            }
            _ => {
                self.error(
                    span,
                    format!(
                        "`std.test` has no `{}`; its checks are equal, not_equal, near, is_error, fail, skip and temp_dir",
                        f
                    ),
                );
                for a in args {
                    let _ = self.expr(cx, &a.value, None);
                }
                unknown(span)
            }
        }
    }

    /// `test.equal(actual, expected)`: both sides take one type, the one
    /// the other side fits into.
    fn test_equal(
        &mut self,
        cx: &mut BodyCx,
        name: &str,
        negate: bool,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        if let Some(a) = args.iter().find(|a| a.name.is_some()) {
            self.error(
                a.name.as_ref().unwrap().span,
                format!("`{}` takes no named arguments", name),
            );
        }
        if args.len() != 2 {
            self.error(
                span,
                format!("`{}` takes 2 arguments, found {}", name, args.len()),
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        }
        let a = self.expr(cx, &args[0].value, None);
        let b = self.expr(cx, &args[1].value, Some(a.ty));
        if a.ty == Types::UNKNOWN || b.ty == Types::UNKNOWN {
            return unknown(span);
        }
        // A variable narrowed by an earlier assignment is compared at its
        // declared type, so `?string s = null; test.equal(s, "x")` works.
        let widen = |x: hir::Expr| match x.kind {
            ExprKind::Narrow(inner) => *inner,
            _ => x,
        };
        let (a, b) = if self.types.assignable(b.ty, a.ty) || self.types.assignable(a.ty, b.ty) {
            (a, b)
        } else {
            (widen(a), widen(b))
        };
        let (a, b) = if self.types.assignable(b.ty, a.ty) {
            let t = a.ty;
            (a, self.coerce(b, t))
        } else if self.types.assignable(a.ty, b.ty) {
            let t = b.ty;
            (self.coerce(a, t), b)
        } else {
            let (x, y) = (self.types.show(a.ty), self.types.show(b.ty));
            self.error(
                span,
                format!(
                    "`{}` compares two values of one type; found `{}` and `{}`",
                    name, x, y
                ),
            );
            return unknown(span);
        };
        let t = a.ty;
        let ok = if self.types.is_union(t) {
            self.types
                .members(t)
                .iter()
                .all(|&m| !self.types.is_error_member(m) && self.equatable(m))
        } else {
            self.equatable(t)
        };
        if !ok {
            let s = self.types.show(t);
            let mut d = ppl_syntax::diag::Diagnostic::error(
                span,
                format!("`{}` cannot compare values of type `{}`", name, s),
            );
            if t == Types::ERROR {
                d = d.note("errors are not compared as values; check the type with `test.is_error`, or narrow to an error record with `is` and compare its fields");
            } else if self.types.has_error(t) {
                d = d.note(
                    "take the value out first with `try`, or check the error with `test.is_error`",
                );
            }
            self.diags.push(d);
            return unknown(span);
        }
        mk(
            ExprKind::Builtin(Builtin::TestEqual(negate), vec![a, b]),
            Types::VOID,
            span,
        )
    }

    /// `__("Save")` and `__("{n} file", "{n} files", n)` (section 19.26). This compiler only builds
    /// the one written in PPL and reads no translations: the text is as it is written.
    fn as_written(&mut self, cx: &mut BodyCx, args: &[ast::Arg], span: Span) -> hir::Expr {
        if cx.in_const {
            self.error(span, "`__()` cannot be used in a constant expression, since the language is known only when the program runs; make it `static readonly`, which gets its value as the program starts (section 19.26)");
            return unknown(span);
        }
        let mut plain: Vec<&ast::Expr> = vec![];
        for a in args {
            if a.moved || a.spread {
                self.error(a.span, "`__()` takes no `move` and no `...`");
                return unknown(span);
            }
            let Some(name) = &a.name else {
                plain.push(&a.value);
                continue;
            };
            if name.name != "context" {
                self.error(a.span, format!("`__()` has no parameter `{}`; the only one with a name is `context:` (section 19.26)", name.name));
                return unknown(span);
            }
            if !is_written_out(&a.value, true) {
                self.error(a.value.span, "the context of `__()` is a plain string literal (section 19.26)");
                return unknown(span);
            }
        }
        if plain.len() != 1 && plain.len() != 3 {
            self.error(span, "`__()` takes a text, as in `__(\"Save\")`, or a text for one, a text for more and the number, as in `__(\"{n} file\", \"{n} files\", n)` (section 19.26)");
            return unknown(span);
        }
        for text in plain.iter().take(2) {
            if !is_written_out(text, false) {
                self.error(text.span, "the text of `__()` is written out in the call, since the compiler lists the texts for the translators; for one of several texts, write a call for each (section 19.26)");
                return unknown(span);
            }
        }
        for text in plain.iter().take(2) {
            let (empty, twice) = of_text(text);
            if empty {
                self.error(text.span, "the text of `__()` is empty (section 19.26)");
                return unknown(span);
            }
            if let Some(n) = twice {
                self.error(text.span, format!("a translator could not tell the value `{{{}}}` from the braces that this text writes itself; join the two with `+` (section 19.26)", n));
                return unknown(span);
            }
        }
        let one = self.expr(cx, plain[0], Some(Types::STRING));
        if plain.len() == 1 {
            return one;
        }
        let many = self.expr(cx, plain[1], Some(Types::STRING));
        let n = self.expr(cx, plain[2], Some(Types::INT));
        let n = self.coerce(n, Types::INT);
        if n.ty != Types::INT {
            if n.ty != Types::UNKNOWN {
                let s = self.types.show(n.ty);
                self.error(plain[2].span, format!("the number of `__()` is an `int`, found `{}`", s));
            }
            return unknown(span);
        }
        let single = mk(
            ExprKind::Binary {
                op: ast::BinaryOp::Eq,
                operand: Types::INT,
                lhs: Box::new(n),
                rhs: Box::new(mk(ExprKind::Int(1), Types::INT, span)),
            },
            Types::BOOL,
            span,
        );
        mk(
            ExprKind::Ternary(Box::new(single), Box::new(one), Box::new(many)),
            Types::STRING,
            span,
        )
    }

    /// `test.is_error(result, kind)`, where `kind` names an error record or
    /// is `error`.
    fn test_is_error(
        &mut self,
        cx: &mut BodyCx,
        name: &str,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        if args.len() != 2 || args.iter().any(|a| a.name.is_some()) {
            self.error(
                span,
                format!("`{}` takes 2 arguments: a result and an error type", name),
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        }
        let mut v = self.expr(cx, &args[0].value, None);
        // A variable narrowed by an earlier assignment is checked at its
        // declared type.
        if let ExprKind::Narrow(inner) = &v.kind {
            if !self.types.has_error(v.ty) && self.types.has_error(inner.ty) {
                v = (**inner).clone();
            }
        }
        let kind = match &unparen(&args[1].value).kind {
            ast::ExprKind::Ident(n) if n == "error" => Some(Types::ERROR),
            ast::ExprKind::Ident(n) => match self.global(n) {
                Some(Global::Record(r)) => {
                    let t = self.types.record_ty(r);
                    self.types.is_error_record(t).then_some(t)
                }
                _ => None,
            },
            _ => None,
        };
        let Some(kind) = kind else {
            self.error(
                args[1].value.span,
                "name an error record, or `error` for any error",
            );
            return unknown(span);
        };
        if v.ty == Types::UNKNOWN {
            return unknown(span);
        }
        let fits = if kind == Types::ERROR {
            self.types.has_error(v.ty)
        } else {
            self.types.assignable(kind, v.ty)
        };
        if !fits {
            let (vs, ks) = (self.types.show(v.ty), self.types.show(kind));
            self.error(
                args[0].value.span,
                format!("a value of type `{}` can never hold `{}`", vs, ks),
            );
            return unknown(span);
        }
        mk(
            ExprKind::Builtin(Builtin::TestIsError(kind), vec![v]),
            Types::VOID,
            span,
        )
    }
}

/// Whether a text of `__()` is a literal; a `plain` one has no values in it.
fn is_written_out(e: &ast::Expr, plain: bool) -> bool {
    match &unparen(e).kind {
        ast::ExprKind::RawStr(_) => true,
        ast::ExprKind::Str(parts) => {
            !plain || parts.iter().all(|p| matches!(p, ppl_syntax::token::StrPart::Text(_)))
        }
        _ => false,
    }
}

/// Whether a text of `__()` is empty, and the name of a value that it also writes itself in braces.
fn of_text(e: &ast::Expr) -> (bool, Option<String>) {
    use ppl_syntax::token::StrPart;
    let parts = match &unparen(e).kind {
        ast::ExprKind::RawStr(s) => return (s.is_empty(), None),
        ast::ExprKind::Str(parts) => parts,
        _ => return (false, None),
    };
    let mut written = String::new();
    let mut names = vec![];
    for p in parts {
        match p {
            StrPart::Text(t) => {
                written.push_str(t);
                written.push('\0');
            }
            StrPart::Interp(path) => {
                let all: Vec<&str> = path.iter().map(|(n, _)| n.as_str()).collect();
                names.push(all.join("."));
            }
        }
    }
    let empty = names.is_empty() && written.trim_matches('\0').is_empty();
    let twice = names.into_iter().find(|n| written.contains(&format!("{{{}}}", n)));
    (empty, twice)
}
