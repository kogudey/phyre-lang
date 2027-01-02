//! Function values (sections 10.4 and 10.5).
//!
//! A function value is a `ppl_fn`: a code pointer and an environment. The
//! code always takes the environment first, then the arguments. A named
//! function gets a small wrapper that ignores the environment; a closure
//! gets a trampoline that unpacks the captured values from its
//! environment and calls the lifted function.

use crate::{wrap, Gen};
use ppl_sema::hir::*;
use ppl_sema::types::{Ty, TyId};

/// A record with more bytes than this is passed by pointer when it can be;
/// a smaller one is as cheap to copy as to read through a pointer.
const LARGE_RECORD: u64 = 32;

impl<'a> Gen<'a> {
    /// The result type of a function type.
    pub(crate) fn fn_ret(&self, t: TyId) -> TyId {
        let Ty::Func(_, r, _) = self.p.types.get(t) else {
            unreachable!("not a function type")
        };
        *r
    }

    /// The C return type and parameter types of a function type.
    fn fn_c_sig(&mut self, t: TyId) -> (String, Vec<String>) {
        let Ty::Func(ps, r, _) = self.p.types.get(t).clone() else {
            unreachable!("not a function type")
        };
        let rc = self.ct(r);
        let pcs = ps.iter().map(|&p| self.ct(p)).collect();
        (rc, pcs)
    }

    /// Whether parameter `j` of `f` is lent: the caller keeps
    /// the argument alive and lets go of it, so neither side counts it.
    /// A parameter is lent when it holds something counted, is never
    /// written in the function (assigned, changed in place, moved or
    /// passed to `out`), holds no resource, and does not take a captured
    /// value. Functions of the runtime and of C keep their own rules.
    pub(crate) fn lends(&self, f: FnId, j: usize) -> bool {
        let p = self.p;
        self.only_read(f, j) && p.fns[f.0 as usize].params.get(j).is_some_and(|x| self.managed(x.ty))
    }

    /// Whether parameter `j` of `f` gets a pointer to the caller's record
    /// instead of a copy (section 9.1): a large record that the function
    /// never writes. Nothing else can write it during the call either: the
    /// pointer is to a local of the caller or to a copy made for the call.
    pub(crate) fn by_ref(&self, f: FnId, j: usize) -> bool {
        let p = self.p;
        self.only_read(f, j)
            && p.fns[f.0 as usize].params.get(j).is_some_and(|x| {
                matches!(p.types.get(x.ty), Ty::Record(_)) && self.c_size(x.ty) > LARGE_RECORD
            })
    }

    /// About how many bytes a value of type `t` takes.
    fn c_size(&self, t: TyId) -> u64 {
        match self.p.types.get(t) {
            Ty::Bool => 1,
            Ty::String | Ty::Bytes => 24,
            Ty::Fixed(e, n) => self.c_size(*e).saturating_mul(*n),
            Ty::Union(ms) => 8 + ms.iter().map(|&m| self.c_size(m)).max().unwrap_or(0),
            Ty::Record(r) => {
                let fs = &self.p.records[r.0 as usize].fields;
                fs.iter().fold(0, |n, f| self.c_size(f.ty).saturating_add(n))
            }
            _ => 8,
        }
    }

    /// The argument `code` for parameter `j` of the function `call_target`
    /// gives for `f`: a pointer when the parameter takes one. A value that
    /// is not a local goes into a copy that lasts for the call.
    pub(crate) fn pass(&mut self, f: FnId, j: usize, code: String, t: TyId) -> String {
        if !self.by_ref(f, j) {
            return code;
        }
        if self.locals.iter().any(|(n, _)| *n == code) {
            format!("&{code}")
        } else {
            format!("({}[1]){{ {code} }}", self.ct(t))
        }
    }

    /// Whether `f` only reads its parameter `j`, which is its own code's.
    fn only_read(&self, f: FnId, j: usize) -> bool {
        let p = self.p;
        let fun = &p.fns[f.0 as usize];
        if fun.no_body || fun.extern_c.is_some() || p.c_imports.contains_key(&f.0) {
            return false;
        }
        let Some(param) = fun.params.get(j) else {
            return false;
        };
        let caps = self.uses.captures.get(&f).copied().unwrap_or(0);
        j >= caps
            && !param.moved
            && !p.types.holds_resource(param.ty)
            && !matches!(p.types.get(param.ty), Ty::Handle(..))
            && !self.uses.written[f.0 as usize].contains(&param.local)
    }

    /// The C function that runs `f`'s code with its lent parameters.
    pub(crate) fn fn_b_name(&self, f: FnId) -> String {
        format!("{}_b", self.fn_c_name(f))
    }

    /// The name to call `f` by, and for each argument whether it is lent.
    pub(crate) fn call_target(&self, f: FnId, n: usize) -> (String, Vec<bool>) {
        let lend: Vec<bool> = (0..n).map(|j| self.lends(f, j)).collect();
        if (0..n).any(|j| lend[j] || self.by_ref(f, j)) {
            (self.fn_b_name(f), lend)
        } else {
            (self.fn_c_name(f), lend)
        }
    }

    /// `static R name(void *env, P0 a0, …)` with the body's call to `callee`.
    /// A function value lends its arguments: `a{i}` is passed
    /// as it is to a lent parameter and retained for one that holds.
    #[allow(clippy::too_many_arguments)]
    fn tramp(
        &mut self,
        name: &str,
        rc: &str,
        own: &[String],
        pre: &str,
        callee: &str,
        front: &[String],
        arg_code: &[String],
    ) {
        let mut ps = vec!["void *env".to_string()];
        for (i, c) in own.iter().enumerate() {
            ps.push(format!("{} a{}", c, i));
        }
        let mut args: Vec<String> = front.to_vec();
        args.extend(arg_code.iter().cloned());
        let call = format!("{}({})", callee, args.join(", "));
        let body = if rc == "void" {
            format!("{};", call)
        } else {
            format!("return {};", call)
        };
        self.helpers_out.push_str(&format!(
            "PPL_UNUSED static {} {}({}) {{\n    (void)env;\n    {}{}\n}}\n",
            rc,
            name,
            ps.join(", "),
            pre,
            body
        ));
    }

    pub(crate) fn fn_ref(&mut self, f: FnId, t: TyId) -> String {
        let name = format!("ppl_fw_{}", f.0);
        if self.done.insert(name.clone()) {
            let (rc, own) = self.fn_c_sig(t);
            let (callee, codes) = self.value_args(f, t, 0);
            self.tramp(&name, &rc, &own, "", &callee, &[], &codes);
        }
        format!("((ppl_fn){{ (ppl_fnptr){}, NULL }})", name)
    }

    pub(crate) fn closure(&mut self, f: FnId, captures: &[Expr], e: &Expr) -> String {
        let name = format!("ppl_cl_{}", f.0);
        let env = format!("ppl_env_{}", f.0);
        if self.done.insert(name.clone()) {
            let (rc, own) = self.fn_c_sig(e.ty);
            let mut fields = String::new();
            for (i, c) in captures.iter().enumerate() {
                let ct = self.ct(c.ty);
                fields.push_str(&format!(" {} c{};", ct, i));
            }
            let (callee, codes) = self.value_args(f, e.ty, captures.len());
            // The lifted function holds its captured values, so each one
            // it gets is retained; the environment keeps its own.
            let mut front = vec![];
            for (i, c) in captures.iter().enumerate() {
                front.push(self.rt_val(format!("e->c{}", i), c.ty));
            }
            let pre = if captures.is_empty() {
                String::new()
            } else {
                self.helpers_out.push_str(&format!(
                    "typedef struct {{ ppl_env h;{} }} {};\n",
                    fields, env
                ));
                // Lets go of the captures, and walks the objects in them
                // for the cycle check.
                let mut drop = String::new();
                let mut trace = String::new();
                for (i, c) in captures.iter().enumerate() {
                    if self.managed(c.ty) {
                        let rl = self.rl_fn(c.ty);
                        drop.push_str(&format!("    {}(&e->c{});\n", rl, i));
                    }
                    if self.holds_obj(c.ty) {
                        let tr = self.tr_fn(c.ty);
                        trace.push_str(&format!("    {}(&e->c{}, v);\n", tr, i));
                    }
                }
                self.helpers_out.push_str(&format!(
                    "PPL_UNUSED static void ppl_envdrop_{n}(void *p) {{\n    {env} *e = p;\n    (void)e;\n{drop}}}\n\nPPL_UNUSED static void ppl_envtrace_{n}(void *p, ppl_visit v) {{\n    {env} *e = p;\n    (void)e;\n    (void)v;\n{trace}}}\n\n",
                    n = f.0
                ));
                format!("{} *e = env;\n    ", env)
            };
            self.tramp(&name, &rc, &own, &pre, &callee, &front, &codes);
        }
        if captures.is_empty() {
            return format!("((ppl_fn){{ (ppl_fnptr){}, NULL }})", name);
        }
        let refs: Vec<&Expr> = captures.iter().collect();
        let order: Vec<usize> = (0..captures.len()).collect();
        let (pre, v) = self.operands_first(&refs, &order);
        let ev = self.tmp();
        let mut s = format!(
            "{env} *{ev} = ppl_alloc(sizeof *{ev}); {ev}->h.rc = 1; {ev}->h.drop = ppl_envdrop_{n}; {ev}->h.trace = ppl_envtrace_{n}; ",
            n = f.0
        );
        for (i, _) in captures.iter().enumerate() {
            s.push_str(&format!("{}->c{} = {}; ", ev, i, v[i]));
        }
        format!(
            "({{ {}{}(ppl_fn){{ (ppl_fnptr){}, {} }}; }})",
            pre, s, name, ev
        )
    }

    /// For a function value made from `f`, whose parameters from `skip`
    /// on take the value's arguments: the C function to call, and the code
    /// for each argument `a{i}`, which the value lends.
    fn value_args(&mut self, f: FnId, fty: TyId, skip: usize) -> (String, Vec<String>) {
        let Ty::Func(ps, _, _) = self.p.types.get(fty).clone() else {
            unreachable!("not a function type")
        };
        let n = self.p.fns[f.0 as usize].params.len();
        let (callee, lend) = self.call_target(f, n);
        let codes = ps
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let a = format!("a{}", i);
                let a = if lend.get(skip + i).copied().unwrap_or(false) {
                    a
                } else {
                    self.rt_val(a, t)
                };
                self.pass(f, skip + i, a, t)
            })
            .collect();
        (callee, codes)
    }

    /// A call of the function value in the C variable `fv`; the arguments
    /// are lent.
    pub(crate) fn call_fn_c(&mut self, fv: &str, fty: TyId, args: &[String]) -> String {
        let (rc, own) = self.fn_c_sig(fty);
        let mut ps = vec!["void *".to_string()];
        ps.extend(own);
        let mut call_args = vec![format!("{}.env", fv)];
        call_args.extend(args.iter().cloned());
        format!(
            "(({} (*)({})){}.fn)({})",
            rc,
            ps.join(", "),
            fv,
            call_args.join(", ")
        )
    }

    /// The function behind a function value written in place: a closure
    /// or a named function, and how many captured values it takes first.
    fn known_fn(&self, fe: &Expr) -> Option<(FnId, usize)> {
        let (f, caps) = match &fe.kind {
            ExprKind::FnRef(f) => (*f, 0),
            ExprKind::Closure { f, captures } => (*f, captures.len()),
            _ => return None,
        };
        let fun = &self.p.fns[f.0 as usize];
        let plain = !fun.no_body && fun.extern_c.is_none() && !self.p.c_imports.contains_key(&f.0);
        plain.then_some((f, caps))
    }

    /// A call of the code behind the function value in the C variable `fv`
    /// with lent `args`, straight to the function when the value is written
    /// in place (a closure or a named function), so the C compiler can
    /// build it into the loop; otherwise through the value.
    pub(crate) fn call_known(&mut self, fe: &Expr, fv: &str, args: &[String]) -> String {
        match self.direct_call(fe, fv, args) {
            Some(c) => c,
            None => self.call_fn_c(fv, fe.ty, args),
        }
    }

    /// Reads the captured values of the closure `fe`, held in the C
    /// variable `fv`, into C locals, for a loop that calls it many times:
    /// the C compiler cannot tell that the closure's block does not change
    /// while the loop stores items, so it would read them again for each
    /// item. A closure's captured values never change once it is
    /// made, and the loop holds the closure, so the copies stay good. The
    /// declarations go after `fv` is set.
    pub(crate) fn hoist_caps(&mut self, fe: &Expr, fv: &str) -> String {
        let Some((f, caps)) = self.known_fn(fe) else {
            return String::new();
        };
        if caps == 0 {
            return String::new();
        }
        let p = self.p;
        let fun = &p.fns[f.0 as usize];
        let mut decl = String::new();
        let mut names = vec![];
        for (i, param) in fun.params.iter().enumerate().take(caps) {
            let n = self.tmp();
            let c = self.ct(param.ty);
            decl.push_str(&format!(
                "{c} {n} = ((ppl_env_{} *)({fv}).env)->c{i}; ",
                f.0
            ));
            names.push(n);
        }
        self.hoisted.insert(fv.to_string(), names);
        decl
    }

    fn direct_call(&mut self, fe: &Expr, fv: &str, args: &[String]) -> Option<String> {
        let (f, caps) = self.known_fn(fe)?;
        let Ty::Func(ps, r, _) = self.p.types.get(fe.ty).clone() else {
            return None;
        };
        let p = self.p;
        let fun = &p.fns[f.0 as usize];
        if fun.params.len() != caps + ps.len() || ps.len() != args.len() {
            return None;
        }
        if self.ct(fun.ret) != self.ct(r)
            || ps
                .iter()
                .zip(&fun.params[caps..])
                .any(|(&a, b)| self.ct(a) != self.ct(b.ty))
        {
            return None;
        }
        let (callee, lend) = self.call_target(f, fun.params.len());
        let mut xs = vec![];
        let hoisted = self.hoisted.get(fv).cloned();
        for (i, param) in fun.params.iter().enumerate().take(caps) {
            let c = match &hoisted {
                Some(h) => h[i].clone(),
                None => format!("((ppl_env_{} *)({}).env)->c{}", f.0, fv, i),
            };
            xs.push(self.rt_val(c, param.ty));
        }
        for (i, a) in args.iter().enumerate() {
            let a = if lend[caps + i] {
                a.clone()
            } else {
                self.rt_val(a.clone(), ps[i])
            };
            let a = self.pass(f, caps + i, a, ps[i]);
            xs.push(a);
        }
        Some(format!("{}({})", callee, xs.join(", ")))
    }

    /// A `less` for `ppl_sort_ctx` that calls a `fn(T, T): int` passed
    /// as the context; it calls the function's code itself when the value
    /// `fe` is written in place.
    pub(crate) fn by_cmp(&mut self, e: TyId, fe: &Expr) -> String {
        let known = self.known_fn(fe).map(|(f, _)| f);
        let name = match known {
            Some(f) => format!("ppl_by_{}_f{}", e.0, f.0),
            None => format!("ppl_by_{}", e.0),
        };
        if self.done.insert(name.clone()) {
            let ec = self.ct(e);
            let a = format!("*(const {ec} *)a");
            let b = format!("*(const {ec} *)b");
            let call = self.call_known(fe, "(*f)", &[a, b]);
            self.helpers_out.push_str(&format!(
                "PPL_UNUSED static int {name}(void *ctx, const void *a, const void *b) {{\n    ppl_fn *f = ctx;\n    int64_t r = {call};\n    return r < 0;\n}}\n"
            ));
        }
        name
    }

    /// The sort to call with a comparison from `by_cmp`: when the function
    /// is known, the sort is inlined where it is called, so the C compiler
    /// can inline the comparison into it.
    pub(crate) fn sort_fn(&self, fe: &Expr) -> &'static str {
        if self.known_fn(fe).is_some() {
            "ppl_sort_ctx_in"
        } else {
            "ppl_sort_ctx"
        }
    }

    pub(crate) fn call_value(&mut self, callee: &Expr, args: &[Expr]) -> String {
        let (rc, own) = self.fn_c_sig(callee.ty);
        let mut refs: Vec<&Expr> = vec![callee];
        refs.extend(args.iter());
        let order: Vec<usize> = (0..refs.len()).collect();
        // The function value and the arguments are lent.
        let held = vec![false; refs.len()];
        let mut lend = vec![true; refs.len()];
        lend[0] = false;
        let (pre, v) = self.call_operands(&refs, &order, &held, &lend);
        let mut ps = vec!["void *".to_string()];
        ps.extend(own);
        let fv = self.tmp();
        let mut call_args = vec![format!("{}.env", fv)];
        call_args.extend(v[1..].iter().cloned());
        let code = format!(
            "(({} (*)({})){}.fn)({})",
            rc,
            ps.join(", "),
            fv,
            call_args.join(", ")
        );
        wrap(format!("{}ppl_fn {} = {}; ", pre, fv, v[0]), code)
    }
}
