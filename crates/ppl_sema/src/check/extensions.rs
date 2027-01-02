//! Extensions (section 10.8).
//!
//! An extension method is a plain function that takes the value as
//! `this`. A call `x.name(…)` that the type of `x` does not answer itself
//! looks for an extension in scope: one declared in the current module or
//! in a module it imports. A generic extension, or a generic method of
//! one, is a generic function whose first type parameters are the
//! extension's, worked out from the type of `x`.

use std::collections::HashMap;

use ppl_syntax::ast::{self, MemberKind, Modifier};
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::span::Span;

use super::expr::unknown;
use super::generics::GenericFn;
use super::{BodyCx, Checker, FnSrc};
use crate::hir::{self, ExprKind, FnId};
use crate::types::{Ty, TyId, Types};

pub(crate) struct ExtInfo<'a> {
    pub ast: &'a ast::ExtendDecl,
    pub module: usize,
    /// The extended type; in a generic extension, with its type
    /// parameters as `Ty::Param`.
    pub target: TyId,
    pub methods: Vec<(String, ExtFn)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ExtFn {
    Plain(FnId),
    /// An entry in `generics`.
    Generic(usize),
}

/// An extension method that a call can use.
#[derive(Clone, Copy)]
pub(crate) struct Found {
    pub ext: usize,
    pub f: ExtFn,
    /// How many classes up from the value's class the extended class is;
    /// 0 for any other type.
    pub depth: usize,
}

const STRING_METHODS: &[&str] = &[
    "is_empty",
    "contains",
    "starts_with",
    "ends_with",
    "find",
    "find_last",
    "slice",
    "replace",
    "split",
    "repeat",
    "get",
    "lower",
    "upper",
    "is_letter",
    "trim",
    "trim_start",
    "trim_end",
    "pad_start",
    "pad_end",
    "lines",
    "chars",
    "bytes",
];
const BYTES_METHODS: &[&str] = &[
    "is_empty",
    "contains",
    "starts_with",
    "ends_with",
    "find",
    "find_last",
    "slice",
    "replace",
    "split",
    "repeat",
    "get",
];
const INT_METHODS: &[&str] = &["abs", "min", "max", "clamp", "pow", "to_base"];
const FLOAT_METHODS: &[&str] = &[
    "abs",
    "min",
    "max",
    "clamp",
    "round",
    "floor",
    "ceil",
    "trunc",
    "is_nan",
    "is_finite",
];
const DURATION_METHODS: &[&str] = &[
    "to_nanos",
    "to_millis",
    "to_seconds",
    "to_string",
    "abs",
    "min",
    "max",
];
const ARRAY_METHODS: &[&str] = &[
    "is_empty", "first", "last", "get", "contains", "index_of", "slice", "sorted", "reversed",
    "map", "reduce", "filter", "find", "any", "all", "join", "push", "pop", "insert", "remove",
    "clear", "truncate", "sort", "reverse", "sum", "product", "min", "max", "dot",
];
const MAP_METHODS: &[&str] = &[
    "is_empty", "filter", "has", "get", "keys", "values", "remove", "clear",
];
const SET_METHODS: &[&str] = &[
    "is_empty",
    "has",
    "to_array",
    "union",
    "intersect",
    "difference",
    "add",
    "remove",
    "clear",
];

impl<'a> Checker<'a> {
    /// Records an `extend` block; its methods are functions, or generic
    /// functions when the extension or the method has type parameters.
    pub(crate) fn collect_extend(&mut self, x: &'a ast::ExtendDecl) {
        let e = self.exts.len();
        let module = self.mod_of(x.span);
        let mut methods: Vec<(String, ExtFn)> = vec![];
        for m in &x.methods {
            for a in &m.annotations {
                self.error(
                    a.span,
                    "an extension method takes no annotations; reflection does not list extensions (section 10.8)",
                );
            }
            let f = match &m.kind {
                MemberKind::Method(f) => f,
                MemberKind::Field { name, .. } => {
                    self.error(
                        name.span,
                        "an extension adds methods only, not fields (section 10.8)",
                    );
                    continue;
                }
                MemberKind::Construct { .. } => {
                    self.error(
                        m.span,
                        "an extension adds methods only, not constructors (section 10.8)",
                    );
                    continue;
                }
                MemberKind::Const(k) => {
                    self.error(
                        k.name.span,
                        "an extension adds methods only, not constants (section 10.8)",
                    );
                    continue;
                }
                _ => {
                    self.error(m.span, "an extension holds methods only (section 10.8)");
                    continue;
                }
            };
            let mut ok = true;
            for (md, sp) in &m.modifiers.0 {
                let msg = match md {
                    Modifier::Static => "an extension adds instance methods only, so `static` cannot be used (section 10.8)".to_string(),
                    Modifier::Public | Modifier::Private | Modifier::Protected => format!(
                        "`{}` cannot be used on an extension method; it can be called wherever the extension applies (section 10.8)",
                        md.as_str()
                    ),
                    _ => format!("`{}` cannot be used on an extension method", md.as_str()),
                };
                self.error(*sp, msg);
                if *md == Modifier::Static {
                    ok = false;
                }
            }
            if !ok {
                continue;
            }
            if f.body.is_none() {
                self.error(f.span, "an extension method needs a body");
                continue;
            }
            if methods.iter().any(|(n, _)| *n == f.name.name) {
                self.error(
                    f.name.span,
                    format!(
                        "method `{}` is declared twice in this extension",
                        f.name.name
                    ),
                );
                continue;
            }
            let ef = if !x.type_params.is_empty() || !f.type_params.is_empty() {
                let g = self.generics.len();
                let mut gf = GenericFn::new(f);
                gf.ext = Some(e);
                let mut names: Vec<String> =
                    x.type_params.iter().map(|t| t.name.name.clone()).collect();
                names.extend(gf.names);
                gf.names = names;
                self.generics.push(gf);
                ExtFn::Generic(g)
            } else {
                ExtFn::Plain(self.add_fn(FnSrc::Ext { decl: f, ext: e }, f.name.name.clone()))
            };
            methods.push((f.name.name.clone(), ef));
        }
        self.exts.push(ExtInfo {
            ast: x,
            module,
            target: Types::UNKNOWN,
            methods,
        });
    }

    /// The type each extension extends, checked against what may be
    /// extended.
    pub(crate) fn resolve_exts(&mut self) {
        for e in 0..self.exts.len() {
            let x = self.exts[e].ast;
            let mut scope = HashMap::new();
            for (i, tp) in x.type_params.iter().enumerate() {
                if x.type_params[..i]
                    .iter()
                    .any(|q| q.name.name == tp.name.name)
                {
                    self.error(
                        tp.name.span,
                        format!("type parameter `{}` is declared twice", tp.name.name),
                    );
                }
                let t = self.types.param(&tp.name.name);
                scope.insert(tp.name.name.clone(), t);
            }
            let saved = std::mem::replace(&mut self.type_scope, scope);
            let t = self.resolve_ty(&x.target);
            self.type_scope = saved;
            let ok = self.ext_target_ok(t, x.target.span);
            if ok {
                for tp in &x.type_params {
                    let mut probe = HashMap::new();
                    for q in &x.type_params {
                        let p = self.types.param(&q.name.name);
                        probe.insert(q.name.name.clone(), p);
                    }
                    probe.insert(tp.name.name.clone(), Types::NEVER);
                    if self.types.subst(t, &probe) == t {
                        self.error(
                            tp.name.span,
                            format!(
                                "type parameter `{}` must appear in the extended type, as in `extend<{}> array<{}>` (section 10.8)",
                                tp.name.name, tp.name.name, tp.name.name
                            ),
                        );
                    }
                }
            }
            let t = if ok { t } else { Types::UNKNOWN };
            self.exts[e].target = t;
            let shown = self.types.show(t);
            for (n, f) in self.exts[e].methods.clone() {
                if let ExtFn::Plain(f) = f {
                    self.sigs[f.0 as usize].name = format!("{}.{}", shown, n);
                }
            }
        }
        // The same method for the same type twice in one module.
        for a in 0..self.exts.len() {
            for b in 0..a {
                let (ea, eb) = (&self.exts[a], &self.exts[b]);
                if ea.module != eb.module || ea.target != eb.target || ea.target == Types::UNKNOWN {
                    continue;
                }
                let dups: Vec<String> = ea
                    .methods
                    .iter()
                    .filter(|(n, _)| eb.methods.iter().any(|(m, _)| m == n))
                    .map(|(n, _)| n.clone())
                    .collect();
                let ast = ea.ast;
                for n in dups {
                    let span = ast
                        .methods
                        .iter()
                        .find_map(|m| match &m.kind {
                            MemberKind::Method(f) if f.name.name == n => Some(f.name.span),
                            _ => None,
                        })
                        .unwrap_or(ast.span);
                    let s = self.types.show(self.exts[a].target);
                    self.error(
                        span,
                        format!("this module already extends `{}` with a method `{}`", s, n),
                    );
                }
            }
        }
    }

    fn ext_target_ok(&mut self, t: TyId, span: Span) -> bool {
        let what = match self.types.get(t) {
            Ty::Unknown => return false,
            Ty::Iface(_) | Ty::Inst { iface: true, .. } => {
                "an interface cannot be extended; extend the classes that implement it (section 10.8)"
            }
            Ty::Union(_) => {
                "a union type cannot be extended; extend each of its member types (section 10.8)"
            }
            Ty::Param(_) => {
                "an extension names the type it extends, as in `extend<T> array<T>`; a bare type parameter would extend every type"
            }
            Ty::Handle(..) => {
                self.unsupported(span, "extensions of threads, shared values, atomics and channels");
                return false;
            }
            Ty::Error | Ty::Null | Ty::Undefined | Ty::Void | Ty::Never | Ty::TypeOf(_) => {
                let s = self.types.show(t);
                self.error(span, format!("`{}` cannot be extended (section 10.8)", s));
                return false;
            }
            _ => return true,
        };
        self.error(span, what);
        false
    }

    /// Warns about extension methods that the extended type's own
    /// methods hide, so they are never called (section 10.8).
    pub(crate) fn ext_hidden_warnings(&mut self) {
        for e in 0..self.exts.len() {
            let t = self.exts[e].target;
            if t == Types::UNKNOWN || matches!(self.types.get(t), Ty::Inst { .. }) {
                continue;
            }
            let ast = self.exts[e].ast;
            for (n, _) in self.exts[e].methods.clone() {
                if !self.own_method(t, &n) {
                    continue;
                }
                let span = ast
                    .methods
                    .iter()
                    .find_map(|m| match &m.kind {
                        MemberKind::Method(f) if f.name.name == n => Some(f.name.span),
                        _ => None,
                    })
                    .unwrap_or(ast.span);
                let s = self.types.show(t);
                self.diags.push(Diagnostic::warning(
                    span,
                    format!(
                        "`{}` already has a member `{}`, which wins over this extension method, so it is never called (section 10.8)",
                        s, n
                    ),
                ));
                self.ext_hidden.insert((e, n));
            }
        }
    }

    /// Whether type `t` answers `.name(…)` itself: a method or field it
    /// declares or inherits, or a built-in method.
    pub(crate) fn own_method(&self, t: TyId, name: &str) -> bool {
        let has = |list: &[&str]| list.contains(&name);
        match self.types.get(t) {
            Ty::Class(c) => {
                let ci = &self.class_info[c.0 as usize];
                ci.methods.contains_key(name) || ci.fields.contains_key(name)
            }
            Ty::Record(r) => {
                self.record_methods
                    .get(r.0 as usize)
                    .is_some_and(|m| m.contains_key(name))
                    || self
                        .records
                        .get(r.0 as usize)
                        .is_some_and(|rec| rec.fields.iter().any(|f| f.name == name))
            }
            Ty::String => has(STRING_METHODS),
            Ty::Bytes => has(BYTES_METHODS),
            Ty::Int(_) => has(INT_METHODS),
            Ty::Float(_) => has(FLOAT_METHODS),
            Ty::Duration => has(DURATION_METHODS),
            Ty::Array(_) | Ty::Fixed(..) => has(ARRAY_METHODS),
            Ty::Map(..) => has(MAP_METHODS),
            Ty::Set(_) => has(SET_METHODS),
            Ty::Iface(_) | Ty::Handle(..) | Ty::Union(_) | Ty::Unknown => true,
            _ => false,
        }
    }

    /// Whether `t` still mentions a type parameter; unlike `has_param`,
    /// a use of a generic class counts only through its arguments.
    fn open_param(&self, t: TyId) -> bool {
        match self.types.get(t) {
            Ty::Param(_) => true,
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => self.open_param(*e),
            Ty::Map(k, v) => self.open_param(*k) || self.open_param(*v),
            Ty::Func(ps, r, _) => ps.iter().any(|&p| self.open_param(p)) || self.open_param(*r),
            Ty::TypeOf(x) | Ty::Handle(_, x) => self.open_param(*x),
            Ty::Union(ms) => ms.iter().any(|&m| self.open_param(m)),
            Ty::Inst { args, .. } => args.iter().any(|&a| self.open_param(a)),
            _ => false,
        }
    }

    fn ext_in_scope(&self, e: usize) -> bool {
        let m = self.exts[e].module;
        m == self.cur_mod || self.modules[self.cur_mod].imports.contains(&m)
    }

    /// The extension method in scope that `.name(…)` on a value of type
    /// `t` would call: `Ok(None)` when there is none, `Err(())` when two
    /// apply equally (reported here).
    pub(crate) fn find_ext(
        &mut self,
        t: TyId,
        name: &str,
        span: Span,
        report: bool,
    ) -> Result<Option<Found>, ()> {
        if t == Types::UNKNOWN {
            return Ok(None);
        }
        let mut found: Vec<Found> = vec![];
        for e in 0..self.exts.len() {
            if !self.ext_in_scope(e) {
                continue;
            }
            let Some(&(_, f)) = self.exts[e].methods.iter().find(|(n, _)| n == name) else {
                continue;
            };
            let target = self.exts[e].target;
            if target == Types::UNKNOWN {
                continue;
            }
            let concrete = if self.types.has_param(target) {
                let mut bind = HashMap::new();
                self.unify(target, t, &mut bind);
                let s = self.types.subst(target, &bind);
                if self.open_param(s) {
                    continue;
                }
                self.concretize(s, span)
            } else {
                target
            };
            let depth = if concrete == t {
                0
            } else {
                match (self.types.get(t), self.types.get(concrete)) {
                    (&Ty::Class(c), &Ty::Class(p)) if self.types.is_subclass(c, p) => {
                        let mut d = 0;
                        let mut k = Some(c);
                        while let Some(x) = k {
                            if x == p {
                                break;
                            }
                            d += 1;
                            k = self.types.class_parent(x);
                        }
                        d
                    }
                    _ => continue,
                }
            };
            found.push(Found { ext: e, f, depth });
        }
        let Some(best) = found.iter().map(|f| f.depth).min() else {
            return Ok(None);
        };
        let at: Vec<Found> = found.into_iter().filter(|f| f.depth == best).collect();
        if at.len() > 1 {
            if report {
                let s = self.types.show(t);
                let mut mods: Vec<String> = at
                    .iter()
                    .map(|f| format!("`{}`", self.modules[self.exts[f.ext].module].name))
                    .collect();
                mods.sort();
                mods.dedup();
                self.error(
                    span,
                    format!(
                        "two extensions in scope give `{}` a method `{}`, from modules {}; import only one of them here, or rename one method (section 10.8)",
                        s,
                        name,
                        mods.join(" and ")
                    ),
                );
            }
            return Err(());
        }
        Ok(Some(at[0]))
    }

    /// `x.name(…)` where `name` may be an extension method: the call, or
    /// `None` when the type of `x` answers it itself or no extension does.
    pub(crate) fn try_ext_call(
        &mut self,
        cx: &mut BodyCx,
        object: &ast::Expr,
        name: &ast::Ident,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> Option<hir::Expr> {
        if !(0..self.exts.len()).any(|e| {
            self.ext_in_scope(e) && self.exts[e].methods.iter().any(|(n, _)| *n == name.name)
        }) {
            return None;
        }
        let t = self.peek_ty(cx, object);
        let own = self.own_method(t, &name.name);
        let found = match self.find_ext(t, &name.name, name.span, !own) {
            Ok(Some(f)) => f,
            Ok(None) => return None,
            Err(()) if own => return None,
            Err(()) => {
                let _ = self.expr(cx, object, None);
                for a in args {
                    let _ = self.expr(cx, &a.value, None);
                }
                return Some(unknown(span));
            }
        };
        if own {
            if self.ext_hidden.insert((found.ext, name.name.clone())) {
                let s = self.types.show(t);
                let m = self.modules[self.exts[found.ext].module].name.clone();
                self.diags.push(Diagnostic::warning(
                    name.span,
                    format!(
                        "this calls `{}`'s own `{}`; the extension method from module `{}` is hidden here (section 10.8)",
                        s, name.name, m
                    ),
                ));
            }
            return None;
        }
        let o = self.expr(cx, object, None);
        Some(self.ext_call(cx, found, o, type_args, args, span))
    }

    /// Calls extension method `found` on `recv`.
    pub(crate) fn ext_call(
        &mut self,
        cx: &mut BodyCx,
        found: Found,
        recv: hir::Expr,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        match found.f {
            ExtFn::Plain(f) => {
                let what = format!("`{}`", self.sigs[f.0 as usize].name);
                if !type_args.is_empty() {
                    self.error(
                        span,
                        format!(
                            "{} is not generic, so it takes no type arguments in `<…>` (section 10.6)",
                            what
                        ),
                    );
                    for a in args {
                        let _ = self.expr(cx, &a.value, None);
                    }
                    return unknown(span);
                }
                let this_ty = self.exts[found.ext].target;
                let recv = self.coerce(recv, this_ty);
                let ret = self.sigs[f.0 as usize].ret;
                let xs = self.bind_sig(cx, f, &what, args, span);
                let mut all = vec![recv];
                all.extend(xs);
                hir::Expr {
                    kind: ExprKind::Call(f, all),
                    ty: ret,
                    span,
                }
            }
            ExtFn::Generic(g) => self.ext_generic_call(cx, g, recv, type_args, args, span),
        }
    }

    /// A call of a generic extension method: the extension's type
    /// parameters come from the value, the method's own from `<…>` or
    /// from the arguments.
    fn ext_generic_call(
        &mut self,
        cx: &mut BodyCx,
        g: usize,
        recv: hir::Expr,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        self.resolve_generic_sig(g);
        let e = self.generics[g].ext.expect("an extension method");
        let n_ext = self.exts[e].ast.type_params.len();
        let decl = self.generics[g].decl;
        let names = self.generics[g].names.clone();
        let pat = self.generics[g].this_pat;
        let mut bind = HashMap::new();
        self.unify(pat, recv.ty, &mut bind);
        let label = format!("{}.{}", self.types.show(pat), decl.name.name);
        let own = &names[n_ext..];
        let fail = |this: &mut Self, cx: &mut BodyCx| {
            for a in args {
                let _ = this.expr(cx, &a.value, None);
            }
            unknown(span)
        };
        if !type_args.is_empty() {
            if type_args.len() != own.len() {
                self.error(
                    span,
                    format!(
                        "`{}` takes {} type argument{}, but {} {} given",
                        decl.name.name,
                        own.len(),
                        if own.len() == 1 { "" } else { "s" },
                        type_args.len(),
                        if type_args.len() == 1 { "was" } else { "were" }
                    ),
                );
                return fail(self, cx);
            }
            for (n, t) in own.iter().zip(type_args) {
                let t = self.resolve_ty(t);
                bind.insert(n.clone(), t);
            }
        } else if !own.is_empty() {
            let pats = self.generics[g].params.clone();
            let mut pos = 0;
            for a in args {
                let idx = match &a.name {
                    Some(n) => decl.params.iter().position(|p| p.name.name == n.name),
                    None => {
                        pos += 1;
                        Some(pos - 1)
                    }
                };
                let Some(i) = idx.filter(|&i| i < pats.len()) else {
                    continue;
                };
                if !self.types.has_param(pats[i]) {
                    continue;
                }
                let t = self.peek_ty(cx, &a.value);
                self.unify(pats[i], t, &mut bind);
            }
        }
        let mut targs = vec![];
        for n in &names {
            match bind.get(n) {
                Some(&t) => targs.push(t),
                None => {
                    self.error(
                        span,
                        format!(
                            "cannot work out `{}` for `{}` from the arguments; write `.{}<…>(…)`",
                            n, decl.name.name, decl.name.name
                        ),
                    );
                    return fail(self, cx);
                }
            }
        }
        if targs.contains(&Types::UNKNOWN) {
            return fail(self, cx);
        }
        let bounds = self.generics[g].bounds.clone();
        if !self.targs_fit(&label, &names, &bounds, &targs, span) {
            return fail(self, cx);
        }
        let f = self.instantiate(g, targs, span);
        let this_ty = self.types.subst(pat, &bind);
        let this_ty = self.concretize(this_ty, span);
        let recv = self.coerce(recv, this_ty);
        let ret = self.sigs[f.0 as usize].ret;
        let what = format!("`{}`", self.sigs[f.0 as usize].name);
        let xs = self.bind_sig(cx, f, &what, args, span);
        let mut all = vec![recv];
        all.extend(xs);
        hir::Expr {
            kind: ExprKind::Call(f, all),
            ty: ret,
            span,
        }
    }

    /// A class or record value as text through an extension's
    /// `fn to_string(): string`, if one in scope applies (section 3.2).
    pub(crate) fn ext_text(&mut self, x: hir::Expr) -> hir::Expr {
        if !matches!(self.types.get(x.ty), Ty::Class(_) | Ty::Record(_))
            || self.own_method(x.ty, "to_string")
        {
            return x;
        }
        let Ok(Some(found)) = self.find_ext(x.ty, "to_string", x.span, false) else {
            return x;
        };
        let span = x.span;
        match found.f {
            ExtFn::Plain(f) => {
                let sig = &self.sigs[f.0 as usize];
                if sig.ret != Types::STRING || sig.params.iter().any(|p| p.default.is_none()) {
                    return x;
                }
                let defaults: Vec<hir::Expr> = sig
                    .params
                    .iter()
                    .map(|p| {
                        let mut d = p.default.clone().unwrap();
                        d.span = span;
                        d
                    })
                    .collect();
                let this_ty = self.exts[found.ext].target;
                let mut all = vec![self.coerce(x, this_ty)];
                all.extend(defaults);
                hir::Expr {
                    kind: ExprKind::Call(f, all),
                    ty: Types::STRING,
                    span,
                }
            }
            ExtFn::Generic(g) => {
                self.resolve_generic_sig(g);
                let gf = &self.generics[g];
                let n_ext = self.exts[found.ext].ast.type_params.len();
                if gf.names.len() != n_ext
                    || gf.ret != Types::STRING
                    || gf.decl.params.iter().any(|p| p.default.is_none())
                {
                    return x;
                }
                let names = gf.names.clone();
                let pat = gf.this_pat;
                let mut bind = HashMap::new();
                self.unify(pat, x.ty, &mut bind);
                let Some(targs) = names
                    .iter()
                    .map(|n| bind.get(n).copied())
                    .collect::<Option<Vec<TyId>>>()
                else {
                    return x;
                };
                let label = format!("{}.to_string", self.types.show(pat));
                let bounds = self.generics[g].bounds.clone();
                if !self.targs_fit(&label, &names, &bounds, &targs, span) {
                    return x;
                }
                let f = self.instantiate(g, targs, span);
                let this_ty = self.types.subst(pat, &bind);
                let this_ty = self.concretize(this_ty, span);
                let mut all = vec![self.coerce(x, this_ty)];
                for p in &self.sigs[f.0 as usize].params {
                    let mut d = p.default.clone().unwrap_or_else(|| unknown(span));
                    d.span = span;
                    all.push(d);
                }
                hir::Expr {
                    kind: ExprKind::Call(f, all),
                    ty: Types::STRING,
                    span,
                }
            }
        }
    }
}
