//! `pplc decls`: the checker's first two passes, printed in a plain form.
//!
//! The self-hosted checker prints the same text, so the two can be
//! compared line by line. It shows every type the passes made, in the
//! order they were made, and what each module, record, enum, constant,
//! function, class, interface and generic stands for. Diagnostics are
//! printed by the caller.

use super::classes::{MethodInfo, Vis};
use super::generics::Bound;
use super::{check_modules_with, in_order, AliasSrc, Checker, FnSrc, Global, Module, Owner, ParamSig};
use crate::hir::ConstValue;
use crate::types::TyId;
use ppl_syntax::ast::ItemKind;
use ppl_syntax::diag::{Diagnostic, Severity};
use ppl_syntax::span::SourceMap;
use std::collections::HashMap;
use std::fmt::Write;

/// Runs passes 1 and 2 on the program and prints what they found.
pub fn decls<'a>(
    mods: &[Module<'a>],
    start: usize,
    map: &'a SourceMap,
) -> (String, Vec<Diagnostic>) {
    check_modules_with(mods, Some(start), map, |c, mods| {
        c.lockresult = c.builtin_lockresult();
        c.resolve_imports(mods);
        c.resolve_declarations();
        for (i, m) in mods.iter().enumerate() {
            if i == start {
                continue;
            }
            for it in &m.file.items {
                if let ItemKind::Stmt(_) = it.kind {
                    c.error(
                        it.span,
                        "only the start file may contain top-level statements; this file holds declarations only (section 15.3)",
                    );
                    break;
                }
            }
        }
        let out = c.dump();
        let mut diags = std::mem::take(&mut c.diags);
        diags.append(&mut c.kept_diags);
        in_order(&mut diags, map);
        (out, diags)
    })
}

/// Runs passes 1, 2 and 3 on the program and prints what pass 3 found:
/// the type of each checked expression and local, what each local name
/// refers to, and the value of each constant.
pub fn bodies<'a>(
    mods: &[Module<'a>],
    start: usize,
    map: &'a SourceMap,
) -> (String, Vec<Diagnostic>) {
    check_modules_with(mods, Some(start), map, |c, mods| {
        check_all(c, mods, start);
        let mut w = String::new();
        let name = |c: &Checker, f: ppl_syntax::span::FileId| -> String {
            let mut s = String::new();
            quote_into(&mut s, &c.map.get(f).name);
            s
        };
        let mut tys: Vec<_> = c.index.types.iter().map(|(s, t)| (*s, *t)).collect();
        tys.sort_by_key(|(s, _)| (s.file.0, s.lo, s.hi));
        for (s, t) in tys {
            let _ = writeln!(
                w,
                "type {} {} {} {}",
                name(c, s.file),
                s.lo,
                s.hi,
                c.types.show(t)
            );
        }
        let mut locals: Vec<_> = c.local_tys.iter().map(|(s, t)| (*s, *t)).collect();
        locals.sort_by_key(|(s, _)| (s.file.0, s.lo, s.hi));
        for (s, t) in locals {
            let _ = writeln!(
                w,
                "local {} {} {} {}",
                name(c, s.file),
                s.lo,
                s.hi,
                c.types.show(t)
            );
        }
        let mut refs = c.index.refs.clone();
        refs.sort_by_key(|(u, d)| (u.file.0, u.lo, u.hi, d.file.0, d.lo, d.hi));
        refs.dedup();
        for (u, d) in refs {
            let _ = writeln!(
                w,
                "ref {} {} {} -> {} {}",
                name(c, u.file),
                u.lo,
                u.hi,
                d.lo,
                d.hi
            );
        }
        for (i, k) in c.consts.iter().enumerate() {
            let v = c
                .fold(&k.value)
                .map(|v| value(&v))
                .unwrap_or_else(|| "-".into());
            let _ = writeln!(w, "constval {} {}", i, v);
        }
        for (i, e) in c.enums.iter().enumerate() {
            for x in &e.cases {
                let v = x.value.as_ref().map(value).unwrap_or_else(|| "-".into());
                let _ = writeln!(w, "caseval {} {} {}", i, x.name, v);
            }
        }
        let mut diags = std::mem::take(&mut c.diags);
        diags.append(&mut c.kept_diags);
        // The C back end names types by their numbers, so these count too.
        if !diags.iter().any(|d| d.severity == Severity::Error) {
            for i in 0..c.types.len() {
                let _ = writeln!(w, "typeid {} {}", i, c.types.show(TyId(i as u32)));
            }
        }
        in_order(&mut diags, map);
        (w, diags)
    })
}

/// The checker's three passes, without the checks over the whole program.
fn check_all<'a>(c: &mut Checker<'a>, mods: &[Module<'a>], start: usize) {
    c.lockresult = c.builtin_lockresult();
    c.resolve_imports(mods);
    c.resolve_declarations();
    for (i, m) in mods.iter().enumerate() {
        if i == start {
            continue;
        }
        for it in &m.file.items {
            if let ItemKind::Stmt(_) = it.kind {
                c.error(
                    it.span,
                    "only the start file may contain top-level statements; this file holds declarations only (section 15.3)",
                );
                break;
            }
        }
    }
    let _ = c.check_bodies(Some(mods[start].file));
}

/// What `pplc names` prints: the index for editors, every declaration,
/// every link from a name to one and every pair of methods with one name.
pub fn names<'a>(
    mods: &[Module<'a>],
    start: usize,
    map: &'a SourceMap,
) -> (String, Vec<Diagnostic>) {
    check_modules_with(mods, Some(start), map, |c, mods| {
        check_all(c, mods, start);
        c.build_index(mods);
        let mut w = String::new();
        let place = |s: ppl_syntax::span::Span| format!("{}:{}-{}", s.file.0, s.lo, s.hi);
        let quoted = |s: &str| {
            let mut out = String::new();
            quote_into(&mut out, s);
            out
        };
        for d in &c.index.defs {
            let ty = match d.ty {
                Some(t) => quoted(&c.types.show(t)),
                None => "-".into(),
            };
            let _ = writeln!(
                w,
                "def {:?} {} {} head {} full {} {} {} {}",
                d.kind,
                quoted(&d.name),
                place(d.span),
                place(d.head),
                place(d.full),
                ty,
                quoted(d.container.as_deref().unwrap_or("")),
                quoted(d.doc.as_deref().unwrap_or(""))
            );
        }
        for (u, d) in &c.index.refs {
            let _ = writeln!(w, "ref {} -> {}", place(*u), place(*d));
        }
        for (a, b) in &c.index.same_name {
            let _ = writeln!(w, "same {} {}", place(*a), place(*b));
        }
        let mut diags = std::mem::take(&mut c.diags);
        diags.append(&mut c.kept_diags);
        in_order(&mut diags, map);
        (w, diags)
    })
}

/// Text in double quotes, as `pplc tokens` writes it.
pub(crate) fn quote_into(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn global(g: &Global) -> String {
    match g {
        Global::Fn(f) => format!("fn {}", f.0),
        Global::Record(r) => format!("record {}", r.0),
        Global::Enum(e) => format!("enum {}", e.0),
        Global::Const(k) => format!("const {}", k.0),
        Global::Alias(a) => format!("alias {}", a),
        Global::Class(c) => format!("class {}", c.0),
        Global::Iface(i) => format!("iface {}", i.0),
        Global::Generic(g) => format!("generic {}", g),
        Global::GenericClass(g) => format!("generic_class {}", g),
        Global::GenericIface(g) => format!("generic_iface {}", g),
        Global::ModVar(v) => format!("modvar {}", v),
    }
}

fn sorted<V>(m: &HashMap<String, V>) -> Vec<(&String, &V)> {
    let mut v: Vec<(&String, &V)> = m.iter().collect();
    v.sort_by(|a, b| a.0.cmp(b.0));
    v
}

fn vis(v: Vis) -> &'static str {
    match v {
        Vis::Public => "public",
        Vis::Protected => "protected",
        Vis::Private => "private",
    }
}

fn owner(o: Owner) -> String {
    match o {
        Owner::Class(c) => format!("class {}", c.0),
        Owner::Record(r) => format!("record {}", r.0),
    }
}

fn opt(o: Option<u32>) -> String {
    o.map(|x| x.to_string()).unwrap_or_else(|| "-".into())
}

fn value(v: &ConstValue) -> String {
    match v {
        ConstValue::Int(i) => format!("int {}", i),
        ConstValue::Float(f) => format!("float {:?}", f),
        ConstValue::Bool(b) => format!("bool {}", b),
        ConstValue::Str(s) => {
            let mut out = String::from("string ");
            quote_into(&mut out, s);
            out
        }
    }
}

impl Checker<'_> {
    fn ty(&self, t: TyId) -> String {
        format!("{} {}", t.0, self.types.show(t))
    }

    fn method(&self, name: &str, m: &MethodInfo) -> String {
        let mut s = format!(
            "{} fn {} {} slot {} {}",
            name,
            m.fn_id.0,
            owner(m.owner),
            m.slot.map(|x| x.to_string()).unwrap_or_else(|| "-".into()),
            vis(m.vis)
        );
        for (on, w) in [
            (m.is_static, " static"),
            (m.is_abstract, " abstract"),
            (m.is_final, " final"),
        ] {
            if on {
                s.push_str(w);
            }
        }
        s
    }

    fn params(&self, ps: &[ParamSig]) -> String {
        let v: Vec<String> = ps
            .iter()
            .map(|p| {
                format!(
                    "{}{}: {}",
                    if p.moved { "move " } else { "" },
                    p.name,
                    self.ty(p.ty)
                )
            })
            .collect();
        v.join(", ")
    }

    fn bound_text(&self, b: &Option<Bound>) -> String {
        match b {
            None => "-".into(),
            Some(Bound::Comparable) => "comparable".into(),
            Some(Bound::Ty(t)) => self.ty(*t),
        }
    }

    pub(crate) fn dump(&self) -> String {
        let mut o = String::new();
        let w = &mut o;
        let _ = writeln!(w, "types {}", self.types.len());
        for i in 0..self.types.len() {
            let _ = writeln!(w, "  {}", self.ty(TyId(i as u32)));
        }
        for m in &self.modules {
            let _ = writeln!(
                w,
                "module {}{}",
                m.name,
                if m.unsafe_mod { " unsafe" } else { "" }
            );
            for (n, g) in sorted(&m.own) {
                let _ = writeln!(w, "  own {} = {}", n, global(g));
            }
            for (n, g) in sorted(&m.imported) {
                let _ = writeln!(w, "  imported {} = {}", n, global(g));
            }
            for (n, t) in sorted(&m.aliases) {
                let _ = writeln!(w, "  alias {} = {}", n, self.modules[*t].name);
            }
            let mut public: Vec<&String> = m.public.iter().collect();
            public.sort();
            for n in public {
                let _ = writeln!(w, "  public {}", n);
            }
            let mut imports: Vec<&String> =
                m.imports.iter().map(|&i| &self.modules[i].name).collect();
            imports.sort();
            for n in imports {
                let _ = writeln!(w, "  imports {}", n);
            }
            if let Some(t) = &m.std_test {
                let _ = writeln!(w, "  std_test {}", t);
            }
        }
        let mut builtins: Vec<(&String, &Global)> = self.builtins.iter().collect();
        builtins.sort_by(|a, b| a.0.cmp(b.0));
        for (n, g) in builtins {
            let _ = writeln!(w, "builtin {} = {}", n, global(g));
        }
        for (i, r) in self.records.iter().enumerate() {
            let _ = writeln!(
                w,
                "record {} {}{} compare {}",
                i,
                r.name,
                if r.is_error { " error" } else { "" },
                opt(r.compare.map(|f| f.0))
            );
            for f in &r.fields {
                let _ = writeln!(
                    w,
                    "  field {}: {}{}",
                    f.name,
                    self.ty(f.ty),
                    if f.readonly { " readonly" } else { "" }
                );
            }
            for (n, m) in sorted(&self.record_methods[i]) {
                let _ = writeln!(w, "  method {}", self.method(n, m));
            }
        }
        for (i, e) in self.enums.iter().enumerate() {
            let _ = writeln!(
                w,
                "enum {} {} backing {}",
                i,
                e.name,
                e.backing.map(|t| self.ty(t)).unwrap_or_else(|| "-".into())
            );
            for c in &e.cases {
                let _ = writeln!(w, "  case {}", c.name);
            }
        }
        for (i, k) in self.consts.iter().enumerate() {
            let _ = writeln!(w, "const {} {}: {}", i, k.name, self.ty(k.ty));
        }
        for (i, a) in self.aliases.iter().enumerate() {
            let kind = match a.ast {
                AliasSrc::Alias(_) => "alias",
                AliasSrc::FnIface(_) => "fn_iface",
            };
            let _ = writeln!(
                w,
                "{} {} {} = {}",
                kind,
                i,
                a.ast.name().name,
                a.ty.map(|t| self.ty(t)).unwrap_or_else(|| "-".into())
            );
        }
        for (i, s) in self.sigs.iter().enumerate() {
            let src = match self.fn_ast[i] {
                FnSrc::Plain(_) => "plain".to_string(),
                FnSrc::Method {
                    owner: o,
                    is_static,
                    ..
                } => format!(
                    "method {}{}",
                    owner(o),
                    if is_static { " static" } else { "" }
                ),
                FnSrc::Ctor(c) => format!("ctor class {}", c.0),
                FnSrc::StaticInit(c) => format!("static_init class {}", c.0),
                FnSrc::Destruct(c) => format!("destruct class {}", c.0),
                FnSrc::Test(_) => "test".into(),
                FnSrc::Ext { ext, .. } => format!("ext {}", ext),
                FnSrc::Done => "done".into(),
            };
            let mut extra = String::new();
            if let Some(g) = self.generic_method.get(&i) {
                let _ = write!(extra, " generic {}", g);
            }
            if self.variadic.contains(&i) {
                extra.push_str(" variadic");
            }
            if let Some(c) = self.extern_c.get(&i) {
                let _ = write!(extra, " extern {}", c);
            }
            let _ = writeln!(
                w,
                "fn {} {} ({}): {} {}{}",
                i,
                s.name,
                self.params(&s.params),
                self.ty(s.ret),
                src,
                extra
            );
        }
        for (i, c) in self.classes.iter().enumerate() {
            let info = &self.class_info[i];
            let _ = writeln!(
                w,
                "class {} {} parent {} ctor {} destruct {} state {}{}{}",
                i,
                c.name,
                opt(c.parent.map(|p| p.0)),
                c.ctor.0,
                opt(c.destruct.map(|f| f.0)),
                info.state,
                if c.is_abstract { " abstract" } else { "" },
                if c.resource { " resource" } else { "" }
            );
            let ifs: Vec<String> = info.ifaces.iter().map(|i| i.0.to_string()).collect();
            let _ = writeln!(w, "  ifaces [{}]", ifs.join(", "));
            for f in &c.fields {
                let _ = writeln!(
                    w,
                    "  field {}: {}{}",
                    f.name,
                    self.ty(f.ty),
                    if f.readonly { " readonly" } else { "" }
                );
            }
            for f in &c.statics {
                let _ = writeln!(
                    w,
                    "  static {}: {}{}",
                    f.name,
                    self.ty(f.ty),
                    if f.readonly { " readonly" } else { "" }
                );
            }
            for (map, word) in [(&info.fields, "fields"), (&info.statics, "statics")] {
                for (n, f) in sorted(map) {
                    let _ = writeln!(
                        w,
                        "  {} {} class {} index {} {} {}{}",
                        word,
                        n,
                        f.class.0,
                        f.index,
                        self.ty(f.ty),
                        vis(f.vis),
                        if f.readonly { " readonly" } else { "" }
                    );
                }
            }
            for (n, (k, v)) in sorted(&info.consts) {
                let _ = writeln!(w, "  const {} {} {}", n, k.0, vis(*v));
            }
            for (n, m) in sorted(&info.methods) {
                let _ = writeln!(w, "  method {}", self.method(n, m));
            }
            let own: Vec<String> = info
                .own_methods
                .iter()
                .map(|(m, f)| format!("{}:{}", m, f.0))
                .collect();
            let _ = writeln!(w, "  own_methods [{}]", own.join(", "));
            let own: Vec<String> = info
                .own_consts
                .iter()
                .map(|(m, k)| format!("{}:{}", m, k.0))
                .collect();
            let _ = writeln!(w, "  own_consts [{}]", own.join(", "));
            let vt: Vec<String> = c.vtable.iter().map(|f| opt(f.map(|f| f.0))).collect();
            let _ = writeln!(w, "  vtable [{}]", vt.join(", "));
            let sd: Vec<String> = c.slot_decl.iter().map(|f| f.0.to_string()).collect();
            let _ = writeln!(w, "  slot_decl [{}]", sd.join(", "));
            for (i, fs) in &c.itabs {
                let fs: Vec<String> = fs.iter().map(|f| f.0.to_string()).collect();
                let _ = writeln!(w, "  itab {} [{}]", i.0, fs.join(", "));
            }
            let pr: Vec<String> = info
                .promoted
                .iter()
                .map(|(p, f)| format!("{}:{}", p, f))
                .collect();
            let _ = writeln!(w, "  promoted [{}]", pr.join(", "));
        }
        for (i, f) in self.ifaces.iter().enumerate() {
            let _ = writeln!(
                w,
                "iface {} {}{}",
                i,
                f.name,
                if self
                    .types
                    .is_resource_iface(crate::types::IfaceId(i as u32))
                {
                    " resource"
                } else {
                    ""
                }
            );
            for s in &self.iface_sigs[i] {
                let _ = writeln!(
                    w,
                    "  method {} ({}): {}",
                    s.name,
                    self.params(&s.params),
                    self.ty(s.ret)
                );
            }
        }
        for (i, g) in self.generics.iter().enumerate() {
            let ps: Vec<String> = g.params.iter().map(|&t| self.ty(t)).collect();
            let bs: Vec<String> = g.bounds.iter().map(|b| self.bound_text(b)).collect();
            let _ = writeln!(
                w,
                "generic {} {}<{}> ({}): {} bounds [{}] template {}",
                i,
                g.decl.name.name,
                g.names.join(", "),
                ps.join(", "),
                self.ty(g.ret),
                bs.join(", "),
                opt(g.template.map(|t| t as u32))
            );
        }
        for (i, g) in self.generic_classes.iter().enumerate() {
            let bs: Vec<String> = g
                .bounds
                .iter()
                .flatten()
                .map(|b| self.bound_text(b))
                .collect();
            let ks: Vec<String> = g
                .own_consts
                .iter()
                .map(|(m, k)| format!("{}:{}", m, k.0))
                .collect();
            let _ = writeln!(
                w,
                "generic_class {} {}<{}> bounds [{}] own_consts [{}]",
                i,
                g.decl.name.name,
                g.names.join(", "),
                bs.join(", "),
                ks.join(", ")
            );
        }
        for (i, g) in self.generic_ifaces.iter().enumerate() {
            let bs: Vec<String> = g
                .bounds
                .iter()
                .flatten()
                .map(|b| self.bound_text(b))
                .collect();
            let _ = writeln!(
                w,
                "generic_iface {} {}<{}> bounds [{}]",
                i,
                g.decl.name.name,
                g.names.join(", "),
                bs.join(", ")
            );
        }
        for (i, (c, n)) in self.modvars.iter().enumerate() {
            let _ = writeln!(w, "modvar {} {} class {}", i, n.name, c.0);
        }
        let si: Vec<String> = self.static_inits.iter().map(|f| f.0.to_string()).collect();
        let _ = writeln!(w, "static_inits [{}]", si.join(", "));
        o
    }
}
