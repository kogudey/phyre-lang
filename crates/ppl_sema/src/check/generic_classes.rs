//! Generic classes and interfaces (section 10.6).
//!
//! Like a generic function, a generic class is expanded for each list of
//! type arguments it is used with: `cache<string, int>` is a class of its
//! own, made from the declaration of `cache` with `K` standing for
//! `string` and `V` for `int`. So `cache<string, int>` and
//! `cache<string, float>` are unrelated types, as the section asks.
//!
//! A use found while declarations are resolved waits for the classes to
//! be resolved in order; a use found in a body is resolved there and then,
//! and its methods are checked with the other bodies.

use std::collections::HashMap;

use ppl_syntax::ast::{self, MemberKind};
use ppl_syntax::span::Span;

use super::generics::Bound;
use super::{BodyCx, Checker, FnSrc, Owner};
use crate::hir::ConstId;
use crate::types::{ClassId, IfaceId, Ty, TyId, Types};

/// How deep uses of generic classes and functions may nest.
pub(crate) const MAX_DEPTH: usize = 32;

pub(crate) struct GenericClass<'a> {
    pub decl: &'a ast::ClassDecl,
    pub names: Vec<String>,
    pub bounds: Option<Vec<Option<Bound>>>,
    /// The constants it declares, shared by every use.
    pub own_consts: Vec<(usize, ConstId)>,
    /// The constructor's parameter types, with `Ty::Param`s.
    pub ctor_pats: Option<Vec<TyId>>,
}

impl<'a> GenericClass<'a> {
    pub fn new(decl: &'a ast::ClassDecl, own_consts: Vec<(usize, ConstId)>) -> Self {
        GenericClass {
            decl,
            names: decl
                .type_params
                .iter()
                .map(|p| p.name.name.clone())
                .collect(),
            bounds: None,
            own_consts,
            ctor_pats: None,
        }
    }
}

pub(crate) struct GenericIface<'a> {
    pub decl: &'a ast::InterfaceDecl,
    pub names: Vec<String>,
    pub bounds: Option<Vec<Option<Bound>>>,
}

impl<'a> GenericIface<'a> {
    pub fn new(decl: &'a ast::InterfaceDecl) -> Self {
        GenericIface {
            decl,
            names: decl
                .type_params
                .iter()
                .map(|p| p.name.name.clone())
                .collect(),
            bounds: None,
        }
    }
}

/// One use of a generic class.
#[derive(Clone, Debug)]
pub(crate) struct InstInfo {
    /// Its index in `generic_classes`.
    pub generic: usize,
    pub args: Vec<TyId>,
    /// Where it was first used, for the note on its messages.
    pub used_at: Span,
    pub depth: usize,
}

#[derive(Clone, Copy)]
enum Kind {
    Class(usize),
    Iface(usize),
}

impl<'a> Checker<'a> {
    /// Reports type parameters declared twice, and resolves the `is` of
    /// each, for every generic class and interface.
    pub(crate) fn resolve_generic_type_params(&mut self) {
        for g in 0..self.generic_classes.len() {
            let tps = &self.generic_classes[g].decl.type_params;
            self.no_twice(tps);
            self.bounds_of(Kind::Class(g));
        }
        for g in 0..self.generic_ifaces.len() {
            let tps = &self.generic_ifaces[g].decl.type_params;
            self.no_twice(tps);
            self.bounds_of(Kind::Iface(g));
        }
    }

    fn no_twice(&mut self, tps: &[ast::TypeParam]) {
        for (i, tp) in tps.iter().enumerate() {
            if tps[..i].iter().any(|q| q.name.name == tp.name.name) {
                self.error(
                    tp.name.span,
                    format!("type parameter `{}` is declared twice", tp.name.name),
                );
            }
        }
    }

    fn bounds_of(&mut self, k: Kind) -> Vec<Option<Bound>> {
        let (have, tps) = match k {
            Kind::Class(g) => (
                self.generic_classes[g].bounds.clone(),
                &self.generic_classes[g].decl.type_params,
            ),
            Kind::Iface(g) => (
                self.generic_ifaces[g].bounds.clone(),
                &self.generic_ifaces[g].decl.type_params,
            ),
        };
        if let Some(b) = have {
            return b;
        }
        // Mark them first, so a bound that uses the class itself stops.
        let none: Vec<Option<Bound>> = tps.iter().map(|_| None).collect();
        match k {
            Kind::Class(g) => self.generic_classes[g].bounds = Some(none),
            Kind::Iface(g) => self.generic_ifaces[g].bounds = Some(none),
        }
        let saved = std::mem::take(&mut self.type_scope);
        let bounds: Vec<Option<Bound>> = tps
            .iter()
            .map(|tp| tp.bound.as_ref().map(|b| self.bound(b)))
            .collect();
        self.type_scope = saved;
        match k {
            Kind::Class(g) => self.generic_classes[g].bounds = Some(bounds.clone()),
            Kind::Iface(g) => self.generic_ifaces[g].bounds = Some(bounds.clone()),
        }
        bounds
    }

    fn kind_name(&self, k: Kind) -> (String, Vec<String>) {
        match k {
            Kind::Class(g) => (
                self.generic_classes[g].decl.name.name.clone(),
                self.generic_classes[g].names.clone(),
            ),
            Kind::Iface(g) => (
                self.generic_ifaces[g].decl.name.name.clone(),
                self.generic_ifaces[g].names.clone(),
            ),
        }
    }

    /// The type arguments written in `name<…>`, checked against the
    /// generic's parameters; `None` after an error.
    fn written_targs(&mut self, k: Kind, type_args: &[ast::Type], span: Span) -> Option<Vec<TyId>> {
        let (name, names) = self.kind_name(k);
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
            for t in type_args {
                let _ = self.resolve_ty(t);
            }
            return None;
        }
        let targs: Vec<TyId> = type_args.iter().map(|t| self.resolve_ty(t)).collect();
        if targs.contains(&Types::UNKNOWN) {
            return None;
        }
        Some(targs)
    }

    /// `name<…>` as a type: a generic class or interface (`iface`).
    pub(crate) fn generic_type(
        &mut self,
        g: usize,
        iface: bool,
        type_args: &[ast::Type],
        span: Span,
    ) -> TyId {
        let k = if iface {
            Kind::Iface(g)
        } else {
            Kind::Class(g)
        };
        let Some(targs) = self.written_targs(k, type_args, span) else {
            return Types::UNKNOWN;
        };
        if targs.iter().any(|&t| self.types.has_param(t)) {
            // In a generic function's signature: a pattern to match.
            let (name, _) = self.kind_name(k);
            return self.types.inst(&name, iface, g, targs);
        }
        match k {
            Kind::Class(g) => match self.class_use(g, targs, span) {
                Some(c) => self.types.class_ty(c),
                None => Types::UNKNOWN,
            },
            Kind::Iface(g) => match self.iface_use(g, targs, span) {
                Some(i) => self.types.iface_ty(i),
                None => Types::UNKNOWN,
            },
        }
    }

    /// `cache<…>` before `.` or after `new`.
    pub(crate) fn generic_class_use(
        &mut self,
        g: usize,
        type_args: &[ast::Type],
        span: Span,
    ) -> Option<ClassId> {
        let targs = self.written_targs(Kind::Class(g), type_args, span)?;
        if targs.iter().any(|&t| self.types.has_param(t)) {
            return None;
        }
        self.class_use(g, targs, span)
    }

    fn class_use(&mut self, g: usize, targs: Vec<TyId>, span: Span) -> Option<ClassId> {
        let (name, names) = self.kind_name(Kind::Class(g));
        let bounds = self.bounds_of(Kind::Class(g));
        if !self.targs_fit(&name, &names, &bounds, &targs, span) {
            return None;
        }
        self.instantiate_class(g, targs, span)
    }

    fn iface_use(&mut self, g: usize, targs: Vec<TyId>, span: Span) -> Option<IfaceId> {
        let (name, names) = self.kind_name(Kind::Iface(g));
        let bounds = self.bounds_of(Kind::Iface(g));
        if !self.targs_fit(&name, &names, &bounds, &targs, span) {
            return None;
        }
        self.instantiate_iface(g, targs, span)
    }

    /// Whether each type argument meets its parameter's `is`.
    pub(crate) fn targs_fit(
        &mut self,
        name: &str,
        names: &[String],
        bounds: &[Option<Bound>],
        targs: &[TyId],
        span: Span,
    ) -> bool {
        let mut ok = true;
        for ((t, b), n) in targs.iter().zip(bounds).zip(names) {
            let fits = match b {
                None => true,
                Some(Bound::Comparable) => self.comparable(*t),
                Some(Bound::Ty(x)) => *x == Types::UNKNOWN || self.types.assignable(*t, *x),
            };
            if !fits {
                let ts = self.types.show(*t);
                let bs = match b {
                    Some(Bound::Ty(x)) => self.types.show(*x),
                    _ => "comparable".to_string(),
                };
                self.error(
                    span,
                    format!(
                        "`{}` needs `{}` to be `{}`, but here it is `{}`",
                        name, n, bs, ts
                    ),
                );
                ok = false;
            }
            if matches!(self.types.get(*t), Ty::Void | Ty::Never) {
                let ts = self.types.show(*t);
                self.error(span, format!("`{}` cannot stand for `{}`", ts, n));
                ok = false;
            }
        }
        ok
    }

    /// Runs `f` with its messages kept even if the expression around it is
    /// only being looked at: a use is made once, so its messages are too.
    fn kept<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = std::mem::take(&mut self.diags);
        let r = f(self);
        let new = std::mem::replace(&mut self.diags, saved);
        self.kept_diags.extend(new);
        r
    }

    fn depth_error(&mut self, name: &str, span: Span) -> bool {
        if self.inst_depth < MAX_DEPTH {
            return false;
        }
        self.error(
            span,
            format!(
                "uses of generic types and functions nest more than {} deep here; does `{}` use itself with ever larger types?",
                MAX_DEPTH, name
            ),
        );
        true
    }

    /// The class for one use of a generic class, made the first time these
    /// type arguments are seen.
    pub(crate) fn instantiate_class(
        &mut self,
        g: usize,
        targs: Vec<TyId>,
        span: Span,
    ) -> Option<ClassId> {
        let key = (g, targs.clone());
        if let Some(&c) = self.class_insts.get(&key) {
            return Some(c);
        }
        let decl = self.generic_classes[g].decl;
        if self.kept(|me| me.depth_error(&decl.name.name, span)) {
            return None;
        }
        let names = self.generic_classes[g].names.clone();
        let shown: Vec<String> = targs.iter().map(|&t| self.types.show(t)).collect();
        let name = format!("{}<{}>", decl.name.name, shown.join(", "));
        let scope: HashMap<String, TyId> =
            names.iter().cloned().zip(targs.iter().copied()).collect();
        let consts = self.generic_classes[g].own_consts.clone();
        let info = InstInfo {
            generic: g,
            args: targs,
            used_at: span,
            depth: self.inst_depth + 1,
        };
        let first = self.sigs.len();
        let c = self.make_class(decl, name, consts, scope, Some(info));
        let last = self.sigs.len();
        self.class_insts.insert(key, c);
        if self.classes_ready {
            self.kept(|me| {
                me.resolve_class(c);
                if me.defaults_ready {
                    for i in first..last {
                        me.fn_defaults(i);
                    }
                }
            });
        }
        Some(c)
    }

    pub(crate) fn instantiate_iface(
        &mut self,
        g: usize,
        targs: Vec<TyId>,
        span: Span,
    ) -> Option<IfaceId> {
        let key = (g, targs.clone());
        if let Some(&i) = self.iface_insts.get(&key) {
            return Some(i);
        }
        let decl = self.generic_ifaces[g].decl;
        if self.kept(|me| me.depth_error(&decl.name.name, span)) {
            return None;
        }
        let names = self.generic_ifaces[g].names.clone();
        let shown: Vec<String> = targs.iter().map(|&t| self.types.show(t)).collect();
        let name = format!("{}<{}>", decl.name.name, shown.join(", "));
        let scope: HashMap<String, TyId> =
            names.iter().cloned().zip(targs.iter().copied()).collect();
        let i = self.make_iface(decl, name.clone(), scope, Some((g, targs)));
        self.iface_insts.insert(key, i);
        if self.ifaces_ready {
            self.kept(|me| {
                let nd = me.diags.len();
                me.inst_depth += 1;
                me.resolve_iface(i.0 as usize);
                me.inst_depth -= 1;
                me.inst_notes(&name, span, nd);
            });
        }
        Some(i)
    }

    /// One note on each message from `nd` on, naming the outermost use.
    pub(crate) fn inst_notes(&mut self, name: &str, used_at: Span, nd: usize) {
        let line = self.line_of(used_at);
        for d in &mut self.diags[nd..] {
            d.notes
                .retain(|n| !(n.starts_with("in `") && n.ends_with("(section 10.6)")));
            d.notes.push(format!(
                "in `{}`, used on line {} (section 10.6)",
                name, line
            ));
        }
    }

    pub(crate) fn class_inst_notes(&mut self, c: ClassId, nd: usize) {
        let Some(inst) = &self.class_info[c.0 as usize].inst else {
            return;
        };
        let used_at = inst.used_at;
        let name = self.classes[c.0 as usize].name.clone();
        self.inst_notes(&name, used_at, nd);
    }

    /// For a function of a use of a generic class: the class and how
    /// deeply uses nest there.
    pub(crate) fn inst_of_fn(&self, i: usize) -> Option<(ClassId, usize)> {
        let c = match self.fn_ast[i] {
            FnSrc::Method {
                owner: Owner::Class(c),
                ..
            }
            | FnSrc::Ctor(c)
            | FnSrc::StaticInit(c) => c,
            _ => return None,
        };
        let inst = self.class_info[c.0 as usize].inst.as_ref()?;
        Some((c, inst.depth))
    }

    /// `new cache(…)` or `new cache<…>(…)`: which use of the generic class,
    /// from the type arguments, the expected type or the arguments.
    pub(crate) fn new_generic_class(
        &mut self,
        cx: &mut BodyCx,
        g: usize,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        expected: Option<TyId>,
        span: Span,
    ) -> Option<ClassId> {
        if !type_args.is_empty() {
            return self.generic_class_use(g, type_args, span);
        }
        // `cache<string, int> c = new cache();`
        if let Some(e) = expected {
            for m in self.types.members(e) {
                if let Ty::Class(c) = self.types.get(m) {
                    if let Some(inst) = &self.class_info[c.0 as usize].inst {
                        if inst.generic == g {
                            return Some(*c);
                        }
                    }
                }
            }
        }
        // From the constructor's arguments.
        let (name, names) = self.kind_name(Kind::Class(g));
        let pats = self.ctor_pats(g);
        let decl = self.generic_classes[g].decl;
        let cparams: Vec<&ast::Param> = decl
            .members
            .iter()
            .find_map(|m| match &m.kind {
                MemberKind::Construct { params, .. } => Some(params.iter().collect()),
                _ => None,
            })
            .unwrap_or_default();
        let mut bind = HashMap::new();
        let mut pos = 0;
        for a in args {
            let idx = match &a.name {
                Some(n) => cparams.iter().position(|p| p.name.name == n.name),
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
        let mut targs = vec![];
        for n in &names {
            match bind.get(n) {
                Some(&t) => targs.push(t),
                None => {
                    self.error(
                        span,
                        format!(
                            "cannot work out `{}` for `{}` from the arguments; write `new {}<…>(…)`",
                            n, name, name
                        ),
                    );
                    return None;
                }
            }
        }
        self.class_use(g, targs, span)
    }

    /// The constructor's parameter types of a generic class, with its
    /// type parameters left as `Ty::Param`.
    fn ctor_pats(&mut self, g: usize) -> Vec<TyId> {
        if let Some(p) = &self.generic_classes[g].ctor_pats {
            return p.clone();
        }
        let decl = self.generic_classes[g].decl;
        let mut scope = HashMap::new();
        for n in &self.generic_classes[g].names.clone() {
            let t = self.types.param(n);
            scope.insert(n.clone(), t);
        }
        let saved = std::mem::replace(&mut self.type_scope, scope);
        let nd = self.diags.len();
        let mut pats = vec![];
        for m in &decl.members {
            if let MemberKind::Construct { params, .. } = &m.kind {
                for p in params {
                    pats.push(self.param_ty(p));
                }
            }
        }
        // The use itself reports any mistake in these types.
        self.diags.truncate(nd);
        self.type_scope = saved;
        self.generic_classes[g].ctor_pats = Some(pats.clone());
        pats
    }

    /// `t` with each pattern use of a generic class or interface whose
    /// type arguments are now known replaced by that use.
    pub(crate) fn concretize(&mut self, t: TyId, span: Span) -> TyId {
        if !self.types.has_inst(t) {
            return t;
        }
        match self.types.get(t).clone() {
            Ty::Inst {
                iface,
                generic,
                args,
                ..
            } => {
                let args: Vec<TyId> = args.iter().map(|&a| self.concretize(a, span)).collect();
                if args.contains(&Types::UNKNOWN) {
                    return Types::UNKNOWN;
                }
                if iface {
                    match self.iface_use(generic, args, span) {
                        Some(i) => self.types.iface_ty(i),
                        None => Types::UNKNOWN,
                    }
                } else {
                    match self.class_use(generic, args, span) {
                        Some(c) => self.types.class_ty(c),
                        None => Types::UNKNOWN,
                    }
                }
            }
            Ty::Array(e) => {
                let e = self.concretize(e, span);
                self.types.array(e)
            }
            Ty::Set(e) => {
                let e = self.concretize(e, span);
                self.types.set(e)
            }
            Ty::Fixed(e, n) => {
                let e = self.concretize(e, span);
                self.types.fixed(e, n)
            }
            Ty::Map(k, v) => {
                let k = self.concretize(k, span);
                let v = self.concretize(v, span);
                self.types.map(k, v)
            }
            Ty::Func(ps, r, v) => {
                let ps = ps.iter().map(|&p| self.concretize(p, span)).collect();
                let r = self.concretize(r, span);
                self.types.vfunc(ps, r, v)
            }
            Ty::Union(ms) => {
                let ms: Vec<TyId> = ms.iter().map(|&m| self.concretize(m, span)).collect();
                self.types.union(&ms)
            }
            Ty::TypeOf(x) => {
                let x = self.concretize(x, span);
                self.types.type_of(x)
            }
            _ => t,
        }
    }

    /// The type arguments of the use of generic class `g` that class `c`
    /// is or extends.
    pub(crate) fn class_args_of(&self, c: ClassId, g: usize) -> Option<Vec<TyId>> {
        let mut k = Some(c);
        while let Some(x) = k {
            if let Some(inst) = &self.class_info[x.0 as usize].inst {
                if inst.generic == g {
                    return Some(inst.args.clone());
                }
            }
            k = self.classes[x.0 as usize].parent;
        }
        None
    }

    /// The type arguments of the use of generic interface `g` that `t`
    /// (a class or interface) is or implements.
    pub(crate) fn iface_args_of(&self, t: TyId, g: usize) -> Option<Vec<TyId>> {
        let ifaces = match self.types.get(t) {
            Ty::Iface(i) => vec![*i],
            Ty::Class(c) => self.class_info[c.0 as usize].ifaces.clone(),
            _ => return None,
        };
        ifaces
            .into_iter()
            .find_map(|i| match &self.iface_inst[i.0 as usize] {
                Some((x, args)) if *x == g => Some(args.clone()),
                _ => None,
            })
    }
}
