//! Statements (section 6), definite assignment (section 4.1), and how
//! narrowings flow through branches and loops (section 7.3).

use super::collections::set_miss;
use super::expr::{local_of, mk, unparen};
use super::{BodyCx, Checker, Fact, Flow, LoopInfo, Slot};
use crate::hir::{self, ArmBody, Builtin, ExprKind, LocalId, Miss, Place, StmtKind};
use crate::types::{Handle, Ty, TyId, Types};
use ppl_syntax::ast::{self, AssignOp, BinaryOp};
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::span::Span;
use std::collections::HashMap;

fn stmt(kind: StmtKind, span: Span) -> hir::Stmt {
    hir::Stmt { kind, span }
}

fn arith_op(op: AssignOp) -> BinaryOp {
    match op {
        AssignOp::Assign => unreachable!(),
        AssignOp::Add => BinaryOp::Add,
        AssignOp::Sub => BinaryOp::Sub,
        AssignOp::Mul => BinaryOp::Mul,
        AssignOp::Div => BinaryOp::Div,
        AssignOp::Rem => BinaryOp::Rem,
        AssignOp::Pow => BinaryOp::Pow,
        AssignOp::BitAnd => BinaryOp::BitAnd,
        AssignOp::BitOr => BinaryOp::BitOr,
        AssignOp::BitXor => BinaryOp::BitXor,
        AssignOp::Shl => BinaryOp::Shl,
        AssignOp::Shr => BinaryOp::Shr,
    }
}

impl<'a> Checker<'a> {
    pub(crate) fn block_in_scope(&mut self, cx: &mut BodyCx, b: &ast::Block) -> hir::Block {
        cx.scopes.push(HashMap::new());
        let mut out = hir::Block::default();
        let mut warned = false;
        for s in &b.stmts {
            if !cx.flow.reachable && !warned && !matches!(s.kind, ast::StmtKind::Elided) {
                self.diags
                    .push(Diagnostic::warning(s.span, "this code can never run"));
                warned = true;
            }
            self.stmt(cx, s, &mut out);
        }
        cx.scopes.pop();
        out
    }

    /// Drops narrowings of the locals a loop assigns, in its body, its
    /// condition or its step, since a later pass may see a different type.
    fn forget_assigned_in(
        &mut self,
        cx: &mut BodyCx,
        body: &ast::Block,
        cond: Option<&ast::Expr>,
        step: Option<&ast::Stmt>,
    ) {
        let mut writes = vec![];
        self.writes_in_block(body, &mut writes);
        if let Some(c) = cond {
            self.writes_in_expr(c, &mut writes);
        }
        if let Some(s) = step {
            self.writes_in_stmt(s, &mut writes);
        }
        self.forget_writes(cx, &writes);
    }

    fn loop_body(&mut self, cx: &mut BodyCx, body: &ast::Block) -> (hir::Block, LoopInfo) {
        cx.loops.push(LoopInfo::default());
        let b = self.block_in_scope(cx, body);
        let info = cx.loops.pop().unwrap();
        (b, info)
    }

    /// After a loop without a condition, or whose condition is `true`: only
    /// a `break` leaves it.
    fn after_endless(&mut self, cx: &mut BodyCx, info: LoopInfo) {
        match info.breaks {
            Some(assigned) => cx.flow.assigned = assigned,
            None => cx.flow.reachable = false,
        }
    }

    pub(crate) fn stmt(&mut self, cx: &mut BodyCx, s: &ast::Stmt, out: &mut hir::Block) {
        let old = self.enter_mod(s.span);
        self.stmt_here(cx, s, out);
        self.cur_mod = old;
    }

    fn stmt_here(&mut self, cx: &mut BodyCx, s: &ast::Stmt, out: &mut hir::Block) {
        use ast::StmtKind as S;
        let span = s.span;
        match &s.kind {
            S::Var(v) => self.var_decl(cx, v, out),
            S::Const(k) => {
                let ty = self.resolve_ty(&k.ty);
                let value = self.const_decl_value(k, ty);
                let l = self.declare_local(cx, &k.name, ty);
                cx.readonly.insert(l);
                cx.flow.assigned.insert(l);
                out.stmts.push(stmt(
                    StmtKind::Let {
                        local: l,
                        init: Some(value),
                    },
                    span,
                ));
            }
            S::Block(b) => {
                let b = self.block_in_scope(cx, b);
                out.stmts.push(stmt(StmtKind::Block(b), span));
            }
            S::If {
                branches,
                else_block,
            } => {
                let mut ends = vec![];
                let mut conds = vec![];
                for (c, body) in branches {
                    let (c, t, f) = self.cond(cx, c);
                    let c = self.need_bool(c);
                    let before = cx.flow.clone();
                    self.apply(cx, &t);
                    let b = self.block_in_scope(cx, body);
                    ends.push(std::mem::replace(&mut cx.flow, before));
                    self.apply(cx, &f);
                    conds.push((c, b));
                }
                let otherwise = else_block.as_ref().map(|b| self.block_in_scope(cx, b));
                let mut flow = cx.flow.clone();
                for e in ends {
                    flow = self.join(e, flow);
                }
                cx.flow = flow;
                // `if … elseif … else` becomes nested `if`s.
                let mut tail = otherwise;
                let mut result = None;
                for (c, b) in conds.into_iter().rev() {
                    let st = stmt(
                        StmtKind::If {
                            cond: c,
                            then: b,
                            otherwise: tail.take(),
                        },
                        span,
                    );
                    tail = Some(hir::Block {
                        stmts: vec![st.clone()],
                    });
                    result = Some(st);
                }
                out.stmts.extend(result);
            }
            S::While { cond, body } => {
                self.forget_assigned_in(cx, body, Some(cond), None);
                let (c, t, f) = self.cond(cx, cond);
                let c = self.need_bool(c);
                let before = cx.flow.clone();
                self.apply(cx, &t);
                let (b, info) = self.loop_body(cx, body);
                cx.flow = before;
                let forever = matches!(unparen(cond).kind, ast::ExprKind::Bool(true));
                if info.breaks.is_none() {
                    self.apply(cx, &f);
                }
                if forever {
                    self.after_endless(cx, info);
                }
                out.stmts.push(stmt(
                    StmtKind::Loop {
                        cond: Some(c),
                        test_first: true,
                        body: b,
                        step: None,
                    },
                    span,
                ));
            }
            S::DoWhile { body, cond } => {
                self.forget_assigned_in(cx, body, Some(cond), None);
                let before = cx.flow.clone();
                let (b, info) = self.loop_body(cx, body);
                if let Some(assigned) = info.continues {
                    // `continue` reaches the condition with the state from
                    // before the body, at least.
                    let f = std::mem::take(&mut cx.flow);
                    let at = Flow {
                        reachable: true,
                        assigned,
                        ..before.clone()
                    };
                    cx.flow = self.join(f, at);
                }
                let body_end_reachable = cx.flow.reachable;
                let (c, _t, f) = self.cond(cx, cond);
                let c = self.need_bool(c);
                if let Some(assigned) = info.breaks {
                    if matches!(unparen(cond).kind, ast::ExprKind::Bool(true)) {
                        cx.flow.reachable = false;
                    }
                    let f2 = std::mem::take(&mut cx.flow);
                    cx.flow = self.join(
                        f2,
                        Flow {
                            reachable: true,
                            assigned,
                            ..before
                        },
                    );
                    // A `break` may leave before anything after it in the body.
                } else if body_end_reachable {
                    self.apply(cx, &f);
                    if matches!(unparen(cond).kind, ast::ExprKind::Bool(true)) {
                        cx.flow.reachable = false;
                    }
                }
                out.stmts.push(stmt(
                    StmtKind::Loop {
                        cond: Some(c),
                        test_first: false,
                        body: b,
                        step: None,
                    },
                    span,
                ));
            }
            S::For {
                init,
                cond,
                step,
                body,
            } => {
                cx.scopes.push(HashMap::new());
                let mut init_block = hir::Block::default();
                if let Some(i) = init {
                    self.stmt(cx, i, &mut init_block);
                }
                self.forget_assigned_in(cx, body, cond.as_ref(), step.as_deref());
                let (c, t, f) = match cond {
                    Some(c) => {
                        let (c, t, f) = self.cond(cx, c);
                        (Some(self.need_bool(c)), t, f)
                    }
                    None => (None, vec![], vec![]),
                };
                let before = cx.flow.clone();
                self.apply(cx, &t);
                let (b, info) = self.loop_body(cx, body);
                let mut step_block = hir::Block::default();
                if let Some(st) = step {
                    // The step runs after the body and after `continue`.
                    if !cx.flow.reachable || info.continues.is_some() {
                        let mut assigned = match &info.continues {
                            Some(a) => a.clone(),
                            None => before.assigned.clone(),
                        };
                        if cx.flow.reachable {
                            assigned.retain(|l| cx.flow.assigned.contains(l));
                        }
                        cx.flow = Flow {
                            reachable: true,
                            assigned,
                            ..before.clone()
                        };
                    }
                    self.stmt(cx, st, &mut step_block);
                }
                cx.flow = before;
                if info.breaks.is_none() {
                    self.apply(cx, &f);
                }
                if c.is_none() {
                    self.after_endless(cx, info);
                }
                cx.scopes.pop();
                init_block.stmts.push(stmt(
                    StmtKind::Loop {
                        cond: c,
                        test_first: true,
                        body: b,
                        step: step.as_ref().map(|_| step_block),
                    },
                    span,
                ));
                out.stmts.push(stmt(StmtKind::Block(init_block), span));
            }
            S::Foreach {
                iter,
                key,
                value,
                body,
            } => self.foreach(cx, iter, key.as_ref(), value, body, span, out),
            S::Return(e) => {
                let value = match (e, cx.is_main) {
                    (Some(e), true) => {
                        let x = self.expr(cx, e, Some(Types::INT));
                        let x = self.coerce(x, Types::INT);
                        Some(x)
                    }
                    (None, true) => None,
                    (None, false) => {
                        if !self.types.contains(cx.ret, Types::VOID) && cx.ret != Types::UNKNOWN {
                            let s = self.types.show(cx.ret);
                            self.error(
                                span,
                                format!(
                                    "`{}` returns `{}`, so `return` needs a value",
                                    cx.fn_name, s
                                ),
                            );
                        }
                        None
                    }
                    (Some(e), false) => {
                        if cx.ret == Types::VOID {
                            self.error(
                                e.span,
                                format!(
                                    "`{}` returns nothing, so `return` takes no value",
                                    cx.fn_name
                                ),
                            );
                            None
                        } else {
                            let x = self.expr(cx, e, Some(cx.ret));
                            if x.ty == Types::VOID {
                                self.error(e.span, "this has no value; its type is `void`");
                            }
                            let ret = cx.ret;
                            Some(self.coerce(x, ret))
                        }
                    }
                };
                cx.flow.reachable = false;
                out.stmts.push(stmt(StmtKind::Return(value), span));
            }
            S::Break(n) | S::Continue(n) => {
                let is_break = matches!(s.kind, S::Break(_));
                let word = if is_break { "break" } else { "continue" };
                let n = n.unwrap_or(1);
                let valid = n >= 1 && n as usize <= cx.loops.len();
                if n == 0 {
                    self.error(
                        span,
                        format!("`{} 0` is not allowed; the count starts at 1", word),
                    );
                } else if n as usize > cx.loops.len() {
                    if cx.loops.is_empty() {
                        self.error(span, format!("`{}` outside a loop", word));
                    } else {
                        self.error(
                            span,
                            format!(
                                "`{} {}` but only {} loop{} enclose it",
                                word,
                                n,
                                cx.loops.len(),
                                if cx.loops.len() == 1 { "" } else { "s" }
                            ),
                        );
                    }
                } else {
                    let i = cx.loops.len() - n as usize;
                    let way = if is_break {
                        &mut cx.loops[i].breaks
                    } else {
                        &mut cx.loops[i].continues
                    };
                    LoopInfo::leave(way, &cx.flow.assigned);
                }
                if valid {
                    cx.flow.reachable = false;
                }
                let k = if is_break {
                    StmtKind::Break(n.max(1))
                } else {
                    StmtKind::Continue(n.max(1))
                };
                out.stmts.push(stmt(k, span));
            }
            S::Echo(es) => {
                let mut xs = vec![];
                for e in es {
                    let x = self.expr(cx, e, None);
                    let x = self.as_text(x);
                    if x.ty != Types::UNKNOWN && !self.types.is_printable(x.ty) {
                        let t = self.types.show(x.ty);
                        if self.types.is_union(x.ty) {
                            self.error(
                                e.span,
                                format!("`{}` must be narrowed before `echo` (section 6.5)", t),
                            );
                        } else {
                            self.error(
                                e.span,
                                format!("`echo` prints primitives; this is `{}` (section 6.5)", t),
                            );
                        }
                    }
                    xs.push(x);
                }
                out.stmts.push(stmt(StmtKind::Echo(xs), span));
            }
            S::Discard(e) => {
                let x = self.expr(cx, e, None);
                if x.ty == Types::NEVER {
                    cx.flow.reachable = false;
                }
                out.stmts.push(stmt(StmtKind::Expr(x), span));
            }
            S::Assign { place, op, value } => self.assign(cx, place, *op, value, None, span, out),
            S::DiscardAssign { place, op, value } => {
                self.assign(cx, place, *op, value, Some(Miss::Discard), span, out)
            }
            S::Expr(e) => self.expr_stmt(cx, e, out),
            S::Wait(es) => self.wait_stmt(cx, es, out),
            S::Lock(h, body) => self.lock_stmt(cx, h, body, span, out),
            S::Select(arms) => self.select_stmt(cx, arms, span, out),
            S::Close(name) => match cx.lookup(&name.name) {
                Some(l) => {
                    let v = self.read_local(cx, l, name.span);
                    if v.ty != Types::UNKNOWN && !self.types.holds_resource(cx.declared_ty(l)) {
                        self.error(
                            name.span,
                            format!(
                                "`close` takes a resource, but `{}` is `{}` (section 9.6)",
                                name.name,
                                self.types.show(v.ty)
                            ),
                        );
                    } else {
                        out.stmts.push(stmt(StmtKind::Close(l), span));
                    }
                }
                None => self.error(name.span, format!("unknown name `{}`", name.name)),
            },
            S::Elided => {}
        }
    }

    fn var_decl(&mut self, cx: &mut BodyCx, v: &ast::VarDecl, out: &mut hir::Block) {
        let mut declared = v.ty.as_ref().map(|t| self.resolve_ty(t));
        if declared == Some(Types::VOID) {
            self.error(
                v.ty.as_ref().unwrap().span,
                "a variable cannot have type `void`",
            );
        }
        if v.shared {
            match (declared, &v.ty) {
                (Some(t), Some(at)) => declared = Some(self.shared_ty(t, at.span)),
                _ => {
                    self.error(
                        v.span,
                        "a `shared` variable needs its type written out (section 11.4)",
                    );
                    declared = Some(Types::UNKNOWN);
                }
            }
            if v.init.is_none() {
                self.error(
                    v.span,
                    "a `shared` variable needs a first value (section 11.4)",
                );
            }
        }
        // A `shared` variable or an atomic is set from a plain value, which
        // goes into the box the variable owns (section 11).
        let boxed = declared.and_then(|t| match self.types.handle_of(t) {
            Some((Handle::Shared | Handle::Atomic, inner)) => Some(inner),
            _ => None,
        });
        let want = boxed.or(declared);
        let init = v.init.as_ref().map(|e| self.expr(cx, e, want)).map(|x| {
            if matches!(self.types.handle_of(x.ty), Some((Handle::Atomic | Handle::Shared, _))) {
                self.error(
                    x.span,
                    "an atomic or a `shared` variable is passed by reference and cannot be copied into another variable (section 11.6)",
                );
                return super::expr::unknown(x.span);
            }
            x
        });
        let ty = match (declared, &init) {
            (Some(t), _) => t,
            (None, Some(x)) => {
                // `auto` takes the type of its initializer (section 3.10).
                match self.types.get(x.ty) {
                    Ty::Null | Ty::Undefined => {
                        self.error(v.span, "`auto` cannot work out a type from `null` or `undefined`; write the type");
                        Types::UNKNOWN
                    }
                    Ty::Void | Ty::Never => {
                        self.error(
                            v.init.as_ref().unwrap().span,
                            "this has no value to give `auto` a type",
                        );
                        Types::UNKNOWN
                    }
                    _ => x.ty,
                }
            }
            (None, None) => {
                self.error(v.span, "`auto` needs an initializer");
                Types::UNKNOWN
            }
        };
        let nonneg = init.as_ref().is_some_and(|x| self.expr_nonneg(cx, x));
        let init = init.map(|x| {
            let narrow_to = x.ty;
            (self.coerce(x, boxed.unwrap_or(ty)), narrow_to)
        });
        let l = self.declare_local(cx, &v.name, ty);
        let init = match init {
            Some((x, narrow_to)) => {
                cx.flow.assigned.insert(l);
                self.narrow_after_assign(cx, l, narrow_to);
                if nonneg {
                    cx.flow.nonneg.insert(l);
                }
                if narrow_to == Types::NEVER {
                    cx.flow.reachable = false;
                }
                Some(x)
            }
            None if self.types.contains(ty, Types::UNDEFINED) => {
                // A variable whose type holds `undefined` starts as it (section 4.1).
                cx.flow.assigned.insert(l);
                let u = mk(ExprKind::Undefined, Types::UNDEFINED, v.span);
                Some(self.coerce(u, ty))
            }
            None if matches!(self.types.handle_of(ty), Some((Handle::Atomic, _))) => {
                // An atomic starts at zero or `false`.
                cx.flow.assigned.insert(l);
                None
            }
            None if matches!(self.types.get(ty), Ty::Fixed(..)) => {
                // A fixed-size array starts with every element at zero
                // (section 9.1); one whose elements have no starting value
                // is unassigned, as any other variable.
                let x = self.start_value(ty, v.span);
                if x.is_some() {
                    cx.flow.assigned.insert(l);
                }
                x
            }
            None => None,
        };
        out.stmts
            .push(stmt(StmtKind::Let { local: l, init }, v.span));
    }

    /// After `x = value`, `x` has the narrowed type of the value (section 7.3).
    fn narrow_after_assign(&mut self, cx: &mut BodyCx, l: LocalId, value_ty: TyId) {
        let declared = cx.declared_ty(l);
        if self.types.is_union(declared)
            && value_ty != declared
            && value_ty != Types::UNKNOWN
            && value_ty != Types::NEVER
        {
            // Only members of the declared union narrow; a widened value
            // such as an `int8` in an `?int` is just the `int` member.
            let t = self.types.intersect(declared, value_ty);
            if t != Types::NEVER && t != declared {
                cx.flow.narrow.insert(Slot::Local(l), t);
                return;
            }
        }
        cx.flow.narrow.remove(&Slot::Local(l));
    }

    /// Settles how a write handles an index that may miss (section 7.8):
    /// an unproven index needs `try` or `discard`, and `try` or `discard`
    /// needs an index that may miss. Returns false after an error.
    fn settle_miss(
        &mut self,
        cx: &mut BodyCx,
        p: &mut Place,
        mode: Option<Miss>,
        span: Span,
    ) -> bool {
        let errs = self.place_miss_errors(cx, p);
        match mode {
            None if !errs.is_empty() => {
                self.diags.push(
                    Diagnostic::error(span, "this index is not proven in range, so the write may miss (section 7.8)")
                        .note("write `try a[i] = v;` to pass the error up, `discard a[i] = v;` to skip a missed write, or prove the index first"),
                );
                false
            }
            None => true,
            Some(m) if errs.is_empty() => {
                let w = if m == Miss::Try { "try" } else { "discard" };
                self.error(
                    span,
                    format!(
                        "every index here is proven in range, so `{}` is not needed",
                        w
                    ),
                );
                true
            }
            Some(m) => {
                if m == Miss::Try && !cx.is_main {
                    let e = self.types.union(&errs);
                    self.try_fits(cx, e, span);
                }
                set_miss(p, m);
                true
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn assign(
        &mut self,
        cx: &mut BodyCx,
        place: &ast::Expr,
        op: AssignOp,
        value: &ast::Expr,
        mode: Option<Miss>,
        span: Span,
        out: &mut hir::Block,
    ) {
        // `try a[i] = v;` parses as an assignment to `try a[i]`.
        let (place, mode) = match (&unparen(place).kind, mode) {
            (ast::ExprKind::Try(p, None), None) => (&**p, Some(Miss::Try)),
            _ => (place, mode),
        };
        if op == AssignOp::Assign {
            // The value runs before the write.
            let Some((mut p, ty)) = self.place_before(cx, place, false, &[value]) else {
                let _ = self.expr(cx, value, None);
                return;
            };
            let v = self.expr(cx, value, Some(ty));
            let vty = v.ty;
            let nonneg = self.expr_nonneg(cx, &v);
            let v = self.coerce(v, ty);
            if !self.settle_miss(cx, &mut p, mode, place.span) {
                return;
            }
            match &p {
                Place::Local(l) => {
                    let l = *l;
                    cx.flow.assigned.insert(l);
                    self.forget_local(cx, l);
                    self.narrow_after_assign(cx, l, vty);
                    if nonneg {
                        cx.flow.nonneg.insert(l);
                    }
                }
                _ => {
                    self.after_place_write(cx, &p, vty);
                    // `m[k] = k++`: the entry is not the one `k` names now.
                    let mut writes = vec![];
                    self.writes_in_expr(value, &mut writes);
                    self.forget_writes(cx, &writes);
                }
            }
            if vty == Types::NEVER {
                cx.flow.reachable = false;
            }
            out.stmts
                .push(stmt(StmtKind::Assign { place: p, value: v }, span));
            return;
        }
        // A narrowed local works on its narrowed type and keeps it.
        let Some((mut p, ty)) = self.place_before(cx, place, true, &[value]) else {
            let _ = self.expr(cx, value, None);
            return;
        };
        if !self.settle_miss(cx, &mut p, mode, place.span) {
            let _ = self.expr(cx, value, None);
            return;
        }
        let bop = arith_op(op);
        // A literal added to an array of numbers takes the element type.
        let want = match self.num_elem(ty) {
            Some(e) if super::expr::untyped_literal(value) => e,
            _ => ty,
        };
        let v = self.expr(cx, value, Some(want));
        if ty == Types::UNKNOWN || v.ty == Types::UNKNOWN {
            return;
        }
        if self.num_elem(ty).is_some() && self.is_vec_binary(bop, ty, v.ty) {
            return self.vec_assign_op(cx, place, p, op, bop, ty, v, span, out);
        }
        if self.types.is_union(ty) {
            let s = self.types.show(ty);
            self.error(
                place.span,
                format!("`{}` must be narrowed before `{}`", s, op.as_str()),
            );
            return;
        }
        let (ts, vs) = (self.types.show(ty), self.types.show(v.ty));
        let bad = |c: &mut Checker| {
            c.error(
                span,
                format!("`{}` does not apply to `{}` and `{}`", op.as_str(), ts, vs),
            )
        };
        let int = self.types.int_ty(ty).is_some();
        let v = match (self.types.get(ty).clone(), bop) {
            (Ty::String, BinaryOp::Add) => {
                if !matches!(
                    self.types.get(v.ty),
                    Ty::String | Ty::Int(_) | Ty::Float(_) | Ty::Bool
                ) {
                    return bad(self);
                }
                v
            }
            (Ty::Bytes, BinaryOp::Add) if v.ty == Types::BYTES => v,
            (Ty::Duration, BinaryOp::Add | BinaryOp::Sub) if v.ty == Types::DURATION => v,
            (Ty::Duration, BinaryOp::Mul | BinaryOp::Div) if self.types.int_ty(v.ty).is_some() => {
                self.coerce(v, Types::INT)
            }
            (_, BinaryOp::Shl | BinaryOp::Shr) if int && self.types.int_ty(v.ty).is_some() => v,
            (_, BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor)
                if int && self.types.assignable(v.ty, ty) =>
            {
                self.coerce(v, ty)
            }
            (
                Ty::Int(_) | Ty::Float(_),
                BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Rem
                | BinaryOp::Pow,
            ) if self.types.assignable(v.ty, ty) => self.coerce(v, ty),
            _ => return bad(self),
        };
        match &p {
            Place::Local(l) if bop == BinaryOp::Add && self.expr_nonneg(cx, &v) => {
                let l = *l;
                self.after_increase(cx, l);
            }
            Place::Local(l) => {
                let l = *l;
                let keep = cx.flow.narrow.get(&Slot::Local(l)).copied();
                self.forget_local(cx, l);
                if let Some(t) = keep {
                    cx.flow.narrow.insert(Slot::Local(l), t);
                }
            }
            _ => {
                let t = v.ty;
                self.after_place_write(cx, &p, t);
            }
        }
        out.stmts.push(stmt(
            StmtKind::AssignOp {
                place: p,
                op: bop,
                ty,
                value: v,
            },
            span,
        ));
    }

    /// `a += b` and the like on an array of numbers: `a = a + b`, a new
    /// array (Numeric work, B3). The place is read again as an expression,
    /// so it has to be one that reads the same: a variable or a field.
    #[allow(clippy::too_many_arguments)]
    fn vec_assign_op(
        &mut self,
        cx: &mut BodyCx,
        place: &ast::Expr,
        p: Place,
        op: AssignOp,
        bop: BinaryOp,
        ty: TyId,
        v: hir::Expr,
        span: Span,
        out: &mut hir::Block,
    ) {
        if !super::vector::plain_place(place) {
            self.error(
                place.span,
                format!(
                    "`{}` on an array works on a variable or a field; write `x = x {} y` here (Numeric work, B3)",
                    op.as_str(),
                    bop.as_str()
                ),
            );
            return;
        }
        let cur = self.expr(cx, place, None);
        if cur.ty == Types::UNKNOWN {
            return;
        }
        let x = self.vec_binary(bop, cur, v, span);
        if x.ty == Types::UNKNOWN {
            return;
        }
        if x.ty != ty {
            let (ts, xs) = (self.types.show(ty), self.types.show(x.ty));
            self.error(
                span,
                format!(
                    "`{}` gives `{}`, which does not fit `{}`",
                    op.as_str(),
                    xs,
                    ts
                ),
            );
            return;
        }
        match &p {
            Place::Local(l) => {
                let l = *l;
                cx.flow.assigned.insert(l);
                self.forget_local(cx, l);
            }
            _ => self.after_place_write(cx, &p, ty),
        }
        out.stmts
            .push(stmt(StmtKind::Assign { place: p, value: x }, span));
    }

    fn expr_stmt(&mut self, cx: &mut BodyCx, e: &ast::Expr, out: &mut hir::Block) {
        let span = e.span;
        match &unparen(e).kind {
            ast::ExprKind::Match { subject, arms } if is_stmt_form(arms) => {
                let (m, _) = self.match_(cx, subject, arms, None, false, true, span);
                out.stmts.push(stmt(StmtKind::Match(m), span));
                return;
            }
            ast::ExprKind::Check {
                binding,
                subject,
                arms,
            } if is_stmt_form(arms) => {
                let (c, _) = self.check_(
                    cx,
                    binding.as_ref(),
                    subject,
                    arms,
                    None,
                    false,
                    true,
                    span,
                );
                out.stmts.push(stmt(StmtKind::Check(c), span));
                return;
            }
            _ => {}
        }
        let x = self.expr(cx, e, None);
        // `a?.m();` where `m` gives nothing (section 5.8).
        if let (ExprKind::Check(_), true, ast::ExprKind::OptChain { .. }) =
            (&x.kind, x.ty == Types::VOID, &unparen(e).kind)
        {
            let ExprKind::Check(c) = x.kind else { unreachable!() };
            out.stmts.push(stmt(StmtKind::Check(*c), span));
            return;
        }
        if let ExprKind::Spawn(..) = x.kind {
            // The joining pass reports a thread that nothing keeps (section 11.3).
            out.stmts.push(stmt(StmtKind::Expr(x), span));
            return;
        }
        let allowed = matches!(x.kind, ExprKind::Wait(_)) && x.ty == Types::VOID
            || matches!(x.kind, ExprKind::LockTry { .. })
            || matches!(
                x.kind,
                ExprKind::Call(..)
                    | ExprKind::IncDec { .. }
                    | ExprKind::Try(_)
                    | ExprKind::Builtin(Builtin::Assert | Builtin::Panic, _)
            )
            || matches!(
                unparen(e).kind,
                ast::ExprKind::Call { .. } | ast::ExprKind::Try(..)
            );
        if !allowed && x.ty != Types::UNKNOWN {
            self.error(span, "this value is not used; only calls, `++`/`--` and `try` can stand alone as statements (section 6.9)");
        } else {
            self.ignored_result(&x, span);
        }
        if x.ty == Types::NEVER {
            cx.flow.reachable = false;
        }
        out.stmts.push(stmt(StmtKind::Expr(x), span));
    }

    /// Reports a result that nothing reads although it may say that
    /// something went wrong.
    pub(crate) fn ignored_result(&mut self, x: &hir::Expr, span: Span) {
        if let ExprKind::LockTry { .. } = x.kind {
            self.error(
                span,
                "`lock nowait` and `lock wait` give a `lockresult` that must be used, so a skipped body is never silent (section 11.5)",
            );
        } else if !matches!(x.kind, ExprKind::Try(_)) && self.types.has_error(x.ty) {
            let s = self.types.show(x.ty);
            self.diags.push(
                Diagnostic::error(
                    span,
                    format!(
                        "the result may be an error (`{}`) and cannot be ignored (section 8.2)",
                        s
                    ),
                )
                .note("use the value, `try` it, branch on it with `if (x is)`, or write `discard`"),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn foreach(
        &mut self,
        cx: &mut BodyCx,
        iter: &ast::Expr,
        key: Option<&ast::Ident>,
        value: &ast::Ident,
        body: &ast::Block,
        span: Span,
        out: &mut hir::Block,
    ) {
        // `foreach (range(a, b) as i)`
        if let ast::ExprKind::Call { callee, args, .. } = &unparen(iter).kind {
            if matches!(&unparen(callee).kind, ast::ExprKind::Ident(n) if n == "range")
                && cx.lookup("range").is_none()
            {
                if args.len() != 2 || args.iter().any(|a| a.name.is_some()) {
                    self.error(iter.span, "`range` takes a start and an end: `range(a, b)`");
                }
                if let Some(k) = key {
                    self.error(
                        k.span,
                        "a `range` gives only values; write `foreach (range(a, b) as i)`",
                    );
                }
                let mut xs: Vec<hir::Expr> = args
                    .iter()
                    .take(2)
                    .map(|a| self.expr(cx, &a.value, None))
                    .collect();
                while xs.len() < 2 {
                    xs.push(mk(ExprKind::Int(0), Types::UNKNOWN, iter.span));
                }
                let mut ty = Types::INT;
                if xs.iter().all(|x| x.ty != Types::UNKNOWN) {
                    match self
                        .types
                        .common(xs[0].ty, xs[1].ty)
                        .filter(|&t| self.types.int_ty(t).is_some())
                    {
                        Some(t) => ty = t,
                        None => {
                            let (a, b) = (self.types.show(xs[0].ty), self.types.show(xs[1].ty));
                            self.error(
                                iter.span,
                                format!(
                                    "`range` needs two integers of one type, found `{}` and `{}`",
                                    a, b
                                ),
                            );
                        }
                    }
                }
                // Untyped literals take the other bound's type.
                let end = xs.pop().unwrap();
                let start = xs.pop().unwrap();
                let start = self.coerce(start, ty);
                let end = self.coerce(end, ty);
                self.forget_assigned_in(cx, body, None, None);
                cx.scopes.push(HashMap::new());
                let var = self.declare_local(cx, value, ty);
                cx.flow.assigned.insert(var);
                let before = cx.flow.clone();
                let (b, _) = self.loop_body(cx, body);
                cx.flow = before;
                cx.scopes.pop();
                out.stmts.push(stmt(
                    StmtKind::ForRange {
                        var,
                        index: None,
                        start,
                        end,
                        body: b,
                    },
                    span,
                ));
                return;
            }
        }
        let s = self.expr(cx, iter, None);
        if s.ty == Types::UNKNOWN {
            return;
        }
        if self.types.is_collection(s.ty) || matches!(self.types.get(s.ty), Ty::Fixed(..)) {
            if let Some(st) = self.foreach_coll(cx, s, key, value, body, span) {
                out.stmts.push(st);
            }
            return;
        }
        if matches!(self.types.get(s.ty), Ty::Class(_) | Ty::Iface(_)) {
            if let Some(st) = self.foreach_iterable(cx, s, key, value, body, iter.span, span) {
                out.stmts.push(st);
            }
            return;
        }
        if s.ty != Types::STRING {
            let t = self.types.show(s.ty);
            if self.types.is_union(s.ty) {
                self.error(
                    iter.span,
                    format!("`{}` must be narrowed before `foreach`", t),
                );
            } else {
                self.error(iter.span, format!("`foreach` over `{}` is not supported by this compiler yet; strings, collections and `range(a, b)` are", t));
            }
            return;
        }
        // Over a string, by character: `foreach (s as c)`, `foreach (s as i => c)`.
        self.forget_assigned_in(cx, body, None, None);
        cx.scopes.push(HashMap::new());
        let index = key.map(|k| {
            let l = self.declare_local(cx, k, Types::INT);
            cx.flow.assigned.insert(l);
            l
        });
        let var = self.declare_local(cx, value, Types::STRING);
        cx.flow.assigned.insert(var);
        let before = cx.flow.clone();
        let (b, _) = self.loop_body(cx, body);
        cx.flow = before;
        cx.scopes.pop();
        out.stmts.push(stmt(
            StmtKind::ForString {
                var,
                index,
                string: s,
                body: b,
            },
            span,
        ));
    }

    /// `foreach (x as v)` over a value whose type implements
    /// `iter.iterable<T>`: `iterate()` once, then `next()` until it gives
    /// `iter.end`, with no snapshot (section 6.3).
    #[allow(clippy::too_many_arguments)]
    fn foreach_iterable(
        &mut self,
        cx: &mut BodyCx,
        s: hir::Expr,
        key: Option<&ast::Ident>,
        value: &ast::Ident,
        body: &ast::Block,
        iter_span: Span,
        span: Span,
    ) -> Option<hir::Stmt> {
        let shown = self.types.show(s.ty);
        if !self.has_method_named(s.ty, "iterate") {
            self.error(iter_span, format!("`foreach` over `{}` needs it to implement `iter.iterable<T>`, whose `iterate()` gives the iterator (section 6.3)", shown));
            return None;
        }
        if let Some(k) = key {
            self.error(k.span, "a program's own type gives only values in `foreach` for now; write `foreach (x as v)` (section 6.3)");
            return None;
        }
        let name = |n: &str| ast::Ident { name: n.to_string(), span: iter_span };
        let it = self.method_call(cx, s, &name("iterate"), &[], &[], iter_span);
        if it.ty == Types::UNKNOWN {
            return None;
        }
        if !matches!(self.types.get(it.ty), Ty::Class(_) | Ty::Iface(_)) || !self.has_method_named(it.ty, "next") {
            let t = self.types.show(it.ty);
            self.error(iter_span, format!("`iterate()` of `{}` gives `{}`, which is no iterator; it gives an `iter.iterator<T>` (section 6.3)", shown, t));
            return None;
        }
        let it_l = self.hidden_local(cx, it.ty, iter_span);
        cx.flow.assigned.insert(it_l);
        let it_ty = it.ty;
        let next = self.method_call(cx, mk(ExprKind::Local(it_l), it_ty, iter_span), &name("next"), &[], &[], iter_span);
        if next.ty == Types::UNKNOWN {
            return None;
        }
        let end = self
            .types
            .members(next.ty)
            .into_iter()
            .find(|&m| self.is_iter_end(m));
        let Some(end) = end else {
            let t = self.types.show(next.ty);
            self.error(iter_span, format!("`next()` of the iterator gives `{}`, which has no `iter.end` to say that it has ended (section 6.3)", t));
            return None;
        };
        let elem = self.types.minus(next.ty, end);
        let n_l = self.hidden_local(cx, next.ty, iter_span);
        cx.flow.assigned.insert(n_l);
        self.forget_assigned_in(cx, body, None, None);
        cx.scopes.push(HashMap::new());
        let var = self.declare_local(cx, value, elem);
        cx.flow.assigned.insert(var);
        let before = cx.flow.clone();
        let (user, _) = self.loop_body(cx, body);
        cx.flow = before;
        cx.scopes.pop();
        let n_read = mk(ExprKind::Local(n_l), next.ty, iter_span);
        let is_end = mk(ExprKind::Is(Box::new(n_read.clone()), end), Types::BOOL, iter_span);
        let item = mk(ExprKind::Narrow(Box::new(n_read)), elem, iter_span);
        let mut inner = hir::Block::default();
        inner.stmts.push(stmt(StmtKind::Let { local: n_l, init: Some(next) }, span));
        inner.stmts.push(stmt(
            StmtKind::If {
                cond: is_end,
                then: hir::Block { stmts: vec![stmt(StmtKind::Break(1), span)] },
                otherwise: None,
            },
            span,
        ));
        inner.stmts.push(stmt(StmtKind::Let { local: var, init: Some(item) }, span));
        inner.stmts.push(stmt(StmtKind::Block(user), span));
        let mut outer = hir::Block::default();
        outer.stmts.push(stmt(StmtKind::Let { local: it_l, init: Some(it) }, span));
        outer.stmts.push(stmt(
            StmtKind::Loop {
                cond: None,
                test_first: true,
                body: inner,
                step: None,
            },
            span,
        ));
        Some(stmt(StmtKind::Block(outer), span))
    }

    /// Whether type `t` is `iter.end`, the record that ends an iterator
    /// (section 6.3).
    fn is_iter_end(&self, t: TyId) -> bool {
        match *self.types.get(t) {
            Ty::Record(r) => self.std_record("std.iter", "end") == Some(r),
            _ => false,
        }
    }

    /// Whether a class or interface type has a method of this name.
    fn has_method_named(&self, t: TyId, name: &str) -> bool {
        match *self.types.get(t) {
            Ty::Class(c) => self.class_info[c.0 as usize].methods.contains_key(name),
            Ty::Iface(i) => self.iface_sigs[i.0 as usize].iter().any(|s| s.name == name),
            _ => false,
        }
    }

    // ------------------------------------------------------------ match and check

    /// An arm body: an expression in the expression form, a statement in
    /// the statement form. Returns the body and, for an expression, its
    /// type before conversion.
    fn arm_body(
        &mut self,
        cx: &mut BodyCx,
        body: &ast::ArmBody,
        expected: Option<TyId>,
        own_type: bool,
        is_stmt: bool,
    ) -> (ArmBody, Option<hir::Expr>) {
        match body {
            ast::ArmBody::Stmt(s) => {
                if !is_stmt {
                    self.error(
                        s.span,
                        "an arm of an `if` used as a value must be an expression",
                    );
                }
                cx.scopes.push(HashMap::new());
                let mut b = hir::Block::default();
                match &s.kind {
                    // `{ … }` as an arm is the block itself.
                    ast::StmtKind::Block(inner) => b = self.block_in_scope(cx, inner),
                    _ => self.stmt(cx, s, &mut b),
                }
                cx.scopes.pop();
                (ArmBody::Block(b), None)
            }
            ast::ArmBody::Expr(e) => {
                if is_stmt {
                    let mut b = hir::Block::default();
                    self.expr_stmt(cx, e, &mut b);
                    return (ArmBody::Block(b), None);
                }
                cx.own_type = own_type;
                let x = self.expr(cx, e, expected);
                if x.ty == Types::NEVER {
                    cx.flow.reachable = false;
                }
                (ArmBody::Expr(x.clone()), Some(x))
            }
        }
    }

    /// The common type of the arms of an `if` used as a value,
    /// and the arms converted to it. With `own_type` the arms' own common
    /// type comes before the expected one.
    fn unify_arms(
        &mut self,
        values: Vec<hir::Expr>,
        expected: Option<TyId>,
        own_type: bool,
        span: Span,
    ) -> TyId {
        let common = || {
            values
                .iter()
                .try_fold(Types::NEVER, |t, x| self.types.common(t, x.ty))
        };
        let expected = if own_type {
            common().or(expected)
        } else {
            expected
        };
        if let Some(t) = expected {
            if values.iter().all(|x| self.types.assignable(x.ty, t)) {
                return t;
            }
        }
        let mut ty = Types::NEVER;
        for x in &values {
            match self.types.common(ty, x.ty) {
                Some(t) => ty = t,
                None => {
                    let (a, b) = (self.types.show(ty), self.types.show(x.ty));
                    self.error(
                        x.span,
                        format!("the arms give different types, `{}` and `{}`", a, b),
                    );
                    return Types::UNKNOWN;
                }
            }
        }
        let _ = span;
        ty
    }

    fn coerce_arm(&mut self, a: ArmBody, ty: TyId) -> ArmBody {
        match a {
            ArmBody::Expr(x) => ArmBody::Expr(self.coerce(x, ty)),
            b => b,
        }
    }

    pub(crate) fn match_(
        &mut self,
        cx: &mut BodyCx,
        subject: &ast::Expr,
        arms: &[ast::Arm],
        expected: Option<TyId>,
        own_type: bool,
        is_stmt: bool,
        span: Span,
    ) -> (hir::Match, TyId) {
        let guards = matches!(unparen(subject).kind, ast::ExprKind::Bool(true));
        let subj = self.expr(cx, subject, None);
        let sty = subj.ty;
        if self.types.is_union(sty) {
            let s = self.types.show(sty);
            self.error(
                subject.span,
                format!(
                    "`if (x ==)` cannot compare a union (`{}`); use `if (x is)` (section 6.6)",
                    s
                ),
            );
        } else if sty != Types::UNKNOWN && !self.equatable(sty) {
            let s = self.types.show(sty);
            self.error(
                subject.span,
                format!("`if (x ==)` compares with `==`, which `{}` does not have", s),
            );
        }
        let enum_cases = match self.types.get(sty) {
            Ty::Enum(e) => Some((*e, self.enums[e.0 as usize].cases.len())),
            _ => None,
        };
        let mut covered_cases: Vec<usize> = vec![];
        let mut covered_bools: Vec<bool> = vec![];
        let mut seen_consts: Vec<hir::ConstValue> = vec![];
        let mut has_default = false;
        let mut default_span = span;
        let mut start = cx.flow.clone();
        let mut ends: Vec<Flow> = vec![];
        let mut out_arms = vec![];
        let mut values_for_ty = vec![];
        for (i, arm) in arms.iter().enumerate() {
            cx.flow = start.clone();
            let mut values = vec![];
            // An arm's values run before every arm that follows.
            let mut writes = vec![];
            self.writes_in_labels(&arm.labels, &mut writes);
            if !writes.is_empty() {
                self.forget_writes(cx, &writes);
                start = std::mem::replace(&mut cx.flow, start);
            }
            match &arm.labels {
                ast::ArmLabels::Default => {
                    if i + 1 != arms.len() {
                        self.error(arm.span, "`default` must be the last arm");
                    }
                    has_default = true;
                    default_span = arm.span;
                }
                ast::ArmLabels::Types(_) => self.error(
                    arm.span,
                    "an arm of `if (x ==)` lists values; types belong in `if (x is)`",
                ),
                ast::ArmLabels::Values(vs) => {
                    for v in vs {
                        if guards {
                            let (c, t, _) = self.cond(cx, v);
                            let c = self.need_bool(c);
                            if vs.len() == 1 {
                                self.apply(cx, &t);
                            }
                            values.push(c);
                            continue;
                        }
                        let x = self.expr(cx, v, Some(sty));
                        let x = self.coerce(x, sty);
                        let mut dup = false;
                        match &x.kind {
                            ExprKind::EnumCase(_, c) => {
                                dup = covered_cases.contains(c);
                                covered_cases.push(*c);
                            }
                            ExprKind::Bool(b) => {
                                dup = covered_bools.contains(b);
                                covered_bools.push(*b);
                            }
                            _ => {
                                if let Some(k) = self.fold(&x) {
                                    dup = seen_consts.contains(&k);
                                    seen_consts.push(k);
                                }
                            }
                        }
                        if dup {
                            self.error(v.span, "an earlier arm already matches this value");
                        }
                        values.push(x);
                    }
                }
            }
            let (body, val) = self.arm_body(cx, &arm.body, expected, own_type, is_stmt);
            values_for_ty.extend(val);
            ends.push(std::mem::take(&mut cx.flow));
            out_arms.push(hir::MatchArm { values, body });
        }
        // An `@exhaustive` enum takes no `default` (sections 3.5 and 6.6).
        if let (true, Some((e, n))) = (has_default, enum_cases) {
            if self.exhaustive_enums.contains(&e.0) {
                let en = &self.enums[e.0 as usize];
                let missing: Vec<String> = (0..n)
                    .filter(|c| !covered_cases.contains(c))
                    .map(|c| format!("`{}`", en.cases[c].name))
                    .collect();
                let left = if missing.is_empty() {
                    "remove it, since every case is named".to_string()
                } else {
                    format!("name {} instead", missing.join(", "))
                };
                let msg = format!(
                    "`{}` is marked `@exhaustive` where it is declared, so this `if` may not have a `default` arm; {} (section 6.6)",
                    en.name, left
                );
                self.error(default_span, msg);
            }
        }
        // Exhaustiveness (section 6.6).
        let mut exhaustive = has_default;
        if !has_default && sty != Types::UNKNOWN {
            if let Some((e, n)) = enum_cases {
                let missing: Vec<String> = (0..n)
                    .filter(|c| !covered_cases.contains(c))
                    .map(|c| format!("`{}`", self.enums[e.0 as usize].cases[c].name))
                    .collect();
                exhaustive = missing.is_empty();
                if !exhaustive && !is_stmt || !exhaustive && is_stmt {
                    self.error(
                        span,
                        format!(
                            "this `if` does not cover {}; add the case{} or `default`",
                            missing.join(", "),
                            if missing.len() > 1 { "s" } else { "" }
                        ),
                    );
                }
            } else if sty == Types::BOOL && !guards {
                exhaustive = covered_bools.contains(&true) && covered_bools.contains(&false);
                if !exhaustive {
                    self.error(span, "this `if` does not cover both `true` and `false`; add the other or `default`");
                }
            } else {
                self.error(span, "this `if` needs a `default` arm, since its values cannot all be listed (section 6.6)");
            }
        }
        let mut flow = if exhaustive {
            Flow {
                reachable: false,
                ..start.clone()
            }
        } else {
            start
        };
        for e in ends {
            flow = self.join(e, flow);
        }
        cx.flow = flow;
        let ty = if is_stmt {
            Types::VOID
        } else {
            self.unify_arms(values_for_ty, expected, own_type, span)
        };
        if !is_stmt {
            out_arms = out_arms
                .into_iter()
                .map(|a| hir::MatchArm {
                    values: a.values,
                    body: self.coerce_arm(a.body, ty),
                })
                .collect();
        }
        (
            hir::Match {
                subject: subj,
                guards,
                arms: out_arms,
            },
            ty,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_(
        &mut self,
        cx: &mut BodyCx,
        binding: Option<&ast::Ident>,
        subject: &ast::Expr,
        arms: &[ast::Arm],
        expected: Option<TyId>,
        own_type: bool,
        is_stmt: bool,
        span: Span,
    ) -> (hir::Check, TyId) {
        let subj = self.expr(cx, subject, None);
        let sty = subj.ty;
        // The subject: a variable, a binding, or a call (section 7.4).
        cx.scopes.push(HashMap::new());
        // `check (a[i])`: the arms narrow the element place (section 7.8).
        let elem = if binding.is_none() {
            self.elem_slot(&subj)
        } else {
            None
        };
        let (local, init) = match (binding, &subj.kind) {
            (Some(b), _) => {
                let l = self.declare_local(cx, b, sty);
                (l, Some(subj))
            }
            (None, _) if local_of(&subj).is_some() => (local_of(&subj).unwrap(), None),
            (
                None,
                ExprKind::Call(..)
                | ExprKind::Builtin(..)
                | ExprKind::Index { .. }
                | ExprKind::Narrow(_),
            ) => {
                let l = self.hidden_local(cx, sty, subject.span);
                (l, Some(subj))
            }
            (None, _) => {
                if sty != Types::UNKNOWN {
                    self.error(subject.span, "`if (x is)` needs a variable, a call, or a binding such as `if (u = find(id) is)`");
                }
                let l = self.hidden_local(cx, sty, subject.span);
                (l, Some(subj))
            }
        };
        cx.flow.assigned.insert(local);
        // For a variable, the arms start from what is known about it here.
        let mut remaining = cx.current_ty(local);
        if sty != Types::UNKNOWN && !self.types.is_union(remaining) {
            let s = self.types.show(remaining);
            self.error(
                subject.span,
                format!("`if (x is)` branches on a union, but this is `{}`", s),
            );
        }
        let start = cx.flow.clone();
        let mut ends = vec![];
        let mut out_arms = vec![];
        let mut values_for_ty = vec![];
        for (i, arm) in arms.iter().enumerate() {
            cx.flow = start.clone();
            let arm_ty = match &arm.labels {
                ast::ArmLabels::Default => {
                    if i + 1 != arms.len() {
                        self.error(arm.span, "`default` must be the last arm");
                    }
                    let t = remaining;
                    if t == Types::NEVER {
                        self.error(
                            arm.span,
                            "every member is already covered, so `default` can never run",
                        );
                    }
                    remaining = Types::NEVER;
                    t
                }
                ast::ArmLabels::Values(_) => {
                    self.error(
                        arm.span,
                        "an arm of `if (x is)` names types; values belong in `if (x ==)`",
                    );
                    Types::UNKNOWN
                }
                ast::ArmLabels::Types(tys) => {
                    let named: Vec<TyId> = tys.iter().map(|t| self.resolve_ty(t)).collect();
                    let test = self.types.union(&named);
                    if test == Types::UNKNOWN || remaining == Types::UNKNOWN {
                        Types::UNKNOWN
                    } else {
                        let t = self.types.intersect(remaining, test);
                        if t == Types::NEVER {
                            let (ts, rs) = (self.types.show(test), self.types.show(remaining));
                            self.error(arm.span, format!("this arm can never run: `{}` is not among the members left, `{}`", ts, rs));
                        }
                        remaining = self.types.minus(remaining, test);
                        t
                    }
                }
            };
            if arm_ty != Types::UNKNOWN && arm_ty != Types::NEVER {
                if arm_ty == cx.declared_ty(local) {
                    cx.flow.narrow.remove(&Slot::Local(local));
                } else {
                    cx.flow.narrow.insert(Slot::Local(local), arm_ty);
                }
                if let Some(s) = &elem {
                    if !self.has_miss(arm_ty) {
                        self.apply(cx, &vec![Fact::Ty(s.clone(), arm_ty)]);
                    }
                }
            }
            let (body, val) = self.arm_body(cx, &arm.body, expected, own_type, is_stmt);
            values_for_ty.extend(val);
            ends.push(std::mem::take(&mut cx.flow));
            out_arms.push(hir::CheckArm { ty: arm_ty, body });
        }
        let mut exhaustive = true;
        if remaining != Types::NEVER && remaining != Types::UNKNOWN && self.types.is_union(sty) {
            let s = self.types.show(remaining);
            self.error(
                span,
                format!(
                    "this `if` does not cover `{}`; add an arm for it or `default`",
                    s
                ),
            );
            exhaustive = false;
        }
        let mut flow = Flow {
            reachable: !exhaustive,
            ..start
        };
        for e in ends {
            flow = self.join(e, flow);
        }
        cx.flow = flow;
        cx.scopes.pop();
        let ty = if is_stmt {
            Types::VOID
        } else {
            self.unify_arms(values_for_ty, expected, own_type, span)
        };
        if !is_stmt {
            out_arms = out_arms
                .into_iter()
                .map(|a| hir::CheckArm {
                    ty: a.ty,
                    body: self.coerce_arm(a.body, ty),
                })
                .collect();
        }
        (
            hir::Check {
                local,
                init,
                arms: out_arms,
            },
            ty,
        )
    }
}

fn is_stmt_form(arms: &[ast::Arm]) -> bool {
    arms.iter().any(|a| matches!(a.body, ast::ArmBody::Stmt(_)))
}
