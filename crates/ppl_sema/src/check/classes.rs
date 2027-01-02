//! Classes, interfaces and methods (sections 4.5, 9.2 to 9.5, and record
//! methods from 9.1).
//!
//! A method is an ordinary function whose first parameter is `this`. A
//! class keeps a table of virtual slots: a slot is made where a method is
//! first declared, and an overriding method takes over its parent's slot.
//! The constructor is one more function that runs the steps of section 9.3
//! in order, and the static setup of each class another.

use super::expr::{mk, unparen};
use super::{BodyCx, Checker, FnSig, FnSrc, Global, Owner, ParamSig};
use crate::hir::{self, ConstId, ExprKind, FnId, LocalId, Place, StmtKind};
use crate::types::{ClassId, IfaceId, RecordId, Ty, TyId, Types};
use ppl_syntax::ast::{self, MemberKind, Modifier};
use ppl_syntax::span::Span;
use std::collections::HashMap;

/// What `class_of_type` gives for a type that already has an error.
const REPORTED: usize = usize::MAX;

fn unknown(span: Span) -> hir::Expr {
    mk(ExprKind::Bool(false), Types::UNKNOWN, span)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Vis {
    Public,
    Protected,
    Private,
}

impl Vis {
    fn word(self) -> &'static str {
        match self {
            Vis::Public => "public",
            Vis::Protected => "protected",
            Vis::Private => "private",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MethodInfo {
    pub fn_id: FnId,
    pub owner: Owner,
    /// The virtual slot; `None` for static and private methods, which are
    /// called directly.
    pub slot: Option<usize>,
    pub is_static: bool,
    pub vis: Vis,
    pub is_abstract: bool,
    pub is_final: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct FieldInfo {
    /// The class that declares it.
    pub class: ClassId,
    pub index: usize,
    pub ty: TyId,
    pub readonly: bool,
    pub vis: Vis,
    /// Who may set it, for `private(set)` and `protected(set)` (section 9.2).
    pub set_vis: Option<Vis>,
}

pub(crate) struct ClassInfo<'a> {
    pub ast: &'a ast::ClassDecl,
    /// Instance fields by name, inherited ones included.
    pub fields: HashMap<String, FieldInfo>,
    pub statics: HashMap<String, FieldInfo>,
    pub consts: HashMap<String, (ConstId, Vis)>,
    /// Methods by name, inherited ones included.
    pub methods: HashMap<String, MethodInfo>,
    /// `(member index, function)` for each method the class declares.
    pub own_methods: Vec<(usize, FnId)>,
    /// `(member index, constant)` for each constant the class declares.
    pub own_consts: Vec<(usize, ConstId)>,
    pub ctor: FnId,
    /// `(parameter index, own field index)` for promoted parameters.
    pub promoted: Vec<(usize, usize)>,
    /// Every interface the class implements, through its parents too.
    pub ifaces: Vec<IfaceId>,
    /// 0 not resolved, 1 resolving, 2 done.
    pub state: u8,
    /// What the type parameters stand for, in a use of a generic class.
    pub scope: HashMap<String, TyId>,
    /// For a use of a generic class: which one, its type arguments, where
    /// it was first used, and how deeply uses nest there.
    pub inst: Option<super::generic_classes::InstInfo>,
}

fn vis_of(m: &ast::Modifiers) -> Vis {
    if m.has(Modifier::Private) {
        Vis::Private
    } else if m.has(Modifier::Protected) {
        Vis::Protected
    } else {
        Vis::Public
    }
}

/// The construct member of a class, if it has one.
fn ctor_member(c: &ast::ClassDecl) -> Option<(&Vec<ast::Param>, &ast::Block, Span)> {
    c.members.iter().find_map(|m| match &m.kind {
        MemberKind::Construct { params, body } => Some((params, body, m.span)),
        _ => None,
    })
}

/// Who may call the constructor of a class; anyone when it has none.
fn ctor_vis(c: &ast::ClassDecl) -> Vis {
    c.members
        .iter()
        .find(|m| matches!(m.kind, MemberKind::Construct { .. }))
        .map_or(Vis::Public, |m| vis_of(&m.modifiers))
}

/// Whether the parameter is promoted to a field (section 9.2).
pub(crate) fn promoted(p: &ast::Param) -> bool {
    p.modifiers.0.iter().any(|(m, _)| {
        matches!(
            m,
            Modifier::Public
                | Modifier::Protected
                | Modifier::Private
                | Modifier::Readonly
                | Modifier::PrivateSet
                | Modifier::ProtectedSet
        )
    })
}

/// The write visibility that `private(set)` or `protected(set)` gives.
fn set_vis_of(m: &ast::Modifiers) -> Option<Vis> {
    if m.has(Modifier::PrivateSet) {
        Some(Vis::Private)
    } else if m.has(Modifier::ProtectedSet) {
        Some(Vis::Protected)
    } else {
        None
    }
}

/// Whether these statements assign `this.name` on every path, as far as a
/// simple look at the top level can tell (section 9.3).
fn assigns(stmts: &[ast::Stmt], name: &str) -> bool {
    stmts.iter().any(|s| match &s.kind {
        ast::StmtKind::Assign {
            place,
            op: ast::AssignOp::Assign,
            ..
        } => match &unparen(place).kind {
            ast::ExprKind::Member { object, name: n } => {
                n.name == name && matches!(unparen(object).kind, ast::ExprKind::This)
            }
            _ => false,
        },
        ast::StmtKind::Block(b) => assigns(&b.stmts, name),
        ast::StmtKind::If {
            branches,
            else_block: Some(e),
        } => branches.iter().all(|(_, b)| assigns(&b.stmts, name)) && assigns(&e.stmts, name),
        _ => false,
    })
}

/// Whether these statements assign `class.name` at their top level.
fn assigns_static(stmts: &[ast::Stmt], class: &str, name: &str) -> bool {
    stmts.iter().any(|s| match &s.kind {
        ast::StmtKind::Assign {
            place,
            op: ast::AssignOp::Assign,
            ..
        } => match &unparen(place).kind {
            ast::ExprKind::Member { object, name: n } => {
                n.name == name
                    && matches!(&unparen(object).kind, ast::ExprKind::Ident(c) if c == class)
            }
            _ => false,
        },
        ast::StmtKind::Block(b) => assigns_static(&b.stmts, class, name),
        _ => false,
    })
}

/// `parent.construct(…)` as a statement: its arguments.
fn parent_construct(s: &ast::Stmt) -> Option<&Vec<ast::Arg>> {
    let ast::StmtKind::Expr(e) = &s.kind else {
        return None;
    };
    let ast::ExprKind::Call { callee, args, .. } = &unparen(e).kind else {
        return None;
    };
    let ast::ExprKind::Member { object, name } = &unparen(callee).kind else {
        return None;
    };
    (name.name == "construct" && parent_word(object)).then_some(args)
}

/// `parent`, which is not a keyword: a name that no variable takes.
fn parent_word(e: &ast::Expr) -> bool {
    match &unparen(e).kind {
        ast::ExprKind::Parent => true,
        ast::ExprKind::Ident(n) => n == "parent",
        _ => false,
    }
}

impl<'a> Checker<'a> {
    // ------------------------------------------------------------ pass 1

    pub(crate) fn collect_class(&mut self, c: &'a ast::ClassDecl) {
        if c.kind == ast::ClassKind::Resource && !c.type_params.is_empty() {
            self.unsupported(c.name.span, "generic resources");
            return;
        }
        let own_consts = self.collect_class_consts(c);
        if !c.type_params.is_empty() {
            let g = self.generic_classes.len();
            self.generic_classes
                .push(super::generic_classes::GenericClass::new(c, own_consts));
            self.declare(&c.name, Global::GenericClass(g));
            return;
        }
        let id = self.make_class(c, c.name.name.clone(), own_consts, HashMap::new(), None);
        self.declare(&c.name, Global::Class(id));
    }

    /// The constants a class declares; a generic class's uses share them.
    fn collect_class_consts(&mut self, c: &'a ast::ClassDecl) -> Vec<(usize, ConstId)> {
        let mut own_consts = vec![];
        for (mi, m) in c.members.iter().enumerate() {
            if let MemberKind::Const(k) = &m.kind {
                let kid = ConstId(self.const_ast.len() as u32);
                self.const_ast.push(k);
                self.consts.push(hir::Const {
                    name: format!("{}.{}", c.name.name, k.name.name),
                    ty: Types::UNKNOWN,
                    value: hir::Expr {
                        kind: ExprKind::Bool(false),
                        ty: Types::UNKNOWN,
                        span: k.span,
                    },
                    span: k.span,
                });
                own_consts.push((mi, kid));
            }
        }
        own_consts
    }

    /// A class and its functions, not resolved yet: a declared class, or
    /// one use of a generic class.
    pub(crate) fn make_class(
        &mut self,
        c: &'a ast::ClassDecl,
        cname: String,
        own_consts: Vec<(usize, ConstId)>,
        scope: HashMap<String, TyId>,
        inst: Option<super::generic_classes::InstInfo>,
    ) -> ClassId {
        let (id, _) = self.types.add_class(&cname);
        let mut own_methods = vec![];
        for (mi, m) in c.members.iter().enumerate() {
            if let MemberKind::Method(f) = &m.kind {
                let fid = self.add_fn(
                    FnSrc::Method {
                        decl: f,
                        owner: Owner::Class(id),
                        is_static: m.modifiers.has(Modifier::Static),
                    },
                    format!("{}.{}", cname, f.name.name),
                );
                own_methods.push((mi, fid));
            }
        }
        let ctor = self.add_fn(FnSrc::Ctor(id), format!("{}.construct", cname));
        let resource = c.kind == ast::ClassKind::Resource;
        let mut destruct = None;
        if resource {
            self.types.set_class_resource(id);
            let ds: Vec<&ast::Member> = c
                .members
                .iter()
                .filter(|m| matches!(m.kind, MemberKind::Destruct(_)))
                .collect();
            match ds.len() {
                0 => self.error(
                    c.name.span,
                    format!(
                        "resource `{}` must declare `destruct {{ … }}` (section 9.6)",
                        cname
                    ),
                ),
                1 => {}
                _ => self.error(
                    ds[1].span,
                    format!("resource `{}` declares `destruct` twice", cname),
                ),
            }
            if !ds.is_empty() {
                destruct = Some(self.add_fn(FnSrc::Destruct(id), format!("{}.destruct", cname)));
            }
        }
        let has_statics = c.members.iter().any(|m| match &m.kind {
            MemberKind::Field { .. } => m.modifiers.has(Modifier::Static),
            MemberKind::StaticBlock(_) => true,
            _ => false,
        });
        if has_statics {
            let sid = self.add_fn(FnSrc::StaticInit(id), format!("{}.static", cname));
            self.static_inits.push(sid);
        }
        self.classes.push(hir::Class {
            name: cname,
            parent: None,
            is_abstract: c.is_abstract,
            fields: vec![],
            statics: vec![],
            vtable: vec![],
            slot_decl: vec![],
            itabs: vec![],
            ctor,
            resource,
            destruct,
            span: c.span,
        });
        self.class_info.push(ClassInfo {
            ast: c,
            fields: HashMap::new(),
            statics: HashMap::new(),
            consts: HashMap::new(),
            methods: HashMap::new(),
            own_methods,
            own_consts,
            ctor,
            promoted: vec![],
            ifaces: vec![],
            state: 0,
            scope,
            inst,
        });
        id
    }

    pub(crate) fn collect_iface(&mut self, i: &'a ast::InterfaceDecl) {
        if !i.type_params.is_empty() {
            let g = self.generic_ifaces.len();
            self.generic_ifaces
                .push(super::generic_classes::GenericIface::new(i));
            self.declare(&i.name, Global::GenericIface(g));
            return;
        }
        let id = self.make_iface(i, i.name.name.clone(), HashMap::new(), None);
        self.declare(&i.name, Global::Iface(id));
    }

    /// An interface, not resolved yet: a declared one, or one use of a
    /// generic interface.
    pub(crate) fn make_iface(
        &mut self,
        i: &'a ast::InterfaceDecl,
        name: String,
        scope: HashMap<String, TyId>,
        inst: Option<(usize, Vec<TyId>)>,
    ) -> IfaceId {
        let (id, _) = self.types.add_iface(&name);
        self.ifaces.push(hir::Iface {
            name,
            methods: vec![],
        });
        self.iface_ast.push(i);
        self.iface_sigs.push(vec![]);
        self.iface_scope.push(scope);
        self.iface_inst.push(inst);
        id
    }

    /// Methods declared in records, collected with the other functions.
    pub(crate) fn collect_record_methods(&mut self, r: &'a ast::RecordDecl, id: RecordId) {
        for m in &r.members {
            if let MemberKind::Method(f) = &m.kind {
                let fid = self.add_fn(
                    FnSrc::Method {
                        decl: f,
                        owner: Owner::Record(id),
                        is_static: m.modifiers.has(Modifier::Static),
                    },
                    format!("{}.{}", r.name.name, f.name.name),
                );
                self.record_method_src.push((id, m, fid));
            }
        }
    }

    // ------------------------------------------------------------ pass 2

    pub(crate) fn resolve_ifaces(&mut self) {
        let mut k = 0;
        while k < self.iface_ast.len() {
            self.resolve_iface(k);
            k += 1;
        }
    }

    /// The method signatures of interface `k`.
    pub(crate) fn resolve_iface(&mut self, k: usize) {
        let scope = self.iface_scope[k].clone();
        let saved = std::mem::replace(&mut self.type_scope, scope);
        {
            let i = self.iface_ast[k];
            let mut sigs: Vec<FnSig> = vec![];
            for m in &i.methods {
                let MemberKind::Method(f) = &m.kind else {
                    self.error(
                        m.span,
                        "an interface lists method signatures only (section 9.5)",
                    );
                    continue;
                };
                for (md, sp) in &m.modifiers.0 {
                    if *md != Modifier::Public {
                        self.error(
                            *sp,
                            format!("`{}` cannot be used on an interface method", md.as_str()),
                        );
                    }
                }
                if f.body.is_some() {
                    self.error(
                        f.name.span,
                        "an interface method has no body; the classes that implement it give one",
                    );
                }
                if !f.type_params.is_empty() {
                    self.unsupported(f.name.span, "generic methods");
                }
                if sigs.iter().any(|s| s.name == f.name.name) {
                    self.error(
                        f.name.span,
                        format!("method `{}` is declared twice", f.name.name),
                    );
                    continue;
                }
                let ret = match &f.ret {
                    Some(t) => self.resolve_ty(t),
                    None => Types::VOID,
                };
                let mut params = vec![];
                for p in &f.params {
                    let ty = self.param_ty(p);
                    if p.default.is_some() {
                        self.error(p.span, "an interface method's parameters have no defaults");
                    }
                    params.push(ParamSig {
                        name: p.name.name.clone(),
                        ty,
                        default: None,
                        moved: p.modifiers.has(Modifier::Move),
                    });
                }
                sigs.push(FnSig {
                    name: f.name.name.clone(),
                    params,
                    ret,
                });
            }
            self.ifaces[k].methods = sigs
                .iter()
                .map(|s| hir::IfaceMethod {
                    name: s.name.clone(),
                    params: s.params.iter().map(|p| p.ty).collect(),
                    moved: s.params.iter().map(|p| p.moved).collect(),
                    ret: s.ret,
                })
                .collect();
            self.iface_sigs[k] = sigs;
        }
        self.type_scope = saved;
    }

    /// Marks each interface that a resource implements, before any class
    /// is resolved: a value of such an interface is a resource (section
    /// 9.6), wherever it appears.
    pub(crate) fn mark_resource_ifaces(&mut self) {
        for ci in 0..self.class_info.len() {
            if !self.classes[ci].resource {
                continue;
            }
            let ast = self.class_info[ci].ast;
            for t in &ast.implements {
                let ast::TypeKind::Named { name, args } = &t.kind else {
                    continue;
                };
                if !args.is_empty() {
                    continue;
                }
                let old = self.enter_mod(t.span);
                let g = if name.parts.len() == 1 || self.is_module_alias(&name.parts[0].name) {
                    self.global(&name.to_string())
                } else {
                    None
                };
                self.cur_mod = old;
                if let Some(Global::Iface(i)) = g {
                    self.types.set_iface_resource(i);
                }
            }
        }
    }

    fn class_of_type(&mut self, t: &ast::Type) -> Option<Global> {
        let old = self.enter_mod(t.span);
        let g = self.class_of_type_here(t);
        self.cur_mod = old;
        g
    }

    fn class_of_type_here(&mut self, t: &ast::Type) -> Option<Global> {
        match &t.kind {
            ast::TypeKind::Named { name, args }
                if name.parts.len() == 2
                    && args.is_empty()
                    && self.is_module_alias(&name.parts[0].name) =>
            {
                self.global(&name.to_string())
            }
            ast::TypeKind::Named { name, args } if name.parts.len() == 1 && args.is_empty() => {
                let n = &name.parts[0].name;
                if let Some(&ty) = self.type_scope.get(n) {
                    return match self.types.get(ty) {
                        Ty::Class(c) => Some(Global::Class(*c)),
                        Ty::Iface(i) => Some(Global::Iface(*i)),
                        _ => None,
                    };
                }
                self.global(n)
            }
            ast::TypeKind::Named { name, .. }
                if name.parts.len() == 1
                    || (name.parts.len() == 2 && self.is_module_alias(&name.parts[0].name)) =>
            {
                // A use of a generic class or interface.
                let ty = self.resolve_ty(t);
                match self.types.get(ty) {
                    Ty::Class(c) => Some(Global::Class(*c)),
                    Ty::Iface(i) => Some(Global::Iface(*i)),
                    // Already reported.
                    Ty::Unknown => Some(Global::Alias(REPORTED)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(crate) fn resolve_class(&mut self, c: ClassId) {
        let ci = c.0 as usize;
        match self.class_info[ci].state {
            2 => return,
            1 => {
                let n = &self.class_info[ci].ast.name;
                let (span, name) = (n.span, n.name.clone());
                self.error(span, format!("class `{}` extends itself", name));
                return;
            }
            _ => {}
        }
        self.class_info[ci].state = 1;
        let scope = self.class_info[ci].scope.clone();
        let saved_scope = std::mem::replace(&mut self.type_scope, scope);
        let saved_depth = self.inst_depth;
        if let Some(inst) = &self.class_info[ci].inst {
            self.inst_depth = inst.depth;
        }
        let nd = self.diags.len();
        self.resolve_class_body(c);
        if self.class_info[ci].inst.is_some() {
            self.class_inst_notes(c, nd);
        }
        self.inst_depth = saved_depth;
        self.type_scope = saved_scope;
    }

    fn resolve_class_body(&mut self, c: ClassId) {
        let ci = c.0 as usize;
        let ast = self.class_info[ci].ast;
        let cname = self.classes[ci].name.clone();
        // The class's own method signatures come first: overriding and
        // interfaces compare them with others.
        for (_, f) in self.class_info[ci].own_methods.clone() {
            self.resolve_fn_sig(f.0 as usize);
        }

        // `extends` and `implements`.
        let mut parent = None;
        if let Some(t) = &ast.extends {
            match self.class_of_type(t) {
                Some(Global::Class(p)) => {
                    self.resolve_class(p);
                    if self.class_info[p.0 as usize].state == 2 {
                        if self.class_info[p.0 as usize].ast.is_final {
                            let pn = self.classes[p.0 as usize].name.clone();
                            self.error(
                                t.span,
                                format!("class `{}` is `final` and cannot be extended", pn),
                            );
                        }
                        parent = Some(p);
                    }
                }
                Some(Global::Iface(_)) => self.error(
                    t.span,
                    "a class `implements` an interface; `extends` names a class",
                ),
                Some(Global::Alias(REPORTED)) => {}
                _ => self.error(t.span, "`extends` must name a class"),
            }
        }
        let mut own_ifaces = vec![];
        let mut iface_spans = vec![];
        for t in &ast.implements {
            match self.class_of_type(t) {
                Some(Global::Iface(i)) => {
                    if own_ifaces.contains(&i) {
                        self.error(t.span, "this interface is listed twice");
                    }
                    own_ifaces.push(i);
                    iface_spans.push(t.span);
                }
                Some(Global::Class(_)) => self.error(
                    t.span,
                    "a class `extends` a class; `implements` names an interface",
                ),
                Some(Global::Alias(REPORTED)) => {}
                _ => self.error(t.span, "`implements` must name an interface"),
            }
        }
        if let Some(p) = parent {
            if self.classes[p.0 as usize].resource {
                let pn = self.classes[p.0 as usize].name.clone();
                let what = if self.classes[ci].resource {
                    "resource"
                } else {
                    "class"
                };
                self.error(
                    ast.extends
                        .as_ref()
                        .map(|t| t.span)
                        .unwrap_or(ast.name.span),
                    format!(
                        "{} `{}` cannot extend resource `{}`; resources cannot be extended yet",
                        what, cname, pn
                    ),
                );
                parent = None;
            }
        }
        if self.classes[ci].resource {
            if let (Some(t), Some(_)) = (&ast.extends, parent) {
                self.error(t.span, "a resource cannot extend a class yet");
                parent = None;
            }
            for (&sp, &i) in iface_spans.iter().zip(&own_ifaces) {
                if !self.types.is_resource_iface(i) {
                    self.error(
                        sp,
                        "a resource can implement only an interface without type parameters",
                    );
                }
            }
            own_ifaces.retain(|&i| self.types.is_resource_iface(i));
        } else {
            for (&sp, &i) in iface_spans.iter().zip(&own_ifaces) {
                if self.types.is_resource_iface(i) {
                    let n = self.ifaces[i.0 as usize].name.clone();
                    self.error(sp, format!("interface `{}` is implemented by resources, so only resources can implement it (section 9.6)", n));
                }
            }
            own_ifaces.retain(|&i| !self.types.is_resource_iface(i));
        }
        self.types.set_class_parent(c, parent);
        self.types.set_class_ifaces(c, own_ifaces.clone());
        self.classes[ci].parent = parent;

        // Start from what the parent has.
        let (
            mut fields,
            mut statics,
            mut consts,
            mut methods,
            mut vtable,
            mut slot_decl,
            mut ifaces,
        ) = match parent {
            Some(p) => {
                let pi = &self.class_info[p.0 as usize];
                let pc = &self.classes[p.0 as usize];
                (
                    pi.fields.clone(),
                    pi.statics.clone(),
                    pi.consts.clone(),
                    pi.methods.clone(),
                    pc.vtable.clone(),
                    pc.slot_decl.clone(),
                    pi.ifaces.clone(),
                )
            }
            None => Default::default(),
        };
        for i in own_ifaces {
            if !ifaces.contains(&i) {
                ifaces.push(i);
            }
        }
        let own_methods = self.class_info[ci].own_methods.clone();
        let own_consts = self.class_info[ci].own_consts.clone();
        let mut own_names: Vec<String> = vec![];
        let clash = |me: &mut Checker, name: &ast::Ident, own_names: &mut Vec<String>| -> bool {
            if own_names.contains(&name.name) {
                me.error(
                    name.span,
                    format!("`{}` is already a member of class `{}`", name.name, cname),
                );
                return true;
            }
            own_names.push(name.name.clone());
            false
        };
        for (mi, m) in ast.members.iter().enumerate() {
            let vis = vis_of(&m.modifiers);
            let is_static = m.modifiers.has(Modifier::Static);
            match &m.kind {
                MemberKind::Field { ty, name, .. } => {
                    for (md, sp) in &m.modifiers.0 {
                        match md {
                            Modifier::Public
                            | Modifier::Protected
                            | Modifier::Private
                            | Modifier::Static
                            | Modifier::Readonly
                            | Modifier::PrivateSet
                            | Modifier::ProtectedSet => {}
                            Modifier::Shared => self.unsupported(*sp, "`shared` fields"),
                            _ => self
                                .error(*sp, format!("`{}` cannot be used on a field", md.as_str())),
                        }
                    }
                    if clash(self, name, &mut own_names) {
                        continue;
                    }
                    if fields.contains_key(&name.name)
                        || statics.contains_key(&name.name)
                        || methods.contains_key(&name.name)
                    {
                        self.error(
                            name.span,
                            format!(
                                "`{}` is already a member of a parent of class `{}`",
                                name.name, cname
                            ),
                        );
                        continue;
                    }
                    let t = self.resolve_ty(ty);
                    self.check_class_field_ty(t, ty.span);
                    let readonly = m.modifiers.has(Modifier::Readonly);
                    let set_vis = self.set_vis_ok(&m.modifiers, vis, is_static);
                    let f = hir::Field {
                        name: name.name.clone(),
                        ty: t,
                        default: None,
                        readonly,
                        lent: false,
                        span: name.span,
                    };
                    if is_static {
                        let index = self.classes[ci].statics.len();
                        self.classes[ci].statics.push(f);
                        statics.insert(
                            name.name.clone(),
                            FieldInfo {
                                class: c,
                                index,
                                ty: t,
                                readonly,
                                vis,
                                set_vis,
                            },
                        );
                    } else {
                        let index = self.classes[ci].fields.len();
                        self.classes[ci].fields.push(f);
                        fields.insert(
                            name.name.clone(),
                            FieldInfo {
                                class: c,
                                index,
                                ty: t,
                                readonly,
                                vis,
                                set_vis,
                            },
                        );
                    }
                }
                MemberKind::Method(f) => {
                    let Some(&(_, fid)) = own_methods.iter().find(|(i, _)| *i == mi) else {
                        continue;
                    };
                    let is_abstract = m.modifiers.has(Modifier::Abstract);
                    let is_final = m.modifiers.has(Modifier::Final);
                    for (md, sp) in &m.modifiers.0 {
                        if !matches!(
                            md,
                            Modifier::Public
                                | Modifier::Protected
                                | Modifier::Private
                                | Modifier::Static
                                | Modifier::Abstract
                                | Modifier::Final
                        ) {
                            self.error(
                                *sp,
                                format!("`{}` cannot be used on a method", md.as_str()),
                            );
                        }
                    }
                    if clash(self, &f.name, &mut own_names) {
                        continue;
                    }
                    if is_abstract {
                        if !ast.is_abstract {
                            self.error(f.name.span, format!("method `{}` is `abstract`, so class `{}` must be declared `abstract class`", f.name.name, cname));
                        }
                        if f.body.is_some() {
                            self.error(f.name.span, "an `abstract` method has no body");
                        }
                        if is_static || vis == Vis::Private {
                            self.error(
                                f.name.span,
                                "an `abstract` method cannot be `static` or `private`",
                            );
                        }
                    } else if f.body.is_none() {
                        self.error(
                            f.name.span,
                            format!(
                                "method `{}` needs a body, or `abstract` in front",
                                f.name.name
                            ),
                        );
                    }
                    if f.name.name == "construct" {
                        self.error(
                            f.name.span,
                            "the constructor is written `construct(…) { … }`, without `fn`",
                        );
                        continue;
                    }
                    if fields.contains_key(&f.name.name) || statics.contains_key(&f.name.name) {
                        self.error(
                            f.name.span,
                            format!(
                                "`{}` is already a field of class `{}` or a parent",
                                f.name.name, cname
                            ),
                        );
                        continue;
                    }
                    let info = |slot| MethodInfo {
                        fn_id: fid,
                        owner: Owner::Class(c),
                        slot,
                        is_static,
                        vis,
                        is_abstract,
                        is_final,
                    };
                    let old = methods
                        .get(&f.name.name)
                        .cloned()
                        .filter(|o| o.vis != Vis::Private);
                    // Each use of a generic method is its own function, made
                    // where it is called, so it has no slot to override.
                    let generic = !f.type_params.is_empty();
                    let old_generic = old
                        .as_ref()
                        .is_some_and(|o| self.generic_method.contains_key(&(o.fn_id.0 as usize)));
                    if generic && is_abstract {
                        self.error(f.name.span, "a generic method cannot be `abstract`: each use is made from its own body (section 10.6)");
                        continue;
                    }
                    if !is_static && (generic || old_generic) {
                        if let Some(old) = old.as_ref().filter(|o| !o.is_static) {
                            let pname = match old.owner {
                                Owner::Class(p) => self.classes[p.0 as usize].name.clone(),
                                Owner::Record(_) => String::new(),
                            };
                            let msg = if old_generic {
                                format!("method `{}` of class `{}` is generic, so it cannot be overridden (section 10.6)", f.name.name, pname)
                            } else {
                                format!("generic method `{}` cannot override method `{}` of class `{}` (section 10.6)", f.name.name, f.name.name, pname)
                            };
                            self.error(f.name.span, msg);
                            continue;
                        }
                        if generic {
                            methods.insert(f.name.name.clone(), info(None));
                            continue;
                        }
                    }
                    if is_static {
                        if old.as_ref().is_some_and(|o| !o.is_static) {
                            self.error(f.name.span, format!("`{}` is an instance method of a parent class; a `static` method cannot replace it", f.name.name));
                            continue;
                        }
                        methods.insert(f.name.name.clone(), info(None));
                    } else if let Some(old) = old {
                        if old.is_static {
                            self.error(f.name.span, format!("`{}` is a `static` method of a parent class and cannot be overridden", f.name.name));
                            continue;
                        }
                        let pname = match old.owner {
                            Owner::Class(p) => self.classes[p.0 as usize].name.clone(),
                            Owner::Record(_) => String::new(),
                        };
                        if old.is_final {
                            self.error(
                                f.name.span,
                                format!("method `{}` is `final` in class `{}`", f.name.name, pname),
                            );
                        }
                        self.check_override(fid, old.fn_id, &pname, f);
                        if vis > old.vis {
                            self.error(f.name.span, format!("method `{}` is {} in class `{}`; an override cannot make it {}", f.name.name, old.vis.word(), pname, vis.word()));
                        }
                        let slot = old.slot.expect("a public or protected method has a slot");
                        vtable[slot] = if is_abstract { None } else { Some(fid) };
                        methods.insert(f.name.name.clone(), info(Some(slot)));
                    } else if vis == Vis::Private {
                        methods.insert(f.name.name.clone(), info(None));
                    } else {
                        let slot = vtable.len();
                        vtable.push(if is_abstract { None } else { Some(fid) });
                        slot_decl.push(fid);
                        methods.insert(f.name.name.clone(), info(Some(slot)));
                    }
                }
                MemberKind::Const(k) => {
                    for (md, sp) in &m.modifiers.0 {
                        if !matches!(
                            md,
                            Modifier::Public | Modifier::Protected | Modifier::Private
                        ) {
                            self.error(
                                *sp,
                                format!("`{}` cannot be used on a constant", md.as_str()),
                            );
                        }
                    }
                    if clash(self, &k.name, &mut own_names) {
                        continue;
                    }
                    if let Some(&(_, kid)) = own_consts.iter().find(|(i, _)| *i == mi) {
                        consts.insert(k.name.name.clone(), (kid, vis));
                    }
                }
                MemberKind::Construct { .. } => {
                    if ast.members[..mi]
                        .iter()
                        .any(|x| matches!(x.kind, MemberKind::Construct { .. }))
                    {
                        self.error(m.span, format!("class `{}` declares `construct` twice; a class has at most one (section 9.2)", cname));
                    }
                }
                MemberKind::Init(_) | MemberKind::StaticBlock(_) => {}
                MemberKind::Destruct(_) => {
                    if !self.classes[ci].resource {
                        self.error(
                            m.span,
                            "a class cannot declare `destruct`; only a resource can (section 9.6)",
                        )
                    }
                }
                MemberKind::Use(_) => self.error(
                    m.span,
                    "a DSL block after `use` needs a plugin that makes members, which this compiler does not support yet; a block is only a value (section 14.5)",
                ),
            }
        }

        // The constructor's parameters; promoted ones become fields.
        let mut params = vec![];
        let mut promoted_list = vec![];
        if let Some((ps, _, _)) = ctor_member(ast) {
            for (j, p) in ps.iter().enumerate() {
                let ty = if promoted(p) {
                    for (md, sp) in &p.modifiers.0 {
                        if !matches!(
                            md,
                            Modifier::Public
                                | Modifier::Protected
                                | Modifier::Private
                                | Modifier::Readonly
                                | Modifier::PrivateSet
                                | Modifier::ProtectedSet
                        ) {
                            self.error(
                                *sp,
                                format!("`{}` cannot be used on a promoted parameter", md.as_str()),
                            );
                        }
                    }
                    let t = self.resolve_ty(&p.ty);
                    self.check_class_field_ty(t, p.ty.span);
                    if p.variadic {
                        self.unsupported(p.span, "variadic parameters");
                    }
                    if clash(self, &p.name, &mut own_names) {
                        t
                    } else if fields.contains_key(&p.name.name)
                        || statics.contains_key(&p.name.name)
                        || methods.contains_key(&p.name.name)
                    {
                        self.error(
                            p.name.span,
                            format!(
                                "`{}` is already a member of a parent of class `{}`",
                                p.name.name, cname
                            ),
                        );
                        t
                    } else {
                        let readonly = p.modifiers.has(Modifier::Readonly);
                        let index = self.classes[ci].fields.len();
                        // A class may refer to a resource only this way: a readonly
                        // parameter of any visibility (section 9.2).
                        let lent = !self.classes[ci].resource && readonly && self.types.is_resource(t);
                        self.classes[ci].fields.push(hir::Field {
                            name: p.name.name.clone(),
                            ty: t,
                            default: None,
                            readonly,
                            lent,
                            span: p.name.span,
                        });
                        fields.insert(
                            p.name.name.clone(),
                            FieldInfo {
                                class: c,
                                index,
                                ty: t,
                                readonly,
                                vis: vis_of(&p.modifiers),
                                set_vis: self.set_vis_ok(&p.modifiers, vis_of(&p.modifiers), false),
                            },
                        );
                        promoted_list.push((j, index));
                        t
                    }
                } else {
                    self.param_ty(p)
                };
                if params.iter().any(|q: &ParamSig| q.name == p.name.name) {
                    self.error(
                        p.name.span,
                        format!("parameter `{}` is declared twice", p.name.name),
                    );
                }
                params.push(ParamSig {
                    name: p.name.name.clone(),
                    ty,
                    default: None,
                    moved: p.modifiers.has(Modifier::Move),
                });
            }
        }
        let ctor = self.class_info[ci].ctor;
        self.sigs[ctor.0 as usize].params = params;

        // A class that can be created has a method in every slot.
        let own_abstract = ast.members.iter().any(|m| {
            matches!(m.kind, MemberKind::Method(_)) && m.modifiers.has(Modifier::Abstract)
        });
        if !ast.is_abstract && !own_abstract {
            let missing: Vec<String> = vtable
                .iter()
                .enumerate()
                .filter(|(_, f)| f.is_none())
                .map(|(s, _)| {
                    let n = &self.sigs[slot_decl[s].0 as usize].name;
                    format!("`{}`", n)
                })
                .collect();
            if !missing.is_empty() {
                self.error(ast.name.span, format!("class `{}` must define the abstract method{} {}, or be declared `abstract class`", cname, if missing.len() > 1 { "s" } else { "" }, missing.join(", ")));
            }
        }

        // Interfaces: each of their methods must be here, public, with the
        // same parameters and a return type that fits.
        let mut itabs = vec![];
        for &i in &ifaces {
            let mut entries = vec![];
            let n = self.iface_sigs[i.0 as usize].len();
            for k in 0..n {
                let (mname, iparams, iret) = {
                    let s = &self.iface_sigs[i.0 as usize][k];
                    (
                        s.name.clone(),
                        s.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
                        s.ret,
                    )
                };
                let iname = self.ifaces[i.0 as usize].name.clone();
                match methods.get(&mname) {
                    Some(m)
                        if self.generic_method.contains_key(&(m.fn_id.0 as usize))
                            && !m.is_static =>
                    {
                        self.error(ast.name.span, format!("method `{}` of class `{}` is generic, so it cannot implement interface `{}`", mname, cname, iname));
                        entries.clear();
                        break;
                    }
                    Some(m) if !m.is_static && m.vis == Vis::Public => {
                        let sig = &self.sigs[m.fn_id.0 as usize];
                        let ps: Vec<TyId> = sig.params.iter().map(|p| p.ty).collect();
                        let ret = sig.ret;
                        if ps != iparams || !self.types.assignable(ret, iret) {
                            let have = self.sig_text(&ps, ret);
                            let want = self.sig_text(&iparams, iret);
                            self.error(ast.name.span, format!("method `{}` of class `{}` is `{}`, but interface `{}` wants `{}`", mname, cname, have, iname, want));
                        }
                        if m.is_abstract {
                            entries.clear();
                            break;
                        }
                        entries.push(m.fn_id);
                    }
                    Some(_) => {
                        self.error(ast.name.span, format!("method `{}` of class `{}` must be public and not static, to implement interface `{}`", mname, cname, iname));
                        entries.clear();
                        break;
                    }
                    None => {
                        if !ast.is_abstract {
                            self.error(
                                ast.name.span,
                                format!(
                                    "class `{}` implements interface `{}` but has no method `{}`",
                                    cname, iname, mname
                                ),
                            );
                        }
                        entries.clear();
                        break;
                    }
                }
            }
            if entries.len() == n {
                itabs.push((i, entries));
            }
        }

        let ii = &mut self.class_info[ci];
        ii.fields = fields;
        ii.statics = statics;
        ii.consts = consts;
        ii.methods = methods;
        ii.promoted = promoted_list;
        ii.ifaces = ifaces;
        ii.state = 2;
        let hc = &mut self.classes[ci];
        hc.vtable = vtable;
        hc.slot_decl = slot_decl;
        hc.itabs = itabs;
    }

    fn sig_text(&self, params: &[TyId], ret: TyId) -> String {
        let ps: Vec<String> = params.iter().map(|&p| self.types.show(p)).collect();
        format!("fn({}): {}", ps.join(", "), self.types.show(ret))
    }

    /// An override keeps the parameter types and may narrow the return
    /// type (section 9.2).
    fn check_override(&mut self, new: FnId, old: FnId, parent: &str, f: &ast::FnDecl) {
        let (np, nr) = {
            let s = &self.sigs[new.0 as usize];
            (s.params.iter().map(|p| p.ty).collect::<Vec<_>>(), s.ret)
        };
        let (op, or) = {
            let s = &self.sigs[old.0 as usize];
            (s.params.iter().map(|p| p.ty).collect::<Vec<_>>(), s.ret)
        };
        if np != op {
            let (have, want) = (self.sig_text(&np, nr), self.sig_text(&op, or));
            self.error(f.name.span, format!("method `{}` overrides the one in class `{}`, so its parameters must be the same: `{}` here, `{}` there", f.name.name, parent, have, want));
        } else if !self.types.assignable(nr, or) {
            let (a, b) = (self.types.show(nr), self.types.show(or));
            self.error(f.name.span, format!("method `{}` returns `{}`, which does not fit the `{}` that class `{}` declares", f.name.name, a, b, parent));
        }
    }

    /// Class fields hold anything but resources and `void` (section 9.7).
    fn check_class_field_ty(&mut self, t: TyId, span: Span) {
        for m in self.types.members(t) {
            if m == Types::VOID {
                self.error(span, "a field cannot have type `void`");
            }
        }
    }

    /// Finds each record's `fn compare(R other): int`.
    pub(crate) fn record_compares(&mut self) {
        for ri in 0..self.records.len() {
            let Some(m) = self.record_methods[ri].get("compare") else {
                continue;
            };
            if m.is_static || self.generic_method.contains_key(&(m.fn_id.0 as usize)) {
                continue;
            }
            let rt = self.types.record_ty(RecordId(ri as u32));
            let sig = &self.sigs[m.fn_id.0 as usize];
            if sig.params.len() == 1 && sig.params[0].ty == rt && sig.ret == Types::INT {
                self.records[ri].compare = Some(m.fn_id);
            }
        }
    }

    pub(crate) fn record_method_tables(&mut self) {
        for k in 0..self.record_method_src.len() {
            let (r, m, fid) = self.record_method_src[k];
            let MemberKind::Method(f) = &m.kind else {
                continue;
            };
            for (md, sp) in &m.modifiers.0 {
                if !matches!(md, Modifier::Static | Modifier::Public) {
                    self.error(
                        *sp,
                        format!("`{}` cannot be used on a record method", md.as_str()),
                    );
                }
            }
            if f.body.is_none() {
                self.error(
                    f.name.span,
                    format!("method `{}` needs a body", f.name.name),
                );
            }
            let rec = &self.records[r.0 as usize];
            if rec.fields.iter().any(|x| x.name == f.name.name) {
                let rn = rec.name.clone();
                self.error(
                    f.name.span,
                    format!("`{}` is already a field of record `{}`", f.name.name, rn),
                );
                continue;
            }
            if self.record_methods[r.0 as usize].contains_key(&f.name.name) {
                self.error(
                    f.name.span,
                    format!("method `{}` is declared twice", f.name.name),
                );
                continue;
            }
            let info = MethodInfo {
                fn_id: fid,
                owner: Owner::Record(r),
                slot: None,
                is_static: m.modifiers.has(Modifier::Static),
                vis: Vis::Public,
                is_abstract: false,
                is_final: false,
            };
            self.record_methods[r.0 as usize].insert(f.name.name.clone(), info);
        }
    }

    // ------------------------------------------------------------ pass 3

    /// Constant defaults of the constructor's parameters.
    pub(crate) fn ctor_defaults(&mut self, c: ClassId, fid: usize) {
        let ast = self.class_info[c.0 as usize].ast;
        let Some((ps, _, _)) = ctor_member(ast) else {
            return;
        };
        for (j, p) in ps.iter().enumerate() {
            if let Some(d) = &p.default {
                let Some(ty) = self.sigs[fid].params.get(j).map(|x| x.ty) else {
                    continue;
                };
                let e = self.const_expr(d, ty);
                self.sigs[fid].params[j].default = Some(e);
            }
        }
    }

    /// Declares the `this` parameter of a method or constructor.
    pub(crate) fn this_param(&mut self, cx: &mut BodyCx, ty: TyId, span: Span) -> LocalId {
        let id = LocalId(cx.locals.len() as u32);
        cx.locals.push(hir::Local {
            name: "this".into(),
            ty,
            span,
        });
        cx.this_local = Some(id);
        cx.params.insert(id);
        cx.readonly.insert(id);
        cx.flow.assigned.insert(id);
        id
    }

    /// The constructor: the parent's, then field initializers and `init`
    /// blocks, then promoted parameters, then the body (section 9.3).
    pub(crate) fn check_ctor(&mut self, c: ClassId, fid: FnId) -> hir::Function {
        let ci = c.0 as usize;
        let ast = self.class_info[ci].ast;
        let cty = self.types.class_ty(c);
        let name = self.sigs[fid.0 as usize].name.clone();
        let mut cx = BodyCx::new(Types::VOID, false, &name);
        cx.owner = Some(Owner::Class(c));
        cx.ctor_of = Some(c);
        let this = self.this_param(&mut cx, cty, ast.name.span);
        let mut params = vec![hir::Param {
            name: "this".into(),
            ty: cty,
            default: None,
            local: this,
            moved: false,
        }];
        let ctor = ctor_member(ast);
        let mut param_locals = vec![];
        if let Some((ps, _, _)) = ctor {
            for (j, p) in ps.iter().enumerate() {
                let Some(sig) = self.sigs[fid.0 as usize].params.get(j) else {
                    continue;
                };
                let (ty, default, moved) = (sig.ty, sig.default.clone(), sig.moved);
                let local = self.declare_local(&mut cx, &p.name, ty);
                cx.params.insert(local);
                cx.flow.assigned.insert(local);
                param_locals.push(local);
                params.push(hir::Param {
                    name: p.name.name.clone(),
                    ty,
                    default,
                    local,
                    moved,
                });
            }
        }
        let span = ctor.map(|x| x.2).unwrap_or(ast.name.span);
        let this_x = mk(ExprKind::Local(this), cty, span);
        let mut block = hir::Block::default();
        let body: &[ast::Stmt] = ctor.map(|x| &x.1.stmts[..]).unwrap_or(&[]);
        let mut rest = 0;

        // 1. The parent's constructor.
        if let Some(p) = self.classes[ci].parent {
            let pctor = self.classes[p.0 as usize].ctor;
            let explicit = body.first().and_then(parent_construct);
            let args: &[ast::Arg] = explicit.map(|a| &a[..]).unwrap_or(&[]);
            if explicit.is_some() {
                rest = 1;
            }
            if explicit.is_none() && self.needs_args(pctor) {
                let pn = self.classes[p.0 as usize].name.clone();
                let at = ctor.map(|x| x.2).unwrap_or(ast.name.span);
                self.error(at, format!("the constructor of class `{}` takes arguments, so `construct` must start with `parent.construct(…)` (section 9.3)", pn));
            } else {
                let vis = ctor_vis(self.class_info[p.0 as usize].ast);
                self.check_visible(&cx, p, vis, "the constructor", span);
                let e = self.ctor_call(&mut cx, pctor, this_x.clone(), args, span);
                block.stmts.push(hir::Stmt {
                    kind: StmtKind::Expr(e),
                    span,
                });
            }
        }

        // 2. Field initializers and `init` blocks, in the order written.
        for m in &ast.members {
            if m.modifiers.has(Modifier::Static) {
                continue;
            }
            match &m.kind {
                MemberKind::Field { name, init, .. } => {
                    let Some(fi) = self.class_info[ci]
                        .fields
                        .get(&name.name)
                        .cloned()
                        .filter(|f| f.class == c)
                    else {
                        continue;
                    };
                    let value = match init {
                        Some(init) => {
                            let v = self.expr(&mut cx, init, Some(fi.ty));
                            self.coerce(v, fi.ty)
                        }
                        None if self.types.contains(fi.ty, Types::UNDEFINED) => {
                            let u = mk(ExprKind::Undefined, Types::UNDEFINED, name.span);
                            self.coerce(u, fi.ty)
                        }
                        None => continue,
                    };
                    let place = Place::ObjField {
                        obj: Box::new(this_x.clone()),
                        class: c,
                        field: fi.index,
                    };
                    block.stmts.push(hir::Stmt {
                        kind: StmtKind::Assign { place, value },
                        span: m.span,
                    });
                }
                MemberKind::Init(b) => {
                    let blk = self.block_in_scope(&mut cx, b);
                    block.stmts.push(hir::Stmt {
                        kind: StmtKind::Block(blk),
                        span: m.span,
                    });
                }
                _ => {}
            }
        }

        // 3. Promoted parameters, then the body.
        let promoted_list = self.class_info[ci].promoted.clone();
        for (j, idx) in promoted_list {
            let Some(&l) = param_locals.get(j) else {
                continue;
            };
            let ty = cx.locals[l.0 as usize].ty;
            let mut value = mk(ExprKind::Local(l), ty, span);
            if self.types.holds_resource(ty) && self.classes[ci].resource {
                value = mk(ExprKind::Move(Box::new(value)), ty, span);
            }
            let place = Place::ObjField {
                obj: Box::new(this_x.clone()),
                class: c,
                field: idx,
            };
            block.stmts.push(hir::Stmt {
                kind: StmtKind::Assign { place, value },
                span,
            });
        }
        for s in &body[rest..] {
            self.stmt(&mut cx, s, &mut block);
        }

        // Every field without an initializer is set by the end (section 9.3).
        let mut inits: Vec<&ast::Stmt> = vec![];
        for m in &ast.members {
            if let MemberKind::Init(b) = &m.kind {
                inits.extend(b.stmts.iter());
            }
        }
        let inits: Vec<ast::Stmt> = inits.into_iter().cloned().collect();
        for m in &ast.members {
            if let MemberKind::Field {
                name, init: None, ..
            } = &m.kind
            {
                if m.modifiers.has(Modifier::Static) {
                    continue;
                }
                let Some(fi) = self.class_info[ci]
                    .fields
                    .get(&name.name)
                    .cloned()
                    .filter(|f| f.class == c)
                else {
                    continue;
                };
                if self.types.contains(fi.ty, Types::UNDEFINED) {
                    continue;
                }
                if !assigns(body, &name.name) && !assigns(&inits, &name.name) {
                    self.error(name.span, format!("field `{}` has no initializer, so `construct` must assign `this.{}` (section 9.3)", name.name, name.name));
                }
            }
        }
        hir::Function {
            name,
            params,
            ret: Types::VOID,
            body: hir::Body {
                locals: cx.locals,
                block,
            },
            span,
            no_body: false,
            extern_c: None,
        }
    }

    /// A resource's `destruct` block, as a method that takes `this` and
    /// returns nothing, so it cannot fail (section 9.6).
    pub(crate) fn check_destruct(&mut self, c: ClassId, fid: FnId) -> hir::Function {
        let ci = c.0 as usize;
        let ast = self.class_info[ci].ast;
        let cty = self.types.class_ty(c);
        let name = self.sigs[fid.0 as usize].name.clone();
        let (body, span) = ast
            .members
            .iter()
            .find_map(|m| match &m.kind {
                MemberKind::Destruct(b) => Some((b, m.span)),
                _ => None,
            })
            .expect("a resource with a destruct function declares one");
        let mut cx = BodyCx::new(Types::VOID, false, &name);
        cx.owner = Some(Owner::Class(c));
        let this = self.this_param(&mut cx, cty, span);
        let block = self.block_in_scope(&mut cx, body);
        hir::Function {
            name,
            params: vec![hir::Param {
                name: "this".into(),
                ty: cty,
                default: None,
                local: this,
                moved: false,
            }],
            ret: Types::VOID,
            body: hir::Body {
                locals: cx.locals,
                block,
            },
            span,
            no_body: false,
            extern_c: None,
        }
    }

    /// Whether a constructor has a parameter the caller must give.
    fn needs_args(&self, ctor: FnId) -> bool {
        self.sigs[ctor.0 as usize]
            .params
            .iter()
            .any(|p| p.default.is_none() && !self.types.contains(p.ty, Types::UNDEFINED))
    }

    /// Calls a constructor on an object that already exists.
    fn ctor_call(
        &mut self,
        cx: &mut BodyCx,
        ctor: FnId,
        obj: hir::Expr,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let what = format!("`{}`", self.sigs[ctor.0 as usize].name);
        let xs = self.bind_sig(cx, ctor, &what, args, span);
        let mut all = vec![obj];
        all.extend(xs);
        mk(ExprKind::Call(ctor, all), Types::VOID, span)
    }

    /// The static properties' initializers and `static { }` blocks, in the
    /// order written (section 13.2).
    pub(crate) fn check_static_init(&mut self, c: ClassId, fid: FnId) -> hir::Function {
        let ci = c.0 as usize;
        let ast = self.class_info[ci].ast;
        let name = self.sigs[fid.0 as usize].name.clone();
        let mut cx = BodyCx::new(Types::VOID, false, &name);
        cx.owner = Some(Owner::Class(c));
        cx.static_of = Some(c);
        let mut block = hir::Block::default();
        for m in &ast.members {
            match &m.kind {
                MemberKind::Field { name, init, .. } if m.modifiers.has(Modifier::Static) => {
                    let Some(fi) = self.class_info[ci]
                        .statics
                        .get(&name.name)
                        .cloned()
                        .filter(|f| f.class == c)
                    else {
                        continue;
                    };
                    let value = match init {
                        Some(init) => {
                            let v = self.expr(&mut cx, init, Some(fi.ty));
                            self.coerce(v, fi.ty)
                        }
                        None => {
                            let unit = if self.types.contains(fi.ty, Types::UNDEFINED) {
                                Some((ExprKind::Undefined, Types::UNDEFINED))
                            } else if self.types.contains(fi.ty, Types::NULL) {
                                Some((ExprKind::Null, Types::NULL))
                            } else {
                                None
                            };
                            let Some((k, t)) = unit else {
                                let set = ast.members.iter().any(|x| match &x.kind {
                                    MemberKind::StaticBlock(b) => {
                                        assigns_static(&b.stmts, &ast.name.name, &name.name)
                                    }
                                    _ => false,
                                });
                                if !set && super::is_modvar_class(&ast.name.name) {
                                    self.error(name.span, format!("module variable `{}` needs an initializer (section 15.3)", name.name));
                                } else if !set {
                                    self.error(name.span, format!("static property `{}` needs an initializer, or an assignment in a `static {{ }}` block (section 13.2)", name.name));
                                }
                                continue;
                            };
                            let u = mk(k, t, name.span);
                            self.coerce(u, fi.ty)
                        }
                    };
                    block.stmts.push(hir::Stmt {
                        kind: StmtKind::Assign {
                            place: Place::Static(c, fi.index),
                            value,
                        },
                        span: m.span,
                    });
                }
                MemberKind::StaticBlock(b) => {
                    let blk = self.block_in_scope(&mut cx, b);
                    block.stmts.push(hir::Stmt {
                        kind: StmtKind::Block(blk),
                        span: m.span,
                    });
                }
                _ => {}
            }
        }
        hir::Function {
            name,
            params: vec![],
            ret: Types::VOID,
            body: hir::Body {
                locals: cx.locals,
                block,
            },
            span: ast.span,
            no_body: false,
            extern_c: None,
        }
    }

    // ------------------------------------------------------------ expressions

    /// Binds call arguments to a function's parameters.
    pub(crate) fn bind_sig(
        &mut self,
        cx: &mut BodyCx,
        f: FnId,
        what: &str,
        args: &[ast::Arg],
        span: Span,
    ) -> Vec<hir::Expr> {
        let mut slots: Vec<super::calls::Slot> = self.sigs[f.0 as usize]
            .params
            .iter()
            .map(|p| super::calls::Slot {
                name: p.name.clone(),
                ty: p.ty,
                default: p.default.clone(),
                fixed: false,
            })
            .collect();
        let mut kept: Vec<&ast::Arg> = args.iter().collect();
        let mut spread = None;
        if self.variadic.contains(&(f.0 as usize)) {
            (kept, spread) = self.variadic_args(cx, &mut slots, args, span);
        }
        match self.bind_args(cx, what, &slots, &kept, true, span) {
            Some(mut xs) => {
                if let Some((at, arr)) = spread {
                    xs[at] = arr;
                }
                xs
            }
            None => slots.iter().map(|_| unknown(span)).collect(),
        }
    }

    pub(crate) fn this_expr(&mut self, cx: &mut BodyCx, span: Span) -> hir::Expr {
        match cx.this_local {
            Some(l) => {
                cx.used.insert(l);
                let ty = cx.locals[l.0 as usize].ty;
                mk(ExprKind::Local(l), ty, span)
            }
            None => {
                self.error(
                    span,
                    "`this` can only be used inside a method or `construct`",
                );
                unknown(span)
            }
        }
    }

    /// Whether the code being checked may reach a member declared in
    /// `class` with visibility `vis`.
    fn visible(&self, cx: &BodyCx, class: ClassId, vis: Vis) -> bool {
        // Code the compiler wrote for `std.reflect` reaches every member.
        if self.privileged {
            return true;
        }
        // A test reaches every member of the classes in its own file.
        if cx.test_file.is_some()
            && cx.test_file == Some(self.class_info[class.0 as usize].ast.name.span.file)
        {
            return true;
        }
        match vis {
            Vis::Public => true,
            Vis::Private => cx.owner == Some(Owner::Class(class)),
            Vis::Protected => match cx.owner {
                Some(Owner::Class(k)) => {
                    self.types.is_subclass(k, class) || self.types.is_subclass(class, k)
                }
                _ => false,
            },
        }
    }

    /// The write visibility of a class property, after the rules on where
    /// `private(set)` and `protected(set)` may stand (section 9.2).
    fn set_vis_ok(&mut self, m: &ast::Modifiers, vis: Vis, is_static: bool) -> Option<Vis> {
        let sv = set_vis_of(m)?;
        let sp = m
            .0
            .iter()
            .find(|(x, _)| matches!(x, Modifier::PrivateSet | Modifier::ProtectedSet))
            .map(|(_, s)| *s)
            .unwrap();
        let word = if sv == Vis::Private { "private(set)" } else { "protected(set)" };
        if is_static {
            self.error(sp, format!("`{}` is not taken on a `static` property yet (section 9.2)", word));
            return None;
        }
        if m.has(Modifier::Readonly) {
            self.error(sp, format!("`{}` and `readonly` do not go together: `readonly` already forbids every write after construction (section 9.2)", word));
            return None;
        }
        if vis == Vis::Private && sv == Vis::Protected {
            self.error(sp, "a property may be set by no more code than may read it, so a `private` one cannot be `protected(set)` (section 9.2)");
            return None;
        }
        Some(sv)
    }

    fn check_visible(&mut self, cx: &BodyCx, class: ClassId, vis: Vis, what: &str, span: Span) {
        if !self.visible(cx, class, vis) {
            let cn = self.classes[class.0 as usize].name.clone();
            let msg = match vis {
                Vis::Private => format!("{} is private to class `{}`", what, cn),
                _ => format!(
                    "{} is protected; only class `{}` and its subclasses can reach it",
                    what, cn
                ),
            };
            self.error(span, msg);
        }
    }

    /// `o.name` where `o` is an object.
    pub(crate) fn object_member(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        name: &ast::Ident,
        span: Span,
    ) -> hir::Expr {
        match *self.types.get(o.ty) {
            Ty::Class(c) => {
                let ci = c.0 as usize;
                if let Some(fi) = self.class_info[ci].fields.get(&name.name).cloned() {
                    self.check_visible(
                        cx,
                        fi.class,
                        fi.vis,
                        &format!("field `{}`", name.name),
                        name.span,
                    );
                    return mk(
                        ExprKind::ObjField(Box::new(o), fi.class, fi.index),
                        fi.ty,
                        span,
                    );
                }
                let cn = self.classes[ci].name.clone();
                if self.class_info[ci].methods.contains_key(&name.name) {
                    self.error(name.span, format!("method `{}` must be called, as in `{}(…)`; methods cannot be used as values yet", name.name, name.name));
                } else if self.class_info[ci].statics.contains_key(&name.name)
                    || self.class_info[ci].consts.contains_key(&name.name)
                {
                    self.error(
                        name.span,
                        format!(
                            "`{}` belongs to the class; write `{}.{}`",
                            name.name, cn, name.name
                        ),
                    );
                } else {
                    self.error(
                        name.span,
                        format!("class `{}` has no field `{}`", cn, name.name),
                    );
                }
                unknown(span)
            }
            Ty::Iface(i) => {
                let n = self.ifaces[i.0 as usize].name.clone();
                self.error(
                    name.span,
                    format!(
                        "interface `{}` has only methods; `{}` must be called",
                        n, name.name
                    ),
                );
                unknown(span)
            }
            _ => unreachable!("object_member on an object"),
        }
    }

    /// `c.name` where `c` names a class: a static property or a constant.
    pub(crate) fn static_member(
        &mut self,
        cx: &mut BodyCx,
        c: ClassId,
        name: &ast::Ident,
        span: Span,
    ) -> hir::Expr {
        let ci = c.0 as usize;
        if let Some(fi) = self.class_info[ci].statics.get(&name.name).cloned() {
            self.check_visible(cx, fi.class, fi.vis, &format!("`{}`", name.name), name.span);
            if cx.in_const {
                let what = if super::is_modvar_class(&self.classes[ci].name) {
                    "a module variable"
                } else {
                    "a static property"
                };
                self.error(
                    span,
                    format!("{} cannot be used in a constant expression", what),
                );
                return unknown(span);
            }
            return mk(ExprKind::Static(fi.class, fi.index), fi.ty, span);
        }
        if let Some((k, vis)) = self.class_info[ci].consts.get(&name.name).cloned() {
            let owner = self.const_owner(c, &name.name);
            self.check_visible(cx, owner, vis, &format!("`{}`", name.name), name.span);
            let ty = self.consts[k.0 as usize].ty;
            return mk(ExprKind::Const(k), ty, span);
        }
        let cn = self.classes[ci].name.clone();
        if self.class_info[ci].methods.contains_key(&name.name) {
            self.error(
                name.span,
                format!(
                    "method `{}` must be called, as in `{}.{}(…)`",
                    name.name, cn, name.name
                ),
            );
        } else if self.class_info[ci].fields.contains_key(&name.name) {
            self.error(
                name.span,
                format!(
                    "`{}` is a field of each object, not of the class; read it from an object",
                    name.name
                ),
            );
        } else {
            self.error(
                name.span,
                format!(
                    "class `{}` has no static property or constant `{}`",
                    cn, name.name
                ),
            );
        }
        unknown(span)
    }

    /// The class that declares constant `name`, seen from class `c`.
    fn const_owner(&self, c: ClassId, name: &str) -> ClassId {
        let mut k = c;
        while let Some(p) = self.classes[k.0 as usize].parent {
            if !self.class_info[p.0 as usize].consts.contains_key(name) {
                break;
            }
            k = p;
        }
        k
    }

    /// `new c(…)` (section 5.10).
    pub(crate) fn new_expr(
        &mut self,
        cx: &mut BodyCx,
        class: &ast::Expr,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let c = match &unparen(class).kind {
            ast::ExprKind::Ident(n)
                if cx.lookup(n).is_none() && self.type_scope.contains_key(n) =>
            {
                // `new T()` in a generic function or class, where `T`
                // stands for a class.
                let t = self.type_scope[n];
                match self.types.get(t) {
                    Ty::Class(c) if type_args.is_empty() => *c,
                    _ => {
                        let ts = self.types.show(t);
                        self.error(
                            class.span,
                            format!(
                                "`{}` stands for `{}` here, which `new` cannot create",
                                n, ts
                            ),
                        );
                        return unknown(span);
                    }
                }
            }
            ast::ExprKind::Ident(n) if cx.lookup(n).is_none() => match self.global(n) {
                Some(Global::GenericClass(g)) => {
                    match self.new_generic_class(cx, g, type_args, args, expected, class.span) {
                        Some(c) => c,
                        None => {
                            for a in args {
                                let _ = self.expr(cx, &a.value, None);
                            }
                            return unknown(span);
                        }
                    }
                }
                Some(Global::Class(_)) if !type_args.is_empty() => {
                    self.error(
                        class.span,
                        format!(
                            "class `{}` is not generic, so it takes no type arguments",
                            n
                        ),
                    );
                    return unknown(span);
                }
                Some(Global::Class(c)) => c,
                Some(Global::Record(_)) => {
                    self.error(
                        class.span,
                        format!(
                            "`{}` is a record; create it with `{}(…)`, without `new`",
                            n, n
                        ),
                    );
                    return unknown(span);
                }
                Some(Global::Iface(_) | Global::GenericIface(_)) => {
                    self.error(
                        class.span,
                        format!(
                            "`{}` is an interface; only a class can be created with `new`",
                            n
                        ),
                    );
                    return unknown(span);
                }
                _ => {
                    self.error(class.span, format!("unknown class `{}`", n));
                    return unknown(span);
                }
            },
            _ => {
                self.unsupported(class.span, "`new` through a class value (`type<T>`)");
                return unknown(span);
            }
        };
        if cx.in_const {
            self.error(span, "`new` cannot be used in a constant expression");
        }
        let cn = self.classes[c.0 as usize].name.clone();
        if self.classes[c.0 as usize].is_abstract {
            self.error(
                class.span,
                format!(
                    "class `{}` is abstract, so it cannot be created; create a subclass",
                    cn
                ),
            );
        }
        let vis = ctor_vis(self.class_info[c.0 as usize].ast);
        self.check_visible(cx, c, vis, "the constructor", class.span);
        let ctor = self.classes[c.0 as usize].ctor;
        let what = format!("the constructor of `{}`", cn);
        let xs = self.bind_sig(cx, ctor, &what, args, span);
        let ty = self.types.class_ty(c);
        mk(ExprKind::New(c, xs), ty, span)
    }

    /// `o.name(…)` where `o` is an object or a record.
    pub(crate) fn method_call(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        name: &ast::Ident,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        match *self.types.get(o.ty) {
            Ty::Class(c) => {
                let ci = c.0 as usize;
                let cn = self.classes[ci].name.clone();
                let Some(m) = self.class_info[ci].methods.get(&name.name).cloned() else {
                    if self.class_info[ci].fields.contains_key(&name.name) {
                        // A field holding a function value (section 10.5).
                        let f = self.object_member(cx, o, name, span);
                        return self.call_value(cx, f, args, span);
                    } else {
                        self.error(
                            name.span,
                            format!("class `{}` has no method `{}`", cn, name.name),
                        );
                    }
                    return unknown(span);
                };
                if m.is_static {
                    self.error(
                        name.span,
                        format!(
                            "`{}` is a static method; call it as `{}.{}(…)`",
                            name.name, cn, name.name
                        ),
                    );
                    return unknown(span);
                }
                let Owner::Class(declarer) = m.owner else {
                    unreachable!()
                };
                self.check_visible(
                    cx,
                    declarer,
                    m.vis,
                    &format!("method `{}`", name.name),
                    name.span,
                );
                let what = format!("`{}.{}`", cn, name.name);
                if self.generic_method.contains_key(&(m.fn_id.0 as usize)) || !type_args.is_empty()
                {
                    return self.generic_or_not(cx, m.fn_id, Some(o), type_args, args, &what, span);
                }
                let ret = self.sigs[m.fn_id.0 as usize].ret;
                let xs = self.bind_sig(cx, m.fn_id, &what, args, span);
                let mut all = vec![o];
                all.extend(xs);
                match m.slot {
                    Some(slot) => mk(
                        ExprKind::Virtual {
                            class: c,
                            slot,
                            args: all,
                        },
                        ret,
                        span,
                    ),
                    None => mk(ExprKind::Call(m.fn_id, all), ret, span),
                }
            }
            Ty::Iface(i) => {
                let ii = i.0 as usize;
                let Some(k) = self.iface_sigs[ii].iter().position(|s| s.name == name.name) else {
                    let n = self.ifaces[ii].name.clone();
                    self.error(
                        name.span,
                        format!("interface `{}` has no method `{}`", n, name.name),
                    );
                    return unknown(span);
                };
                let slots: Vec<super::calls::Slot> = self.iface_sigs[ii][k]
                    .params
                    .iter()
                    .map(|p| super::calls::Slot {
                        name: p.name.clone(),
                        ty: p.ty,
                        default: None,
                        fixed: false,
                    })
                    .collect();
                let ret = self.iface_sigs[ii][k].ret;
                let what = format!("`{}.{}`", self.ifaces[ii].name, name.name);
                let xs = match self.bind_args(cx, &what, &slots, args, true, span) {
                    Some(xs) => xs,
                    None => return unknown(span),
                };
                let mut all = vec![o];
                all.extend(xs);
                mk(
                    ExprKind::IfaceCall {
                        iface: i,
                        method: k,
                        args: all,
                    },
                    ret,
                    span,
                )
            }
            Ty::Record(r) => {
                let ri = r.0 as usize;
                let rn = self.records[ri].name.clone();
                let Some(m) = self.record_methods[ri].get(&name.name).cloned() else {
                    self.error(
                        name.span,
                        format!("record `{}` has no method `{}`", rn, name.name),
                    );
                    return unknown(span);
                };
                if m.is_static {
                    self.error(
                        name.span,
                        format!(
                            "`{}` is a static method; call it as `{}.{}(…)`",
                            name.name, rn, name.name
                        ),
                    );
                    return unknown(span);
                }
                if cx.in_const {
                    self.error(span, "a method cannot be called in a constant expression");
                }
                let what = format!("`{}.{}`", rn, name.name);
                if self.generic_method.contains_key(&(m.fn_id.0 as usize)) || !type_args.is_empty()
                {
                    return self.generic_or_not(cx, m.fn_id, Some(o), type_args, args, &what, span);
                }
                let ret = self.sigs[m.fn_id.0 as usize].ret;
                let xs = self.bind_sig(cx, m.fn_id, &what, args, span);
                let mut all = vec![o];
                all.extend(xs);
                mk(ExprKind::Call(m.fn_id, all), ret, span)
            }
            _ => unreachable!("method_call on an object or record"),
        }
    }

    /// A call of a generic method `f`, or an error when type arguments are
    /// given to a method that is not generic.
    #[allow(clippy::too_many_arguments)]
    fn generic_or_not(
        &mut self,
        cx: &mut BodyCx,
        f: FnId,
        recv: Option<hir::Expr>,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        what: &str,
        span: Span,
    ) -> hir::Expr {
        if let Some(&g) = self.generic_method.get(&(f.0 as usize)) {
            return self.generic_method_call(cx, g, recv, type_args, args, what, span);
        }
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
        unknown(span)
    }

    /// `c.name(…)` where `c` names a class or record: a static method.
    pub(crate) fn static_call(
        &mut self,
        cx: &mut BodyCx,
        owner: Owner,
        name: &ast::Ident,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let (m, on) = match owner {
            Owner::Class(c) => (
                self.class_info[c.0 as usize]
                    .methods
                    .get(&name.name)
                    .cloned(),
                self.classes[c.0 as usize].name.clone(),
            ),
            Owner::Record(r) => (
                self.record_methods[r.0 as usize].get(&name.name).cloned(),
                self.records[r.0 as usize].name.clone(),
            ),
        };
        if m.is_none() {
            if let Owner::Record(r) = owner {
                if let Some(x) = self.c_layout_query(cx, r, name, args, span) {
                    return x;
                }
            }
        }
        let Some(m) = m else {
            self.error(name.span, format!("`{}` has no method `{}`", on, name.name));
            return unknown(span);
        };
        if !m.is_static {
            self.error(
                name.span,
                format!(
                    "`{}` is a method of each object; call it on an object, not on `{}`",
                    name.name, on
                ),
            );
            return unknown(span);
        }
        if let Owner::Class(d) = m.owner {
            self.check_visible(cx, d, m.vis, &format!("method `{}`", name.name), name.span);
        }
        if cx.in_const {
            self.error(span, "a function cannot be called in a constant expression");
        }
        let what = format!("`{}.{}`", on, name.name);
        if self.generic_method.contains_key(&(m.fn_id.0 as usize)) || !type_args.is_empty() {
            return self.generic_or_not(cx, m.fn_id, None, type_args, args, &what, span);
        }
        let ret = self.sigs[m.fn_id.0 as usize].ret;
        let xs = self.bind_sig(cx, m.fn_id, &what, args, span);
        mk(ExprKind::Call(m.fn_id, xs), ret, span)
    }

    /// `parent.name(…)`: the parent's own version, called directly.
    pub(crate) fn parent_call(
        &mut self,
        cx: &mut BodyCx,
        name: &ast::Ident,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let (Some(Owner::Class(c)), Some(this)) = (cx.owner, cx.this_local) else {
            self.error(
                span,
                "`parent` can only be used inside a method or `construct` of a class",
            );
            return unknown(span);
        };
        let Some(p) = self.classes[c.0 as usize].parent else {
            let cn = self.classes[c.0 as usize].name.clone();
            self.error(span, format!("class `{}` has no parent class", cn));
            return unknown(span);
        };
        if name.name == "construct" {
            self.error(span, "`parent.construct(…)` can only be the first statement of `construct` (section 9.3)");
            return unknown(span);
        }
        let pn = self.classes[p.0 as usize].name.clone();
        let Some(m) = self.class_info[p.0 as usize]
            .methods
            .get(&name.name)
            .cloned()
            .filter(|m| !m.is_static)
        else {
            self.error(
                name.span,
                format!("class `{}` has no method `{}`", pn, name.name),
            );
            return unknown(span);
        };
        if m.is_abstract {
            self.error(
                name.span,
                format!(
                    "method `{}` is abstract in class `{}`, so it has no code to call",
                    name.name, pn
                ),
            );
            return unknown(span);
        }
        if let Owner::Class(d) = m.owner {
            self.check_visible(cx, d, m.vis, &format!("method `{}`", name.name), name.span);
        }
        let what = format!("`parent.{}`", name.name);
        cx.used.insert(this);
        let this_ty = cx.locals[this.0 as usize].ty;
        let this_e = mk(ExprKind::Local(this), this_ty, span);
        if self.generic_method.contains_key(&(m.fn_id.0 as usize)) || !type_args.is_empty() {
            return self.generic_or_not(cx, m.fn_id, Some(this_e), type_args, args, &what, span);
        }
        let ret = self.sigs[m.fn_id.0 as usize].ret;
        let xs = self.bind_sig(cx, m.fn_id, &what, args, span);
        let mut all = vec![mk(ExprKind::Local(this), this_ty, span)];
        all.extend(xs);
        mk(ExprKind::Call(m.fn_id, all), ret, span)
    }

    /// The method that turns a class or record value into text, if it has
    /// a public `fn to_string(): string` (section 3.2).
    fn to_string_method(&self, t: TyId) -> Option<(MethodInfo, Option<ClassId>)> {
        let (m, c) = match *self.types.get(t) {
            Ty::Class(c) => (
                self.class_info[c.0 as usize]
                    .methods
                    .get("to_string")
                    .cloned()?,
                Some(c),
            ),
            Ty::Record(r) => (
                self.record_methods[r.0 as usize]
                    .get("to_string")
                    .cloned()?,
                None,
            ),
            _ => return None,
        };
        let sig = &self.sigs[m.fn_id.0 as usize];
        (!m.is_static
            && m.vis == Vis::Public
            && sig.ret == Types::STRING
            && sig.params.iter().all(|p| p.default.is_some()))
        .then_some((m, c))
    }

    /// A class or record value with `to_string()` as its text; anything
    /// else unchanged.
    pub(crate) fn as_text(&mut self, x: hir::Expr) -> hir::Expr {
        let Some((m, c)) = self.to_string_method(x.ty) else {
            return self.ext_text(x);
        };
        let span = x.span;
        let mut args = vec![x];
        args.extend(self.sigs[m.fn_id.0 as usize].params.iter().map(|p| {
            let mut d = p.default.clone().unwrap();
            d.span = span;
            d
        }));
        match (m.slot, c) {
            (Some(slot), Some(c)) => mk(
                ExprKind::Virtual {
                    class: c,
                    slot,
                    args,
                },
                Types::STRING,
                span,
            ),
            _ => mk(ExprKind::Call(m.fn_id, args), Types::STRING, span),
        }
    }

    // ------------------------------------------------------------ places

    /// `o.name = …` where `o` is an object.
    pub(crate) fn object_field_place(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        name: &ast::Ident,
    ) -> Option<(Place, TyId)> {
        let Ty::Class(c) = *self.types.get(o.ty) else {
            let n = self.types.show(o.ty);
            self.error(
                name.span,
                format!("`{}` has no field `{}` to assign", n, name.name),
            );
            return None;
        };
        let Some(fi) = self.class_info[c.0 as usize]
            .fields
            .get(&name.name)
            .cloned()
        else {
            let _ = self.object_member(cx, o, name, name.span);
            return None;
        };
        self.check_visible(
            cx,
            fi.class,
            fi.vis,
            &format!("field `{}`", name.name),
            name.span,
        );
        if let Some(sv) = fi.set_vis {
            if !self.visible(cx, fi.class, sv) {
                let cn = self.classes[fi.class.0 as usize].name.clone();
                let msg = match sv {
                    Vis::Private => format!("field `{}` is `private(set)`, so only class `{}` can set it (section 9.2)", name.name, cn),
                    _ => format!("field `{}` is `protected(set)`, so only class `{}` and its subclasses can set it (section 9.2)", name.name, cn),
                };
                self.error(name.span, msg);
                return None;
            }
        }
        if fi.readonly {
            let on_this = matches!(o.kind, ExprKind::Local(l) if Some(l) == cx.this_local);
            if !(on_this && cx.ctor_of == Some(fi.class)) {
                self.error(name.span, format!("field `{}` is `readonly`; it can be set only by its initializer, an `init` block or `construct`", name.name));
                return None;
            }
        }
        Some((
            Place::ObjField {
                obj: Box::new(o),
                class: fi.class,
                field: fi.index,
            },
            fi.ty,
        ))
    }

    /// `c.name = …` where `c` names a class.
    pub(crate) fn static_place(
        &mut self,
        cx: &mut BodyCx,
        c: ClassId,
        name: &ast::Ident,
    ) -> Option<(Place, TyId)> {
        let Some(fi) = self.class_info[c.0 as usize]
            .statics
            .get(&name.name)
            .cloned()
        else {
            if self.class_info[c.0 as usize]
                .consts
                .contains_key(&name.name)
            {
                self.error(
                    name.span,
                    format!("`{}` is a constant and cannot be assigned", name.name),
                );
            } else {
                let _ = self.static_member(cx, c, name, name.span);
            }
            return None;
        };
        self.check_visible(cx, fi.class, fi.vis, &format!("`{}`", name.name), name.span);
        if fi.readonly && cx.static_of != Some(fi.class) {
            let by = if super::is_modvar_class(&self.classes[fi.class.0 as usize].name) {
                "only its initializer"
            } else {
                "only its initializer and `static { }` blocks"
            };
            self.error(
                name.span,
                format!("`{}` is `static readonly`; {} can set it", name.name, by),
            );
            return None;
        }
        Some((Place::Static(fi.class, fi.index), fi.ty))
    }

    /// The type an expression has, without keeping any message or fact
    /// from checking it: used to decide how to read a method call.
    pub(crate) fn peek_ty(&mut self, cx: &mut BodyCx, e: &ast::Expr) -> TyId {
        let key = (e as *const ast::Expr, e.span);
        let known = cx.flow.known();
        if let Some((k, t)) = cx.peeked.get(&key) {
            if *k == known {
                return *t;
            }
        }
        let nd = self.diags.len();
        let flow = cx.flow.clone();
        let nl = cx.locals.len();
        let scopes = cx.scopes.clone();
        // Functions made while looking (closures, uses of generic
        // functions and classes) stay: they are numbered already, and
        // unused ones cost nothing.
        let x = self.expr(cx, e, None);
        self.diags.truncate(nd);
        cx.flow = flow;
        cx.locals.truncate(nl);
        cx.scopes = scopes;
        cx.peeked.insert(key, (known, x.ty));
        x.ty
    }

    /// Whether `e` is `parent` as in `parent.method(…)`.
    pub(crate) fn is_parent(&self, cx: &BodyCx, e: &ast::Expr) -> bool {
        parent_word(e) && cx.lookup("parent").is_none() && self.global("parent").is_none()
    }

    /// Whether a name used before `.` stands for a class or record type,
    /// not a local.
    pub(crate) fn type_owner(&mut self, cx: &BodyCx, e: &ast::Expr) -> Option<Owner> {
        if let ast::ExprKind::Generic { base, type_args } = &unparen(e).kind {
            // `cache<string, int>.name`
            let ast::ExprKind::Ident(n) = &unparen(base).kind else {
                return None;
            };
            if cx.lookup(n).is_some() {
                return None;
            }
            let Some(Global::GenericClass(g)) = self.global(n) else {
                return None;
            };
            let c = self.generic_class_use(g, type_args, e.span)?;
            return Some(Owner::Class(c));
        }
        let ast::ExprKind::Ident(n) = &unparen(e).kind else {
            return None;
        };
        if cx.lookup(n).is_none() {
            if let Some(&t) = self.type_scope.get(n) {
                return match self.types.get(t) {
                    Ty::Class(c) => Some(Owner::Class(*c)),
                    Ty::Record(r) => Some(Owner::Record(*r)),
                    _ => None,
                };
            }
        }
        if cx.lookup(n).is_some() {
            return None;
        }
        match self.global(n) {
            Some(Global::Class(c)) => Some(Owner::Class(c)),
            Some(Global::Record(r)) => Some(Owner::Record(r)),
            _ => None,
        }
    }
}
