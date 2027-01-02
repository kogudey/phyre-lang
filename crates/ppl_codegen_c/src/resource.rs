//! Resources (section 9.6).
//!
//! A resource is an object like any other, with one owner. Each resource
//! class gets a close function, `ppl_close_K`, which does nothing for
//! `NULL`, runs `destruct`, closes the resource's own resource fields in
//! reverse order and frees the object. A local that owns a resource is
//! closed when its block ends and on every `return`, `break`, `continue`
//! or `try` that leaves the block; `move` and `close` leave it `NULL`, so
//! closing it again does nothing.

use crate::mem::Cleanup;
use crate::Gen;
use ppl_sema::hir::*;
use ppl_sema::types::{ClassId, Handle, TyId};
use std::fmt::Write;

impl<'a> Gen<'a> {
    pub(crate) fn close_fn(&self, c: ClassId) -> String {
        format!("ppl_close_{}", c.0)
    }

    /// The close function for a resource of class `c`, or, for a value of
    /// a resource interface, the one that asks the object's own class.
    fn close_any(&self, c: Option<ClassId>) -> String {
        match c {
            Some(c) => self.close_fn(c),
            None => "ppl_close_dyn".into(),
        }
    }

    /// Closes the resource in the lvalue `code` of type `t`, if it holds one.
    pub(crate) fn close_code(&self, code: &str, t: TyId) -> String {
        let types = &self.p.types;
        let mut s = String::new();
        // A `shared` value, an atomic and a channel belong to the scope
        // that made them (section 11).
        match types.handle_of(t) {
            Some((Handle::Shared, _)) => return format!("ppl_shared_free({code}); "),
            Some((Handle::Atomic, _)) => return format!("ppl_free({code}); "),
            Some((Handle::Channel, _)) => return format!("ppl_chan_free({code}); "),
            _ => {}
        }
        if types.is_union(t) {
            for (m, c) in types.resource_members(t) {
                let _ = write!(
                    s,
                    "if (({code}).tag == {}) {{ {}(({code}).u.m{}); }} ",
                    m.0,
                    self.close_any(c),
                    m.0
                );
            }
        } else if let Some((_, c)) = types.resource_members(t).first() {
            let _ = write!(s, "{}({code}); ", self.close_any(*c));
        }
        s
    }

    /// Empties the lvalue `code` after its resource was moved or closed.
    pub(crate) fn forget_code(&self, code: &str, t: TyId) -> String {
        let types = &self.p.types;
        let mut s = String::new();
        if types.is_union(t) {
            for (m, _) in types.resource_members(t) {
                let _ = write!(
                    s,
                    "if (({code}).tag == {}) {{ ({code}).u.m{} = NULL; }} ",
                    m.0, m.0
                );
            }
        } else if types.holds_resource(t) || self.boxed(t) {
            let _ = write!(s, "{code} = NULL; ");
        }
        s
    }

    /// A `shared` value or an atomic: a pointer to a box its scope frees.
    pub(crate) fn boxed(&self, t: TyId) -> bool {
        matches!(
            self.p.types.handle_of(t),
            Some((Handle::Shared | Handle::Atomic, _))
        )
    }

    /// Whether local `l` holds a resource; the caller knows it is not a
    /// lent parameter.
    pub(crate) fn owns(&self, l: LocalId) -> bool {
        let (_, t) = &self.locals[l.0 as usize];
        self.p.types.holds_resource(*t) || self.boxed(*t)
    }

    /// Notes that local `l` owns a resource, or holds something counted,
    /// until the current block ends.
    pub(crate) fn own_local(&mut self, l: LocalId) {
        let t = self.locals[l.0 as usize].1;
        if self.owns(l) || self.managed(t) {
            if let Some(s) = self.scopes.last_mut() {
                if !s.iter().any(|c| matches!(c, Cleanup::Local(x) if *x == l)) {
                    s.push(Cleanup::Local(l));
                }
            }
        }
    }

    /// Closes the owned locals of the blocks from `depth` inward, and lets
    /// go of what they and the pool temporaries hold, innermost first and
    /// each block's in reverse order.
    pub(crate) fn cleanup_from(&mut self, depth: usize) -> String {
        let mut s = String::new();
        let scopes: Vec<Vec<Cleanup>> = self.scopes[depth.min(self.scopes.len())..].to_vec();
        for scope in scopes.iter().rev() {
            for c in scope.iter().rev() {
                let (name, t) = match c {
                    Cleanup::Local(l) | Cleanup::Held(l) => self.locals[l.0 as usize].clone(),
                    Cleanup::Temp(n, t) => (n.clone(), *t),
                    Cleanup::Pin(n) => {
                        s.push_str(&crate::mem::unpin(n));
                        continue;
                    }
                    Cleanup::Code(code) => {
                        s.push_str(code);
                        continue;
                    }
                };
                if matches!(c, Cleanup::Local(_)) {
                    s.push_str(&self.close_code(&name, t));
                    s.push_str(&self.forget_code(&name, t));
                }
                s.push_str(&self.rl_code(&name, t));
            }
        }
        s
    }

    /// What runs before leaving the function: every owned local, and in
    /// the start file the static resources too.
    pub(crate) fn exit_cleanup(&mut self) -> String {
        let mut s = self.cleanup_from(0);
        if self.is_main {
            s.push_str(&self.statics_cleanup());
        }
        s
    }

    /// Static resources close at exit, in the reverse of the order they
    /// are set up in (section 13.2).
    pub(crate) fn statics_cleanup(&self) -> String {
        let p = self.p;
        let mut list = vec![];
        for (ci, c) in p.classes.iter().enumerate() {
            for (i, f) in c.statics.iter().enumerate() {
                if p.types.holds_resource(f.ty) {
                    list.push((self.static_c(ClassId(ci as u32), i), f.ty));
                }
            }
        }
        let mut s = String::new();
        for (name, t) in list.iter().rev() {
            s.push_str(&self.close_code(name, *t));
            s.push_str(&self.forget_code(name, *t));
        }
        s
    }

    /// Whether some class refers to a resource it does not own.
    pub(crate) fn refers_to_resources(&self) -> bool {
        self.p.classes.iter().any(|c| c.fields.iter().any(|f| f.lent))
    }

    /// The close function of each resource class: prototypes, then bodies.
    pub(crate) fn close_fns(&mut self) -> (String, String) {
        let p = self.p;
        let mut protos = String::new();
        let mut bodies = String::new();
        for (ci, c) in p.classes.iter().enumerate() {
            if !c.resource {
                continue;
            }
            let id = ClassId(ci as u32);
            self.ensure_class(id);
            let name = self.close_fn(id);
            let link = self.linkage();
            let _ = writeln!(protos, "{}void {}(ppl_obj *o);", link, name);
            let mut b = format!(
                "/* close resource {} */\n{}void {}(ppl_obj *o) {{\n    if (!o) return;\n",
                c.name, link, name
            );
            let referred = self.refers_to_resources();
            if referred {
                b.push_str("    ppl_res_close(o);\n");
            }
            if let Some(d) = c.destruct {
                let _ = writeln!(b, "    {}(o);", self.fn_c_name(d));
            }
            for (i, f) in c.fields.iter().enumerate().rev() {
                if p.types.holds_resource(f.ty) {
                    let lv = self.obj_field("o", id, i);
                    let _ = writeln!(b, "    {}", self.close_code(&lv, f.ty).trim_end());
                }
            }
            // A resource's other fields are counted like any object's.
            let mut k = Some(id);
            while let Some(x) = k {
                for (i, f) in p.classes[x.0 as usize].fields.iter().enumerate() {
                    if self.voidish(f.ty) || !self.managed(f.ty) {
                        continue;
                    }
                    let lv = self.obj_field("o", x, i);
                    let r = self.rl_code(&lv, f.ty);
                    let _ = writeln!(b, "    {}", r.trim_end());
                }
                k = p.classes[x.0 as usize].parent;
            }
            b.push_str(if referred {
                "    ppl_res_let(o);\n}\n\n"
            } else {
                "    ppl_free(o);\n}\n\n"
            });
            bodies.push_str(&b);
        }
        (protos, bodies)
    }
}
