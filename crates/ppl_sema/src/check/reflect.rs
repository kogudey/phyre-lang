//! User-defined attributes (section 4.8) and `std.reflect` (section 13.3).
//!
//! Attributes are checked for every program, as constant record values.
//!
//! When a program imports `std.reflect`, the module calls `__reflect_…`
//! intrinsics. For each one the checker writes a small PPL function, as it
//! does for `std.json`, parses it as part of `std.reflect` and checks it
//! like any other function:
//!
//! - `__reflect_types()` and `__reflect_fns()` build the lists of types and
//!   functions. Every listed type, field, method and function is a *site*,
//!   numbered from 0, which is how the other intrinsics name it.
//! - `__reflect_attrs(site, type<A>)` gives the `A` attributes on a site.
//! - `__reflect_fn<I>(site)` gives a function or static method as a value of
//!   the function interface `I` when it matches, otherwise `null`.
//! - `__reflect_get(obj, site)` and `__reflect_static(site)` read a field;
//!   `__reflect_val(x)` turns a value into a `reflect.value`.
//!
//! The generated code names program types as `__tN`, functions as
//! `__fnref_N`, attribute values as `__attr_N` and static properties as
//! `__static_C_I`, and it may reach private members.

use super::classes::Vis;
use super::expr::mk;
use super::{BodyCx, Checker, FnSrc, Global, Owner, ParamSig};
use crate::hir::{self, ExprKind, FnId};
use crate::types::{ClassId, FloatTy, IntTy, Ty, TyId, Types};
use ppl_syntax::ast::{self, MemberKind, Modifier};
use ppl_syntax::span::Span;
use std::collections::HashMap;

/// What a site is.
pub(crate) enum What {
    Type,
    Field {
        owner: Owner,
        index: usize,
        is_static: bool,
    },
    /// A method, and whether it is static.
    Method(FnId, bool),
    Func(FnId),
}

pub(crate) struct Site {
    what: What,
    /// The annotation spans of its attributes, in source order.
    attrs: Vec<Span>,
}

/// The program's reflection data, worked out on first use.
pub(crate) struct Data {
    sites: Vec<Site>,
    /// The site of each listed class and record.
    type_site: HashMap<TyId, usize>,
    /// The bodies of `__reflect_types` and `__reflect_fns`.
    types_src: String,
    fns_src: String,
    /// The attribute value behind each `__attr_N`.
    attr_list: Vec<Span>,
}

/// A single-quoted PPL string: no interpolation, only `\'` and `\\`.
fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn vis_word(v: Vis) -> &'static str {
    match v {
        Vis::Public => "public",
        Vis::Protected => "protected",
        Vis::Private => "private",
    }
}

/// The `__tN` names generated code gives types.
#[derive(Default)]
struct Names(HashMap<String, TyId>);

impl Names {
    fn ty(&mut self, t: TyId) -> String {
        let n = format!("__t{}", t.0);
        self.0.insert(n.clone(), t);
        n
    }
}

impl<'a> Checker<'a> {
    // ------------------------------------------------------------ attributes

    /// Checks each user-defined attribute as a constant value of its
    /// attribute record (section 4.8).
    pub(crate) fn check_attributes(&mut self) {
        let todo = std::mem::take(&mut self.attr_todo);
        for a in todo {
            let old = self.enter_mod(a.span);
            self.check_attribute(a);
            self.cur_mod = old;
        }
    }

    fn check_attribute(&mut self, a: &ast::Annotation) {
        let name = a.name.to_string();
        let r = match self.global(&name) {
            Some(Global::Record(r)) if self.attr_records.contains(&r) => r,
            Some(Global::Record(_)) => {
                self.error(
                    a.name.span,
                    format!(
                        "`{}` is a record but not an attribute; declare it with `attribute record` (section 4.8)",
                        name
                    ),
                );
                return;
            }
            _ => {
                self.error(
                    a.name.span,
                    format!(
                        "unknown attribute `@{}`; an attribute is a record declared with `attribute record` (section 4.8)",
                        name
                    ),
                );
                return;
            }
        };
        let args = a
            .args
            .iter()
            .flatten()
            .map(|f| ast::Arg {
                name: Some(f.name.clone()),
                moved: false,
                spread: false,
                value: f.value.clone(),
                span: f.name.span.to(f.value.span),
            })
            .collect();
        let call = ast::Expr {
            kind: ast::ExprKind::Call {
                callee: Box::new(ast::Expr {
                    kind: ast::ExprKind::Ident(name),
                    span: a.name.span,
                }),
                type_args: vec![],
                args,
            },
            span: a.span,
        };
        let ty = self.types.record_ty(r);
        let x = self.const_expr(&call, ty);
        self.attr_vals.insert(a.span, (r, x));
    }

    /// The spans of the user-defined attributes among `anns`.
    fn attr_spans(&self, anns: &[ast::Annotation]) -> Vec<Span> {
        anns.iter()
            .filter(|a| self.attr_vals.contains_key(&a.span))
            .map(|a| a.span)
            .collect()
    }

    // ------------------------------------------------------------ data

    fn is_std(&self, span: Span) -> bool {
        self.modules[self.mod_of(span)].name.starts_with("std.")
    }

    /// `module.name`, or just `name` in a module without a name.
    fn qname(&self, span: Span, name: &str) -> String {
        let m = &self.modules[self.mod_of(span)].name;
        if m.is_empty() {
            name.to_string()
        } else {
            format!("{}.{}", m, name)
        }
    }

    fn iface_name(&self, i: crate::types::IfaceId) -> String {
        let k = i.0 as usize;
        match self.iface_ast.get(k) {
            Some(a) if self.iface_inst.get(k).map_or(true, |x| x.is_none()) => {
                self.qname(a.name.span, &a.name.name)
            }
            _ => self.ifaces[k].name.clone(),
        }
    }

    /// The `param_info` values of a function's parameters, as code; a
    /// variadic one shows its element type (section 13.3).
    fn params_code(&self, f: FnId) -> String {
        let sig = &self.sigs[f.0 as usize];
        let n = sig.params.len();
        let v = self.variadic.contains(&(f.0 as usize));
        let parts: Vec<String> = sig
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let last = v && i + 1 == n;
                let t = match self.types.get(p.ty) {
                    Ty::Array(e) if last => *e,
                    _ => p.ty,
                };
                format!(
                    "param_info(name: {}, type_name: {}, variadic: {})",
                    lit(&p.name),
                    lit(&self.types.show(t)),
                    last
                )
            })
            .collect();
        parts.join(", ")
    }

    fn fn_type(&mut self, f: FnId) -> TyId {
        let sig = &self.sigs[f.0 as usize];
        let ps: Vec<TyId> = sig.params.iter().map(|p| p.ty).collect();
        let ret = sig.ret;
        let v = self.variadic.contains(&(f.0 as usize));
        self.types.vfunc(ps, ret, v)
    }

    fn site(&mut self, what: What, attrs: Vec<Span>) -> usize {
        let data = self.reflect.as_mut().unwrap();
        data.sites.push(Site { what, attrs });
        data.sites.len() - 1
    }

    /// Works out the sites and the code that lists them, once.
    fn reflect_data(&mut self) {
        if self.reflect.is_some() {
            return;
        }
        self.reflect = Some(Data {
            sites: vec![],
            type_site: HashMap::new(),
            types_src: String::new(),
            fns_src: String::new(),
            attr_list: vec![],
        });
        let mut src = String::new();
        // Classes, parents first.
        let mut classes: Vec<usize> = (0..self.classes.len())
            .filter(|&c| {
                let info = &self.class_info[c];
                info.inst.is_none()
                    && info.ast.type_params.is_empty()
                    && !self.is_std(info.ast.name.span)
                    && !super::is_modvar_class(&info.ast.name.name)
            })
            .collect();
        let depth = |c: usize, cl: &[hir::Class]| {
            let mut d = 0;
            let mut k = cl[c].parent;
            while let Some(p) = k {
                d += 1;
                k = cl[p.0 as usize].parent;
                if d > cl.len() {
                    break;
                }
            }
            d
        };
        classes.sort_by_key(|&c| (depth(c, &self.classes), c));
        for c in classes {
            let ast = self.class_info[c].ast;
            let ty = self.types.class_ty(ClassId(c as u32));
            let anns = self.json_ann.get(&ast.name.span).copied().unwrap_or(&[]);
            let attrs = self.attr_spans(anns);
            let site = self.site(What::Type, attrs);
            self.reflect.as_mut().unwrap().type_site.insert(ty, site);
            let name = self.qname(ast.name.span, &ast.name.name);
            let kind = if self.classes[c].resource {
                "resource"
            } else {
                "class"
            };
            let parent = match self.classes[c].parent {
                Some(p) => {
                    let pt = self.types.class_ty(p);
                    match self.reflect.as_ref().unwrap().type_site.get(&pt) {
                        Some(s) => format!("t{}", s),
                        None => "null".into(),
                    }
                }
                None => "null".into(),
            };
            let ifaces: Vec<String> = self.class_info[c]
                .ifaces
                .clone()
                .into_iter()
                .map(|i| lit(&self.iface_name(i)))
                .collect();
            // Instance fields this class declares.
            let mut fields = vec![];
            for i in 0..self.classes[c].fields.len() {
                let f = &self.classes[c].fields[i];
                let (fname, fty, ro) = (f.name.clone(), f.ty, f.readonly);
                let vis = self.class_info[c]
                    .fields
                    .get(&fname)
                    .map_or(Vis::Public, |x| x.vis);
                let attrs = member_anns(&ast.members, &fname)
                    .map(|a| self.attr_spans(a))
                    .unwrap_or_default();
                let mut mods = vec![lit(vis_word(vis))];
                match self.class_info[c].fields.get(&fname).and_then(|x| x.set_vis) {
                    Some(Vis::Private) => mods.push(lit("private(set)")),
                    Some(_) => mods.push(lit("protected(set)")),
                    None => {}
                }
                if ro {
                    mods.push(lit("readonly"));
                }
                let s = self.site(
                    What::Field {
                        owner: Owner::Class(ClassId(c as u32)),
                        index: i,
                        is_static: false,
                    },
                    attrs,
                );
                let shown = self.types.show(fty);
                fields.push(format!(
                    "new field_info({}, {}, [{}], {}, {}, false)",
                    lit(&fname),
                    lit(&shown),
                    mods.join(", "),
                    lit(&name),
                    s
                ));
            }
            let mut statics = vec![];
            for i in 0..self.classes[c].statics.len() {
                let f = &self.classes[c].statics[i];
                let (fname, fty, ro) = (f.name.clone(), f.ty, f.readonly);
                let vis = self.class_info[c]
                    .statics
                    .get(&fname)
                    .map_or(Vis::Public, |x| x.vis);
                let attrs = member_anns(&ast.members, &fname)
                    .map(|a| self.attr_spans(a))
                    .unwrap_or_default();
                let mut mods = vec![lit(vis_word(vis)), lit("static")];
                if ro {
                    mods.push(lit("readonly"));
                }
                let s = self.site(
                    What::Field {
                        owner: Owner::Class(ClassId(c as u32)),
                        index: i,
                        is_static: true,
                    },
                    attrs,
                );
                let shown = self.types.show(fty);
                statics.push(format!(
                    "new field_info({}, {}, [{}], {}, {}, true)",
                    lit(&fname),
                    lit(&shown),
                    mods.join(", "),
                    lit(&name),
                    s
                ));
            }
            let mut methods = vec![];
            let own = self.class_info[c].own_methods.clone();
            for (mi, fid) in own {
                if self.generic_method.contains_key(&(fid.0 as usize)) {
                    continue;
                }
                let m = &ast.members[mi];
                let MemberKind::Method(d) = &m.kind else {
                    continue;
                };
                let attrs = self.attr_spans(&m.annotations);
                let is_static = m.modifiers.has(Modifier::Static);
                let mods = method_mods(&m.modifiers);
                let ft = self.fn_type(fid);
                let shown = self.types.show(ft);
                let s = self.site(What::Method(fid, is_static), attrs);
                let ps = self.params_code(fid);
                methods.push(format!(
                    "new method_info({}, {}, [{}], {}, {}, [{}])",
                    lit(&d.name.name),
                    lit(&shown),
                    mods.join(", "),
                    lit(&name),
                    s,
                    ps
                ));
            }
            src += &format!(
                "    type_info t{} = new type_info({}, type_kind.{}, {}, [{}], {}, [{}], [{}], [{}]);\n    all.push(t{});\n",
                site,
                lit(&name),
                kind,
                parent,
                ifaces.join(", "),
                site,
                fields.join(", "),
                statics.join(", "),
                methods.join(", "),
                site
            );
        }
        // Records.
        for k in 0..self.record_ast.len() {
            let r = self.record_ast[k];
            if self.is_std(r.name.span) || !r.type_params.is_empty() {
                continue;
            }
            let rid = crate::types::RecordId((k + self.record_base) as u32);
            let ty = self.types.record_ty(rid);
            let anns = self.json_ann.get(&r.name.span).copied().unwrap_or(&[]);
            let attrs = self.attr_spans(anns);
            let site = self.site(What::Type, attrs);
            self.reflect.as_mut().unwrap().type_site.insert(ty, site);
            let name = self.qname(r.name.span, &r.name.name);
            let mut fields = vec![];
            for i in 0..self.records[rid.0 as usize].fields.len() {
                let f = &self.records[rid.0 as usize].fields[i];
                let (fname, fty, ro) = (f.name.clone(), f.ty, f.readonly);
                let attrs = member_anns(&r.members, &fname)
                    .map(|a| self.attr_spans(a))
                    .unwrap_or_default();
                let mut mods = vec![lit("public")];
                if ro {
                    mods.push(lit("readonly"));
                }
                let s = self.site(
                    What::Field {
                        owner: Owner::Record(rid),
                        index: i,
                        is_static: false,
                    },
                    attrs,
                );
                let shown = self.types.show(fty);
                fields.push(format!(
                    "new field_info({}, {}, [{}], {}, {}, false)",
                    lit(&fname),
                    lit(&shown),
                    mods.join(", "),
                    lit(&name),
                    s
                ));
            }
            let mut methods = vec![];
            let src_methods: Vec<(&'a ast::Member, FnId)> = self
                .record_method_src
                .iter()
                .filter(|(o, _, _)| *o == rid)
                .map(|(_, m, f)| (*m, *f))
                .collect();
            for (m, fid) in src_methods {
                let MemberKind::Method(d) = &m.kind else {
                    continue;
                };
                let attrs = self.attr_spans(&m.annotations);
                let is_static = m.modifiers.has(Modifier::Static);
                let mods = method_mods(&m.modifiers);
                let ft = self.fn_type(fid);
                let shown = self.types.show(ft);
                let s = self.site(What::Method(fid, is_static), attrs);
                let ps = self.params_code(fid);
                methods.push(format!(
                    "new method_info({}, {}, [{}], {}, {}, [{}])",
                    lit(&d.name.name),
                    lit(&shown),
                    mods.join(", "),
                    lit(&name),
                    s,
                    ps
                ));
            }
            src += &format!(
                "    type_info t{} = new type_info({}, type_kind.record, null, [], {}, [{}], [], [{}]);\n    all.push(t{});\n",
                site,
                lit(&name),
                site,
                fields.join(", "),
                methods.join(", "),
                site
            );
        }
        // Top-level functions, in the order they were declared.
        let mut fns: Vec<FnId> = vec![];
        for m in 0..self.modules.len() {
            if self.modules[m].name.starts_with("std.") {
                continue;
            }
            for g in self.modules[m].own.values() {
                if let Global::Fn(f) = g {
                    fns.push(*f);
                }
            }
        }
        fns.sort();
        let mut fsrc = String::new();
        for f in fns {
            let FnSrc::Plain(d) = self.fn_ast[f.0 as usize] else {
                continue;
            };
            let anns = self.json_ann.get(&d.name.span).copied().unwrap_or(&[]);
            let attrs = self.attr_spans(anns);
            let name = self.qname(d.name.span, &d.name.name);
            let ft = self.fn_type(f);
            let shown = self.types.show(ft);
            let s = self.site(What::Func(f), attrs);
            let ps = self.params_code(f);
            fsrc += &format!(
                "    all.push(new fn_info({}, {}, {}, [{}]));\n",
                lit(&name),
                lit(&shown),
                s,
                ps
            );
        }
        let data = self.reflect.as_mut().unwrap();
        data.types_src = src;
        data.fns_src = fsrc;
    }

    // ------------------------------------------------------------ intrinsics

    /// The span to report a problem at: where the program used
    /// `std.reflect`, not inside it.
    fn reflect_site_span(&self, span: Span) -> Span {
        self.inst_sites
            .iter()
            .copied()
            .find(|s| !self.modules[self.mod_of(*s)].name.starts_with("std."))
            .unwrap_or(span)
    }

    fn reflect_class(&mut self, name: &str) -> TyId {
        let Some(m) = self.modules.iter().position(|m| m.name == "std.reflect") else {
            return Types::UNKNOWN;
        };
        match self.modules[m].own.get(name).copied() {
            Some(Global::Class(c)) => self.types.class_ty(c),
            _ => Types::UNKNOWN,
        }
    }

    fn reflect_value_ty(&mut self) -> TyId {
        let Some(m) = self.modules.iter().position(|m| m.name == "std.reflect") else {
            return Types::UNKNOWN;
        };
        match self.modules[m].own.get("value").copied() {
            Some(Global::Alias(a)) => self.resolve_alias(a, Span::default()),
            _ => Types::UNKNOWN,
        }
    }

    /// The type a `type<T>` argument names.
    fn type_arg(&mut self, cx: &mut BodyCx, a: &ast::Arg) -> TyId {
        let x = self.expr(cx, &a.value, None);
        match self.types.get(x.ty) {
            Ty::TypeOf(t) => *t,
            Ty::Unknown => Types::UNKNOWN,
            _ => {
                let s = self.types.show(x.ty);
                self.error(
                    a.span,
                    format!("expected a type, such as `user`, found `{}`", s),
                );
                Types::UNKNOWN
            }
        }
    }

    pub(crate) fn reflect_intrinsic(
        &mut self,
        cx: &mut BodyCx,
        name: &str,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        self.reflect_data();
        let bad = |s: &mut Self| {
            s.error(span, format!("wrong use of `{}`", name));
            mk(ExprKind::Bool(false), Types::UNKNOWN, span)
        };
        let site_span = self.reflect_site_span(span);
        match name {
            "__reflect_types" | "__reflect_fns" => {
                let types = name == "__reflect_types";
                let elem = self.reflect_class(if types { "type_info" } else { "fn_info" });
                let ret = self.types.array(elem);
                let data = self.reflect.as_ref().unwrap();
                let body = if types {
                    data.types_src.clone()
                } else {
                    data.fns_src.clone()
                };
                let elem_name = if types { "type_info" } else { "fn_info" };
                let src = format!(
                    "fn {}_fn(): array<{}> {{\n    array<{}> all = [];\n{}    return all;\n}}\n",
                    name, elem_name, elem_name, body
                );
                match self.reflect_gen(
                    (name.into(), Types::VOID),
                    src,
                    Names::default(),
                    vec![],
                    ret,
                    name.into(),
                    site_span,
                ) {
                    Some(f) => mk(ExprKind::Call(f, vec![]), ret, span),
                    None => mk(ExprKind::Bool(false), Types::UNKNOWN, span),
                }
            }
            "__reflect_site" => {
                let [a] = args else { return bad(self) };
                let t = self.type_arg(cx, a);
                if t == Types::UNKNOWN {
                    return mk(ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                match self.reflect.as_ref().unwrap().type_site.get(&t) {
                    Some(&s) => mk(ExprKind::Int(s as i128), Types::INT, span),
                    None => {
                        let shown = self.types.show(t);
                        self.error(
                            site_span,
                            format!(
                                "reflection lists the program's own classes, resources and records, not `{}` (section 13.3)",
                                shown
                            ),
                        );
                        mk(ExprKind::Bool(false), Types::UNKNOWN, span)
                    }
                }
            }
            "__reflect_iface" => {
                let [a] = args else { return bad(self) };
                let t = self.type_arg(cx, a);
                match self.types.get(t).clone() {
                    Ty::Iface(i) => {
                        let n = self.iface_name(i);
                        mk(ExprKind::Str(n), Types::STRING, span)
                    }
                    Ty::Unknown => mk(ExprKind::Bool(false), Types::UNKNOWN, span),
                    _ => {
                        let shown = self.types.show(t);
                        self.error(
                            site_span,
                            format!(
                                "`implementors` takes an interface, not `{}` (section 13.3)",
                                shown
                            ),
                        );
                        mk(ExprKind::Bool(false), Types::UNKNOWN, span)
                    }
                }
            }
            "__reflect_attrs" => {
                let [s, a] = args else { return bad(self) };
                let sx = self.expr(cx, &s.value, Some(Types::INT));
                let sx = self.coerce(sx, Types::INT);
                let t = self.type_arg(cx, a);
                if t == Types::UNKNOWN {
                    return mk(ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                let ok =
                    matches!(self.types.get(t), Ty::Record(r) if self.attr_records.contains(r));
                if !ok {
                    let shown = self.types.show(t);
                    self.error(
                        site_span,
                        format!(
                            "`{}` is not an attribute record; declare it with `attribute record` (section 4.8)",
                            shown
                        ),
                    );
                    return mk(ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                let ret = self.types.array(t);
                let mut names = Names::default();
                let me = names.ty(t);
                let mut body = String::new();
                let n_sites = self.reflect.as_ref().unwrap().sites.len();
                for site in 0..n_sites {
                    let spans = self.reflect.as_ref().unwrap().sites[site].attrs.clone();
                    let mut items = vec![];
                    for sp in spans {
                        let Some((r, _)) = self.attr_vals.get(&sp) else {
                            continue;
                        };
                        let r = *r;
                        if !matches!(self.types.get(t), Ty::Record(x) if *x == r) {
                            continue;
                        }
                        let data = self.reflect.as_mut().unwrap();
                        let k = match data.attr_list.iter().position(|x| *x == sp) {
                            Some(k) => k,
                            None => {
                                data.attr_list.push(sp);
                                data.attr_list.len() - 1
                            }
                        };
                        items.push(format!("__attr_{}", k));
                    }
                    if !items.is_empty() {
                        body += &format!(
                            "    if (site == {}) {{\n        return [{}];\n    }}\n",
                            site,
                            items.join(", ")
                        );
                    }
                }
                let src = format!(
                    "fn __reflect_attrs_fn(int site): array<{}> {{\n{}    return [];\n}}\n",
                    me, body
                );
                match self.reflect_gen(
                    ("attrs".into(), t),
                    src,
                    names,
                    vec![("site", Types::INT)],
                    ret,
                    format!("__reflect_attrs<{}>", self.types.show(t)),
                    site_span,
                ) {
                    Some(f) => mk(ExprKind::Call(f, vec![sx]), ret, span),
                    None => mk(ExprKind::Bool(false), Types::UNKNOWN, span),
                }
            }
            "__reflect_fn" => {
                let ([ta], [s]) = (type_args, args) else {
                    return bad(self);
                };
                let t = self.resolve_ty(ta);
                let sx = self.expr(cx, &s.value, Some(Types::INT));
                let sx = self.coerce(sx, Types::INT);
                if t == Types::UNKNOWN {
                    return mk(ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                if !matches!(self.types.get(t), Ty::Func(..)) {
                    let shown = self.types.show(t);
                    self.error(
                        site_span,
                        format!(
                            "`function<I>()` takes a function interface, such as `interface handler(int id): string;`, not `{}` (section 13.3)",
                            shown
                        ),
                    );
                    return mk(ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                let ret = self.types.union(&[t, Types::NULL]);
                let mut names = Names::default();
                let me = names.ty(t);
                let mut body = String::new();
                let n_sites = self.reflect.as_ref().unwrap().sites.len();
                for site in 0..n_sites {
                    let f = match self.reflect.as_ref().unwrap().sites[site].what {
                        What::Func(f) | What::Method(f, true) => f,
                        _ => continue,
                    };
                    let ft = self.fn_type(f);
                    if self.types.assignable(ft, t) {
                        body += &format!(
                            "    if (site == {}) {{\n        return __fnref_{};\n    }}\n",
                            site, f.0
                        );
                    }
                }
                let src = format!(
                    "fn __reflect_fn_fn(int site): ?{} {{\n{}    return null;\n}}\n",
                    me, body
                );
                match self.reflect_gen(
                    ("fn".into(), t),
                    src,
                    names,
                    vec![("site", Types::INT)],
                    ret,
                    format!("__reflect_fn<{}>", self.types.show(t)),
                    site_span,
                ) {
                    Some(f) => mk(ExprKind::Call(f, vec![sx]), ret, span),
                    None => mk(ExprKind::Bool(false), Types::UNKNOWN, span),
                }
            }
            "__reflect_get" => {
                let [o, s] = args else { return bad(self) };
                let ox = self.expr(cx, &o.value, None);
                let sx = self.expr(cx, &s.value, Some(Types::INT));
                let sx = self.coerce(sx, Types::INT);
                let t = ox.ty;
                if t == Types::UNKNOWN {
                    return mk(ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                let ret = self.reflect_value_ty();
                let mut names = Names::default();
                let me = names.ty(t);
                let shown = self.types.show(t);
                let mut body = String::new();
                let ty = self.types.get(t).clone();
                if !matches!(ty, Ty::Record(_) | Ty::Class(_) | Ty::Iface(_)) {
                    self.error(
                        site_span,
                        format!(
                            "`get` reads a field of an object or a record, not of `{}` (section 13.3)",
                            shown
                        ),
                    );
                    return mk(ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                let n_sites = self.reflect.as_ref().unwrap().sites.len();
                for site in 0..n_sites {
                    let (owner, index) = match self.reflect.as_ref().unwrap().sites[site].what {
                        What::Field {
                            owner,
                            index,
                            is_static: false,
                            ..
                        } => (owner, index),
                        _ => continue,
                    };
                    match (owner, &ty) {
                        (Owner::Record(r), Ty::Record(r2)) if r == *r2 => {
                            let f = self.records[r.0 as usize].fields[index].name.clone();
                            body += &format!(
                                "    if (site == {}) {{\n        return __reflect_val(obj.{});\n    }}\n",
                                site, f
                            );
                        }
                        (Owner::Class(d), Ty::Class(c)) => {
                            let f = self.classes[d.0 as usize].fields[index].name.clone();
                            if self.types.is_subclass(*c, d) {
                                body += &format!(
                                    "    if (site == {}) {{\n        return __reflect_val(obj.{});\n    }}\n",
                                    site, f
                                );
                            } else if self.types.is_subclass(d, *c) {
                                let dt = self.types.class_ty(d);
                                let dn = names.ty(dt);
                                body += &format!(
                                    "    if (site == {} && obj is {}) {{\n        return __reflect_val(obj.{});\n    }}\n",
                                    site, dn, f
                                );
                            }
                        }
                        (Owner::Class(d), Ty::Iface(i)) => {
                            if self.class_info[d.0 as usize].ifaces.contains(i) {
                                let f = self.classes[d.0 as usize].fields[index].name.clone();
                                // Every subclass of `d` that is listed.
                                let dt = self.types.class_ty(d);
                                let dn = names.ty(dt);
                                body += &format!(
                                    "    if (site == {} && obj is {}) {{\n        return __reflect_val(obj.{});\n    }}\n",
                                    site, dn, f
                                );
                            }
                        }
                        _ => {}
                    }
                }
                let src = format!(
                    "fn __reflect_get_fn({} obj, int site): value {{\n{}    panic({});\n}}\n",
                    me,
                    body,
                    lit(&format!(
                        "this field is not part of the `{}` given to get()",
                        shown
                    ))
                );
                match self.reflect_gen(
                    ("get".into(), t),
                    src,
                    names,
                    vec![("obj", t), ("site", Types::INT)],
                    ret,
                    format!("__reflect_get<{}>", shown),
                    site_span,
                ) {
                    Some(f) => mk(ExprKind::Call(f, vec![ox, sx]), ret, span),
                    None => mk(ExprKind::Bool(false), Types::UNKNOWN, span),
                }
            }
            "__reflect_static" => {
                let [s] = args else { return bad(self) };
                let sx = self.expr(cx, &s.value, Some(Types::INT));
                let sx = self.coerce(sx, Types::INT);
                let ret = self.reflect_value_ty();
                let mut body = String::new();
                let n_sites = self.reflect.as_ref().unwrap().sites.len();
                for site in 0..n_sites {
                    if let What::Field {
                        owner: Owner::Class(c),
                        index,
                        is_static: true,
                        ..
                    } = self.reflect.as_ref().unwrap().sites[site].what
                    {
                        body += &format!(
                            "    if (site == {}) {{\n        return __reflect_val(__static_{}_{});\n    }}\n",
                            site, c.0, index
                        );
                    }
                }
                let src = format!(
                    "fn __reflect_static_fn(int site): value {{\n{}    panic('not a static property');\n}}\n",
                    body
                );
                match self.reflect_gen(
                    ("static".into(), Types::VOID),
                    src,
                    Names::default(),
                    vec![("site", Types::INT)],
                    ret,
                    "__reflect_static".into(),
                    site_span,
                ) {
                    Some(f) => mk(ExprKind::Call(f, vec![sx]), ret, span),
                    None => mk(ExprKind::Bool(false), Types::UNKNOWN, span),
                }
            }
            "__reflect_val" => {
                let [a] = args else { return bad(self) };
                let x = self.expr(cx, &a.value, None);
                let t = x.ty;
                if t == Types::UNKNOWN {
                    return mk(ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                let ret = self.reflect_value_ty();
                let mut names = Names::default();
                let me = names.ty(t);
                let shown = self.types.show(t);
                let body = self.reflect_val_body(t, &mut names);
                let src = format!("fn __reflect_val_fn({} x): value {{\n{}}}\n", me, body);
                match self.reflect_gen(
                    ("val".into(), t),
                    src,
                    names,
                    vec![("x", t)],
                    ret,
                    format!("__reflect_val<{}>", shown),
                    site_span,
                ) {
                    Some(f) => mk(ExprKind::Call(f, vec![x]), ret, span),
                    None => mk(ExprKind::Bool(false), Types::UNKNOWN, span),
                }
            }
            _ => bad(self),
        }
    }

    fn reflect_val_body(&mut self, t: TyId, names: &mut Names) -> String {
        match self.types.get(t).clone() {
            Ty::Bool | Ty::String | Ty::Int(IntTy::I64) | Ty::Float(FloatTy::F64) => {
                "    return x;\n".into()
            }
            Ty::Int(IntTy::U64) => "    if (x > uint64(9223372036854775807)) {\n        return other(type_name: 'uint64');\n    }\n    return int(x);\n".into(),
            Ty::Int(_) => "    return int(x);\n".into(),
            Ty::Float(_) => "    return float(x);\n".into(),
            Ty::Null | Ty::Undefined => "    return null;\n".into(),
            Ty::Enum(e) => {
                let me = names.ty(t);
                let cases: Vec<String> = self.enums[e.0 as usize]
                    .cases
                    .iter()
                    .map(|c| c.name.clone())
                    .collect();
                let mut s = String::new();
                for c in &cases {
                    s += &format!(
                        "    if (x == {}.{}) {{\n        return {};\n    }}\n",
                        me,
                        c,
                        lit(c)
                    );
                }
                s + "    return '';\n"
            }
            Ty::Union(ms) => {
                let mut s = String::new();
                for m in ms {
                    let cond = match self.types.get(m) {
                        Ty::Null => "null".to_string(),
                        Ty::Undefined => "undefined".to_string(),
                        _ => names.ty(m),
                    };
                    s += &format!(
                        "    if (x is {}) {{\n        return __reflect_val(x);\n    }}\n",
                        cond
                    );
                }
                s + "    panic('a value of no member type');\n"
            }
            _ => {
                let shown = self.types.show(t);
                format!("    return other(type_name: {});\n", lit(&shown))
            }
        }
    }

    /// The names generated `std.reflect` code uses for functions, attribute
    /// values and static properties.
    pub(crate) fn reflect_name(&mut self, name: &str, span: Span) -> Option<hir::Expr> {
        if let Some(n) = name.strip_prefix("__fnref_") {
            let f: usize = n.parse().ok()?;
            return Some(self.fn_ref(FnId(f as u32), span));
        }
        if let Some(n) = name.strip_prefix("__attr_") {
            let k: usize = n.parse().ok()?;
            let sp = *self.reflect.as_ref()?.attr_list.get(k)?;
            let (_, e) = self.attr_vals.get(&sp)?;
            return Some(hir::Expr { span, ..e.clone() });
        }
        if let Some(n) = name.strip_prefix("__static_") {
            let (c, i) = n.split_once('_')?;
            let (c, i): (usize, usize) = (c.parse().ok()?, i.parse().ok()?);
            let ty = self.classes.get(c)?.statics.get(i)?.ty;
            return Some(mk(ExprKind::Static(ClassId(c as u32), i), ty, span));
        }
        None
    }

    /// Parses and checks one generated function, once per key.
    #[allow(clippy::too_many_arguments)]
    fn reflect_gen(
        &mut self,
        key: (String, TyId),
        src: String,
        names: Names,
        params: Vec<(&str, TyId)>,
        ret: TyId,
        label: String,
        site: Span,
    ) -> Option<FnId> {
        if let Some(&f) = self.reflect_cache.get(&key) {
            return Some(f);
        }
        let m = self.modules.iter().position(|m| m.name == "std.reflect")?;
        let file = *self.file_mod.iter().find(|(_, &v)| v == m)?.0;
        let parsed = ppl_syntax::parse_file(file, &src, Default::default());
        if let Some(d) = parsed.diagnostics.first() {
            let msg = d.message.clone();
            self.error(
                site,
                format!("internal error in the reflection code: {}\n{}", msg, src),
            );
            return None;
        }
        let parsed: &'a ast::File = Box::leak(Box::new(parsed.file));
        let decl = match &parsed.items[0].kind {
            ast::ItemKind::Fn(f) => f,
            _ => return None,
        };
        for (n, &ty) in &names.0 {
            let gl = match self.types.get(ty) {
                Ty::Record(r) => Some(Global::Record(*r)),
                Ty::Enum(e) => Some(Global::Enum(*e)),
                Ty::Class(c) => Some(Global::Class(*c)),
                _ => None,
            };
            if let Some(gl) = gl {
                self.json_globals.insert(n.clone(), gl);
            }
        }
        let id = self.add_fn(FnSrc::Done, label.clone());
        let i = id.0 as usize;
        self.sigs[i].params = params
            .iter()
            .map(|(n, ty)| ParamSig {
                name: (*n).into(),
                ty: *ty,
                default: None,
                moved: false,
            })
            .collect();
        self.sigs[i].ret = ret;
        self.bodies[i] = Some(hir::Function {
            name: label.clone(),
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
        self.reflect_cache.insert(key, id);
        let saved_diags = std::mem::take(&mut self.diags);
        let saved_scope = std::mem::replace(&mut self.type_scope, names.0.clone());
        let saved_mod = self.cur_mod;
        let saved_priv = std::mem::replace(&mut self.privileged, true);
        self.cur_mod = m;
        let f = self.check_fn_decl(decl, None, i);
        self.cur_mod = saved_mod;
        self.privileged = saved_priv;
        self.type_scope = saved_scope;
        let new = std::mem::replace(&mut self.diags, saved_diags);
        for d in new {
            if d.span == site {
                self.diags.push(d);
            } else if d.severity == ppl_syntax::diag::Severity::Error {
                self.error(
                    site,
                    format!(
                        "internal error in the reflection code for `{}`: {}\n{}",
                        label, d.message, src
                    ),
                );
            }
        }
        self.bodies[i] = Some(f);
        Some(id)
    }
}

/// The annotations of the field `name` among a type's members.
fn member_anns<'b>(members: &'b [ast::Member], name: &str) -> Option<&'b [ast::Annotation]> {
    members.iter().find_map(|m| match &m.kind {
        MemberKind::Field { name: n, .. } if n.name == name => Some(&m.annotations[..]),
        _ => None,
    })
}

fn method_mods(m: &ast::Modifiers) -> Vec<String> {
    let mut out = vec![];
    let vis = if m.has(Modifier::Private) {
        "private"
    } else if m.has(Modifier::Protected) {
        "protected"
    } else {
        "public"
    };
    out.push(lit(vis));
    for (x, w) in [
        (Modifier::Static, "static"),
        (Modifier::Abstract, "abstract"),
        (Modifier::Final, "final"),
    ] {
        if m.has(x) {
            out.push(lit(w));
        }
    }
    out
}
