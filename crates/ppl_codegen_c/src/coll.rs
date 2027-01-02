//! Arrays, maps, sets and fixed-size arrays (sections 3.7, 7.8, 9.1 and 19.2).
//!
//! In C an array is `ppl_vec` and a map or a set is `ppl_map`, each a
//! pointer to a counted buffer in the runtime. A fixed-size array is a
//! struct holding a C array, so it is copied like any other value.
//!
//! The buffers are counted (see `mem.rs`): storing a collection in a place
//! (a variable, an element, a map value) counts one more holder, and a
//! change made through a place first makes that place's buffer its own.
//! So every change goes through a pointer to the place, made by
//! `place_ptr`.

use crate::{lit, Gen};
use ppl_sema::hir::*;
use ppl_sema::types::{IntTy, Ty, TyId, Types};
use std::fmt::Write;

/// Whether a write through this place goes through an index.
pub(crate) fn has_index(place: &Place) -> bool {
    match place {
        Place::Local(_) | Place::Static(..) | Place::Deref(_) => false,
        Place::Field(inner, _) => has_index(inner),
        Place::Index { .. } | Place::ObjField { .. } => true,
    }
}

/// Whether a method that reads a collection makes a new value, rather than
/// giving one the collection holds.
pub(crate) fn coll_fresh(op: CollOp) -> bool {
    matches!(
        op,
        CollOp::Keys
            | CollOp::ToArray
            | CollOp::Values
            | CollOp::Union
            | CollOp::Intersect
            | CollOp::Difference
            | CollOp::Filter
            | CollOp::Slice
            | CollOp::Sorted
            | CollOp::Reversed
            | CollOp::Join
            | CollOp::MapFn
            | CollOp::Reduce
            | CollOp::Find
    )
}

/// Whether some index in the place is skipped with `discard` on a miss.
pub(crate) fn has_discard(place: &Place) -> bool {
    match place {
        Place::Local(_) | Place::Static(..) | Place::Deref(_) | Place::ObjField { .. } => false,
        Place::Field(inner, _) => has_discard(inner),
        Place::Index { base, miss, .. } => *miss == Miss::Discard || has_discard(base),
    }
}

impl<'a> Gen<'a> {
    // ---------------------------------------------------------------- types

    pub(crate) fn ensure_fixed(&mut self, t: TyId, e: TyId, n: u64) -> String {
        let name = format!("x{}", t.0);
        if self.done.insert(name.clone()) {
            let ec = self.ct(e);
            let _ = writeln!(
                self.types_out,
                "/* {} */\ntypedef struct {{ {} a[{}]; }} {};\n",
                self.p.types.show(t).replace("*/", "*_/"),
                ec,
                n.max(1),
                name
            );
        }
        name
    }

    /// The element type of an array, fixed-size array or set, or the value
    /// type of a map.
    pub(crate) fn elem_ty(&self, t: TyId) -> TyId {
        match self.p.types.get(t) {
            Ty::Array(e) | Ty::Fixed(e, _) | Ty::Set(e) => *e,
            Ty::Map(_, v) => *v,
            other => unreachable!("elements of {:?}", other),
        }
    }

    /// The elements of an array or fixed-size array held in the C variable
    /// `name`, as a `char *` and a length.
    pub(crate) fn seq_view(&mut self, name: &str, t: TyId) -> (String, String) {
        match self.p.types.get(t) {
            Ty::Array(_) => (
                format!("ppl_vdata({})", name),
                format!("ppl_vec_len({})", name),
            ),
            Ty::Fixed(_, n) => (format!("((char *){}.a)", name), format!("INT64_C({})", n)),
            other => unreachable!("a sequence view of {:?}", other),
        }
    }

    /// An index as `int64_t`.
    pub(crate) fn idx64(&self, code: String, t: TyId) -> String {
        match self.p.types.get(t) {
            Ty::Int(IntTy::U64) => format!("ppl_idx_u64({})", code),
            _ => format!("((int64_t)({}))", code),
        }
    }

    // ---------------------------------------------------------------- hashing, equality, order

    /// `uint64_t f(const void *)`: the hash of a value of type `t`.
    fn hash_fn(&mut self, t: TyId) -> String {
        let name = format!("ppl_hash_{}", t.0);
        if !self.done.insert(name.clone()) {
            self.called(
                &name,
                format!("PPL_UNUSED static uint64_t {}(const void *p);", name),
            );
            return name;
        }
        self.making.insert(name.clone());
        let p = self.p;
        let c = self.ct(t);
        let mut b = format!(
            "PPL_UNUSED static uint64_t {}(const void *p) {{\n    const {} *x = p;\n",
            name, c
        );
        match p.types.get(t) {
            Ty::Bool | Ty::Int(_) | Ty::Enum(_) | Ty::Duration => {
                b.push_str("    return ppl_mix((uint64_t)*x);\n")
            }
            Ty::Float(_) => b.push_str("    return ppl_hash_f64((double)*x);\n"),
            Ty::String | Ty::Bytes => b.push_str("    return ppl_hash_bytes(x->p, x->len);\n"),
            Ty::Error => b.push_str("    return ppl_mix((uint64_t)(uintptr_t)*x);\n"),
            Ty::Record(r) => {
                let r = *r;
                let _ = writeln!(b, "    uint64_t h = {};", t.0);
                for (i, f) in p.records[r.0 as usize].fields.iter().enumerate() {
                    let fh = self.hash_fn(f.ty);
                    let _ = writeln!(
                        b,
                        "    h = ppl_hash_comb(h, {}(&x->{}));",
                        fh,
                        self.field_c(r, i)
                    );
                }
                b.push_str("    return h;\n");
            }
            Ty::Union(ms) => {
                b.push_str("    uint64_t h = x->tag;\n");
                if ms.iter().any(|&m| p.types.is_error_member(m)) {
                    b.push_str("    if (ppl_is_error_tag(x->tag)) return ppl_hash_comb(h, (uint64_t)(uintptr_t)x->u.err);\n");
                }
                b.push_str("    switch (x->tag) {\n");
                for &m in ms {
                    if p.types.is_error_member(m) || self.is_unit(m) {
                        continue;
                    }
                    let mh = self.hash_fn(m);
                    let _ = writeln!(
                        b,
                        "    case {}: return ppl_hash_comb(h, {}(&x->u.m{}));",
                        m.0, mh, m.0
                    );
                }
                b.push_str("    default: return h;\n    }\n");
            }
            Ty::Fixed(e, n) => {
                let eh = self.hash_fn(*e);
                let _ = writeln!(b, "    uint64_t h = {};\n    for (int64_t i = 0; i < {}; i++) h = ppl_hash_comb(h, {}(&x->a[i]));\n    return h;", n, n, eh);
            }
            // A record that holds a collection may be a key.
            Ty::Array(e) => {
                let (e, ec) = (*e, self.ct(*e));
                let eh = self.hash_fn(e);
                let _ = writeln!(b, "    int64_t n = ppl_vec_len(*x);\n    uint64_t h = (uint64_t)n;\n    for (int64_t i = 0; i < n; i++) h = ppl_hash_comb(h, {}(&((const {} *)ppl_vdata(*x))[i]));\n    return h;", eh, ec);
            }
            // Maps and sets compare without regard to order, so the hash
            // adds up the entries' hashes.
            Ty::Map(..) | Ty::Set(_) => {
                let (k, v) = match *p.types.get(t) {
                    Ty::Map(k, v) => (k, Some(v)),
                    Ty::Set(e) => (e, None),
                    _ => unreachable!(),
                };
                let d = self.map_desc(t);
                let kh = self.hash_fn(k);
                let vh = v.map(|v| self.hash_fn(v));
                let _ = writeln!(b, "    uint64_t n = (uint64_t)ppl_map_len(*x), s = 0;\n    if (n == 0) return 0;\n    for (int64_t j = 0; j < x->h->used; j++) {{\n        const char *e = ppl_mdata(*x) + j * {d}.es;\n        if (!((const ppl_eh *)e)->alive) continue;\n        uint64_t eh = {kh}(e + {d}.ko);", d = d, kh = kh);
                if let Some(vh) = vh {
                    let _ = writeln!(b, "        eh = ppl_hash_comb(eh, {}(e + {}.vo));", vh, d);
                }
                b.push_str("        s += ppl_mix(eh);\n    }\n    return ppl_hash_comb(n, s);\n");
            }
            // Objects compare by identity and are never in a key.
            _ => b.push_str("    (void)x;\n    return 0;\n"),
        }
        self.making.remove(&name);
        b.push_str("}\n\n");
        self.helpers_out.push_str(&b);
        name
    }

    /// `bool f(const void *, const void *)`: `==` on two values at pointers.
    pub(crate) fn eqp_fn(&mut self, t: TyId) -> String {
        let name = format!("ppl_eqp_{}", t.0);
        if !self.done.insert(name.clone()) {
            self.called(
                &name,
                format!(
                    "PPL_UNUSED static bool {}(const void *a, const void *b);",
                    name
                ),
            );
            return name;
        }
        self.making.insert(name.clone());
        let c = self.ct(t);
        let e = self.eq(
            &format!("(*(const {} *)a)", c),
            &format!("(*(const {} *)b)", c),
            t,
        );
        self.making.remove(&name);
        let _ = writeln!(
            self.helpers_out,
            "PPL_UNUSED static bool {}(const void *a, const void *b) {{\n    return {};\n}}\n",
            name, e
        );
        name
    }

    /// `int f(const void *, const void *)`: `<=>` on two values at pointers.
    fn cmp_fn(&mut self, t: TyId) -> String {
        let name = format!("ppl_cmp_{}", t.0);
        if !self.done.insert(name.clone()) {
            return name;
        }
        let c = self.ct(t);
        let body = match self.p.types.get(t) {
            Ty::String | Ty::Bytes => "return ppl_str_cmp(x, y);".to_string(),
            // A record's own `compare`, which holds its arguments.
            Ty::Record(r) => {
                let f = self.p.records[r.0 as usize]
                    .compare
                    .expect("a sorted record has `compare`");
                let (xa, ya) = (self.rt_val("x".into(), t), self.rt_val("y".into(), t));
                format!(
                    "int64_t r = {}({}, {});\n    return r < 0 ? -1 : r > 0;",
                    self.fn_c_name(f),
                    xa,
                    ya
                )
            }
            // Written as a choice, so the sort's `< 0` reduces to `x < y`.
            _ => "return x < y ? -1 : x > y;".to_string(),
        };
        let _ = writeln!(
            self.helpers_out,
            "PPL_UNUSED static int {}(const void *a, const void *b) {{\n    {c} x = *(const {c} *)a, y = *(const {c} *)b;\n    {}\n}}\n",
            name, body
        );
        name
    }

    /// The runtime's description of a map or set type, defining its entry
    /// struct first.
    pub(crate) fn map_desc(&mut self, t: TyId) -> String {
        let name = format!("ppl_mt_{}", t.0);
        if !self.done.insert(name.clone()) {
            return name;
        }
        let (k, v) = match *self.p.types.get(t) {
            Ty::Map(k, v) => (k, Some(v)),
            Ty::Set(e) => (e, None),
            ref other => unreachable!("map description of {:?}", other),
        };
        let kc = self.ct(k);
        let vc = v.map(|v| self.ct(v));
        let entry = format!("ppl_me_{}", t.0);
        let _ = writeln!(
            self.types_out,
            "/* entry of {} */\ntypedef struct {{\n    ppl_eh e;\n    {} k;\n{}}} {};\n",
            self.p.types.show(t).replace("*/", "*_/"),
            kc,
            vc.as_ref()
                .map(|c| format!("    {} v;\n", c))
                .unwrap_or_default(),
            entry
        );
        // Declared first, so the counting functions of a type that holds
        // this map can name it before it is defined.
        self.protos_out
            .push_str(&format!("PPL_UNUSED static const ppl_map_ty {};\n", name));
        let hash = self.hash_fn(k);
        let eqp = self.eqp_fn(k);
        let (share, vrl) = match v {
            Some(v) => (self.rt_fn(v), self.rl_fn(v)),
            None => ("NULL".into(), "NULL".into()),
        };
        let (krt, krl) = (self.rt_fn(k), self.rl_fn(k));
        let (vo, vs) = match &vc {
            Some(c) => (format!("offsetof({}, v)", entry), format!("sizeof({})", c)),
            None => ("0".into(), "0".into()),
        };
        let _ = writeln!(
            self.helpers_out,
            "PPL_UNUSED static const ppl_map_ty {} = {{ sizeof({e}), offsetof({e}, k), {}, sizeof({}), {}, {}, {}, {}, {}, {}, {} }};\n",
            name,
            vo,
            kc,
            vs,
            hash,
            eqp,
            share,
            vrl,
            krt,
            krl,
            e = entry
        );
        name
    }

    // ---------------------------------------------------------------- errors

    /// An `index_error` for index `i` of a collection of length `n`, as a
    /// `ppl_err_head *`.
    fn index_err(&mut self, i: &str, n: &str, line: i64) -> String {
        let p = self.p;
        let r = p.index_error;
        let rt = self.rec_ty(r);
        let rc = self.ct(rt);
        let name = "ppl_index_err";
        if self.done.insert(name.into()) {
            let _ = writeln!(
                self.helpers_out,
                "PPL_UNUSED static ppl_err_head *{name}(int64_t i, int64_t n, int64_t line, ppl_str function) {{\n    {rc} e = {{ .h = {{ {}, sizeof({rc}), ppl_index_msg(i, n), ppl_cstr(PPL_POS_FILE(line)), PPL_POS_LINE(line), function }}, .cause = PPL_LIT(\"\", 0), .{} = i, .{} = n }};\n    return ppl_box(&e, sizeof e);\n}}\n",
                rt.0,
                self.field_c(r, 5),
                self.field_c(r, 6)
            );
        }
        format!(
            "{}({}, {}, {}, {})",
            name,
            i,
            n,
            line,
            lit(self.fn_name.as_bytes())
        )
    }

    /// A `key_error` for the key in the C variable `key`.
    fn key_err(&mut self, key: &str, k: TyId, line: i64) -> String {
        let p = self.p;
        let rt = self.rec_ty(p.key_error);
        let rc = self.ct(rt);
        let name = "ppl_key_err";
        if self.done.insert(name.into()) {
            let _ = writeln!(
                self.helpers_out,
                "PPL_UNUSED static ppl_err_head *{name}(ppl_str message, int64_t line, ppl_str function) {{\n    {rc} e = {{ .h = {{ {}, sizeof({rc}), message, ppl_cstr(PPL_POS_FILE(line)), PPL_POS_LINE(line), function }}, .cause = PPL_LIT(\"\", 0) }};\n    return ppl_box(&e, sizeof e);\n}}\n",
                rt.0
            );
        }
        let msg = match p.types.get(k) {
            Ty::String => format!("ppl_key_msg({}, true)", key),
            Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::Duration => {
                let t = self.text_b(key.to_string(), k);
                format!("ppl_key_msg({}, false)", t)
            }
            _ => "PPL_LIT(\"key not found\", 13)".into(),
        };
        format!(
            "{}({}, {}, {})",
            name,
            msg,
            line,
            lit(self.fn_name.as_bytes())
        )
    }

    /// What a write does when an index misses; `err` makes the error.
    fn on_miss(&mut self, miss: Miss, err: String, line: i64, skip: Option<u32>) -> String {
        match (miss, skip) {
            (Miss::Discard, Some(k)) => format!("goto skip_{};", k),
            (Miss::Try, _) => {
                let e = self.tmp();
                let c = self.exit_cleanup();
                if self.is_main {
                    format!("{{ ppl_err_head *{e} = {err}; {c}ppl_top_error({e}); }}")
                } else {
                    let ret = self.ret;
                    let r = self.conv(e.clone(), Types::ERROR, ret);
                    format!("{{ ppl_err_head *{e} = {err}; {c}return {r}; }}")
                }
            }
            _ => format!("ppl_index_bug({});", line),
        }
    }

    // ---------------------------------------------------------------- places

    /// Runs the index expressions of a place, base first, into temporaries.
    pub(crate) fn place_temps(&mut self, place: &Place, pre: &mut String, temps: &mut Vec<String>) {
        match place {
            Place::Local(_) | Place::Static(..) | Place::Deref(_) => {}
            Place::ObjField { obj, .. } => {
                // Held, unless it is a local, so the value written cannot
                // let go of the object first.
                if matches!(obj.kind, ExprKind::Local(_)) || !self.managed(obj.ty) {
                    let c = self.expr(obj);
                    let t = self.tmp();
                    let _ = write!(pre, "ppl_obj *{} = {}; ", t, c);
                    temps.push(t);
                } else {
                    let c = self.owned(obj);
                    let (code, var) = self.pool_var(c, obj.ty);
                    let _ = write!(pre, "{}; ", code);
                    temps.push(var);
                }
            }
            Place::Field(inner, _) => self.place_temps(inner, pre, temps),
            Place::Index { base, index, .. } => {
                self.place_temps(base, pre, temps);
                let bt = self.place_ty(base);
                match *self.p.types.get(bt) {
                    Ty::Map(k, _) => {
                        // The key is held until the statement ends.
                        let c = self.owned_to(index, k);
                        let (code, var) = self.pool_var(c, k);
                        let _ = write!(pre, "{}; ", code);
                        temps.push(var);
                    }
                    _ => {
                        let c = self.expr(index);
                        let t = self.tmp();
                        let c = self.idx64(c, index.ty);
                        let _ = write!(pre, "int64_t {} = {}; ", t, c);
                        temps.push(t);
                    }
                }
            }
        }
    }

    /// A pointer to the place, made the place's own all the way down, so a
    /// write through it changes this place alone. The index temporaries
    /// come from `place_temps`; the checks and copies go into `pre`.
    pub(crate) fn place_ptr(
        &mut self,
        place: &Place,
        temps: &[String],
        pos: &mut usize,
        pre: &mut String,
        line: i64,
        skip: Option<u32>,
    ) -> String {
        match place {
            Place::Local(l) => format!("(&{})", self.locals[l.0 as usize].0),
            Place::Deref(l) => format!("(&{})", self.deref(*l)),
            Place::Static(c, i) => format!("(&{})", self.static_c(*c, *i)),
            Place::ObjField { class, field, .. } => {
                let o = temps[*pos].clone();
                *pos += 1;
                format!("(&{})", self.obj_field(&o, *class, *field))
            }
            Place::Field(inner, i) => {
                let Ty::Record(r) = *self.p.types.get(self.place_ty(inner)) else {
                    unreachable!("field of a record")
                };
                let b = self.place_ptr(inner, temps, pos, pre, line, skip);
                format!("(&({})->{})", b, self.field_c(r, *i))
            }
            Place::Index { base, miss, .. } => {
                let bt = self.place_ty(base);
                let b = self.place_ptr(base, temps, pos, pre, line, skip);
                let i = temps[*pos].clone();
                *pos += 1;
                let (bp, ep) = (self.tmp(), self.tmp());
                let bc = self.ct(bt);
                match *self.p.types.get(bt) {
                    Ty::Array(e) => {
                        let ec = self.ct(e);
                        let sh = self.rt_fn(e);
                        let rl = self.rl_fn(e);
                        let err = self.index_err(&i, &format!("ppl_vec_len(*{})", bp), line);
                        let m = self.on_miss(*miss, err, line, skip);
                        let _ = write!(
                            pre,
                            "{bc} *{bp} = {b}; ppl_vec_own({bp}, sizeof({ec}), 0, {sh}, {rl}); {ec} *{ep} = ({ec} *)ppl_vec_at(*{bp}, {i}, sizeof({ec})); if (!{ep}) {m} "
                        );
                    }
                    Ty::Fixed(e, n) => {
                        let ec = self.ct(e);
                        let err = self.index_err(&i, &format!("INT64_C({})", n), line);
                        let m = self.on_miss(*miss, err, line, skip);
                        let _ = write!(
                            pre,
                            "{bc} *{bp} = {b}; {ec} *{ep} = ({i} >= 0 && {i} < {n}) ? &{bp}->a[{i}] : NULL; if (!{ep}) {m} "
                        );
                    }
                    Ty::Map(k, v) => {
                        let d = self.map_desc(bt);
                        let vc = self.ct(v);
                        let en = format!("ppl_me_{}", bt.0);
                        if *miss == Miss::Proven {
                            let f = self.tmp();
                            let _ = write!(
                                pre,
                                "{bc} *{bp} = {b}; bool {f}; {vc} *{ep} = &(({en} *)ppl_map_slot({bp}, &{d}, &{i}, &{f}))->v; "
                            );
                        } else {
                            let j = self.tmp();
                            let err = self.key_err(&i, k, line);
                            let m = self.on_miss(*miss, err, line, skip);
                            let _ = write!(
                                pre,
                                "{bc} *{bp} = {b}; ppl_map_own({bp}, &{d}, 0); int64_t {j} = ppl_map_find(*{bp}, &{d}, &{i}); if ({j} < 0) {m} {vc} *{ep} = &(({en} *)ppl_mdata(*{bp}))[{j}].v; "
                            );
                        }
                    }
                    ref other => unreachable!("index into {:?}", other),
                }
                ep
            }
        }
    }

    /// Everything needed before writing through a place with an index:
    /// the setup code and a pointer variable to write through.
    pub(crate) fn index_place(
        &mut self,
        place: &Place,
        line: i64,
        skip: Option<u32>,
    ) -> (String, String) {
        let mut pre = String::new();
        let mut temps = vec![];
        self.place_temps(place, &mut pre, &mut temps);
        let mut pos = 0;
        let ptr = self.place_ptr(place, &temps, &mut pos, &mut pre, line, skip);
        (pre, ptr)
    }

    // ---------------------------------------------------------------- expressions

    /// `[a, b]` as an array or a fixed-size array; a value the code holds.
    pub(crate) fn array_lit(&mut self, items: &[Expr], ty: TyId) -> String {
        let e = self.elem_ty(ty);
        let ec = self.ct(e);
        let r = self.tmp();
        let fixed = matches!(self.p.types.get(ty), Ty::Fixed(..));
        if items.is_empty() && !fixed {
            return "((ppl_vec){0})".into();
        }
        let refs: Vec<&Expr> = items.iter().collect();
        let order: Vec<usize> = (0..refs.len()).collect();
        let (pre, v) = self.operands_first(&refs, &order);
        let d = self.tmp();
        let mut s = if fixed {
            let xc = self.ct(ty);
            format!("({{ {pre}{xc} {r} = {{0}}; ")
        } else {
            format!(
                "({{ {pre}ppl_vec {r} = ppl_vec_new(sizeof({ec}), {}); {ec} *{d} = ({ec} *)({r}.h + 1); ",
                items.len()
            )
        };
        for (i, x) in items.iter().enumerate() {
            let c = self.conv_o(v[i].clone(), x.ty, e);
            if fixed {
                let _ = write!(s, "{r}.a[{i}] = {c}; ");
            } else {
                let _ = write!(s, "{d}[{i}] = {c}; ");
            }
        }
        let _ = write!(s, "{r}; }})");
        s
    }

    /// `[k => v]`, and `set(a, b)` when `values` is false; a value the code
    /// holds.
    pub(crate) fn map_lit(&mut self, pairs: &[(&Expr, Option<&Expr>)], ty: TyId) -> String {
        if pairs.is_empty() {
            return "((ppl_map){0})".into();
        }
        let (k, v) = match *self.p.types.get(ty) {
            Ty::Map(k, v) => (k, Some(v)),
            Ty::Set(e) => (e, None),
            ref other => unreachable!("a map literal of {:?}", other),
        };
        let d = self.map_desc(ty);
        let en = format!("ppl_me_{}", ty.0);
        let kc = self.ct(k);
        // Keys are borrowed (the map counts its own hold on a new key);
        // values are held, and the map takes them.
        let mut refs: Vec<&Expr> = vec![];
        let mut own = vec![];
        for (key, val) in pairs {
            refs.push(key);
            own.push(false);
            if let Some(x) = val {
                refs.push(x);
                own.push(true);
            }
        }
        let order: Vec<usize> = (0..refs.len()).collect();
        let (pre, ops) = self.operands_in(&refs, &order, &own);
        let (r, f) = (self.tmp(), self.tmp());
        let mut s = format!("({{ {pre}ppl_map {r} = {{0}}; bool {f}; ");
        let mut n = 0;
        for (key, val) in pairs {
            let kt = self.tmp();
            let c = self.conv_b(ops[n].clone(), key.ty, k);
            n += 1;
            let _ = write!(s, "{{ {kc} {kt} = {c}; ");
            match (val, v) {
                (Some(x), Some(v)) => {
                    let c = self.conv_o(ops[n].clone(), x.ty, v);
                    n += 1;
                    let y = self.tmp();
                    let rl = self.rl_code(&format!("{y}->v"), v);
                    let rl = if rl.is_empty() {
                        rl
                    } else {
                        format!("if (!{f}) {rl}")
                    };
                    let _ = write!(
                        s,
                        "{en} *{y} = ppl_map_slot(&{r}, &{d}, &{kt}, &{f}); {rl}{y}->v = {c}; "
                    );
                }
                _ => {
                    let _ = write!(s, "ppl_map_slot(&{r}, &{d}, &{kt}, &{f}); ");
                }
            }
            s.push_str("} ");
        }
        let _ = write!(s, "{r}; }})");
        s
    }

    /// `a[i]` read as a value.
    pub(crate) fn index_read(
        &mut self,
        object: &Expr,
        index: &Expr,
        proven: bool,
        ty: TyId,
        line: i64,
    ) -> String {
        let (pre, v) = self.operands(&[object, index]);
        let ot = object.ty;
        let oc = self.ct(ot);
        let (c, ep) = (self.tmp(), self.tmp());
        let mut s = format!("({{ {pre}{oc} {c} = {}; ", v[0]);
        let (elem, err) = match *self.p.types.get(ot) {
            Ty::Array(e) | Ty::Fixed(e, _) => {
                let ec = self.ct(e);
                let i = self.tmp();
                let ic = self.idx64(v[1].clone(), index.ty);
                let _ = write!(s, "int64_t {i} = {ic}; ");
                let n = match *self.p.types.get(ot) {
                    Ty::Fixed(_, n) => {
                        let _ = write!(
                            s,
                            "{ec} *{ep} = ({i} >= 0 && {i} < {n}) ? &{c}.a[{i}] : NULL; "
                        );
                        format!("INT64_C({})", n)
                    }
                    _ => {
                        let _ = write!(
                            s,
                            "{ec} *{ep} = ({ec} *)ppl_vec_at({c}, {i}, sizeof({ec})); "
                        );
                        format!("ppl_vec_len({})", c)
                    }
                };
                (
                    e,
                    if proven {
                        None
                    } else {
                        Some(self.index_err(&i, &n, line))
                    },
                )
            }
            Ty::Map(k, val) => {
                let d = self.map_desc(ot);
                let en = format!("ppl_me_{}", ot.0);
                let kc = self.ct(k);
                let vc = self.ct(val);
                let (kt, j) = (self.tmp(), self.tmp());
                let kv = self.conv_b(v[1].clone(), index.ty, k);
                let _ = write!(
                    s,
                    "{kc} {kt} = {kv}; int64_t {j} = ppl_map_find({c}, &{d}, &{kt}); {vc} *{ep} = {j} >= 0 ? &(({en} *)ppl_mdata({c}))[{j}].v : NULL; "
                );
                (
                    val,
                    if proven {
                        None
                    } else {
                        Some(self.key_err(&kt, k, line))
                    },
                )
            }
            ref other => unreachable!("index into {:?}", other),
        };
        match err {
            None => {
                // Borrowed from the collection.
                let value = self.conv_b(format!("(*{})", ep), elem, ty);
                let _ = write!(s, "if (!{ep}) ppl_index_bug({line}); {value}; }})");
            }
            Some(err) => {
                // A value the code holds: the element retained, or a new
                // error.
                let value = self.rt_val(format!("(*{})", ep), elem);
                let value = self.conv(value, elem, ty);
                let e = self.conv(err, Types::ERROR, ty);
                let _ = write!(s, "{ep} ? {value} : {e}; }})");
            }
        }
        s
    }

    /// The null member of `?T` as a value of type `ty`.
    pub(crate) fn null_of(&mut self, ty: TyId) -> String {
        self.conv("((uint8_t)0)".into(), Types::NULL, ty)
    }

    /// A method that reads a collection.
    /// Notes that local `l` takes the value of `e` next: when `e` is a
    /// `filter` or `slice` of an array and `l` keeps its value, the result
    /// may share its source's items rather than hold them.
    pub(crate) fn lend_to(&mut self, l: LocalId, e: &Expr) {
        self.lend_args = None;
        if !self.kept.contains(&l) || self.locals[l.0 as usize].1 != e.ty {
            return;
        }
        if let ExprKind::Coll(CollOp::Filter | CollOp::Slice, args) = &e.kind {
            if let Ty::Array(el) = *self.p.types.get(args[0].ty) {
                if args[0].ty == e.ty && self.managed(el) && self.lendable(el, &mut vec![]) {
                    self.lend_args = Some(args.as_ptr() as usize);
                }
            }
        }
    }

    /// Whether items of type `t` can be shared without being held: they
    /// hold only text, bytes and collections and records of those, never
    /// an object, a function, a resource or a thread, which have one
    /// holder or are traced by the cycle collector.
    fn lendable(&self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        if seen.contains(&t) {
            return true;
        }
        seen.push(t);
        let p = self.p;
        match p.types.get(t) {
            Ty::Bool
            | Ty::Int(_)
            | Ty::Float(_)
            | Ty::String
            | Ty::Bytes
            | Ty::Duration
            | Ty::Null
            | Ty::Undefined
            | Ty::Enum(_) => true,
            Ty::Record(r) => p.records[r.0 as usize]
                .fields
                .iter()
                .all(|f| self.lendable(f.ty, seen)),
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => self.lendable(*e, seen),
            Ty::Map(k, v) => self.lendable(*k, seen) && self.lendable(*v, seen),
            Ty::Union(ms) => ms.clone().iter().all(|&m| self.lendable(m, seen)),
            _ => false,
        }
    }

    pub(crate) fn coll(&mut self, op: CollOp, args: &[Expr], ty: TyId) -> String {
        let lend = self.lend_args == Some(args.as_ptr() as usize);
        if lend {
            self.lend_args = None;
        }
        let ot = args[0].ty;
        if op == CollOp::Len {
            if let Ty::Fixed(_, n) = self.p.types.get(ot) {
                let n = *n;
                let c = self.expr(&args[0]);
                return format!("((void)({}), INT64_C({}))", c, n);
            }
        }
        let refs: Vec<&Expr> = args.iter().collect();
        let (pre, v) = self.operands(&refs);
        let oc = self.ct(ot);
        let c = self.tmp();
        let mut s = format!("({{ {pre}{oc} {c} = {}; ", v[0]);
        let is_map = matches!(self.p.types.get(ot), Ty::Map(..) | Ty::Set(_));
        let code = if is_map {
            let d = self.map_desc(ot);
            let en = format!("ppl_me_{}", ot.0);
            let key_ty = match *self.p.types.get(ot) {
                Ty::Map(k, _) => k,
                Ty::Set(e) => e,
                _ => unreachable!(),
            };
            let key = |g: &mut Self, s: &mut String| -> String {
                let kt = g.tmp();
                let kc = g.ct(key_ty);
                let kv = g.conv_b(v[1].clone(), args[1].ty, key_ty);
                let _ = write!(s, "{kc} {kt} = {kv}; ");
                kt
            };
            match op {
                CollOp::Len => format!("ppl_map_len({})", c),
                CollOp::IsEmpty => format!("(ppl_map_len({}) == 0)", c),
                CollOp::Has => {
                    let k = key(self, &mut s);
                    format!("(ppl_map_find({c}, &{d}, &{k}) >= 0)")
                }
                CollOp::GetOr => {
                    let k = key(self, &mut s);
                    let vt = self.elem_ty(ot);
                    let dv = self.conv_b(v[2].clone(), args[2].ty, vt);
                    let j = self.tmp();
                    let _ = write!(s, "int64_t {j} = ppl_map_find({c}, &{d}, &{k}); ");
                    let got = self.conv_b(format!("(({en} *)ppl_mdata({c}))[{j}].v"), vt, ty);
                    let dv = self.conv_b(dv, vt, ty);
                    format!("{j} >= 0 ? {got} : {dv}")
                }
                CollOp::Keys | CollOp::ToArray => format!("ppl_map_list({c}, &{d}, false)"),
                CollOp::Values => format!("ppl_map_list({c}, &{d}, true)"),
                CollOp::Union | CollOp::Intersect | CollOp::Difference => {
                    let n = match op {
                        CollOp::Union => 0,
                        CollOp::Intersect => 1,
                        _ => 2,
                    };
                    format!("ppl_set_op({c}, {}, &{d}, {n})", v[1])
                }
                CollOp::Filter => {
                    let (_k, vt) = match *self.p.types.get(ot) {
                        Ty::Map(k, vt) => (k, vt),
                        _ => unreachable!(),
                    };
                    let (f, r, j, x, y, fr, pin) = (
                        self.tmp(),
                        self.tmp(),
                        self.tmp(),
                        self.tmp(),
                        self.tmp(),
                        self.tmp(),
                        self.tmp(),
                    );
                    // The function borrows the entry; the map is held.
                    let ka = format!("{x}->k");
                    let va = format!("{x}->v");
                    let call = self.call_known(&args[1], &f, &[ka, va]);
                    let sv = self.rt_val(format!("{x}->v"), vt);
                    // Held while the loop runs, so a change made by the
                    // function copies the map rather than moving entries.
                    let _ = write!(
                        s,
                        "ppl_fn {f} = {}; ppl_map {r} = {{NULL}}; bool {fr}; ppl_map {pin} = ppl_map_shared({c}); if ({pin}.h) {{ for (int64_t {j} = 0; {j} < {pin}.h->used; {j}++) {{ {en} *{x} = &(({en} *)ppl_mdata({pin}))[{j}]; if (!((ppl_eh *){x})->alive || !{call}) continue; {en} *{y} = ppl_map_slot(&{r}, &{d}, &{x}->k, &{fr}); {y}->v = {sv}; }} }} ppl_map_rl(&{pin}, &{d}); ",
                        v[1]
                    );
                    r
                }
                other => unreachable!("{:?} on a map", other),
            }
        } else {
            let e = self.elem_ty(ot);
            let ec = self.ct(e);
            let (data, n) = self.seq_view(&c, ot);
            match op {
                CollOp::Len => n,
                CollOp::IsEmpty => format!("({} == 0)", n),
                CollOp::First | CollOp::Last | CollOp::Get => {
                    let i = match op {
                        CollOp::First => "0".to_string(),
                        CollOp::Last => format!("{} - 1", n),
                        _ => self.idx64(v[1].clone(), args[1].ty),
                    };
                    let (it, ep) = (self.tmp(), self.tmp());
                    let _ = write!(s, "int64_t {it} = {i}; {ec} *{ep} = ({it} >= 0 && {it} < {n}) ? &(({ec} *){data})[{it}] : NULL; ");
                    let got = self.conv_b(format!("(*{})", ep), e, ty);
                    let none = self.null_of(ty);
                    format!("{ep} ? {got} : {none}")
                }
                CollOp::Contains | CollOp::IndexOf => {
                    let x = self.tmp();
                    let xv = self.conv_b(v[1].clone(), args[1].ty, e);
                    let eqp = self.eqp_fn(e);
                    let j = self.tmp();
                    let _ = write!(s, "{ec} {x} = {xv}; int64_t {j} = ppl_seq_find({data}, {n}, sizeof({ec}), &{x}, {eqp}); ");
                    if op == CollOp::Contains {
                        format!("({} >= 0)", j)
                    } else {
                        let got = self.conv(j.clone(), Types::INT, ty);
                        let none = self.null_of(ty);
                        format!("{j} >= 0 ? {got} : {none}")
                    }
                }
                CollOp::Slice => {
                    let mut start = self.idx64(v[1].clone(), args[1].ty);
                    if from_end(&args[1]) {
                        start = format!("(({n}) - ({start}))");
                    }
                    let et = args[2].ty;
                    let end = self.tmp();
                    let endc = self.ct(et);
                    let _ = write!(s, "{endc} {end} = {}; ", v[2]);
                    let (has, val) = if self.p.types.is_union(et) {
                        (
                            format!("{end}.tag != {}", Types::NULL.0),
                            format!(
                                "({end}.tag != {} ? {end}.u.m{} : 0)",
                                Types::NULL.0,
                                Types::INT.0
                            ),
                        )
                    } else if et == Types::NULL {
                        ("false".into(), "0".into())
                    } else if from_end(&args[2]) {
                        ("true".into(), format!("(({n}) - ({end}))"))
                    } else {
                        ("true".into(), self.idx64(end.clone(), et))
                    };
                    let sh = self.rt_fn(e);
                    if lend {
                        format!(
                            "ppl_vec_slice_lend({c}, sizeof({ec}), {start}, {has}, {val}, {sh})"
                        )
                    } else {
                        format!(
                            "ppl_seq_slice({data}, {n}, sizeof({ec}), {start}, {has}, {val}, {sh})"
                        )
                    }
                }
                CollOp::Sorted | CollOp::Reversed => {
                    let sh = self.rt_fn(e);
                    let r = self.tmp();
                    let _ = write!(s, "ppl_vec {r} = ppl_seq_slice({data}, {n}, sizeof({ec}), 0, false, 0, {sh}); ");
                    if op == CollOp::Sorted && args.len() == 2 {
                        let by = self.by_cmp(e, &args[1]);
                        let f = self.tmp();
                        let _ = write!(
                            s,
                            "ppl_fn {f} = {}; {}(ppl_vdata({r}), ppl_vec_len({r}), sizeof({ec}), {by}, &{f}); ",
                            v[1],
                            self.sort_fn(&args[1])
                        );
                    } else if op == CollOp::Sorted {
                        let cmp = self.cmp_fn(e);
                        let _ = write!(
                            s,
                            "ppl_sort_in(ppl_vdata({r}), ppl_vec_len({r}), sizeof({ec}), {cmp}); "
                        );
                    } else {
                        let _ = write!(
                            s,
                            "ppl_reverse(ppl_vdata({r}), ppl_vec_len({r}), sizeof({ec})); "
                        );
                    }
                    r
                }
                CollOp::Join => format!("ppl_seq_join({data}, {n}, {})", v[1]),
                CollOp::MapFn
                | CollOp::Filter
                | CollOp::Reduce
                | CollOp::Find
                | CollOp::Any
                | CollOp::All => self.seq_fn_op(op, args, &v, &c, ty, lend, &mut s),
                other => unreachable!("{:?} on an array", other),
            }
        };
        let _ = write!(s, "{}; }})", code);
        s
    }

    /// `map`, `filter`, `reduce`, `find`, `any` and `all` on an array:
    /// a loop that calls the function value on each item. The array is
    /// held while the loop runs, so a change made through another path
    /// copies it rather than moving the items under the loop.
    fn seq_fn_op(
        &mut self,
        op: CollOp,
        args: &[Expr],
        v: &[String],
        c: &str,
        ty: TyId,
        lend: bool,
        s: &mut String,
    ) -> String {
        let ot = args[0].ty;
        let e = self.elem_ty(ot);
        let ec = self.ct(e);
        let is_vec = matches!(self.p.types.get(ot), Ty::Array(_));
        let pin = self.tmp();
        let src = if is_vec { pin.clone() } else { c.to_string() };
        let (data, n) = self.seq_view(&src, ot);
        let fi = args.len() - 1;
        let fty = args[fi].ty;
        let (f, xp, end) = (self.tmp(), self.tmp(), self.tmp());
        // Each item is read where it is, through a pointer, rather than
        // copied out first.
        let x = format!("(*{xp})");
        // The function borrows each element. An array is held
        // while the loop runs, so a change the function makes copies it;
        // a fixed-size array is not, so each element is held for the call.
        let lend_fixed = !is_vec && self.managed(e);
        let caps = self.hoist_caps(&args[fi], &f);
        let call = if lend_fixed {
            let h = self.tmp();
            let held = self.rt_val(x.clone(), e);
            let inner = self.call_known(&args[fi], &f, std::slice::from_ref(&h));
            let rl = self.rl_code(&h, e);
            let rt = self.ct(self.fn_ret(fty));
            let r = self.tmp();
            if rt == "void" {
                format!("({{ {ec} {h} = {held}; {inner}; {rl}}})")
            } else {
                format!("({{ {ec} {h} = {held}; {rt} {r} = {inner}; {rl}{r}; }})")
            }
        } else {
            self.call_known(&args[fi], &f, std::slice::from_ref(&x))
        };
        let _ = write!(s, "ppl_fn {f} = {}; {caps}", v[fi]);
        if is_vec {
            let _ = write!(s, "ppl_vec {pin} = ppl_vec_shared({c}); ");
        }
        let r = self.tmp();
        let head = format!(
            "{ec} *{xp} = ({ec} *){data}; {ec} *{end} = {xp} + {n}; for (; {xp} < {end}; {xp}++) {{ "
        );
        match op {
            CollOp::MapFn => {
                let u = self.elem_ty(ty);
                let uc = self.ct(u);
                let sh = self.rt_fn(u);
                let rl = self.rl_fn(u);
                let y = self.tmp();
                let _ = write!(s, "ppl_vec {r} = {{NULL}}; {head}{uc} {y} = {call}; *({uc} *)ppl_vec_push(&{r}, sizeof({uc}), {sh}, {rl}) = {y}; }} ");
            }
            CollOp::Filter => {
                let sh = self.rt_fn(e);
                let rl = self.rl_fn(e);
                // For a local that keeps the result, the items are copied
                // without being held, and the result may go on sharing
                // them with the array's block.
                let lend = lend && is_vec;
                let sx = if lend {
                    x.clone()
                } else {
                    self.rt_val(x.clone(), e)
                };
                let _ = write!(s, "ppl_vec {r} = {{NULL}}; {head}if ({call}) *({ec} *)ppl_vec_push(&{r}, sizeof({ec}), {sh}, {rl}) = {sx}; }} ");
                if lend {
                    let _ = write!(
                        s,
                        "{r} = ppl_vec_lend({r}, &{pin}, sizeof({ec}), {sh}, {rl}); "
                    );
                    return r;
                }
            }
            CollOp::Reduce => {
                let ac = self.ct(ty);
                let start = self.rt_val(v[1].clone(), args[1].ty);
                let start = self.conv(start, args[1].ty, ty);
                // The function borrows the total so far and the element;
                // its result replaces the total, which is let go of.
                let call = if lend_fixed {
                    let h = self.tmp();
                    let held = self.rt_val(x.clone(), e);
                    let inner = self.call_known(&args[fi], &f, &[r.clone(), h.clone()]);
                    let rl = self.rl_code(&h, e);
                    let t = self.tmp();
                    format!("({{ {ec} {h} = {held}; {ac} {t} = {inner}; {rl}{t}; }})")
                } else {
                    self.call_known(&args[fi], &f, &[r.clone(), x.clone()])
                };
                let n2 = self.tmp();
                let rl = self.rl_code(&r, ty);
                let _ = write!(
                    s,
                    "{ac} {r} = {start}; {head}{ac} {n2} = {call}; {rl}{r} = {n2}; }} "
                );
            }
            CollOp::Find => {
                let rc = self.ct(ty);
                let none = self.null_of(ty);
                let got = self.rt_val(x.clone(), e);
                let got = self.conv(got, e, ty);
                let _ = write!(
                    s,
                    "{rc} {r} = {none}; {head}if ({call}) {{ {r} = {got}; break; }} }} "
                );
            }
            CollOp::Any | CollOp::All => {
                let (init, test, set) = if op == CollOp::Any {
                    ("false", "", "true")
                } else {
                    ("true", "!", "false")
                };
                let _ = write!(
                    s,
                    "bool {r} = {init}; {head}if ({test}{call}) {{ {r} = {set}; break; }} }} "
                );
            }
            other => unreachable!("{:?} with a function", other),
        }
        if is_vec {
            let rl = self.rl_fn(e);
            let _ = write!(s, "ppl_vec_rl(&{pin}, sizeof({ec}), {rl}); ");
        }
        r
    }

    /// A method that changes the collection in a place.
    pub(crate) fn coll_mut(
        &mut self,
        place: &Place,
        op: CollOp,
        args: &[Expr],
        ty: TyId,
        line: i64,
    ) -> String {
        let pt = self.place_ty(place);
        let mut pre = String::new();
        let mut temps = vec![];
        self.place_temps(place, &mut pre, &mut temps);
        // The arguments run before the collection is changed, and are
        // held until the statement ends; a value stored is taken out.
        let mut av = vec![];
        for a in args {
            let c = self.owned(a);
            let (code, var) = self.pool_var(c, a.ty);
            let _ = write!(pre, "{code}; ");
            av.push(var);
        }
        let mut pos = 0;
        let ptr = self.place_ptr(place, &temps, &mut pos, &mut pre, line, None);
        let pc = self.ct(pt);
        let p = self.tmp();
        let _ = write!(pre, "{pc} *{p} = {ptr}; ");
        let code = match *self.p.types.get(pt) {
            Ty::Array(e) | Ty::Fixed(e, _) => {
                let fixed = matches!(self.p.types.get(pt), Ty::Fixed(..));
                let ec = self.ct(e);
                let sh = self.rt_fn(e);
                let rl = self.rl_fn(e);
                let sh = format!("{}, {}", sh, rl);
                match op {
                    CollOp::Push => {
                        for (a, t) in args.iter().zip(&av) {
                            let c = self.take(t, a.ty);
                            let c = self.conv_o(c, a.ty, e);
                            let _ = write!(
                                pre,
                                "*({ec} *)ppl_vec_push({p}, sizeof({ec}), {sh}) = {c}; "
                            );
                        }
                        "(void)0".to_string()
                    }
                    CollOp::PushAll => {
                        // The array is held while its items are added, so it may be the
                        // one that grows.
                        let i = self.tmp();
                        let v = &av[0];
                        let c = self.rt_val(format!("(({ec} *)ppl_vdata({v}))[{i}]"), e);
                        let _ = write!(
                            pre,
                            "for (int64_t {i} = 0; {i} < ppl_vec_len({v}); {i}++) *({ec} *)ppl_vec_push({p}, sizeof({ec}), {sh}) = {c}; "
                        );
                        "(void)0".to_string()
                    }
                    CollOp::Insert => {
                        let i = self.idx64(av[0].clone(), args[0].ty);
                        let c = self.take(&av[1], args[1].ty);
                        let c = self.conv_o(c, args[1].ty, e);
                        format!("(void)(*({ec} *)ppl_vec_insert({p}, sizeof({ec}), {i}, {sh}, {line}) = {c})")
                    }
                    CollOp::Remove => {
                        let i = self.idx64(av[0].clone(), args[0].ty);
                        let r = self.tmp();
                        let _ = write!(pre, "{ec} {r}; ppl_vec_remove({p}, sizeof({ec}), {i}, &{r}, {sh}, {line}); ");
                        self.conv(r, e, ty)
                    }
                    CollOp::Pop => {
                        let r = self.tmp();
                        let _ = write!(
                            pre,
                            "{ec} *{r} = ({ec} *)ppl_vec_pop({p}, sizeof({ec}), {sh}); "
                        );
                        let got = self.conv(format!("(*{})", r), e, ty);
                        let none = self.null_of(ty);
                        format!("{r} ? {got} : {none}")
                    }
                    CollOp::Clear => {
                        format!("ppl_vec_clear({p}, sizeof({ec}), {rl})")
                    }
                    CollOp::Truncate => {
                        let n = self.idx64(av[0].clone(), args[0].ty);
                        format!("ppl_vec_truncate({p}, sizeof({ec}), {n}, {sh}, {line})")
                    }
                    CollOp::Sort | CollOp::Reverse => {
                        // A sort runs code of the program for each
                        // comparison, so it holds the array it sorts: if
                        // that code changes the array, the change goes to a
                        // copy.
                        let pin = (op == CollOp::Sort && !fixed).then(|| self.tmp());
                        let (data, n) = if fixed {
                            let Ty::Fixed(_, n) = *self.p.types.get(pt) else {
                                unreachable!()
                            };
                            (format!("((char *){}->a)", p), format!("INT64_C({})", n))
                        } else if let Some(pin) = &pin {
                            let _ = write!(
                                pre,
                                "ppl_vec_own_order({p}, sizeof({ec}), {sh}); ppl_vec {pin} = ppl_vec_shared(*{p}); "
                            );
                            (format!("ppl_vdata({pin})"), format!("ppl_vec_len({pin})"))
                        } else {
                            let _ = write!(pre, "ppl_vec_own_order({p}, sizeof({ec}), {sh}); ");
                            (format!("ppl_vdata(*{})", p), format!("ppl_vec_len(*{})", p))
                        };
                        let run = if op == CollOp::Sort && !args.is_empty() {
                            let by = self.by_cmp(e, &args[0]);
                            let sf = self.sort_fn(&args[0]);
                            format!("{sf}({data}, {n}, sizeof({ec}), {by}, &{})", av[0])
                        } else if op == CollOp::Sort {
                            let cmp = self.cmp_fn(e);
                            format!("ppl_sort_in({data}, {n}, sizeof({ec}), {cmp})")
                        } else {
                            format!("ppl_reverse({data}, {n}, sizeof({ec}))")
                        };
                        match pin {
                            Some(pin) => {
                                let rl = self.rl_code(&pin, pt);
                                format!("({{ {run}; {rl}}})")
                            }
                            None => run,
                        }
                    }
                    other => unreachable!("{:?} on an array", other),
                }
            }
            Ty::Map(k, v) => {
                let d = self.map_desc(pt);
                match op {
                    CollOp::Clear => format!("ppl_map_clear({p}, &{d})"),
                    CollOp::Remove => {
                        let kt = self.tmp();
                        let kc = self.ct(k);
                        let kv = self.conv_b(av[0].clone(), args[0].ty, k);
                        let vc = self.ct(v);
                        let out = self.tmp();
                        let _ = write!(pre, "{kc} {kt} = {kv}; {vc} {out}; ");
                        let got = self.conv(out.clone(), v, ty);
                        let none = self.null_of(ty);
                        format!("ppl_map_del({p}, &{d}, &{kt}, &{out}) ? {got} : {none}")
                    }
                    other => unreachable!("{:?} on a map", other),
                }
            }
            Ty::Set(e) => {
                let d = self.map_desc(pt);
                if op == CollOp::Clear {
                    format!("ppl_map_clear({p}, &{d})")
                } else {
                    let kt = self.tmp();
                    let kc = self.ct(e);
                    let kv = self.conv_b(av[0].clone(), args[0].ty, e);
                    let _ = write!(pre, "{kc} {kt} = {kv}; ");
                    match op {
                        CollOp::Remove => format!("ppl_map_del({p}, &{d}, &{kt}, NULL)"),
                        CollOp::Add => {
                            let f = self.tmp();
                            let _ = write!(pre, "bool {f}; ppl_map_slot({p}, &{d}, &{kt}, &{f}); ");
                            f
                        }
                        other => unreachable!("{:?} on a set", other),
                    }
                }
            }
            ref other => unreachable!("a changing method on {:?}", other),
        };
        format!("({{ {pre}{code}; }})")
    }

    /// The zero value of a fixed-size array.
    pub(crate) fn zero(&mut self, ty: TyId) -> String {
        let c = self.ct(ty);
        format!("(({}){{0}})", c)
    }

    /// A fixed-size array with every element set to `x`; a value the code
    /// holds.
    pub(crate) fn fill(&mut self, x: &Expr, ty: TyId) -> String {
        let Ty::Fixed(e, n) = *self.p.types.get(ty) else {
            unreachable!("only a fixed-size array is filled")
        };
        let (c, ec) = (self.ct(ty), self.ct(e));
        let (r, v, i) = (self.tmp(), self.tmp(), self.tmp());
        let first = self.owned_to(x, e);
        let each = self.rt_val(v.clone(), e);
        let rl = self.rl_code(&v, e);
        format!(
            "({{ {c} {r}; {ec} {v} = {first}; for (int64_t {i} = 0; {i} < {n}; {i}++) {r}.a[{i}] = {each}; {rl}{r}; }})"
        )
    }
}

/// A slice's bound written `^n`, counted from the end (Numeric work, A1).
pub(crate) fn from_end(x: &Expr) -> bool {
    matches!(x.kind, ExprKind::Builtin(Builtin::FromEnd, _))
}
