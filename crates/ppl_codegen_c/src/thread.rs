//! Threads, `shared` values, locks, atomics, channels and `select`
//! (section 11).
//!
//! - A `thread<T>` is a `ppl_thread *`: a block holding the thread, its
//!   arguments and its result. A thread local is counted as "managed" so
//!   that leaving its scope early (by `return` or `try`) waits for it;
//!   the joining rule makes sure every other path has waited already.
//!   Reading a thread local hands the thread over and empties the local.
//! - A `shared T` local points to a box with a reader-writer lock and the
//!   value; inside `lock` the value is read and written through it.
//! - An `atomic<T>` local points to the value on the heap, which the
//!   methods change with the compiler's atomic operations.
//! - A `channel<T>` points to the runtime's ring of values.
//!
//! The scope that makes a `shared` value, an atomic or a channel frees it
//! when it ends; functions and threads only borrow the pointer.

use crate::mem::Cleanup;
use crate::{wrap, Gen};
use ppl_sema::hir::*;
use ppl_sema::types::{Handle, Ty, TyId};
use std::fmt::Write;

const SEQ: &str = "__ATOMIC_SEQ_CST";

impl<'a> Gen<'a> {
    fn handle_inner(&self, t: TyId) -> TyId {
        self.p
            .types
            .handle_of(t)
            .map(|(_, x)| x)
            .expect("a thread, shared value, atomic or channel")
    }

    /// The C type of a thread's result, or `None` for a thread that gives
    /// nothing.
    fn result_c(&mut self, t: TyId) -> Option<String> {
        let c = self.ct(t);
        (c != "void").then_some(c)
    }

    /// Reading a thread local, or an array of threads, hands it over: the
    /// local is empty afterwards.
    pub(crate) fn take_thread_local(&mut self, l: LocalId) -> String {
        let (name, t) = self.locals[l.0 as usize].clone();
        let c = self.ct(t);
        let v = self.tmp();
        format!("({{ {c} {v} = {name}; {name} = ({c}){{0}}; {v}; }})")
    }

    /// The struct and the start function for threads that run `f`.
    fn thread_fn(&mut self, f: FnId) -> (String, String) {
        let s = format!("ppl_th_{}", f.0);
        let run = format!("ppl_run_{}", f.0);
        if !self.done.insert(s.clone()) {
            return (s, run);
        }
        let func = &self.p.fns[f.0 as usize];
        let mut def = format!("typedef struct {{\n    ppl_thread h;\n");
        let mut args = vec![];
        for (i, p) in func.params.iter().enumerate() {
            if self.voidish(p.ty) {
                args.push("((uint8_t)0)".to_string());
                continue;
            }
            let c = self.ct(p.ty);
            let _ = writeln!(def, "    {} a{};", c, i);
            args.push(format!("x->a{}", i));
        }
        let ret = self.result_c(func.ret);
        if let Some(r) = &ret {
            let _ = writeln!(def, "    {} r;", r);
        }
        let _ = writeln!(def, "}} {};\n", s);
        let call = format!("{}({})", self.fn_c_name(f), args.join(", "));
        let body = if ret.is_some() {
            format!("x->r = {};", call)
        } else {
            format!("{};", call)
        };
        let _ = write!(
            def,
            "PPL_UNUSED static void *{run}(void *p) {{\n    {s} *x = p;\n    {body}\n    ppl_thread_end();\n    return NULL;\n}}\n\n"
        );
        self.helpers_out.push_str(&def);
        (s, run)
    }

    /// `spawn f(args)`: the arguments run first, in the order written; the
    /// thread holds them, as a call would.
    pub(crate) fn spawn(&mut self, f: FnId, args: &[Expr], e: &Expr, line: i64) -> String {
        let refs: Vec<&Expr> = args.iter().collect();
        let order = crate::expr::written_order(args, e);
        let (pre, v) = self.operands_first(&refs, &order);
        let (s, run) = self.thread_fn(f);
        let func = &self.p.fns[f.0 as usize];
        let ret = func.ret;
        let params: Vec<TyId> = func.params.iter().map(|p| p.ty).collect();
        let x = self.tmp();
        let mut code = format!("{s} *{x} = ppl_alloc(sizeof *{x}); ");
        for (i, (c, pt)) in v.iter().zip(params).enumerate() {
            if self.voidish(pt) {
                let _ = write!(code, "(void)({c}); ");
            } else {
                let _ = write!(code, "{x}->a{i} = {c}; ");
            }
        }
        let (roff, rl) = if self.result_c(ret).is_some() {
            (format!("offsetof({s}, r)"), self.rl_fn(ret))
        } else {
            ("0".to_string(), "NULL".to_string())
        };
        let _ = write!(
            code,
            "{x}->h.roff = {roff}; {x}->h.rl = {rl}; ppl_thread_start(&{x}->h, {run}, {line}); (ppl_thread *){x};"
        );
        format!("({{ {pre}{code} }})")
    }

    /// `wait t`: the thread's result, which the code now holds; or, for an
    /// array of threads, the array of their results.
    pub(crate) fn wait(&mut self, l: LocalId, ty: TyId) -> String {
        let (name, lt) = self.locals[l.0 as usize].clone();
        if let Ty::Array(th) = *self.p.types.get(lt) {
            let r = self.handle_inner(th);
            let es = match self.result_c(r) {
                Some(c) => format!("sizeof({})", c),
                None => "0".into(),
            };
            let call = format!("ppl_wait_all(&{}, {})", name, es);
            return if self.result_c(ty).is_some() {
                call
            } else {
                format!("((void){})", call)
            };
        }
        let r = self.handle_inner(lt);
        let t = self.tmp();
        match self.result_c(r) {
            Some(c) => {
                let v = self.tmp();
                format!("({{ ppl_thread *{t} = {name}; {name} = NULL; {c} {v} = *({c} *)ppl_thread_join({t}); ppl_free({t}); {v}; }})")
            }
            None => format!(
                "({{ ppl_thread *{t} = {name}; {name} = NULL; ppl_thread_join({t}); ppl_free({t}); }})"
            ),
        }
    }

    /// The value inside a `shared` local, as an lvalue.
    pub(crate) fn deref(&self, l: LocalId) -> String {
        let (name, t) = &self.locals[l.0 as usize];
        let inner = self.handle_inner(*t);
        format!("(*({} *){}->data)", self.ct_known(inner), name)
    }

    /// The locks of a `lock` statement, taken; and the code that lets go.
    fn lock_head(
        &mut self,
        targets: &[LocalId],
        read: bool,
        line: i64,
    ) -> (String, String, String, String) {
        let arr = self.tmp();
        let names: Vec<String> = targets
            .iter()
            .map(|l| self.locals[l.0 as usize].0.clone())
            .collect();
        let decl = format!("ppl_shared *{arr}[] = {{ {} }}; ", names.join(", "));
        let n = targets.len();
        let take = format!("ppl_lock_n({arr}, {n}, {read}, {line}); ");
        let free = format!("ppl_unlock_n({arr}, {n}); ");
        (arr, decl, take, free)
    }

    /// A block that runs while locks are held: `unlock` runs when it ends
    /// and on any `return`, `break`, `continue` or `try` that leaves it.
    fn locked_block(&mut self, body: &Block, unlock: &str, out: &mut String) {
        self.scopes.push(vec![Cleanup::Code(unlock.to_string())]);
        self.block_pub(body, out);
        self.emit(out, unlock.trim_end());
        self.scopes.pop();
    }

    pub(crate) fn lock_stmt(
        &mut self,
        targets: &[LocalId],
        read: bool,
        body: &Block,
        line: i64,
        out: &mut String,
    ) {
        let (_, decl, take, free) = self.lock_head(targets, read, line);
        self.emit(out, &format!("{{ {}{}", decl, take.trim_end()));
        self.indent += 1;
        self.locked_block(body, &free, out);
        self.indent -= 1;
        self.emit(out, "}");
    }

    /// `lock nowait … { }`: the body runs only when every lock was taken.
    pub(crate) fn lock_try(
        &mut self,
        targets: &[LocalId],
        read: bool,
        timeout: Option<&Expr>,
        body: &Block,
        line: i64,
    ) -> String {
        let to = match timeout {
            Some(t) => {
                let c = self.expr(t);
                format!("(int64_t)({})", c)
            }
            None => "INT64_C(-1)".into(),
        };
        let (arr, decl, _, free) = self.lock_head(targets, read, line);
        let r = self.tmp();
        let n = targets.len();
        let saved = self.indent;
        self.indent = 0;
        let mut inner = String::new();
        self.locked_block(body, &free, &mut inner);
        self.indent = saved;
        let inner = inner.replace('\n', " ");
        format!(
            "({{ {decl}int32_t {r} = ppl_trylock_n({arr}, {n}, {read}, {to}); if ({r} == 0) {{ {inner} }} {r}; }})"
        )
    }

    /// A method of an atomic or a channel, or making a channel.
    pub(crate) fn sync(&mut self, op: SyncOp, xs: &[Expr], ty: TyId, line: i64) -> String {
        if op == SyncOp::NewChannel {
            let inner = self.handle_inner(ty);
            let c = self.ct(inner);
            let rl = self.rl_fn(inner);
            let cap = self.expr(&xs[0]);
            return format!(
                "ppl_chan_new(sizeof({}), (int64_t)({}), {}, {})",
                c, cap, rl, line
            );
        }
        let inner = self.handle_inner(xs[0].ty);
        let ic = self.ct(inner);
        match op {
            SyncOp::Send => {
                let ch = self.expr(&xs[0]);
                let (code, v) = self.pool_var_owned(&xs[1], inner);
                let v = self.take(&v, inner);
                let t = self.tmp();
                format!("({{ {code}; {ic} {t} = {v}; ppl_chan_send({ch}, &{t}, {line}); }})")
            }
            SyncOp::Receive => {
                let ch = self.expr(&xs[0]);
                let t = self.tmp();
                let got = self.conv_o(t.clone(), inner, ty);
                let none = self.null_of(ty);
                format!("({{ {ic} {t} = {{0}}; ppl_chan_recv({ch}, &{t}) ? {got} : {none}; }})")
            }
            SyncOp::Close => {
                let ch = self.expr(&xs[0]);
                format!("ppl_chan_close({})", ch)
            }
            _ => {
                let refs: Vec<&Expr> = xs.iter().collect();
                let (pre, v) = self.operands(&refs);
                let code = match op {
                    SyncOp::AtomicLoad => format!("__atomic_load_n({}, {SEQ})", v[0]),
                    SyncOp::AtomicStore => {
                        format!("__atomic_store_n({}, {}, {SEQ})", v[0], v[1])
                    }
                    SyncOp::AtomicCas => {
                        let e = self.tmp();
                        format!(
                            "({{ {ic} {e} = {}; __atomic_compare_exchange_n({}, &{e}, {}, false, {SEQ}, {SEQ}); }})",
                            v[1], v[0], v[2]
                        )
                    }
                    SyncOp::AtomicAdd => {
                        let (p, d, o, n) = (self.tmp(), self.tmp(), self.tmp(), self.tmp());
                        format!(
                            "({{ {ic} *{p} = {}; {ic} {d} = {}; {ic} {o} = __atomic_load_n({p}, {SEQ}), {n}; do {{ if (__builtin_add_overflow({o}, {d}, &{n})) ppl_panic_c({line}, \"integer overflow in atomic add\"); }} while (!__atomic_compare_exchange_n({p}, &{o}, {n}, false, {SEQ}, {SEQ})); {n}; }})",
                            v[0], v[1]
                        )
                    }
                    _ => unreachable!(),
                };
                wrap(pre, code)
            }
        }
    }

    /// An expression as a value the code holds, kept in a pool temporary
    /// so an early exit lets go of it: the statement and the temporary.
    fn pool_var_owned(&mut self, e: &Expr, to: TyId) -> (String, String) {
        let c = self.owned_to(e, to);
        self.pool_var(c, to)
    }

    /// `let` of a `shared` value or an atomic: a new box holding the value.
    pub(crate) fn let_boxed(&mut self, local: LocalId, init: Option<&Expr>, out: &mut String) {
        let (name, t) = self.locals[local.0 as usize].clone();
        let Some((h, inner)) = self.p.types.handle_of(t) else {
            return;
        };
        let ic = self.ct(inner);
        let v = self.tmp();
        let val = match init {
            Some(e) => self.owned_to(e, inner),
            None => format!("({}){{0}}", ic),
        };
        let make = match h {
            Handle::Shared => {
                let rl = self.shared_end_fn(inner);
                format!("{name} = ppl_shared_new(sizeof({ic}), {rl}); *({ic} *){name}->data = {v};")
            }
            _ => format!("{name} = ppl_atomic_new(sizeof({ic})); *{name} = {v};"),
        };
        self.emit(out, &format!("{{ {ic} {v} = {val}; {make} }}"));
        self.own_local(local);
    }

    /// What ends a `shared` value of type `t` when its scope does: a
    /// resource is closed (section 11.4), and the rest is let go of.
    fn shared_end_fn(&mut self, t: TyId) -> String {
        if !self.p.types.holds_resource(t) {
            return self.rl_fn(t);
        }
        let name = format!("ppl_shared_end_{}", t.0);
        if self.done.insert(name.clone()) {
            let c = self.ct(t);
            let close = self.close_code("(*x)", t);
            let rl = self.rl_code("(*x)", t);
            self.proto(format!("PPL_UNUSED static void {}(void *p)", name));
            let _ = writeln!(
                self.helpers_out,
                "PPL_UNUSED static void {name}(void *p) {{\n    {c} *x = p;\n    {}\n}}\n",
                format!("{close}{rl}").trim_end()
            );
        }
        name
    }

    /// `select` (section 11.8).
    pub(crate) fn select(&mut self, arms: &[SelectArm], line: i64, out: &mut String) {
        let ops = arms
            .iter()
            .filter(|a| matches!(a.kind, SelectKind::Receive { .. } | SelectKind::Send { .. }))
            .count();
        let s = self.tmp();
        let to = self.tmp();
        self.emit(out, "{");
        self.indent += 1;
        self.emit(out, &format!("ppl_sel {s}[{}] = {{{{0}}}};", ops.max(1)));
        self.emit(out, &format!("int64_t {to} = INT64_C(-1);"));
        // Guards, channels and values, top to bottom.
        struct Op {
            k: usize,
            var: String,
            ty: TyId,
            send: bool,
        }
        let mut info: Vec<Option<Op>> = vec![];
        let mut k = 0;
        for a in arms {
            match &a.kind {
                SelectKind::Receive { guard, chan, .. } | SelectKind::Send { guard, chan, .. } => {
                    let send = matches!(a.kind, SelectKind::Send { .. });
                    let inner = self.handle_inner(chan.ty);
                    let ic = self.ct(inner);
                    let var = self.tmp();
                    self.emit(out, &format!("{ic} {var} = {{0}};"));
                    let g = match guard {
                        Some(g) => self.cond(g),
                        None => "true".into(),
                    };
                    self.emit(out, &format!("if ({g}) {{"));
                    self.indent += 1;
                    let ch = self.expr(chan);
                    if let SelectKind::Send { value, .. } = &a.kind {
                        let c = self.owned_to(value, inner);
                        self.emit(out, &format!("{var} = {c};"));
                    }
                    self.emit(
                        out,
                        &format!("{s}[{k}].c = {ch}; {s}[{k}].v = &{var}; {s}[{k}].send = {send};"),
                    );
                    self.indent -= 1;
                    self.emit(out, "}");
                    info.push(Some(Op {
                        k,
                        var,
                        ty: inner,
                        send,
                    }));
                    k += 1;
                }
                SelectKind::Timeout(d) => {
                    let c = self.expr(d);
                    self.emit(
                        out,
                        &format!("{to} = (int64_t)({c}); if ({to} < 0) {to} = 0;"),
                    );
                    info.push(None);
                }
                SelectKind::Default => {
                    self.emit(out, &format!("{to} = INT64_C(-2);"));
                    info.push(None);
                }
            }
        }
        let w = self.tmp();
        self.emit(
            out,
            &format!("int {w} = ppl_select({s}, {}, {to}, {line});", ops),
        );
        // A value that was not sent goes back to whoever made it.
        for op in info.iter().flatten() {
            if op.send && self.managed(op.ty) {
                let rl = self.rl_code(&op.var, op.ty);
                self.emit(
                    out,
                    &format!("if ({w} != {} && {s}[{}].c) {{ {}}}", op.k, op.k, rl),
                );
            }
        }
        let mut first = true;
        for (a, op) in arms.iter().zip(&info) {
            let test = match op {
                Some(op) => format!("{w} == {}", op.k),
                None => format!("{w} < 0"),
            };
            self.emit(
                out,
                &format!("{}if ({}) {{", if first { "" } else { "else " }, test),
            );
            first = false;
            self.indent += 1;
            self.scopes.push(vec![]);
            if let (Some(op), SelectKind::Receive { bind, .. }) = (op, &a.kind) {
                let ok = format!("{s}[{}].ok", op.k);
                match bind {
                    Some(b) => {
                        let (name, bt) = self.locals[b.0 as usize].clone();
                        let got = self.conv_o(op.var.clone(), op.ty, bt);
                        let none = self.null_of(bt);
                        self.emit(out, &format!("{name} = {ok} ? {got} : {none};"));
                        self.own_local(*b);
                    }
                    None => {
                        if self.managed(op.ty) {
                            let rl = self.rl_code(&op.var, op.ty);
                            self.emit(out, &format!("if ({ok}) {{ {}}}", rl));
                        }
                    }
                }
            }
            self.block_pub(&a.body, out);
            let depth = self.scopes.len() - 1;
            let c = self.cleanup_from(depth);
            if !c.is_empty() {
                self.emit(out, c.trim_end());
            }
            self.scopes.pop();
            self.indent -= 1;
            self.emit(out, "}");
        }
        self.indent -= 1;
        self.emit(out, "}");
    }
}
