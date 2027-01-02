//! The name index for editors (section 15.8): after checking, a walk over
//! the syntax tree lists every declaration and links each name to the one
//! it means, using what the checker worked out (types of expressions and
//! the locals it read).
//!
//! The walk goes twice over the files: first for declarations, so a use
//! can find a parameter list declared in a later file, then for bodies.

use super::{Checker, FnSrc, Global, Module};
use crate::hir::{Def, DefKind};
use crate::types::{ClassId, Ty, TyId};
use ppl_syntax::ast::{self, ItemKind, MemberKind, StmtKind};
use ppl_syntax::span::Span;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Walk {
    /// Pass 2: bodies; pass 1: declarations only.
    bodies: bool,
    /// Type parameters in scope, innermost last.
    tparams: Vec<(String, Span)>,
    /// The names something can be called with: the parameters of a
    /// function or method, the fields of a record, the parameters of a
    /// class's constructor; keyed by the name span of what is called.
    params: HashMap<Span, Vec<(String, Span)>>,
    /// Uses already linked, so a name is linked once.
    seen: HashSet<Span>,
}

fn named(name: &ast::Ident) -> (String, Span) {
    (name.name.clone(), name.span)
}

impl<'a> Checker<'a> {
    pub(crate) fn build_index(&mut self, mods: &[Module<'a>]) {
        let mut w = Walk::default();
        for s in self.index.refs.iter().map(|r| r.0) {
            w.seen.insert(s);
        }
        for bodies in [false, true] {
            w.bodies = bodies;
            for (i, m) in mods.iter().enumerate() {
                self.cur_mod = i;
                if bodies {
                    for im in &m.file.imports {
                        if let Some(names) = &im.names {
                            for n in names {
                                if let Some(t) = self
                                    .global(&n.local().name)
                                    .and_then(|g| self.global_span(g))
                                {
                                    self.link(&mut w, n.name.span, t);
                                    if let Some(a) = &n.alias {
                                        self.link(&mut w, a.span, t);
                                    }
                                }
                            }
                        }
                    }
                }
                for it in &m.file.items {
                    self.ix_annotations(&mut w, &it.annotations);
                    self.ix_item(&mut w, it);
                    if let (true, ItemKind::Class(c)) = (bodies, &it.kind) {
                        self.ix_same_names(c);
                    }
                }
            }
        }
        if !self.made.is_empty() {
            self.index_in_files();
        }
    }

    /// Puts what the index says about code from plugins at its place in the
    /// DSL block, and leaves out what has none.
    fn index_in_files(&mut self) {
        let map = self.map;
        let ix = &mut self.index;
        let types = std::mem::take(&mut ix.types);
        ix.types = types
            .into_iter()
            .filter_map(|(s, t)| Some((map.real_exact(s)?, t)))
            .collect();
        ix.defs.retain(|d| map.real_exact(d.span) == Some(d.span));
        let mut seen = HashSet::new();
        let refs = std::mem::take(&mut ix.refs);
        ix.refs = refs
            .into_iter()
            .filter_map(|(u, d)| Some((map.real_exact(u)?, map.real_exact(d)?)))
            .filter(|(u, _)| seen.insert(*u))
            .collect();
        ix.same_name
            .retain(|(a, b)| map.real_exact(*a) == Some(*a) && map.real_exact(*b) == Some(*b));
    }

    /// The class and interface a name in `extends` or `implements` means.
    fn super_decl(
        &mut self,
        t: &ast::Type,
    ) -> (Option<&'a ast::ClassDecl>, Option<&'a ast::InterfaceDecl>) {
        let ast::TypeKind::Named { name, .. } = &t.kind else {
            return (None, None);
        };
        let old = self.enter_mod(t.span);
        let g = self.global(&name.to_string());
        self.cur_mod = old;
        match g {
            Some(Global::Class(c)) => (self.class_info.get(c.0 as usize).map(|i| i.ast), None),
            Some(Global::GenericClass(g)) => (self.generic_classes.get(g).map(|g| g.decl), None),
            Some(Global::Iface(i)) => (None, self.iface_decl(i.0 as usize)),
            Some(Global::GenericIface(g)) => (None, self.generic_ifaces.get(g).map(|g| g.decl)),
            _ => (None, None),
        }
    }

    /// Notes which methods of `class`, its parents and its interfaces
    /// must keep one name.
    fn ix_same_names(&mut self, class: &'a ast::ClassDecl) {
        let mut members: Vec<&'a [ast::Member]> = vec![];
        let mut cur = Some(class);
        let mut seen = HashSet::new();
        while let Some(c) = cur {
            if !seen.insert(c.name.span) {
                break;
            }
            members.push(&c.members);
            for t in &c.implements {
                if let Some(i) = self.super_decl(t).1 {
                    members.push(&i.methods);
                }
            }
            cur = c.extends.as_ref().and_then(|t| self.super_decl(t).0);
        }
        let mut first: HashMap<&str, Span> = HashMap::new();
        for m in members.into_iter().flatten() {
            let MemberKind::Method(d) = &m.kind else {
                continue;
            };
            if m.modifiers.has(ast::Modifier::Private) || m.modifiers.has(ast::Modifier::Static) {
                continue;
            }
            match first.get(d.name.name.as_str()) {
                Some(s) => self.index.same_name.push((*s, d.name.span)),
                None => {
                    first.insert(&d.name.name, d.name.span);
                }
            }
        }
    }

    /// The attributes before a declaration (section 4.8).
    fn ix_annotations(&mut self, w: &mut Walk, anns: &[ast::Annotation]) {
        if !w.bodies {
            return;
        }
        for a in anns {
            let Some(Global::Record(r)) = self.global(&a.name.to_string()) else {
                continue;
            };
            if !self.attr_records.contains(&r) {
                continue;
            }
            let last = a.name.parts.last().map_or(a.name.span, |p| p.span);
            if let Some(s) = self.global_span(Global::Record(r)) {
                self.link(w, last, s);
            }
            let ty = self.types.record_ty(r);
            for f in a.args.iter().flatten() {
                if let Some(s) = self.type_member(ty, &f.name.name) {
                    self.link(w, f.name.span, s);
                }
                self.ix_expr(w, &f.value);
            }
        }
    }

    fn link(&mut self, w: &mut Walk, used: Span, def: Span) {
        if def != Span::default() && w.seen.insert(used) {
            self.index.refs.push((used, def));
        }
    }

    fn def(
        &mut self,
        w: &Walk,
        kind: DefKind,
        name: &ast::Ident,
        head: Span,
        full: Span,
        container: Option<&str>,
        doc: &Option<String>,
    ) {
        // Declarations are listed in the first pass; locals and
        // parameters, whose types come from checking bodies, in the second.
        if w.bodies {
            return;
        }
        let ty = self.local_tys.get(&name.span).copied();
        self.index.defs.push(Def {
            name: name.name.clone(),
            kind,
            span: name.span,
            head,
            full,
            ty,
            container: container.map(String::from),
            doc: doc.clone(),
        });
    }

    /// From `lo` up to the first `{` after `from`, or to `hi`.
    fn head_to_brace(&self, lo: u32, from: u32, hi: u32, file: ppl_syntax::span::FileId) -> Span {
        let text = &self.map.get(file).text;
        let end = text
            .get(from as usize..hi as usize)
            .and_then(|t| t.find('{'))
            .map(|i| from + i as u32)
            .unwrap_or(hi);
        Span { file, lo, hi: end }
    }

    fn fn_head(&self, lo: u32, d: &ast::FnDecl) -> Span {
        match &d.body {
            Some(b) => Span {
                file: d.span.file,
                lo,
                hi: b.span.lo,
            },
            None => Span {
                file: d.span.file,
                lo,
                hi: d.span.hi,
            },
        }
    }

    fn ix_item(&mut self, w: &mut Walk, it: &ast::Item) {
        match &it.kind {
            ItemKind::Fn(d) => self.ix_fn(w, DefKind::Fn, it.span.lo, d, None, &it.doc),
            ItemKind::Const(c) => {
                self.def(w, DefKind::Const, &c.name, c.span, c.span, None, &it.doc);
                self.ix_type(w, &c.ty);
                if let Some(v) = &c.value {
                    self.ix_expr(w, v);
                }
            }
            ItemKind::Record(r) => {
                let head = self.head_to_brace(it.span.lo, r.name.span.hi, r.span.hi, r.span.file);
                self.def(w, DefKind::Record, &r.name, head, r.span, None, &it.doc);
                let n = w.tparams.len();
                w.tparams
                    .extend(r.type_params.iter().map(|t| named(&t.name)));
                self.ix_type_params(w, &r.type_params);
                let mut fields = vec![];
                for m in &r.members {
                    if let MemberKind::Field { name, .. } = &m.kind {
                        fields.push(named(name));
                    }
                    self.ix_member(w, m, &r.name.name);
                }
                if !w.bodies {
                    w.params.insert(r.name.span, fields);
                }
                w.tparams.truncate(n);
            }
            ItemKind::Class(c) if super::is_modvar_class(&c.name.name) => {}
            ItemKind::Class(c) => {
                let head = self.head_to_brace(it.span.lo, c.name.span.hi, c.span.hi, c.span.file);
                self.def(w, DefKind::Class, &c.name, head, c.span, None, &it.doc);
                let n = w.tparams.len();
                w.tparams
                    .extend(c.type_params.iter().map(|t| named(&t.name)));
                self.ix_type_params(w, &c.type_params);
                if w.bodies {
                    if let Some(e) = &c.extends {
                        self.ix_type(w, e);
                    }
                    for t in &c.implements {
                        self.ix_type(w, t);
                    }
                }
                for m in &c.members {
                    if let MemberKind::Construct { params, .. } = &m.kind {
                        if !w.bodies {
                            w.params.insert(
                                c.name.span,
                                params.iter().map(|p| named(&p.name)).collect(),
                            );
                        }
                    }
                    self.ix_member(w, m, &c.name.name);
                }
                w.tparams.truncate(n);
            }
            ItemKind::Interface(i) => {
                let head = self.head_to_brace(it.span.lo, i.name.span.hi, i.span.hi, i.span.file);
                self.def(w, DefKind::Interface, &i.name, head, i.span, None, &it.doc);
                let n = w.tparams.len();
                w.tparams
                    .extend(i.type_params.iter().map(|t| named(&t.name)));
                self.ix_type_params(w, &i.type_params);
                for m in &i.methods {
                    self.ix_member(w, m, &i.name.name);
                }
                w.tparams.truncate(n);
            }
            ItemKind::FnInterface(f) => {
                self.def(w, DefKind::Alias, &f.name, f.span, f.span, None, &it.doc);
                let n = w.tparams.len();
                w.tparams
                    .extend(f.type_params.iter().map(|t| named(&t.name)));
                self.ix_params(w, &f.params);
                if let Some(r) = &f.ret {
                    self.ix_type(w, r);
                }
                w.tparams.truncate(n);
            }
            ItemKind::Enum(e) => {
                let head = self.head_to_brace(it.span.lo, e.name.span.hi, e.span.hi, e.span.file);
                self.def(w, DefKind::Enum, &e.name, head, e.span, None, &it.doc);
                if let Some(b) = &e.backing {
                    self.ix_type(w, b);
                }
                for c in &e.cases {
                    let span = match &c.value {
                        Some(v) => c.name.span.to(v.span),
                        None => c.name.span,
                    };
                    self.def(
                        w,
                        DefKind::Case,
                        &c.name,
                        span,
                        span,
                        Some(&e.name.name),
                        &None,
                    );
                    if let Some(v) = &c.value {
                        self.ix_expr(w, v);
                    }
                }
            }
            ItemKind::TypeAlias(a) => {
                self.def(w, DefKind::Alias, &a.name, a.span, a.span, None, &it.doc);
                self.ix_type(w, &a.ty);
            }
            ItemKind::Extern(x) => {
                for f in &x.fns {
                    let span = f.span;
                    let f = &f.decl;
                    self.def(w, DefKind::Fn, &f.name, span, span, None, &None);
                    if !w.bodies {
                        w.params.insert(
                            f.name.span,
                            f.params.iter().map(|p| named(&p.name)).collect(),
                        );
                    }
                    self.ix_params(w, &f.params);
                    if let Some(r) = &f.ret {
                        self.ix_type(w, r);
                    }
                }
            }
            ItemKind::Extend(x) => {
                let n = w.tparams.len();
                w.tparams
                    .extend(x.type_params.iter().map(|t| named(&t.name)));
                self.ix_type(w, &x.target);
                let owner = self.map.get(x.target.span.file).text
                    [x.target.span.lo as usize..x.target.span.hi as usize]
                    .to_string();
                for m in &x.methods {
                    self.ix_member(w, m, &owner);
                }
                w.tparams.truncate(n);
            }
            ItemKind::Test(t) => self.ix_block(w, &t.body),
            ItemKind::Static(m) => {
                if let MemberKind::Field { ty, name, init } = &m.kind {
                    self.def(w, DefKind::Field, name, m.span, m.span, None, &it.doc);
                    self.ix_type(w, ty);
                    if let Some(e) = init {
                        self.ix_expr(w, e);
                    }
                }
            }
            ItemKind::Stmt(s) => self.ix_stmt(w, s),
        }
    }

    fn ix_type_params(&mut self, w: &mut Walk, ps: &[ast::TypeParam]) {
        for p in ps {
            self.def(
                w,
                DefKind::TypeParam,
                &p.name,
                p.name.span,
                p.name.span,
                None,
                &None,
            );
            if let Some(b) = &p.bound {
                self.ix_type(w, b);
            }
        }
    }

    fn ix_member(&mut self, w: &mut Walk, m: &ast::Member, owner: &str) {
        self.ix_annotations(w, &m.annotations);
        match &m.kind {
            MemberKind::Field { ty, name, init } => {
                self.def(w, DefKind::Field, name, m.span, m.span, Some(owner), &m.doc);
                self.ix_type(w, ty);
                if let Some(e) = init {
                    self.ix_expr(w, e);
                }
            }
            MemberKind::Construct { params, body } => {
                let text = &self.map.get(m.span.file).text;
                if let Some(i) = text
                    .get(m.span.lo as usize..m.span.hi as usize)
                    .and_then(|t| t.find("construct"))
                {
                    let lo = m.span.lo + i as u32;
                    let name = ast::Ident {
                        name: "construct".into(),
                        span: Span {
                            file: m.span.file,
                            lo,
                            hi: lo + 9,
                        },
                    };
                    let head = Span {
                        file: m.span.file,
                        lo: m.span.lo,
                        hi: body.span.lo,
                    };
                    self.def(
                        w,
                        DefKind::Constructor,
                        &name,
                        head,
                        m.span,
                        Some(owner),
                        &m.doc,
                    );
                }
                self.ix_params(w, params);
                self.ix_block(w, body);
            }
            MemberKind::Method(d) => {
                self.ix_fn(w, DefKind::Method, m.span.lo, d, Some(owner), &m.doc)
            }
            MemberKind::Init(b) | MemberKind::StaticBlock(b) | MemberKind::Destruct(b) => {
                self.ix_block(w, b)
            }
            MemberKind::Const(c) => {
                self.def(
                    w,
                    DefKind::Const,
                    &c.name,
                    m.span,
                    m.span,
                    Some(owner),
                    &m.doc,
                );
                self.ix_type(w, &c.ty);
                if let Some(v) = &c.value {
                    self.ix_expr(w, v);
                }
            }
            MemberKind::Use(_) => {}
        }
    }

    fn ix_fn(
        &mut self,
        w: &mut Walk,
        kind: DefKind,
        lo: u32,
        d: &ast::FnDecl,
        owner: Option<&str>,
        doc: &Option<String>,
    ) {
        let head = self.fn_head(lo, d);
        self.def(w, kind, &d.name, head, d.span, owner, doc);
        if !w.bodies {
            w.params.insert(
                d.name.span,
                d.params.iter().map(|p| named(&p.name)).collect(),
            );
        }
        let n = w.tparams.len();
        w.tparams
            .extend(d.type_params.iter().map(|t| named(&t.name)));
        self.ix_type_params(w, &d.type_params);
        self.ix_params(w, &d.params);
        if let Some(r) = &d.ret {
            self.ix_type(w, r);
        }
        if let Some(b) = &d.body {
            self.ix_block(w, b);
        }
        w.tparams.truncate(n);
    }

    fn ix_params(&mut self, w: &mut Walk, ps: &[ast::Param]) {
        for p in ps {
            if w.bodies {
                // The type is known only once the body was checked.
                let ty = self.local_tys.get(&p.name.span).copied();
                self.index.defs.push(Def {
                    name: p.name.name.clone(),
                    kind: DefKind::Param,
                    span: p.name.span,
                    head: p.span,
                    full: p.span,
                    ty,
                    container: None,
                    doc: None,
                });
                self.ix_type(w, &p.ty);
                if let Some(d) = &p.default {
                    self.ix_expr(w, d);
                }
            }
        }
    }

    fn local(&mut self, w: &Walk, name: &ast::Ident, full: Span) {
        if w.bodies {
            let ty = self.local_tys.get(&name.span).copied();
            self.index.defs.push(Def {
                name: name.name.clone(),
                kind: DefKind::Local,
                span: name.span,
                head: Span::default(),
                full,
                ty,
                container: None,
                doc: None,
            });
        }
    }

    // ------------------------------------------------------------ types

    fn ix_type(&mut self, w: &mut Walk, t: &ast::Type) {
        if !w.bodies {
            return;
        }
        use ast::TypeKind as T;
        match &t.kind {
            T::Named { name, args } => {
                let n = name.to_string();
                let last = name.parts.last().map(|p| p.span).unwrap_or(name.span);
                if let Some((_, s)) = w.tparams.iter().rev().find(|(t, _)| *t == n) {
                    let s = *s;
                    self.link(w, last, s);
                } else if let Some(s) = self.global(&n).and_then(|g| self.global_span(g)) {
                    self.link(w, last, s);
                }
                for a in args {
                    self.ix_type(w, a);
                }
            }
            T::Fixed { elem, len } => {
                self.ix_type(w, elem);
                if let ast::ArrayLen::Const(q) = len {
                    let last = q.parts.last().map(|p| p.span).unwrap_or(q.span);
                    if let Some(s) = self
                        .global(&q.to_string())
                        .and_then(|g| self.global_span(g))
                    {
                        self.link(w, last, s);
                    }
                }
            }
            T::Union(ts) => ts.iter().for_each(|t| self.ix_type(w, t)),
            T::Prefixed(_, t) | T::Paren(t) => self.ix_type(w, t),
            T::Fn { params, ret } => {
                params.iter().for_each(|t| self.ix_type(w, t));
                self.ix_type(w, ret);
            }
            T::Null | T::Undefined | T::Error | T::Void | T::Elided => {}
        }
    }

    // ------------------------------------------------------------ what names mean

    /// Where a top-level declaration's name is.
    pub(crate) fn global_span(&self, g: Global) -> Option<Span> {
        Some(match g {
            Global::Fn(f) => match self.fn_ast.get(f.0 as usize)? {
                FnSrc::Plain(d) => d.name.span,
                FnSrc::Method { decl, .. } | FnSrc::Ext { decl, .. } => decl.name.span,
                _ => {
                    let name = &self.sigs.get(f.0 as usize)?.name;
                    return self
                        .index
                        .defs
                        .iter()
                        .find(|d| d.kind == DefKind::Fn && &d.name == name)
                        .map(|d| d.span);
                }
            },
            Global::Record(r) => {
                let i = (r.0 as usize).checked_sub(self.record_base)?;
                self.record_ast.get(i)?.name.span
            }
            Global::Enum(e) => self.enum_ast.get(e.0 as usize)?.name.span,
            Global::Const(c) => self.const_ast.get(c.0 as usize)?.name.span,
            Global::Alias(a) => self.aliases.get(a)?.ast.name().span,
            Global::Class(c) => self.class_info.get(c.0 as usize)?.ast.name.span,
            Global::Iface(i) => self.iface_decl(i.0 as usize)?.name.span,
            Global::Generic(g) => self.generics.get(g)?.decl.name.span,
            Global::GenericClass(g) => self.generic_classes.get(g)?.decl.name.span,
            Global::ModVar(i) => self.modvars.get(i)?.1.span,
            Global::GenericIface(g) => self.generic_ifaces.get(g)?.decl.name.span,
        })
    }

    fn iface_decl(&self, i: usize) -> Option<&'a ast::InterfaceDecl> {
        if let Some(Some((g, _))) = self.iface_inst.get(i) {
            return Some(self.generic_ifaces.get(*g)?.decl);
        }
        self.iface_ast.get(i).copied()
    }

    fn fn_span(&self, f: crate::hir::FnId) -> Option<Span> {
        match self.fn_ast.get(f.0 as usize)? {
            FnSrc::Plain(d) => Some(d.name.span),
            FnSrc::Method { decl, .. } | FnSrc::Ext { decl, .. } => Some(decl.name.span),
            _ => None,
        }
    }

    /// A field, static, constant or method named `name` of a class or one
    /// it extends.
    fn class_member(&self, c: ClassId, name: &str) -> Option<Span> {
        let info = self.class_info.get(c.0 as usize)?;
        if let Some(m) = info.methods.get(name) {
            if let Some(s) = self.fn_span(m.fn_id) {
                return Some(s);
            }
        }
        let owner = info
            .fields
            .get(name)
            .or_else(|| info.statics.get(name))
            .map(|f| f.class);
        let mut cur = Some(owner.unwrap_or(c));
        while let Some(k) = cur {
            let ki = self.class_info.get(k.0 as usize)?;
            for m in &ki.ast.members {
                match &m.kind {
                    MemberKind::Field { name: n, .. } if n.name == name => return Some(n.span),
                    MemberKind::Const(cd) if cd.name.name == name => return Some(cd.name.span),
                    MemberKind::Method(d) if d.name.name == name => return Some(d.name.span),
                    // A field made by the constructor's parameter.
                    MemberKind::Construct { params, .. } => {
                        let p = params
                            .iter()
                            .find(|p| p.name.name == name && super::classes::promoted(p));
                        if let Some(p) = p {
                            return Some(p.name.span);
                        }
                    }
                    _ => {}
                }
            }
            cur = self.classes.get(k.0 as usize).and_then(|k| k.parent);
        }
        None
    }

    fn type_member(&self, t: TyId, name: &str) -> Option<Span> {
        match self.types.get(t) {
            Ty::Class(c) => self.class_member(*c, name),
            Ty::Record(r) => {
                if let Some(m) = self
                    .record_methods
                    .get(r.0 as usize)
                    .and_then(|m| m.get(name))
                {
                    if let Some(s) = self.fn_span(m.fn_id) {
                        return Some(s);
                    }
                }
                let i = (r.0 as usize).checked_sub(self.record_base)?;
                let ast = self.record_ast.get(i)?;
                ast.members.iter().find_map(|m| match &m.kind {
                    MemberKind::Field { name: n, .. } if n.name == name => Some(n.span),
                    MemberKind::Method(d) if d.name.name == name => Some(d.name.span),
                    MemberKind::Const(c) if c.name.name == name => Some(c.name.span),
                    _ => None,
                })
            }
            Ty::Iface(i) => {
                self.iface_decl(i.0 as usize)?
                    .methods
                    .iter()
                    .find_map(|m| match &m.kind {
                        MemberKind::Method(d) if d.name.name == name => Some(d.name.span),
                        _ => None,
                    })
            }
            Ty::Enum(e) => self
                .enum_ast
                .get(e.0 as usize)?
                .cases
                .iter()
                .find(|c| c.name.name == name)
                .map(|c| c.name.span),
            _ => None,
        }
    }

    /// What `object.name` names: a member of the type `object` names, as
    /// in `role.admin`, or of the value's type.
    fn member_target(&mut self, object: &ast::Expr, name: &str) -> Option<Span> {
        let object = super::expr::unparen(object);
        if let ast::ExprKind::Ident(n) = &object.kind {
            if !self.index.types.contains_key(&object.span) {
                match self.global(n)? {
                    Global::Class(c) => return self.class_member(c, name),
                    Global::Enum(e) => {
                        let ty = self.types.enum_ty(e);
                        return self.type_member(ty, name);
                    }
                    Global::Record(r) => {
                        let i = (r.0 as usize).checked_sub(self.record_base)?;
                        return self.record_ast.get(i)?.members.iter().find_map(|m| {
                            match &m.kind {
                                MemberKind::Method(d) if d.name.name == name => Some(d.name.span),
                                MemberKind::Const(c) if c.name.name == name => Some(c.name.span),
                                _ => None,
                            }
                        });
                    }
                    Global::GenericClass(g) => {
                        return self
                            .generic_classes
                            .get(g)?
                            .decl
                            .members
                            .iter()
                            .find_map(|m| match &m.kind {
                                MemberKind::Field { name: n, .. } if n.name == name => Some(n.span),
                                MemberKind::Method(d) if d.name.name == name => Some(d.name.span),
                                MemberKind::Const(c) if c.name.name == name => Some(c.name.span),
                                _ => None,
                            });
                    }
                    _ => return None,
                }
            }
        }
        let t = *self.index.types.get(&object.span)?;
        self.type_member(t, name)
    }

    /// The name span of what a call or `new` calls, for its named arguments.
    fn callee_target(&mut self, callee: &ast::Expr) -> Option<Span> {
        let callee = super::expr::unparen(callee);
        match &callee.kind {
            ast::ExprKind::Ident(n) => {
                let g = self.global(n)?;
                self.global_span(g)
            }
            ast::ExprKind::Member { object, name } => self.member_target(object, &name.name),
            ast::ExprKind::Generic { base, .. } => self.callee_target(base),
            _ => None,
        }
    }

    fn link_args(&mut self, w: &mut Walk, target: Option<Span>, args: &[ast::Arg]) {
        for a in args {
            if let (Some(n), Some(t)) = (&a.name, target) {
                if let Some((_, s)) = w
                    .params
                    .get(&t)
                    .and_then(|ps| ps.iter().find(|(p, _)| *p == n.name))
                {
                    let s = *s;
                    self.link(w, n.span, s);
                }
            }
            self.ix_expr(w, &a.value);
        }
    }

    // ------------------------------------------------------------ bodies

    fn ix_block(&mut self, w: &mut Walk, b: &ast::Block) {
        if !w.bodies {
            return;
        }
        for s in &b.stmts {
            self.ix_stmt(w, s);
        }
    }

    fn ix_stmt(&mut self, w: &mut Walk, s: &ast::Stmt) {
        if !w.bodies {
            return;
        }
        match &s.kind {
            StmtKind::Var(v) => {
                self.local(w, &v.name, v.span);
                if let Some(t) = &v.ty {
                    self.ix_type(w, t);
                }
                if let Some(e) = &v.init {
                    self.ix_expr(w, e);
                }
            }
            StmtKind::Const(c) => {
                self.local(w, &c.name, c.span);
                self.ix_type(w, &c.ty);
                if let Some(v) = &c.value {
                    self.ix_expr(w, v);
                }
            }
            StmtKind::Block(b) => self.ix_block(w, b),
            StmtKind::If {
                branches,
                else_block,
            } => {
                for (c, b) in branches {
                    self.ix_expr(w, c);
                    self.ix_block(w, b);
                }
                if let Some(b) = else_block {
                    self.ix_block(w, b);
                }
            }
            StmtKind::While { cond, body } | StmtKind::DoWhile { body, cond } => {
                self.ix_expr(w, cond);
                self.ix_block(w, body);
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                if let Some(i) = init {
                    self.ix_stmt(w, i);
                }
                if let Some(c) = cond {
                    self.ix_expr(w, c);
                }
                if let Some(st) = step {
                    self.ix_stmt(w, st);
                }
                self.ix_block(w, body);
            }
            StmtKind::Foreach {
                iter,
                key,
                value,
                body,
            } => {
                self.ix_expr(w, iter);
                if let Some(k) = key {
                    self.local(w, k, k.span);
                }
                self.local(w, value, value.span);
                self.ix_block(w, body);
            }
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.ix_expr(w, e);
                }
            }
            StmtKind::Echo(es) | StmtKind::Wait(es) => es.iter().for_each(|e| self.ix_expr(w, e)),
            StmtKind::Discard(e) | StmtKind::Expr(e) => self.ix_expr(w, e),
            StmtKind::Assign { place, value, .. }
            | StmtKind::DiscardAssign { place, value, .. } => {
                self.ix_expr(w, place);
                self.ix_expr(w, value);
            }
            StmtKind::Lock(h, b) => {
                self.ix_lock(w, h);
                self.ix_block(w, b);
            }
            StmtKind::Select(arms) => {
                for a in arms {
                    match &a.kind {
                        ast::SelectArmKind::Op { guard, bind, op } => {
                            if let Some(g) = guard {
                                self.ix_expr(w, g);
                            }
                            self.ix_expr(w, op);
                            if let Some((t, n)) = bind {
                                if let Some(t) = t {
                                    self.ix_type(w, t);
                                }
                                self.local(w, n, n.span);
                            }
                        }
                        ast::SelectArmKind::Timeout(e) => self.ix_expr(w, e),
                        ast::SelectArmKind::Default => {}
                    }
                    self.ix_stmt(w, &a.body);
                }
            }
            StmtKind::Break(_) | StmtKind::Continue(_) | StmtKind::Close(_) | StmtKind::Elided => {}
        }
    }

    fn ix_lock(&mut self, w: &mut Walk, h: &ast::LockHead) {
        if let Some(t) = &h.timeout {
            self.ix_expr(w, t);
        }
        for t in &h.targets {
            self.ix_expr(w, t);
        }
    }

    fn ix_arms(&mut self, w: &mut Walk, arms: &[ast::Arm]) {
        for a in arms {
            match &a.labels {
                ast::ArmLabels::Default => {}
                ast::ArmLabels::Types(ts) => ts.iter().for_each(|t| self.ix_type(w, t)),
                ast::ArmLabels::Values(vs) => vs.iter().for_each(|v| self.ix_expr(w, v)),
            }
            match &a.body {
                ast::ArmBody::Expr(e) => self.ix_expr(w, e),
                ast::ArmBody::Stmt(s) => self.ix_stmt(w, s),
            }
        }
    }

    fn ix_expr(&mut self, w: &mut Walk, e: &ast::Expr) {
        if !w.bodies {
            return;
        }
        use ast::ExprKind as E;
        let old = self.enter_mod(e.span);
        match &e.kind {
            E::Ident(n) => {
                if !w.seen.contains(&e.span) {
                    if let Some(t) = self.global(n).and_then(|g| self.global_span(g)) {
                        // `m.x`: only `x` names the declaration.
                        let last = n.rsplit('.').next().unwrap_or(n).len() as u32;
                        let used = Span {
                            file: e.span.file,
                            lo: e.span.hi.saturating_sub(last).max(e.span.lo),
                            hi: e.span.hi,
                        };
                        self.link(w, used, t);
                    }
                }
            }
            E::Member { object, name } => {
                self.ix_expr(w, object);
                if let Some(t) = self.member_target(object, &name.name) {
                    self.link(w, name.span, t);
                }
            }
            E::Generic { base, type_args } => {
                self.ix_expr(w, base);
                type_args.iter().for_each(|t| self.ix_type(w, t));
            }
            E::Call {
                callee,
                type_args,
                args,
            } => {
                self.ix_expr(w, callee);
                type_args.iter().for_each(|t| self.ix_type(w, t));
                let target = self.callee_target(callee);
                self.link_args(w, target, args);
            }
            E::New {
                class,
                type_args,
                args,
            } => {
                self.ix_expr(w, class);
                type_args.iter().for_each(|t| self.ix_type(w, t));
                let target = self.callee_target(class);
                self.link_args(w, target, args);
            }
            E::With { object, fields } => {
                self.ix_expr(w, object);
                let ty = self
                    .index
                    .types
                    .get(&super::expr::unparen(object).span)
                    .copied();
                for f in fields {
                    if let Some(t) = ty.and_then(|t| self.type_member(t, &f.name.name)) {
                        self.link(w, f.name.span, t);
                    }
                    self.ix_expr(w, &f.value);
                }
            }
            E::Array(xs) => xs.iter().for_each(|x| self.ix_expr(w, x)),
            E::Map(ps) => ps.iter().for_each(|(k, v)| {
                self.ix_expr(w, k);
                self.ix_expr(w, v);
            }),
            E::OptChain { object, rest } => {
                self.ix_expr(w, object);
                self.ix_expr(w, rest);
            }
            E::ChainHole => {}
            E::Slice { object, start, end } => {
                self.ix_expr(w, object);
                for b in [start, end].into_iter().flatten() {
                    self.ix_expr(w, &b.expr);
                }
            }
            E::Try(x, tail) => {
                self.ix_expr(w, x);
                if let Some(ast::TryTail::Wrap(t) | ast::TryTail::As(t)) = tail.as_deref() {
                    self.ix_expr(w, t);
                }
            }
            E::Unary { expr: x, .. }
            | E::Move(x)
            | E::Wait(x)
            | E::Spawn(x)
            | E::Paren(x) => self.ix_expr(w, x),
            E::Binary { lhs, rhs, .. } => {
                self.ix_expr(w, lhs);
                self.ix_expr(w, rhs);
            }
            E::Is { expr, ty } => {
                self.ix_expr(w, expr);
                self.ix_type(w, ty);
            }
            E::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.ix_expr(w, cond);
                self.ix_expr(w, then);
                self.ix_expr(w, otherwise);
            }
            E::Index { object, index } => {
                self.ix_expr(w, object);
                self.ix_expr(w, index);
            }
            E::SpawnBlock { body, .. } => self.ix_block(w, body),
            E::Closure(c) => {
                self.ix_params(w, &c.params);
                if let Some(r) = &c.ret {
                    self.ix_type(w, r);
                }
                match &c.body {
                    ast::ClosureBody::Expr(x) => self.ix_expr(w, x),
                    ast::ClosureBody::Block(b) => self.ix_block(w, b),
                }
            }
            E::Match { subject, arms } => {
                self.ix_expr(w, subject);
                self.ix_arms(w, arms);
            }
            E::Check {
                binding,
                subject,
                arms,
            } => {
                if let Some(b) = binding {
                    self.local(w, b, b.span);
                }
                self.ix_expr(w, subject);
                self.ix_arms(w, arms);
            }
            E::Lock(h, b) => {
                self.ix_lock(w, h);
                self.ix_block(w, b);
            }
            E::Str(parts) => {
                for p in parts {
                    if let ppl_syntax::token::StrPart::Interp(path) = p {
                        self.ix_expr(w, &super::expr::interp_expr(path));
                    }
                }
            }
            E::Int { .. }
            | E::Float { .. }
            | E::Duration { .. }
            | E::Bool(_)
            | E::Null
            | E::Undefined
            | E::RawStr(_)
            | E::Bytes(_)
            | E::This
            | E::Parent
            | E::Dsl(_)
            | E::Elided
            | E::Error => {}
        }
        self.cur_mod = old;
    }
}
