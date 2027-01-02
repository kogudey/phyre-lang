//! Counting (section 12, the `rc` memory manager).
//!
//! A value of a type that holds a counted block (a string with a block, an
//! error, an array, a map, a set, an object or a closure) is "managed".
//! For each managed type there are C functions that take a pointer to a
//! value: `ppl_rt_*` counts one more holder of each block the value holds,
//! `ppl_rl_*` lets go of them and empties the place, and `ppl_tr_*` visits
//! the objects the value holds, for the cycle check.
//!
//! The rules the generated code follows:
//! - Every place (a variable, a field, an element, a map value, a captured
//!   value) holds one count of what it holds.
//! - An expression gives either a value it holds (fresh, such as the result
//!   of a call or a new string) or a value it only borrows from a place.
//!   A fresh value used where it is not kept goes into a temporary, the
//!   "pool", released when the statement ends; a borrowed value that is
//!   kept is retained first.
//! - A parameter the function only reads is lent: the function body
//!   (`fN_b`) neither retains nor releases it, and the caller passes a
//!   value from a stable place as is, or holds a fresh value until the
//!   call returns. Function values lend their arguments too. The entry
//!   `fN`, for callers that hand over their counts, calls `fN_b` and then
//!   releases the lent parameters.
//! - Other parameters hold their arguments: the caller retains each
//!   argument, and the function releases its parameters when it returns.
//! - A function's result is fresh.
//! - Locals are released when their block ends, and on every `return`,
//!   `break`, `continue` or `try` that leaves the block.

use crate::Gen;
use ppl_sema::hir::LocalId;
use ppl_sema::types::{ClassId, Handle, Ty, TyId, Types};
use std::fmt::Write;

/// Something to let go of when a block ends or is left early.
#[derive(Clone)]
pub(crate) enum Cleanup {
    /// A local: a resource is closed, a managed value released.
    Local(LocalId),
    /// A pool temporary holding a fresh value.
    Temp(String, TyId),
    /// Code to run, such as letting go of the locks of a `lock`.
    Code(String),
    /// A pool temporary naming a resource used through an object that
    /// refers to it; until the statement ends it must not be closed.
    Pin(String),
    /// A parameter that holds something counted but lends its resource,
    /// if any: released, never closed.
    Held(LocalId),
}

impl<'a> Gen<'a> {
    // ---------------------------------------------------------------- what is counted

    /// Whether a value of `t` holds something counted.
    pub(crate) fn managed(&self, t: TyId) -> bool {
        self.managed_in(t, &mut vec![])
    }

    fn managed_in(&self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        let p = self.p;
        if seen.contains(&t) {
            return false;
        }
        match p.types.get(t) {
            Ty::String | Ty::Bytes | Ty::Error => true,
            Ty::Array(_) | Ty::Map(..) | Ty::Set(_) | Ty::Func(..) => true,
            // A running thread is waited for when its holder lets go.
            Ty::Handle(Handle::Thread, _) => true,
            Ty::Iface(i) => !p.types.is_resource_iface(*i),
            Ty::Class(c) => !p.types.is_resource_class(*c),
            Ty::Record(r) => {
                if p.records[r.0 as usize].is_error {
                    return true;
                }
                seen.push(t);
                let any = p.records[r.0 as usize]
                    .fields
                    .iter()
                    .any(|f| self.managed_in(f.ty, seen));
                seen.pop();
                any
            }
            Ty::Union(ms) => {
                seen.push(t);
                let any = ms
                    .iter()
                    .any(|&m| p.types.is_error_member(m) || self.managed_in(m, seen));
                seen.pop();
                any
            }
            Ty::Fixed(e, _) => {
                seen.push(t);
                let any = self.managed_in(*e, seen);
                seen.pop();
                any
            }
            _ => false,
        }
    }

    /// Whether a value of `t` can hold an object, for the cycle check.
    pub(crate) fn holds_obj(&self, t: TyId) -> bool {
        self.holds_obj_in(t, &mut vec![])
    }

    fn holds_obj_in(&self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        let p = self.p;
        if seen.contains(&t) {
            return false;
        }
        seen.push(t);
        let r = match p.types.get(t) {
            Ty::Func(..) => true,
            Ty::Iface(i) => !p.types.is_resource_iface(*i),
            Ty::Class(c) => !p.types.is_resource_class(*c),
            Ty::Error => self
                .error_records()
                .iter()
                .any(|&rt| self.holds_obj_in(rt, seen)),
            Ty::Record(r) => p.records[r.0 as usize]
                .fields
                .iter()
                .any(|f| self.holds_obj_in(f.ty, seen)),
            Ty::Union(ms) => ms.iter().any(|&m| {
                (p.types.is_error_member(m) && self.holds_obj_in(Types::ERROR, seen))
                    || self.holds_obj_in(m, seen)
            }),
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => self.holds_obj_in(*e, seen),
            Ty::Map(k, v) => self.holds_obj_in(*k, seen) || self.holds_obj_in(*v, seen),
            _ => false,
        };
        seen.pop();
        r
    }

    /// Whether freeing an array, map or set of type `t` can reach another
    /// block of the same type without passing an object or a closure, which
    /// the runtime frees one after another anyway.
    fn holds_itself(&self, t: TyId) -> bool {
        self.parts_reach(t, t, &mut vec![])
    }

    fn parts_reach(&self, t: TyId, goal: TyId, seen: &mut Vec<TyId>) -> bool {
        let p = self.p;
        if seen.contains(&t) {
            return false;
        }
        seen.push(t);
        let parts: Vec<TyId> = match p.types.get(t) {
            Ty::Record(r) => p.records[r.0 as usize].fields.iter().map(|f| f.ty).collect(),
            Ty::Union(ms) => ms
                .iter()
                .copied()
                .filter(|&m| !p.types.is_error_member(m))
                .collect(),
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => vec![*e],
            Ty::Map(k, v) => vec![*k, *v],
            _ => vec![],
        };
        parts
            .into_iter()
            .any(|x| x == goal || self.parts_reach(x, goal, seen))
    }

    /// The types of all error records, in a fixed order.
    pub(crate) fn error_records(&self) -> Vec<TyId> {
        let mut v: Vec<TyId> = self
            .record_ty
            .iter()
            .filter(|(r, _)| self.p.records[r.0 as usize].is_error)
            .map(|(_, t)| *t)
            .collect();
        v.sort();
        v
    }

    // ---------------------------------------------------------------- generated functions

    /// Declares a generated function before any of them is defined, so
    /// functions for types that contain each other can call each other.
    pub(crate) fn proto(&mut self, decl: String) {
        self.protos_out.push_str(&decl);
        self.protos_out.push_str(";\n");
    }

    /// `void f(void *p)` that counts one more holder of the value at `p`,
    /// or `NULL` when `t` holds nothing counted.
    pub(crate) fn rt_fn(&mut self, t: TyId) -> String {
        self.hold_fn(t, true)
    }

    /// `void f(void *p)` that releases the value at `p` and empties the
    /// place, or `NULL`.
    pub(crate) fn rl_fn(&mut self, t: TyId) -> String {
        self.hold_fn(t, false)
    }

    fn hold_fn(&mut self, t: TyId, rt: bool) -> String {
        if !self.managed(t) {
            return "NULL".into();
        }
        let p = self.p;
        let kind = if rt { "rt" } else { "rl" };
        match p.types.get(t).clone() {
            Ty::String | Ty::Bytes => return format!("ppl_{}_str", kind),
            Ty::Error => return format!("ppl_{}_err", kind),
            Ty::Class(_) | Ty::Iface(_) => return format!("ppl_{}_obj", kind),
            Ty::Func(..) => return format!("ppl_{}_fnv", kind),
            Ty::Handle(..) => return format!("ppl_{}_thr", kind),
            Ty::Array(_) if rt => return "ppl_sh_vec".into(),
            Ty::Map(..) | Ty::Set(_) if rt => return "ppl_sh_map".into(),
            _ => {}
        }
        let name = format!("ppl_{}_{}", kind, t.0);
        if !self.done.insert(name.clone()) {
            return name;
        }
        let c = self.ct(t);
        // Unions and records are small enough to inline, which lets the C
        // compiler drop the work for a value it can see holds nothing
        // counted, such as a union just set to an int.
        let inline = match p.types.get(t) {
            Ty::Union(_) | Ty::Record(_) => "inline ",
            _ => "",
        };
        self.proto(format!(
            "PPL_UNUSED static {}void {}(void *p)",
            inline, name
        ));
        let mut b = format!("PPL_UNUSED static {}void {}(void *p) {{\n", inline, name);
        match p.types.get(t).clone() {
            Ty::Array(e) => {
                let ec = self.ct(e);
                let f = self.rl_fn(e);
                if f == "NULL" {
                    let _ = writeln!(b, "    ppl_vec_rl(p, sizeof({}), NULL);", ec);
                } else {
                    // The elements are released here rather than through a
                    // pointer to their function, so it can be inlined.
                    let drop = format!("    {ec} *d = ({ec} *)(h + 1);\n    for (int64_t i = 0; i < h->len; i++) {f}(&d[i]);\n    ppl_free(h);");
                    let last = if self.holds_itself(t) {
                        let _ = write!(
                            self.helpers_out,
                            "static void ppl_free_{}(void *block) {{\n    ppl_vh *h = block;\n{drop}\n}}\n\n",
                            t.0
                        );
                        format!("    ppl_free_deep(ppl_free_{}, h);", t.0)
                    } else {
                        drop
                    };
                    let _ = writeln!(
                        b,
                        "    ppl_vec *v = p;\n    ppl_vh *h = v->h;\n    v->h = NULL;\n    if (!h || PPL_DEC(h->rc) > 0) return;\n    if (h->base) {{\n        ppl_vec b = {{h->base}};\n        ppl_free(h);\n        {name}(&b);\n        return;\n    }}\n{last}"
                    );
                }
            }
            Ty::Map(..) | Ty::Set(_) => {
                let d = self.map_desc(t);
                if self.holds_itself(t) {
                    let _ = write!(
                        self.helpers_out,
                        "static void ppl_free_{}(void *block) {{ ppl_mh_drop(block, &{}); }}\n\n",
                        t.0, d
                    );
                    let _ = writeln!(b, "    ppl_map *m = p;\n    ppl_mh *h = m->h;\n    m->h = NULL;\n    if (h && PPL_DEC(h->rc) == 0) ppl_free_deep(ppl_free_{}, h);", t.0);
                } else {
                    let _ = writeln!(b, "    ppl_map_rl(p, &{});", d);
                }
            }
            Ty::Record(r) => {
                let _ = writeln!(b, "    {} *x = p;", c);
                let rec = &p.records[r.0 as usize];
                for (i, f) in rec.fields.iter().enumerate() {
                    if !self.managed(f.ty) {
                        continue;
                    }
                    let g = self.hold_fn(f.ty, rt);
                    let _ = writeln!(b, "    {}(&x->{});", g, self.field_c(r, i));
                }
            }
            Ty::Union(ms) => {
                let _ = writeln!(b, "    {} *x = p;", c);
                if ms.iter().any(|&m| p.types.is_error_member(m)) {
                    let _ = writeln!(
                        b,
                        "    if (ppl_is_error_tag(x->tag)) {{ ppl_err_{}(x->u.err); {}return; }}",
                        kind,
                        if rt { "" } else { "memset(x, 0, sizeof *x); " }
                    );
                }
                b.push_str("    switch (x->tag) {\n");
                for &m in &ms {
                    if p.types.is_error_member(m) || !self.managed(m) {
                        continue;
                    }
                    let g = self.hold_fn(m, rt);
                    let _ = writeln!(b, "    case {}: {}(&x->u.m{}); break;", m.0, g, m.0);
                }
                b.push_str("    default: break;\n    }\n");
                if !rt {
                    b.push_str("    memset(x, 0, sizeof *x);\n");
                }
            }
            Ty::Fixed(e, n) => {
                let _ = writeln!(b, "    {} *x = p;", c);
                let g = self.hold_fn(e, rt);
                let _ = writeln!(
                    b,
                    "    for (int64_t i = 0; i < {}; i++) {}(&x->a[i]);",
                    n, g
                );
            }
            other => unreachable!("no counting function for {:?}", other),
        }
        b.push_str("}\n\n");
        self.helpers_out.push_str(&b);
        name
    }

    /// `void f(void *p, ppl_visit v)` that visits the objects the value at
    /// `p` holds, passing through a counted block only when the value is
    /// its one holder; `NULL` when `t` can hold no object.
    pub(crate) fn tr_fn(&mut self, t: TyId) -> String {
        if !self.holds_obj(t) {
            return "NULL".into();
        }
        let p = self.p;
        match p.types.get(t) {
            Ty::Class(_) | Ty::Iface(_) => return "ppl_tr_obj".into(),
            Ty::Func(..) => return "ppl_tr_fnv".into(),
            _ => {}
        }
        let name = format!("ppl_tr_{}", t.0);
        if !self.done.insert(name.clone()) {
            return name;
        }
        let c = self.ct(t);
        self.proto(format!(
            "PPL_UNUSED static void {}(void *p, ppl_visit v)",
            name
        ));
        let mut b = format!("PPL_UNUSED static void {}(void *p, ppl_visit v) {{\n", name);
        match p.types.get(t).clone() {
            Ty::Error => {
                b.push_str("    ppl_err_head *e = *(ppl_err_head **)p;\n    if (e && PPL_BH(e)->rc == 1) ppl_err_trace(e, v);\n");
            }
            Ty::Array(e) => {
                let ec = self.ct(e);
                let f = self.tr_fn(e);
                let _ = writeln!(
                    b,
                    "    ppl_vec *a = p;\n    if (!a->h || a->h->rc != 1) return;\n    for (int64_t i = 0; i < a->h->len; i++) {}(({} *)ppl_vdata(*a) + i, v);",
                    f, ec
                );
            }
            Ty::Map(..) | Ty::Set(_) => {
                let (k, val) = match *p.types.get(t) {
                    Ty::Map(k, v) => (k, Some(v)),
                    Ty::Set(e) => (e, None),
                    _ => unreachable!(),
                };
                self.map_desc(t);
                let en = format!("ppl_me_{}", t.0);
                let kf = self.tr_fn(k);
                let vf = match val {
                    Some(v) => self.tr_fn(v),
                    None => "NULL".into(),
                };
                let _ = writeln!(
                    b,
                    "    ppl_map *m = p;\n    if (!m->h || m->h->rc != 1) return;\n    for (int64_t j = 0; j < m->h->used; j++) {{\n        {en} *e = &(({en} *)ppl_mdata(*m))[j];\n        if (!e->e.alive) continue;"
                );
                if kf != "NULL" {
                    let _ = writeln!(b, "        {}(&e->k, v);", kf);
                }
                if vf != "NULL" {
                    let _ = writeln!(b, "        {}(&e->v, v);", vf);
                }
                b.push_str("    }\n");
            }
            Ty::Record(r) => {
                let _ = writeln!(b, "    {} *x = p;", c);
                for (i, f) in p.records[r.0 as usize].fields.iter().enumerate() {
                    if !self.holds_obj(f.ty) {
                        continue;
                    }
                    let g = self.tr_fn(f.ty);
                    let _ = writeln!(b, "    {}(&x->{}, v);", g, self.field_c(r, i));
                }
            }
            Ty::Union(ms) => {
                let _ = writeln!(b, "    {} *x = p;", c);
                if ms.iter().any(|&m| p.types.is_error_member(m)) && self.holds_obj(Types::ERROR) {
                    let g = self.tr_fn(Types::ERROR);
                    let _ = writeln!(
                        b,
                        "    if (ppl_is_error_tag(x->tag)) {{ {}(&x->u.err, v); return; }}",
                        g
                    );
                }
                b.push_str("    switch (x->tag) {\n");
                for &m in &ms {
                    if p.types.is_error_member(m) || !self.holds_obj(m) {
                        continue;
                    }
                    let g = self.tr_fn(m);
                    let _ = writeln!(b, "    case {}: {}(&x->u.m{}, v); break;", m.0, g, m.0);
                }
                b.push_str("    default: break;\n    }\n");
            }
            Ty::Fixed(e, n) => {
                let _ = writeln!(b, "    {} *x = p;", c);
                let g = self.tr_fn(e);
                let _ = writeln!(
                    b,
                    "    for (int64_t i = 0; i < {}; i++) {}(&x->a[i], v);",
                    n, g
                );
            }
            other => unreachable!("no trace function for {:?}", other),
        }
        b.push_str("}\n\n");
        self.helpers_out.push_str(&b);
        name
    }

    /// `code`, a borrowed value of type `t`, retained: a value the caller
    /// holds.
    pub(crate) fn rt_val(&mut self, code: String, t: TyId) -> String {
        if !self.managed(t) {
            return code;
        }
        match self.p.types.get(t) {
            Ty::String | Ty::Bytes => return format!("ppl_str_rt({})", code),
            Ty::Error => return format!("ppl_err_rt({})", code),
            Ty::Class(_) | Ty::Iface(_) => return format!("ppl_obj_rt({})", code),
            Ty::Func(..) => return format!("ppl_fn_rt({})", code),
            Ty::Array(_) => return format!("ppl_vec_shared({})", code),
            Ty::Map(..) | Ty::Set(_) => return format!("ppl_map_shared({})", code),
            Ty::Handle(..) => return code,
            _ => {}
        }
        let name = format!("ppl_rv_{}", t.0);
        if self.done.insert(name.clone()) {
            let c = self.ct(t);
            let f = self.rt_fn(t);
            self.proto(format!("PPL_UNUSED static {} {}({} x)", c, name, c));
            let _ = writeln!(
                self.helpers_out,
                "PPL_UNUSED static {c} {name}({c} x) {{\n    {f}(&x);\n    return x;\n}}\n"
            );
        }
        format!("{}({})", name, code)
    }

    /// A statement that releases the value in the lvalue `lv` and empties
    /// it; nothing when `t` holds nothing counted.
    pub(crate) fn rl_code(&mut self, lv: &str, t: TyId) -> String {
        if !self.managed(t) {
            return String::new();
        }
        let f = self.rl_fn(t);
        format!("{}(&{}); ", f, lv)
    }

    // ---------------------------------------------------------------- the pool

    /// A fresh value used where it is not kept: it goes into a pool
    /// temporary, released when the statement ends.
    pub(crate) fn pool(&mut self, code: String, t: TyId) -> String {
        if !self.managed(t) || self.scopes.is_empty() {
            return code;
        }
        self.pool_n += 1;
        let name = format!("_p{}", self.pool_n);
        self.pool_decls.push((name.clone(), t));
        self.scopes
            .last_mut()
            .expect("a block is open")
            .push(Cleanup::Temp(name.clone(), t));
        let c = self.ct(t);
        let v = self.tmp();
        let rl = self.rl_code(&name, t);
        format!("({{ {c} {v} = {code}; {rl}{name} = {v}; {v}; }})")
    }

    /// The resource in the field `code` of an object that refers to it: a
    /// panic when it is closed, and it stays open until the statement ends.
    pub(crate) fn pin(&mut self, code: String, t: TyId, name: &str, line: i64) -> String {
        let text = crate::c_bytes(name.as_bytes());
        let used = format!("ppl_res_use({code}, {line}, {text})");
        if self.scopes.is_empty() {
            return used;
        }
        self.pool_n += 1;
        let pin = format!("_p{}", self.pool_n);
        self.pool_decls.push((pin.clone(), t));
        if let Some(s) = self.scopes.last_mut() {
            s.push(Cleanup::Pin(pin.clone()));
        }
        let v = self.tmp();
        format!("({{ ppl_obj *{v} = {used}; ppl_res_pin(&{pin}, {v}); {v}; }})")
    }

    /// Like `pool`, as a statement that stores the value in a pool
    /// temporary, and the temporary's name.
    pub(crate) fn pool_var(&mut self, code: String, t: TyId) -> (String, String) {
        let c = self.ct(t);
        if !self.managed(t) {
            let v = self.tmp();
            return (format!("{c} {v} = {code}"), v);
        }
        self.pool_n += 1;
        let name = format!("_p{}", self.pool_n);
        self.pool_decls.push((name.clone(), t));
        if let Some(s) = self.scopes.last_mut() {
            s.push(Cleanup::Temp(name.clone(), t));
        }
        let v = self.tmp();
        let rl = self.rl_code(&name, t);
        (format!("({{ {c} {v} = {code}; {rl}{name} = {v}; }})"), name)
    }

    /// The value in a pool temporary, taken out of it: the temporary no
    /// longer holds it, so the code that takes it does.
    pub(crate) fn take(&mut self, var: &str, t: TyId) -> String {
        if !self.managed(t) {
            return var.to_string();
        }
        let c = self.ct(t);
        let v = self.tmp();
        format!("({{ {c} {v} = {var}; {var} = ({c}){{0}}; {v}; }})")
    }

    /// The pool temporaries added to the innermost block since `mark`,
    /// taken off it, as statements that release them.
    pub(crate) fn take_temps(&mut self, mark: usize) -> String {
        let Some(scope) = self.scopes.last_mut() else {
            return String::new();
        };
        let mut temps = vec![];
        let mut i = mark.min(scope.len());
        while i < scope.len() {
            if matches!(scope[i], Cleanup::Temp(..) | Cleanup::Pin(_)) {
                temps.push(scope.remove(i));
            } else {
                i += 1;
            }
        }
        let mut s = String::new();
        for c in temps.iter().rev() {
            match c {
                Cleanup::Temp(n, t) => s.push_str(&self.rl_code(n, *t)),
                Cleanup::Pin(n) => s.push_str(&unpin(n)),
                _ => {}
            }
        }
        s
    }

    /// Where the innermost block's cleanups end now.
    pub(crate) fn mark(&self) -> usize {
        self.scopes.last().map(|s| s.len()).unwrap_or(0)
    }

    /// A condition, with the temporaries it made released right after it
    /// is worked out.
    pub(crate) fn cond(&mut self, e: &ppl_sema::hir::Expr) -> String {
        let m = self.mark();
        let c = self.expr(e);
        let rl = self.take_temps(m);
        if rl.is_empty() {
            c
        } else {
            let v = self.tmp();
            format!("({{ bool {v} = {c}; {rl}{v}; }})")
        }
    }

    /// Declarations of the pool temporaries of the function just made.
    pub(crate) fn pool_decl_text(&mut self) -> String {
        let decls = std::mem::take(&mut self.pool_decls);
        let mut s = String::new();
        for (n, t) in decls {
            let c = self.ct(t);
            let _ = writeln!(s, "    {} {} = {{0}};", c, n);
        }
        for (n, size) in std::mem::take(&mut self.scratch_decls) {
            let _ = writeln!(s, "    char {}[{}];", n, size);
        }
        s
    }

    // ---------------------------------------------------------------- errors, objects, closures

    /// `ppl_err_fields` and `ppl_err_trace`: what the record in an error
    /// box holds, by the record's type.
    pub(crate) fn err_fns(&mut self) -> String {
        let p = self.p;
        let mut f = String::from(
            "static void ppl_err_fields(ppl_err_head *e, int op) {\n    ppl_share_fn s = op ? ppl_rt_str : ppl_rl_str;\n    s(&e->message);\n    if (ppl_cause_is_text(e->type)) s(&((ppl_plain_error *)e)->cause);\n    s(&e->file);\n    s(&e->function);\n    switch (e->type) {\n",
        );
        let mut tr = String::from(
            "PPL_UNUSED static void ppl_err_trace(ppl_err_head *e, ppl_visit v) {\n    (void)v;\n    switch (e->type) {\n",
        );
        // A record may declare its own `cause` (section 8.1); it is
        // counted with the record's other fields.
        let mut own_cause = String::new();
        for rt in self.error_records() {
            let Ty::Record(r) = *p.types.get(rt) else {
                unreachable!()
            };
            let c = self.ct(rt);
            let rec = &p.records[r.0 as usize];
            let mut body = String::new();
            let mut tbody = String::new();
            for (i, fl) in rec.fields.iter().enumerate() {
                if i == 1 && fl.ty != Types::STRING {
                    let _ = write!(own_cause, "type != {} && ", rt.0);
                } else if i < 5 {
                    continue;
                }
                if self.managed(fl.ty) {
                    let (a, b) = (self.rt_fn(fl.ty), self.rl_fn(fl.ty));
                    let _ = write!(
                        body,
                        "(op ? {} : {})(&(({} *)e)->{}); ",
                        a,
                        b,
                        c,
                        self.field_c(r, i)
                    );
                }
                if self.holds_obj(fl.ty) {
                    let g = self.tr_fn(fl.ty);
                    let _ = write!(tbody, "{}(&(({} *)e)->{}, v); ", g, c, self.field_c(r, i));
                }
            }
            if !body.is_empty() {
                let _ = writeln!(f, "    case {}: {}break;", rt.0, body);
            }
            if !tbody.is_empty() {
                let _ = writeln!(tr, "    case {}: {}break;", rt.0, tbody);
            }
        }
        f.push_str("    default: break;\n    }\n}\n\n");
        tr.push_str("    default: break;\n    }\n}\n\n");
        f.push_str(&tr);
        format!(
            "PPL_UNUSED static bool ppl_cause_is_text(uint32_t type) {{\n    (void)type;\n    return {}true;\n}}\n\n{}",
            own_cause, f
        )
    }

    /// The classes an object of class `c` can hold, directly or through
    /// the values in its fields.
    fn class_edges(&self, c: ClassId) -> Vec<ClassId> {
        let p = self.p;
        let mut out = vec![];
        let mut k = Some(c);
        while let Some(x) = k {
            for f in &p.classes[x.0 as usize].fields {
                self.classes_in(f.ty, &mut out, &mut vec![]);
            }
            k = p.classes[x.0 as usize].parent;
        }
        out
    }

    /// The classes whose objects a value of type `t` can hold.
    fn classes_in(&self, t: TyId, out: &mut Vec<ClassId>, seen: &mut Vec<TyId>) {
        let p = self.p;
        if seen.contains(&t) {
            return;
        }
        seen.push(t);
        let ty = &p.types;
        let all = |out: &mut Vec<ClassId>, keep: &dyn Fn(ClassId) -> bool| {
            for i in 0..p.classes.len() {
                let k = ClassId(i as u32);
                if keep(k) && !ty.is_resource_class(k) && !out.contains(&k) {
                    out.push(k);
                }
            }
        };
        match ty.get(t) {
            Ty::Class(c) => all(out, &|k| ty.is_subclass(k, *c)),
            Ty::Iface(i) => all(out, &|k| ty.implements(k, *i)),
            // A closure can capture anything.
            Ty::Func(..) => all(out, &|_| true),
            Ty::Error => {
                for rt in self.error_records() {
                    self.classes_in(rt, out, seen);
                }
            }
            Ty::Record(r) => {
                for f in &p.records[r.0 as usize].fields {
                    self.classes_in(f.ty, out, seen);
                }
            }
            Ty::Union(ms) => {
                for &m in ms {
                    if ty.is_error_member(m) {
                        self.classes_in(Types::ERROR, out, seen);
                    } else {
                        self.classes_in(m, out, seen);
                    }
                }
            }
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => self.classes_in(*e, out, seen),
            Ty::Map(k, v) => {
                self.classes_in(*k, out, seen);
                self.classes_in(*v, out, seen);
            }
            _ => {}
        }
        seen.pop();
    }

    /// Whether an object of class `c` can reach another object of class
    /// `c` through fields (section 12.3): only these are checked for cycles.
    pub(crate) fn cyclic(&self, c: ClassId) -> bool {
        let mut seen = vec![false; self.p.classes.len()];
        let mut todo = self.class_edges(c);
        while let Some(k) = todo.pop() {
            if k == c {
                return true;
            }
            if std::mem::replace(&mut seen[k.0 as usize], true) {
                continue;
            }
            todo.extend(self.class_edges(k));
        }
        false
    }

    /// The drop and trace functions of class `c`: release the fields of an
    /// object, and visit the objects they hold.
    pub(crate) fn class_mem_fns(&mut self, c: ClassId) -> (String, String) {
        let p = self.p;
        let drop = format!("ppl_drop_{}", c.0);
        let trace = format!("ppl_trace_{}", c.0);
        let mut d = format!(
            "PPL_UNUSED static void {}(ppl_obj *o) {{\n    (void)o;\n",
            drop
        );
        let mut t = format!(
            "PPL_UNUSED static void {}(ppl_obj *o, ppl_visit v) {{\n    (void)o;\n    (void)v;\n",
            trace
        );
        let mut k = Some(c);
        while let Some(x) = k {
            for (i, f) in p.classes[x.0 as usize].fields.iter().enumerate() {
                if self.voidish(f.ty) {
                    continue;
                }
                if f.lent {
                    let lv = self.obj_field("o", x, i);
                    let _ = writeln!(d, "    ppl_res_let({});", lv);
                }
                if self.managed(f.ty) {
                    let lv = self.obj_field("o", x, i);
                    let r = self.rl_code(&lv, f.ty);
                    let _ = writeln!(d, "    {}", r.trim_end());
                }
                if self.holds_obj(f.ty) {
                    let lv = self.obj_field("o", x, i);
                    let g = self.tr_fn(f.ty);
                    let _ = writeln!(t, "    {}(&{}, v);", g, lv);
                }
            }
            k = p.classes[x.0 as usize].parent;
        }
        d.push_str("}\n");
        t.push_str("}\n");
        self.helpers_out.push_str(&d);
        self.helpers_out.push_str(&t);
        (drop, trace)
    }
}

/// Code that ends the use that `Gen::pin` noted in the temporary `name`.
pub(crate) fn unpin(name: &str) -> String {
    format!("ppl_res_pin(&{name}, NULL); ")
}
