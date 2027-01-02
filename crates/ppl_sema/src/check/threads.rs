//! Threads, locks, atomics and channels (section 11).
//!
//! A `thread<T>`, the box behind a `shared` variable, an `atomic<T>` and a
//! `channel<T>` are each a pointer to something the runtime keeps. The
//! scope that declares a `shared` variable, an atomic or a channel owns it
//! and frees it when the scope ends; parameters and the captures of a
//! `spawn` block borrow it. Whether each thread is waited for is checked
//! afterwards, in `crate::joins`.

use std::collections::HashMap;

use ppl_syntax::ast;
use ppl_syntax::span::Span;

use super::calls::Slot;
use super::expr::{mk, unknown, unparen};
use super::{BodyCx, Checker};
use crate::hir::{self, ExprKind, LocalId, SelectKind, StmtKind, SyncOp};
use crate::types::{Handle, Ty, TyId, Types};

fn stmt(kind: StmtKind, span: Span) -> hir::Stmt {
    hir::Stmt { kind, span }
}

fn slots(params: &[(&str, TyId)]) -> Vec<Slot> {
    params
        .iter()
        .map(|(n, t)| Slot {
            name: (*n).into(),
            ty: *t,
            default: None,
            fixed: false,
        })
        .collect()
}

impl<'a> Checker<'a> {
    // ------------------------------------------------------------ spawn

    /// `spawn f(args)` (section 11.1).
    pub(crate) fn spawn_call(
        &mut self,
        cx: &mut BodyCx,
        inner: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        if !matches!(unparen(inner).kind, ast::ExprKind::Call { .. }) {
            self.error(
                inner.span,
                "`spawn` takes a call, as in `spawn work(x)`, or a block, as in `spawn { … } using (x)` (section 11.1)",
            );
            let _ = self.expr(cx, inner, None);
            return unknown(span);
        }
        let x = self.expr(cx, inner, None);
        let (f, args) = match x.kind {
            ExprKind::Call(f, args) => (f, args),
            _ if x.ty == Types::UNKNOWN => return unknown(span),
            _ => {
                self.error(
                    inner.span,
                    "`spawn` can start a call of a named function or method; start this one inside a block, as in `spawn { … } using (…)` (section 11.1)",
                );
                return unknown(span);
            }
        };
        if self.c_imports.contains_key(&(f.0 as usize)) {
            self.error(
                inner.span,
                "`spawn` cannot start a C function; call it inside a block, as in `spawn { … } using (…)`",
            );
            return unknown(span);
        }
        for a in &args {
            self.thread_arg(a);
        }
        let ret = if x.ty == Types::NEVER {
            Types::VOID
        } else {
            x.ty
        };
        let ty = self.types.handle(Handle::Thread, ret);
        mk(ExprKind::Spawn(f, args), ty, span)
    }

    /// What may cross into a new thread (section 11.1).
    fn thread_arg(&mut self, a: &hir::Expr) {
        if self.types.joins(a.ty) {
            self.error(
                a.span,
                "a thread cannot be handed to another thread; wait for it where it was started (section 11.3)",
            );
        }
    }

    /// `spawn { body } using (captures)`: the block is lifted into a
    /// function, as a closure is, and its captures are its arguments.
    pub(crate) fn spawn_block(
        &mut self,
        cx: &mut BodyCx,
        body: &ast::Block,
        captures: &[ast::Capture],
        span: Span,
    ) -> hir::Expr {
        let c = ast::Closure {
            params: vec![],
            ret: None,
            body: ast::ClosureBody::Block(body.clone()),
            captures: captures.to_vec(),
        };
        let saved = std::mem::replace(&mut self.spawning, true);
        let x = self.closure(cx, &c, None, span);
        self.spawning = saved;
        let ExprKind::Closure { f, captures } = x.kind else {
            return unknown(span);
        };
        for a in &captures {
            self.thread_arg(a);
        }
        let ty = self.types.handle(Handle::Thread, Types::VOID);
        mk(ExprKind::Spawn(f, captures), ty, span)
    }

    /// A closure that is not a `spawn` block cannot keep a pointer to
    /// something its scope frees.
    pub(crate) fn closure_captures_ok(&mut self, x: &hir::Expr) {
        if let ExprKind::Closure { captures, .. } = &x.kind {
            for c in captures {
                let bad = match self.types.handle_of(c.ty) {
                    Some((Handle::Shared | Handle::Atomic | Handle::Thread, _)) => true,
                    _ => self.types.joins(c.ty),
                };
                if bad {
                    let s = self.types.show(c.ty);
                    self.error(
                        c.span,
                        format!("a closure cannot capture `{}`; only a `spawn` block can (section 11.1)", s),
                    );
                }
            }
        }
    }

    // ------------------------------------------------------------ wait

    /// `wait t`: the thread's result, or an array of results for an array
    /// of threads (section 11.2).
    pub(crate) fn wait_expr(
        &mut self,
        cx: &mut BodyCx,
        inner: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let inner = unparen(inner);
        let l = match &inner.kind {
            ast::ExprKind::Ident(n) => cx.lookup(n),
            _ => None,
        };
        let Some(l) = l else {
            let x = self.expr(cx, inner, None);
            if x.ty != Types::UNKNOWN {
                self.error(
                    inner.span,
                    "`wait` takes a variable that holds a thread or an array of threads (section 11.2)",
                );
            }
            return unknown(span);
        };
        let x = self.read_local(cx, l, inner.span);
        let t = cx.declared_ty(l);
        let ty = match self.types.get(t).clone() {
            Ty::Handle(Handle::Thread, r) => r,
            Ty::Array(e) => match self.types.handle_of(e) {
                Some((Handle::Thread, r)) if r == Types::VOID => Types::VOID,
                Some((Handle::Thread, r)) => self.types.array(r),
                _ => Types::UNKNOWN,
            },
            Ty::Unknown => return unknown(span),
            _ => Types::UNKNOWN,
        };
        if ty == Types::UNKNOWN {
            let s = self.types.show(x.ty);
            self.error(
                inner.span,
                format!(
                    "`wait` takes a thread or an array of threads, but this is `{}` (section 11.2)",
                    s
                ),
            );
            return unknown(span);
        }
        mk(ExprKind::Wait(l), ty, span)
    }

    /// `wait a, b;`: only for threads with no result (section 11.2).
    pub(crate) fn wait_stmt(&mut self, cx: &mut BodyCx, es: &[ast::Expr], out: &mut hir::Block) {
        for e in es {
            let x = self.wait_expr(cx, e, e.span);
            if x.ty != Types::VOID && x.ty != Types::UNKNOWN {
                let s = self.types.show(x.ty);
                if self.types.has_error(x.ty) {
                    self.error(
                        e.span,
                        format!("this thread's result may be an error (`{}`) and cannot be ignored; use it or write `discard wait …;` (section 11.2)", s),
                    );
                } else {
                    self.error(
                        e.span,
                        format!("this thread gives a `{}`; use it, or write `discard wait …;` (section 11.2)", s),
                    );
                }
            }
            let span = e.span;
            out.stmts.push(stmt(StmtKind::Expr(x), span));
        }
    }

    // ------------------------------------------------------------ shared

    /// A `shared` local named in an expression: its data inside a `lock`
    /// that names it, and an error elsewhere.
    pub(crate) fn shared_read(&mut self, cx: &mut BodyCx, l: LocalId, span: Span) -> hir::Expr {
        let x = self.read_local(cx, l, span);
        let Some((Handle::Shared, inner)) = self.types.handle_of(x.ty) else {
            return x;
        };
        if cx.locks.iter().any(|(t, _)| *t == l) {
            return mk(ExprKind::Deref(l), inner, span);
        }
        let n = cx.locals[l.0 as usize].name.clone();
        self.error(
            span,
            format!(
                "`{}` is `shared`, so it can only be used inside `lock {} {{ … }}` (section 11.4)",
                n, n
            ),
        );
        unknown(span)
    }

    /// A `shared` local as a place to write: inside a `lock` that names it
    /// and is not `lock read`.
    pub(crate) fn shared_place(
        &mut self,
        cx: &mut BodyCx,
        l: LocalId,
        span: Span,
    ) -> Option<(hir::Place, TyId)> {
        let inner = self.types.handle_of(cx.declared_ty(l))?.1;
        cx.used.insert(l);
        self.note_local(cx, l, span);
        let n = cx.locals[l.0 as usize].name.clone();
        match cx.locks.iter().find(|(t, _)| *t == l) {
            Some((_, true)) => {
                self.error(
                    span,
                    format!("`{}` is locked with `lock read`, so it cannot be changed here (section 11.4)", n),
                );
                None
            }
            Some(_) => Some((hir::Place::Deref(l), inner)),
            None => {
                self.error(
                    span,
                    format!("`{}` is `shared`, so it can only be changed inside `lock {} {{ … }}` (section 11.4)", n, n),
                );
                None
            }
        }
    }

    /// The `shared` locals a `lock` names.
    fn lock_targets(&mut self, cx: &mut BodyCx, h: &ast::LockHead) -> Option<Vec<LocalId>> {
        let mut out: Vec<LocalId> = vec![];
        let mut ok = true;
        for t in &h.targets {
            let name = match &unparen(t).kind {
                ast::ExprKind::Ident(n) => n,
                _ => {
                    self.error(t.span, "`lock` names `shared` variables (section 11.4)");
                    ok = false;
                    continue;
                }
            };
            let Some(l) = cx.lookup(name) else {
                self.error(t.span, format!("unknown name `{}`", name));
                ok = false;
                continue;
            };
            let _ = self.read_local(cx, l, t.span);
            if !matches!(
                self.types.handle_of(cx.declared_ty(l)),
                Some((Handle::Shared, _))
            ) {
                if cx.declared_ty(l) != Types::UNKNOWN {
                    self.error(
                        t.span,
                        format!("`lock` takes `shared` variables, and `{}` is not `shared` (section 11.4)", name),
                    );
                }
                ok = false;
                continue;
            }
            if out.contains(&l) {
                self.error(t.span, format!("`{}` is locked twice", name));
                continue;
            }
            out.push(l);
        }
        if !cx.locks.is_empty() {
            self.error(
                h.span,
                "a `lock` inside another `lock` could deadlock; take every lock you need at once with `lock (a, b) { … }` (section 11.4)",
            );
            return None;
        }
        ok.then_some(out)
    }

    /// The body of a lock, with its targets held.
    fn locked_body(
        &mut self,
        cx: &mut BodyCx,
        targets: &[LocalId],
        read: bool,
        body: &ast::Block,
    ) -> hir::Block {
        for &t in targets {
            cx.locks.push((t, read));
        }
        let b = self.block_in_scope(cx, body);
        for &t in targets {
            cx.locks.pop();
            // Other threads may change it from here on.
            self.forget_local(cx, t);
        }
        b
    }

    /// `lock … { }` as a statement (section 11.4).
    pub(crate) fn lock_stmt(
        &mut self,
        cx: &mut BodyCx,
        h: &ast::LockHead,
        body: &ast::Block,
        span: Span,
        out: &mut hir::Block,
    ) {
        if h.attempt {
            self.error(
                h.span,
                "`lock nowait` and `lock wait` give a `lockresult` that must be used, so a skipped body is never silent (section 11.5)",
            );
        } else if let Some(t) = &h.timeout {
            self.error(t.span, "a timeout goes with `lock wait` (section 11.5)");
        }
        let targets = self.lock_targets(cx, h);
        let b = self.locked_body(cx, targets.as_deref().unwrap_or(&[]), h.read, body);
        if let Some(targets) = targets {
            out.stmts.push(stmt(
                StmtKind::Lock {
                    targets,
                    read: h.read,
                    body: b,
                },
                span,
            ));
        }
    }

    /// `lock nowait|wait d … { }`, a `lockresult` (section 11.5).
    pub(crate) fn lock_try(
        &mut self,
        cx: &mut BodyCx,
        h: &ast::LockHead,
        body: &ast::Block,
        span: Span,
    ) -> hir::Expr {
        if !h.attempt {
            self.error(
                h.span,
                "`lock` gives no value; write `lock nowait … { }` for a `lockresult` (section 11.5)",
            );
        }
        let timeout = h.timeout.as_ref().map(|t| {
            let x = self.expr(cx, t, Some(Types::DURATION));
            Box::new(self.coerce(x, Types::DURATION))
        });
        let targets = self.lock_targets(cx, h);
        // The body may be skipped, so what it does happens on some paths.
        let before = cx.flow.clone();
        let b = self.locked_body(cx, targets.as_deref().unwrap_or(&[]), h.read, body);
        let after = std::mem::replace(&mut cx.flow, before.clone());
        cx.flow = self.join(after, before);
        let ty = self.types.enum_ty(self.lockresult);
        match targets {
            Some(targets) => mk(
                ExprKind::LockTry {
                    targets,
                    read: h.read,
                    timeout,
                    body: b,
                },
                ty,
                span,
            ),
            None => unknown(span),
        }
    }

    // ------------------------------------------------------------ atomics and channels

    /// `channel<T>(capacity: n)` (section 11.7).
    pub(crate) fn new_channel(
        &mut self,
        cx: &mut BodyCx,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let t = self.handle_ty_args("channel", type_args, span);
        if args.is_empty() {
            self.error(
                span,
                "a channel needs its capacity: `channel<T>(capacity: n)` (section 11.7)",
            );
            return unknown(span);
        }
        let s = slots(&[("capacity", Types::INT)]);
        let Some(mut xs) = self.bind_args(cx, "channel", &s, args, true, span) else {
            return unknown(span);
        };
        let Some(cap) = xs.pop() else {
            return unknown(span);
        };
        if let ExprKind::Int(n) = cap.kind {
            if n < 1 {
                self.error(
                    cap.span,
                    "a channel's capacity is at least 1 (section 11.7)",
                );
            }
        }
        if t == Types::UNKNOWN {
            return unknown(span);
        }
        mk(ExprKind::Sync(SyncOp::NewChannel, vec![cap]), t, span)
    }

    /// The methods of `atomic<T>` and `channel<T>`.
    pub(crate) fn sync_method(
        &mut self,
        cx: &mut BodyCx,
        object: &ast::Expr,
        name: &ast::Ident,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let o = self.expr(cx, object, None);
        let Some((h, inner)) = self.types.handle_of(o.ty) else {
            return unknown(span);
        };
        let (op, params, ret): (SyncOp, Vec<(&str, TyId)>, TyId) = match (h, name.name.as_str()) {
            (Handle::Atomic, "add") if inner != Types::BOOL => {
                (SyncOp::AtomicAdd, vec![("value", inner)], inner)
            }
            (Handle::Atomic, "load") => (SyncOp::AtomicLoad, vec![], inner),
            (Handle::Atomic, "store") => (SyncOp::AtomicStore, vec![("value", inner)], Types::VOID),
            (Handle::Atomic, "compare_exchange") => (
                SyncOp::AtomicCas,
                vec![("old", inner), ("new", inner)],
                Types::BOOL,
            ),
            (Handle::Channel, "send") => (SyncOp::Send, vec![("value", inner)], Types::VOID),
            (Handle::Channel, "receive") => {
                let r = self.types.union(&[inner, Types::NULL]);
                (SyncOp::Receive, vec![], r)
            }
            (Handle::Channel, "close") => (SyncOp::Close, vec![], Types::VOID),
            _ => {
                let s = self.types.show(o.ty);
                self.error(name.span, format!("`{}` has no method `{}`", s, name.name));
                for a in args {
                    let _ = self.expr(cx, &a.value, None);
                }
                return unknown(span);
            }
        };
        let s = slots(&params);
        let Some(given) = self.bind_args(cx, &name.name, &s, args, true, span) else {
            return unknown(span);
        };
        let mut xs = vec![o];
        xs.extend(given);
        mk(ExprKind::Sync(op, xs), ret, span)
    }

    /// The type of `channel<T>` from a call's type arguments.
    fn handle_ty_args(&mut self, n: &str, type_args: &[ast::Type], span: Span) -> TyId {
        if type_args.is_empty() {
            self.error(span, format!("write the type it carries: `{}<T>(…)`", n));
            return Types::UNKNOWN;
        }
        let t = ast::Type {
            kind: ast::TypeKind::Named {
                name: ast::QualName {
                    parts: vec![ast::Ident {
                        name: n.into(),
                        span,
                    }],
                    span,
                },
                args: type_args.to_vec(),
            },
            span,
        };
        self.resolve_ty(&t)
    }

    // ------------------------------------------------------------ select

    /// `select { … }` (section 11.8).
    pub(crate) fn select_stmt(
        &mut self,
        cx: &mut BodyCx,
        arms: &[ast::SelectArm],
        span: Span,
        out: &mut hir::Block,
    ) {
        let mut extra = 0;
        let mut ops = 0;
        let mut hir_arms = vec![];
        let mut ends = vec![];
        // Every arm's channel, value and timeout is worked out before the
        // `select` waits, so what they write is written in every arm.
        let mut writes = vec![];
        for a in arms {
            self.writes_in_select_head(&a.kind, &mut writes);
        }
        self.forget_writes(cx, &writes);
        let start = cx.flow.clone();
        for a in arms {
            cx.flow = start.clone();
            cx.scopes.push(HashMap::new());
            let kind = match &a.kind {
                ast::SelectArmKind::Timeout(d) => {
                    extra += 1;
                    let x = self.expr(cx, d, Some(Types::DURATION));
                    Some(SelectKind::Timeout(self.coerce(x, Types::DURATION)))
                }
                ast::SelectArmKind::Default => {
                    extra += 1;
                    Some(SelectKind::Default)
                }
                ast::SelectArmKind::Op { guard, bind, op } => {
                    ops += 1;
                    self.select_op(cx, guard.as_ref(), bind.as_ref(), op)
                }
            };
            let mut body = hir::Block::default();
            self.stmt(cx, &a.body, &mut body);
            cx.scopes.pop();
            ends.push(std::mem::replace(&mut cx.flow, start.clone()));
            if let Some(kind) = kind {
                hir_arms.push(hir::SelectArm { kind, body });
            }
        }
        if extra > 1 {
            self.error(
                span,
                "a `select` may have one `timeout` or one `default` arm, not more (section 11.8)",
            );
        }
        if ops == 0 {
            self.error(
                span,
                "a `select` needs at least one `receive` or `send` arm (section 11.8)",
            );
        }
        let mut flow = match ends.pop() {
            Some(f) => f,
            None => start,
        };
        for e in ends {
            flow = self.join(e, flow);
        }
        cx.flow = flow;
        if hir_arms.len() == arms.len() {
            out.stmts.push(stmt(StmtKind::Select(hir_arms), span));
        }
    }

    fn select_op(
        &mut self,
        cx: &mut BodyCx,
        guard: Option<&ast::Expr>,
        bind: Option<&(Option<ast::Type>, ast::Ident)>,
        op: &ast::Expr,
    ) -> Option<SelectKind> {
        let guard = guard.map(|g| {
            let x = self.expr(cx, g, Some(Types::BOOL));
            self.coerce(x, Types::BOOL)
        });
        let (object, name, args) = match &unparen(op).kind {
            ast::ExprKind::Call { callee, args, .. } => match &unparen(callee).kind {
                ast::ExprKind::Member { object, name } => (object, name, args),
                _ => {
                    self.error(
                        op.span,
                        "a `select` arm is `ch.receive()` or `ch.send(value)` (section 11.8)",
                    );
                    return None;
                }
            },
            _ => {
                self.error(
                    op.span,
                    "a `select` arm is `ch.receive()` or `ch.send(value)` (section 11.8)",
                );
                return None;
            }
        };
        let chan = self.expr(cx, object, None);
        let elem = match self.types.handle_of(chan.ty) {
            Some((Handle::Channel, e)) => e,
            _ => {
                if chan.ty != Types::UNKNOWN {
                    let s = self.types.show(chan.ty);
                    self.error(
                        object.span,
                        format!(
                            "a `select` arm needs a channel, and this is `{}` (section 11.8)",
                            s
                        ),
                    );
                }
                return None;
            }
        };
        match name.name.as_str() {
            "receive" => {
                if !args.is_empty() {
                    self.error(op.span, "`receive` takes no arguments");
                }
                let got = self.types.union(&[elem, Types::NULL]);
                let bind = match bind {
                    Some((ty, n)) => {
                        let t = match ty {
                            Some(t) => {
                                let t = self.resolve_ty(t);
                                if t != Types::UNKNOWN && t != got {
                                    let a = self.types.show(got);
                                    self.error(n.span, format!("this arm receives `{}`; write that type or `auto` (section 11.8)", a));
                                }
                                t
                            }
                            None => got,
                        };
                        let l = self.declare_local(cx, n, t);
                        cx.flow.assigned.insert(l);
                        Some(l)
                    }
                    None => None,
                };
                Some(SelectKind::Receive { guard, chan, bind })
            }
            "send" => {
                if let Some((_, n)) = bind {
                    self.error(n.span, "a `send` arm gives no value to name");
                }
                let [a] = args.as_slice() else {
                    self.error(op.span, "`send` takes one value");
                    return None;
                };
                let x = self.expr(cx, &a.value, Some(elem));
                let value = self.coerce(x, elem);
                Some(SelectKind::Send { guard, chan, value })
            }
            _ => {
                self.error(
                    name.span,
                    "a `select` arm is `ch.receive()` or `ch.send(value)` (section 11.8)",
                );
                None
            }
        }
    }
}
