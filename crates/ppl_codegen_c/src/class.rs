//! Classes and interfaces (sections 9.2 to 9.5).
//!
//! An object is a pointer to a struct that starts with its parent's struct,
//! or with `ppl_obj` for a class with no parent, so a pointer to an object
//! is also a pointer to each of its parents. Its first word points to the
//! class's descriptor, which holds the table of virtual methods and the
//! tables for interfaces. A slot's entry is called through the signature of
//! the method that first declared the slot; an override whose return type
//! is narrower has a small "thunk" that widens the value.

use crate::{c_bytes, ident, Gen};
use ppl_sema::hir::*;
use ppl_sema::types::{ClassId, IfaceId, Ty, TyId};
use std::fmt::Write;

impl<'a> Gen<'a> {
    pub(crate) fn class_c(&self, c: ClassId) -> String {
        format!("c{}_{}", c.0, ident(&self.p.classes[c.0 as usize].name))
    }

    pub(crate) fn class_desc(&self, c: ClassId) -> String {
        format!("ppl_cls_{}", c.0)
    }

    pub(crate) fn obj_field_c(&self, c: ClassId, i: usize) -> String {
        format!(
            "f{}_{}",
            i,
            ident(&self.p.classes[c.0 as usize].fields[i].name)
        )
    }

    pub(crate) fn static_c(&self, c: ClassId, i: usize) -> String {
        format!(
            "s{}_{}_{}",
            c.0,
            i,
            ident(&self.p.classes[c.0 as usize].statics[i].name)
        )
    }

    /// Defines the struct of a class, after its parent's.
    pub(crate) fn ensure_class(&mut self, c: ClassId) {
        if !self.done.insert(format!("c{}", c.0)) {
            return;
        }
        let p = self.p;
        let cls = &p.classes[c.0 as usize];
        let mut body = String::new();
        match cls.parent {
            Some(par) => {
                self.ensure_class(par);
                let _ = writeln!(body, "    struct {} base;", self.class_c(par));
            }
            None => body.push_str("    ppl_obj h;\n"),
        }
        for (i, f) in cls.fields.iter().enumerate() {
            if self.voidish(f.ty) {
                continue;
            }
            let fc = self.ct(f.ty);
            let _ = writeln!(body, "    {} {};", fc, self.obj_field_c(c, i));
        }
        let name = self.class_c(c);
        let _ = writeln!(
            self.types_out,
            "/* class {} */\ntypedef struct {} {{\n{}}} {};\n",
            cls.name, name, body, name
        );
    }

    /// Field `i` of class `c` on the object `obj`, as an lvalue.
    pub(crate) fn obj_field(&mut self, obj: &str, c: ClassId, i: usize) -> String {
        self.ensure_class(c);
        format!(
            "(({} *)({}))->{}",
            self.class_c(c),
            obj,
            self.obj_field_c(c, i)
        )
    }

    /// The runtime test that an object is a `t`, a class or an interface.
    pub(crate) fn obj_test(&self, obj: &str, t: TyId) -> String {
        match self.p.types.get(t) {
            Ty::Class(k) => format!("ppl_isa({}, &{})", obj, self.class_desc(*k)),
            Ty::Iface(i) => format!("ppl_impl({}, {})", obj, i.0),
            other => unreachable!("object test against {:?}", other),
        }
    }

    /// The C type of a pointer to a function with this signature.
    fn fn_ptr_ty(&mut self, ret: TyId, params: &[TyId]) -> String {
        let rc = self.ct(ret);
        let mut ps = vec!["ppl_obj *".to_string()];
        for &t in params {
            let c = self.ct(t);
            ps.push(c);
        }
        format!("{} (*)({})", rc, ps.join(", "))
    }

    /// `recv.method(args)` through the virtual table or an interface table;
    /// `args[0]` is the receiver.
    pub(crate) fn dynamic_call(&mut self, args: &[Expr], e: &Expr, target: DynTarget) -> String {
        // The method holds its receiver and its arguments.
        let refs: Vec<&Expr> = args.iter().collect();
        let order = crate::expr::written_order(args, e);
        let own = vec![true; args.len()];
        let (mut pre, mut v) = self.operands_in(&refs, &order, &own);
        let t = self.tmp();
        let _ = write!(pre, "ppl_obj *{} = {}; ", t, v[0]);
        v[0] = t;
        let recv = v[0].clone();
        let (ret, params, fnp) = match target {
            DynTarget::Slot(c, slot) => {
                let root = self.p.classes[c.0 as usize].slot_decl[slot];
                let f = &self.p.fns[root.0 as usize];
                let params: Vec<TyId> = f.params[1..].iter().map(|p| p.ty).collect();
                (f.ret, params, format!("({})->cls->vt[{}]", recv, slot))
            }
            DynTarget::Iface(i, k) => {
                let m = &self.p.ifaces[i.0 as usize].methods[k];
                (
                    m.ret,
                    m.params.clone(),
                    format!("ppl_ifn({}, {}, {})", recv, i.0, k),
                )
            }
        };
        let pt = self.fn_ptr_ty(ret, &params);
        let call = format!("(({}){})({})", pt, fnp, v.join(", "));
        let code = crate::wrap(pre, call);
        self.conv_o(code, ret, e.ty)
    }

    /// `new C(args)`: the object, then its constructor.
    pub(crate) fn new_obj(&mut self, c: ClassId, args: &[Expr], e: &Expr) -> String {
        self.ensure_class(c);
        let refs: Vec<&Expr> = args.iter().collect();
        let order = crate::expr::written_order(args, e);
        let (pre, v) = self.operands_first(&refs, &order);
        let o = self.tmp();
        let ctor = self.fn_c_name(self.p.classes[c.0 as usize].ctor);
        // The constructor holds the object while it runs.
        let this = self.rt_val(o.clone(), e.ty);
        let mut call_args = vec![this];
        call_args.extend(v);
        format!(
            "({{ {}ppl_obj *{} = ppl_new(sizeof({}), &{}); {}({}); {}; }})",
            pre,
            o,
            self.class_c(c),
            self.class_desc(c),
            ctor,
            call_args.join(", "),
            o
        )
    }

    /// A function with the signature `ret (*)(ppl_obj *, params…)` that
    /// calls `f` and widens its result to `ret`; `f` itself when no
    /// widening is needed.
    fn entry(&mut self, f: FnId, ret: TyId, out: &mut String) -> String {
        let fun = &self.p.fns[f.0 as usize];
        let (fr, fc) = (self.ct(fun.ret), self.ct(ret));
        if fr == fc && !self.p.types.is_union(ret) || fun.ret == ret {
            return format!("(ppl_fnptr){}", self.fn_c_name(f));
        }
        let name = format!("ppl_th_{}_{}", f.0, ret.0);
        if self.done.insert(name.clone()) {
            let mut ps = vec![];
            let mut xs = vec![];
            for (j, p) in fun.params.iter().enumerate() {
                let c = self.ct(p.ty);
                ps.push(format!("{} a{}", c, j));
                xs.push(format!("a{}", j));
            }
            let call = format!("{}({})", self.fn_c_name(f), xs.join(", "));
            let body = if self.voidish(ret) {
                format!("{};", call)
            } else {
                let v = self.conv_o(call, fun.ret, ret);
                format!("return {};", v)
            };
            let _ = writeln!(
                out,
                "static {} {}({}) {{ {} }}",
                fc,
                name,
                ps.join(", "),
                body
            );
        }
        format!("(ppl_fnptr){}", name)
    }

    /// Tentative definitions of the class descriptors, so functions can
    /// point to them before the tables exist.
    pub(crate) fn class_forward(&self) -> String {
        let mut s = String::new();
        for i in 0..self.p.classes.len() {
            let _ = writeln!(
                s,
                "{} const ppl_class {};",
                if self.split { "extern" } else { "static" },
                self.class_desc(ClassId(i as u32))
            );
        }
        s
    }

    /// The static properties of every class.
    /// Declarations and, when split, definitions.
    pub(crate) fn class_statics(&mut self) -> (String, String) {
        let mut s = String::new();
        let mut d = String::new();
        let p = self.p;
        for (ci, c) in p.classes.iter().enumerate() {
            for (i, f) in c.statics.iter().enumerate() {
                if self.voidish(f.ty) {
                    continue;
                }
                let t = self.ct(f.ty);
                let name = self.static_c(ClassId(ci as u32), i);
                if self.split {
                    let _ = writeln!(s, "extern {} {};", t, name);
                    let _ = writeln!(d, "{} {};", t, name);
                } else {
                    let _ = writeln!(s, "static {} {};", t, name);
                }
            }
        }
        (s, d)
    }

    /// Thunks, method tables and descriptors, after the prototypes.
    pub(crate) fn class_tables(&mut self) -> String {
        let p = self.p;
        let mut thunks = String::new();
        let mut tables = String::new();
        for (ci, c) in p.classes.iter().enumerate() {
            let id = ClassId(ci as u32);
            let mut vt = vec![];
            for (slot, entry) in c.vtable.iter().enumerate() {
                match entry {
                    Some(f) => {
                        let root = p.fns[c.slot_decl[slot].0 as usize].ret;
                        vt.push(self.entry(*f, root, &mut thunks));
                    }
                    None => vt.push("NULL".into()),
                }
            }
            if vt.is_empty() {
                vt.push("NULL".into());
            }
            let _ = writeln!(
                tables,
                "static const ppl_fnptr ppl_vt_{}[] = {{ {} }};",
                ci,
                vt.join(", ")
            );
            let mut its = vec![];
            for (iface, fns) in &c.itabs {
                let im = &p.ifaces[iface.0 as usize].methods;
                let es: Vec<String> = fns
                    .iter()
                    .zip(im)
                    .map(|(f, m)| self.entry(*f, m.ret, &mut thunks))
                    .collect();
                let es = if es.is_empty() {
                    vec!["NULL".to_string()]
                } else {
                    es
                };
                let _ = writeln!(
                    tables,
                    "static const ppl_fnptr ppl_it_{}_{}[] = {{ {} }};",
                    ci,
                    iface.0,
                    es.join(", ")
                );
                its.push(format!("{{ {}, ppl_it_{}_{} }}", iface.0, ci, iface.0));
            }
            let nits = its.len();
            if its.is_empty() {
                its.push("{ 0, NULL }".into());
            }
            let _ = writeln!(
                tables,
                "static const ppl_itab ppl_its_{}[] = {{ {} }};",
                ci,
                its.join(", ")
            );
            let parent = match c.parent {
                Some(par) => format!("&{}", self.class_desc(par)),
                None => "NULL".into(),
            };
            self.ensure_class(id);
            let (drop, trace) = self.class_mem_fns(id);
            let cyclic = !c.resource && self.cyclic(id);
            let _ = writeln!(
                tables,
                "{}const ppl_class {} = {{ {}, {}, ppl_vt_{}, ppl_its_{}, {}, {}, {}, {}, sizeof({}), {} }};",
                if self.split { "" } else { "static " },
                self.class_desc(id),
                c_bytes(c.name.as_bytes()),
                parent,
                ci,
                ci,
                nits,
                drop,
                trace,
                cyclic as u32,
                self.class_c(id),
                if c.resource {
                    self.close_fn(id)
                } else {
                    "NULL".into()
                }
            );
        }
        thunks.push_str(&tables);
        thunks
    }
}

pub(crate) enum DynTarget {
    Slot(ClassId, usize),
    Iface(IfaceId, usize),
}
