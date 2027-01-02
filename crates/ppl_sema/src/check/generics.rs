//! Generic functions (section 10.6).
//!
//! A generic function is checked once for each list of type arguments it
//! is used with, as an ordinary function whose type parameters stand for
//! those types. Its signature is also kept with the type parameters as
//! `Ty::Param`, so a call can work out the type arguments from the types
//! of its arguments.

use std::collections::HashMap;

use ppl_syntax::ast;
use ppl_syntax::span::Span;

use super::expr::unknown;
use super::{BodyCx, Checker, FnSrc, ParamSig};
use crate::hir::{self, FnId};
use crate::types::{Ty, TyId, Types};

/// What a type parameter's `is X` asks of its type argument.
#[derive(Clone, Copy)]
pub(crate) enum Bound {
    /// `comparable`: the type has `<` and `<=>` (section 5.5).
    Comparable,
    /// A class or interface the type must be, extend or implement.
    Ty(TyId),
}

pub(crate) struct GenericFn<'a> {
    pub decl: &'a ast::FnDecl,
    pub names: Vec<String>,
    pub bounds: Vec<Option<Bound>>,
    /// The parameter types and return type, with `Ty::Param`s.
    pub params: Vec<TyId>,
    pub ret: TyId,
    /// For a generic method: the placeholder function the class or record
    /// lists it under, whose owner and `static` the uses share.
    pub template: Option<usize>,
    /// For a method of a generic extension, or a generic method of any
    /// extension: the extension, whose own type parameters come first in
    /// `names` (section 10.8).
    pub ext: Option<usize>,
    /// For an extension: the type of `this`, with `Ty::Param`s.
    pub this_pat: TyId,
    pub resolved: bool,
}

impl<'a> GenericFn<'a> {
    pub fn new(decl: &'a ast::FnDecl) -> GenericFn<'a> {
        GenericFn {
            decl,
            names: decl
                .type_params
                .iter()
                .map(|p| p.name.name.clone())
                .collect(),
            bounds: vec![],
            params: vec![],
            ret: Types::UNKNOWN,
            template: None,
            ext: None,
            this_pat: Types::UNKNOWN,
            resolved: false,
        }
    }
}

use super::generic_classes::MAX_DEPTH;

impl<'a> Checker<'a> {
    pub(crate) fn resolve_generic_sigs(&mut self) {
        for g in 0..self.generics.len() {
            self.resolve_generic_sig(g);
        }
    }

    /// The parameter and return types of generic function `g`, with its
    /// type parameters as `Ty::Param`. A generic method of a use of a
    /// generic class also sees what the class's type parameters stand for.
    pub(crate) fn resolve_generic_sig(&mut self, g: usize) {
        if self.generics[g].resolved {
            return;
        }
        self.generics[g].resolved = true;
        {
            let decl = self.generics[g].decl;
            let mut scope = match self.generics[g].template {
                Some(t) => self.scope_of_fn(t),
                None => HashMap::new(),
            };
            let ext = self.generics[g].ext.map(|e| self.exts[e].ast);
            let mut bounds = vec![];
            if let Some(x) = ext {
                for tp in &x.type_params {
                    let t = self.types.param(&tp.name.name);
                    scope.insert(tp.name.name.clone(), t);
                }
                for tp in &x.type_params {
                    bounds.push(tp.bound.as_ref().map(|b| self.bound(b)));
                }
                for tp in &decl.type_params {
                    if x.type_params.iter().any(|q| q.name.name == tp.name.name) {
                        self.error(
                            tp.name.span,
                            format!(
                                "type parameter `{}` is already declared by the extension",
                                tp.name.name
                            ),
                        );
                    }
                }
                let e = self.generics[g].ext.unwrap();
                self.generics[g].this_pat = self.exts[e].target;
            }
            for (i, tp) in decl.type_params.iter().enumerate() {
                if decl.type_params[..i]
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
            for tp in &decl.type_params {
                bounds.push(tp.bound.as_ref().map(|b| self.bound(b)));
            }
            let saved = std::mem::replace(&mut self.type_scope, scope);
            let mut params = vec![];
            for (i, p) in decl.params.iter().enumerate() {
                if decl.params[..i].iter().any(|q| q.name.name == p.name.name) {
                    self.error(
                        p.name.span,
                        format!("parameter `{}` is declared twice", p.name.name),
                    );
                }
                params.push(self.param_ty(p));
            }
            let ret = match &decl.ret {
                Some(t) => self.resolve_ty(t),
                None => Types::VOID,
            };
            self.type_scope = saved;
            let gf = &mut self.generics[g];
            gf.bounds = bounds;
            gf.params = params;
            gf.ret = ret;
        }
    }

    /// Registers a method with type parameters: `fid` stays as a
    /// placeholder with no body, and each use is checked as its own
    /// function, called directly (section 10.6).
    pub(crate) fn add_generic_method(&mut self, fid: usize, decl: &'a ast::FnDecl) {
        let g = self.generics.len();
        let mut gf = GenericFn::new(decl);
        gf.template = Some(fid);
        self.generics.push(gf);
        self.generic_method.insert(fid, g);
        self.bodies[fid] = Some(hir::Function {
            name: self.sigs[fid].name.clone(),
            params: vec![],
            ret: Types::VOID,
            body: hir::Body {
                locals: vec![],
                block: hir::Block::default(),
            },
            span: decl.span,
            no_body: true,
            extern_c: None,
        });
    }

    /// A call of a generic method `g` on `recv` (`None` for a static one):
    /// works out the type arguments, checks that use, and calls it.
    pub(crate) fn generic_method_call(
        &mut self,
        cx: &mut BodyCx,
        g: usize,
        recv: Option<hir::Expr>,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        what: &str,
        span: Span,
    ) -> hir::Expr {
        let Some(targs) = self.type_args_for(cx, g, type_args, Some(args), span) else {
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        };
        let f = self.instantiate(g, targs, span);
        let ret = self.sigs[f.0 as usize].ret;
        let xs = self.bind_sig(cx, f, what, args, span);
        let mut all = vec![];
        all.extend(recv);
        all.extend(xs);
        hir::Expr {
            kind: hir::ExprKind::Call(f, all),
            ty: ret,
            span,
        }
    }

    pub(crate) fn bound(&mut self, b: &ast::Type) -> Bound {
        if let ast::TypeKind::Named { name, args } = &b.kind {
            if name.parts.len() == 1
                && args.is_empty()
                && name.parts[0].name == "comparable"
                && self.global("comparable").is_none()
            {
                return Bound::Comparable;
            }
        }
        let t = self.resolve_ty(b);
        if t != Types::UNKNOWN && !matches!(self.types.get(t), Ty::Class(_) | Ty::Iface(_)) {
            let s = self.types.show(t);
            self.error(
                b.span,
                format!(
                    "`is {}` cannot constrain a type parameter; use a class, an interface or `comparable`",
                    s
                ),
            );
            return Bound::Ty(Types::UNKNOWN);
        }
        Bound::Ty(t)
    }

    /// Works out what the type parameters stand for from one argument.
    pub(crate) fn unify(&mut self, pat: TyId, actual: TyId, bind: &mut HashMap<String, TyId>) {
        if actual == Types::UNKNOWN || actual == Types::NEVER {
            return;
        }
        match (self.types.get(pat).clone(), self.types.get(actual).clone()) {
            (Ty::Param(n), _) => {
                bind.entry(n).or_insert(actual);
            }
            (Ty::Array(p), Ty::Array(a))
            | (Ty::Set(p), Ty::Set(a))
            | (Ty::Fixed(p, _), Ty::Fixed(a, _))
            | (Ty::Array(p), Ty::Fixed(a, _)) => self.unify(p, a, bind),
            (Ty::TypeOf(p), Ty::TypeOf(a)) => self.unify(p, a, bind),
            (Ty::Map(pk, pv), Ty::Map(ak, av)) => {
                self.unify(pk, ak, bind);
                self.unify(pv, av, bind);
            }
            (Ty::Func(pp, pr, pv), Ty::Func(ap, ar, av)) if pp.len() == ap.len() && pv == av => {
                for (p, a) in pp.into_iter().zip(ap) {
                    self.unify(p, a, bind);
                }
                self.unify(pr, ar, bind);
            }
            (
                Ty::Inst {
                    iface: false,
                    generic,
                    args: pa,
                    ..
                },
                Ty::Class(c),
            ) => {
                if let Some(aa) = self.class_args_of(c, generic) {
                    for (p, a) in pa.into_iter().zip(aa) {
                        self.unify(p, a, bind);
                    }
                }
            }
            (
                Ty::Inst {
                    iface: true,
                    generic,
                    args: pa,
                    ..
                },
                Ty::Class(_) | Ty::Iface(_),
            ) => {
                if let Some(aa) = self.iface_args_of(actual, generic) {
                    for (p, a) in pa.into_iter().zip(aa) {
                        self.unify(p, a, bind);
                    }
                }
            }
            (Ty::Union(pm), _) => {
                // `?T` against `?int` or `int`: what is left once the
                // pattern's other members are taken out belongs to `T`.
                let params: Vec<TyId> = pm
                    .iter()
                    .copied()
                    .filter(|&m| matches!(self.types.get(m), Ty::Param(_)))
                    .collect();
                if params.len() != 1 {
                    return;
                }
                let fixed: Vec<TyId> = pm.iter().copied().filter(|m| *m != params[0]).collect();
                let rest: Vec<TyId> = self
                    .types
                    .members(actual)
                    .into_iter()
                    .filter(|&m| !fixed.iter().any(|&f| self.types.assignable(m, f)))
                    .collect();
                if !rest.is_empty() {
                    let t = self.types.union(&rest);
                    self.unify(params[0], t, bind);
                }
            }
            _ => {}
        }
    }

    /// A call of a generic function, with or without type arguments.
    pub(crate) fn generic_call(
        &mut self,
        cx: &mut BodyCx,
        g: usize,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let Some(targs) = self.type_args_for(cx, g, type_args, Some(args), span) else {
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        };
        let f = self.instantiate(g, targs, span);
        self.fn_call(cx, f, args, span)
    }

    /// `name<T…>` used as a function value.
    pub(crate) fn generic_ref(
        &mut self,
        cx: &mut BodyCx,
        g: usize,
        type_args: &[ast::Type],
        span: Span,
    ) -> hir::Expr {
        let Some(targs) = self.type_args_for(cx, g, type_args, None, span) else {
            return unknown(span);
        };
        let f = self.instantiate(g, targs, span);
        self.fn_ref(f, span)
    }

    fn type_args_for(
        &mut self,
        cx: &mut BodyCx,
        g: usize,
        type_args: &[ast::Type],
        args: Option<&[ast::Arg]>,
        span: Span,
    ) -> Option<Vec<TyId>> {
        self.resolve_generic_sig(g);
        let name = self.generics[g].decl.name.name.clone();
        let names = self.generics[g].names.clone();
        let targs: Vec<TyId> = if !type_args.is_empty() {
            if type_args.len() != names.len() {
                self.error(
                    span,
                    format!(
                        "`{}` takes {} type argument{}, but {} {} given",
                        name,
                        names.len(),
                        if names.len() == 1 { "" } else { "s" },
                        type_args.len(),
                        if type_args.len() == 1 { "was" } else { "were" }
                    ),
                );
                return None;
            }
            type_args.iter().map(|t| self.resolve_ty(t)).collect()
        } else {
            let Some(args) = args else {
                self.error(
                    span,
                    format!(
                        "write `{}<…>` to say which types this use of the generic function `{}` has",
                        name, name
                    ),
                );
                return None;
            };
            let decl = self.generics[g].decl;
            let pats = self.generics[g].params.clone();
            // The values past the others, and each `...xs`, fill a variadic
            // parameter: each value is a `T`, each spread an `array<T>`.
            let variadic = decl.params.last().is_some_and(|p| p.variadic);
            let last = pats.len().saturating_sub(1);
            let mut bind = HashMap::new();
            let mut pos = 0;
            for a in args {
                let idx = match &a.name {
                    Some(n) => decl.params.iter().position(|p| p.name.name == n.name),
                    None => {
                        pos += 1;
                        Some(pos - 1)
                    }
                };
                let idx = match idx {
                    Some(i) if variadic && (i >= last || a.spread) => Some(last),
                    other => other,
                };
                let Some(i) = idx.filter(|&i| i < pats.len()) else {
                    continue;
                };
                if !self.types.has_param(pats[i]) {
                    continue;
                }
                let pat = match (variadic && i == last && !a.spread, self.types.get(pats[i])) {
                    (true, Ty::Array(e)) => *e,
                    _ => pats[i],
                };
                let t = self.peek_ty(cx, &a.value);
                self.unify(pat, t, &mut bind);
            }
            let mut out = vec![];
            for n in &names {
                match bind.get(n) {
                    Some(&t) => out.push(t),
                    None => {
                        self.error(
                            span,
                            format!(
                                "cannot work out `{}` for `{}` from the arguments; write `{}<…>(…)`",
                                n, name, name
                            ),
                        );
                        return None;
                    }
                }
            }
            out
        };
        if targs.contains(&Types::UNKNOWN) {
            return None;
        }
        // Each type argument must meet its parameter's `is`.
        let bounds = self.generics[g].bounds.clone();
        self.targs_fit(&name, &names, &bounds, &targs, span)
            .then_some(targs)
    }

    /// The function for one use of a generic function, checking it the
    /// first time these type arguments are seen.
    pub(crate) fn instantiate(&mut self, g: usize, targs: Vec<TyId>, span: Span) -> FnId {
        let key = (g, targs.clone());
        if let Some(&f) = self.insts.get(&key) {
            return f;
        }
        self.resolve_generic_sig(g);
        let decl = self.generics[g].decl;
        let names = self.generics[g].names.clone();
        let template = self.generics[g].template;
        let shown: Vec<String> = targs.iter().map(|&t| self.types.show(t)).collect();
        let base = match template {
            Some(t) => self.sigs[t].name.clone(),
            None => decl.name.name.clone(),
        };
        let mut name = format!("{}<{}>", base, shown.join(", "));
        let mut bind: HashMap<String, TyId> = match template {
            Some(t) => self.scope_of_fn(t),
            None => HashMap::new(),
        };
        bind.extend(names.iter().cloned().zip(targs.iter().copied()));
        // An extension method: named after the type it extends, as in
        // `array<int>.sum`, and given its `this`.
        let ext_this = match self.generics[g].ext {
            Some(_) => {
                let pat = self.generics[g].this_pat;
                let t = self.types.subst(pat, &bind);
                let t = self.concretize(t, span);
                let own = decl.type_params.len();
                let n = shown.len();
                name = format!("{}.{}", self.types.show(t), decl.name.name);
                if own > 0 {
                    name = format!("{}<{}>", name, shown[n - own..].join(", "));
                }
                Some(t)
            }
            None => None,
        };
        let method = template.map(|t| match self.fn_ast[t] {
            FnSrc::Method {
                owner, is_static, ..
            } => (owner, is_static),
            _ => unreachable!("a generic method's placeholder"),
        });
        let pats = self.generics[g].params.clone();
        let ret = self.generics[g].ret;
        let ret = self.types.subst(ret, &bind);
        let ret = self.concretize(ret, span);
        let mut params = vec![];
        for (p, &pt) in decl.params.iter().zip(&pats) {
            let ty = self.types.subst(pt, &bind);
            let ty = self.concretize(ty, span);
            params.push(ParamSig {
                name: p.name.name.clone(),
                ty,
                default: None,
                moved: p.modifiers.has(ppl_syntax::ast::Modifier::Move),
            });
        }
        for t in params.iter().map(|p| p.ty).chain([ret]) {
            if let Some(k) = self.bad_key(t) {
                let s = self.types.show(k);
                self.error(
                    span,
                    format!(
                        "this use of `{}` makes `{}` a map key or set element, which must be a primitive, an enum or a record (section 3.7)",
                        name, s
                    ),
                );
                break;
            }
        }
        let id = self.add_fn(FnSrc::Done, name.clone());
        if decl.params.last().is_some_and(|p| p.variadic) {
            self.variadic.insert(id.0 as usize);
        }
        self.sigs[id.0 as usize].params = params;
        self.sigs[id.0 as usize].ret = ret;
        self.bodies[id.0 as usize] = Some(hir::Function {
            name: name.clone(),
            params: vec![],
            ret,
            body: hir::Body {
                locals: vec![],
                block: hir::Block::default(),
            },
            span: decl.span,
            no_body: false,
            extern_c: None,
        });
        self.insts.insert(key, id);
        if self.inst_depth >= MAX_DEPTH {
            self.error(
                span,
                format!(
                    "uses of generic functions nest more than {} deep here; does `{}` call itself with ever larger types?",
                    MAX_DEPTH, decl.name.name
                ),
            );
            return id;
        }
        // Its messages are kept even when the call is only looked at,
        // since it is checked once.
        let saved_diags = std::mem::take(&mut self.diags);
        let saved = std::mem::replace(&mut self.type_scope, bind);
        self.inst_depth += 1;
        self.inst_sites.push(span);
        for (j, p) in decl.params.iter().enumerate() {
            if let Some(d) = &p.default {
                let ty = self.sigs[id.0 as usize].params[j].ty;
                let e = self.const_expr(d, ty);
                self.sigs[id.0 as usize].params[j].default = Some(e);
            }
        }
        self.ext_this = ext_this;
        let f = self.check_fn_decl(decl, method, id.0 as usize);
        self.inst_sites.pop();
        self.inst_depth -= 1;
        self.type_scope = saved;
        self.inst_notes(&name, span, 0);
        let new = std::mem::replace(&mut self.diags, saved_diags);
        self.kept_diags.extend(new);
        self.bodies[id.0 as usize] = Some(f);
        id
    }

    pub(crate) fn generic_value_error(&mut self, g: usize, span: Span) -> hir::Expr {
        let name = self.generics[g].decl.name.name.clone();
        self.error(
            span,
            format!(
                "write `{}<…>` to say which types this use of the generic function `{}` has",
                name, name
            ),
        );
        unknown(span)
    }
}
