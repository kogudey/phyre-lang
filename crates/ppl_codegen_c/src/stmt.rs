//! Statements, functions and the program's entry point.
//!
//! Loops are C `for (;;)` loops with a label for `continue` and one for
//! `break`, so `break 2` and `continue 2` become a `goto` (section 6.3).
//! Every local is declared at the top of its function, so a `goto` never
//! jumps past a declaration.

use crate::coll::{has_discard, has_index};
use crate::Gen;
use ppl_sema::hir::*;
use ppl_sema::types::{Ty, TyId, Types};
use ppl_syntax::ast::BinaryOp;
use ppl_syntax::span::Span;

impl<'a> Gen<'a> {
    pub(crate) fn emit(&self, out: &mut String, line: &str) {
        for _ in 0..self.indent {
            out.push_str("    ");
        }
        out.push_str(line);
        out.push('\n');
    }

    pub(crate) fn block_pub(&mut self, b: &Block, out: &mut String) {
        self.block(b, out)
    }

    fn block(&mut self, b: &Block, out: &mut String) {
        self.scopes.push(vec![]);
        let long = self.is_long(b);
        let mut i = 0;
        while i < b.stmts.len() {
            if long {
                let (n, reads) = self.part_len(&b.stmts[i..]);
                if n > 0 {
                    let call = self.part(&b.stmts[i..i + n], &reads);
                    self.emit(out, &call);
                    i += n;
                    continue;
                }
            }
            self.stmt(&b.stmts[i], out);
            i += 1;
        }
        let depth = self.scopes.len() - 1;
        let c = self.cleanup_from(depth);
        if !c.is_empty() {
            self.emit(out, c.trim_end());
        }
        self.scopes.pop();
    }

    /// A block as one line, for an arm inside an expression.
    fn block_inline(&mut self, b: &Block) -> String {
        let saved = self.indent;
        self.indent = 0;
        let mut out = String::new();
        self.block(b, &mut out);
        self.indent = saved;
        out.replace('\n', " ")
    }

    /// A statement, then the release of the pool temporaries it made.
    pub(crate) fn stmt(&mut self, s: &Stmt, out: &mut String) {
        let m = self.mark();
        self.stmt_kind(s, out);
        let rl = self.take_temps(m);
        if !rl.is_empty() {
            self.emit(out, rl.trim_end());
        }
    }

    /// `place op= value` (section 5: operands run left to right): the
    /// place's indexes run, its current value is read, then the value
    /// runs, and the result is stored. `ty` is the type the operator works
    /// on: the place's type, or the member a union local is narrowed to.
    ///
    /// A value that cannot change the place (a number, a local, a call when
    /// the place is a local) needs no copy of the current value.
    fn assign_op(
        &mut self,
        place: &Place,
        op: BinaryOp,
        ty: TyId,
        value: &Expr,
        span: Span,
        out: &mut String,
    ) {
        let line = self.line(span);
        let pt = self.place_ty(place);
        let indexed = has_index(place);
        let concat = op == BinaryOp::Add && (ty == Types::STRING || ty == Types::BYTES);
        // Whether the value may change the place, or move its elements.
        let keep = !self.quiet(value)
            && match root_local(place) {
                Some(l) => changes_local(value, l),
                None => true,
            };
        if concat && !indexed && !keep {
            // `s += c ? a : b` adds a or b to s as it is, without
            // making the chosen text first.
            if let ExprKind::Ternary(c, a, b) = &value.kind {
                if a.ty == ty && b.ty == ty {
                    let add = |v: &Expr| Block {
                        stmts: vec![Stmt {
                            kind: StmtKind::AssignOp {
                                place: place.clone(),
                                op,
                                ty,
                                value: v.clone(),
                            },
                            span,
                        }],
                    };
                    let st = Stmt {
                        kind: StmtKind::If {
                            cond: (**c).clone(),
                            then: add(a),
                            otherwise: Some(add(b)),
                        },
                        span,
                    };
                    self.stmt(&st, out);
                    return;
                }
            }
        }
        let skip = if indexed {
            self.skip_label(place)
        } else {
            None
        };
        let mut pre = String::new();
        let mut temps = vec![];
        if indexed {
            self.place_temps(place, &mut pre, &mut temps);
        }
        let mut pc = self.op_place(place, pt, ty, &temps, &mut pre, line, skip);
        let mut parts = vec![];
        if concat {
            // `s += a + b …` adds every part to s, in place when it
            // can; the parts are all worked out first.
            crate::expr::concat_parts(value, &mut parts);
            if !indexed && !keep {
                let reps: Vec<_> = parts
                    .iter_mut()
                    .map(|e| {
                        let (b, from, to) = self.fused_rep(e)?;
                        *e = b;
                        Some((from, to))
                    })
                    .collect();
                if reps.iter().any(|r| r.is_some()) {
                    let code = self.add_rep(&pc, &parts, &reps);
                    self.emit(out, &format!("{{ {}{} }}", pre, code));
                    return;
                }
            }
        }
        let code = if keep {
            // The current value, held until the value has run. An element
            // is looked up again then, since its array or map may have a
            // new buffer, or be shared, by now.
            let cur = self.rt_val(pc.clone(), ty);
            let (code, old) = self.pool_var(cur, ty);
            pre.push_str(&format!("{}; ", code));
            let v = self.tmp();
            if concat {
                let (vpre, list) = self.text_parts(&parts);
                pre.push_str(&format!(
                    "{}ppl_str {}[{}] = {{{}}}; ",
                    vpre,
                    v,
                    parts.len(),
                    list
                ));
            } else {
                let c = self.ct(value.ty);
                let vc = self.expr(value);
                pre.push_str(&format!("{} {} = {}; ", c, v, vc));
            }
            if holds_index(place) {
                pc = self.op_place(place, pt, ty, &temps, &mut pre, line, skip);
            }
            if concat {
                format!("ppl_str_addn_to(&{}, &{}, {}, {});", pc, old, parts.len(), v)
            } else {
                let code = self.op_code(op, ty, &old, v, value.ty, line);
                format!("{} = {};", pc, code)
            }
        } else if concat {
            let (vpre, list) = self.text_parts(&parts);
            pre.push_str(&vpre);
            if parts.len() == 1 {
                format!("ppl_str_add(&{}, {});", pc, list)
            } else {
                format!(
                    "ppl_str_addn(&{}, {}, (ppl_str[]){{{}}});",
                    pc,
                    parts.len(),
                    list
                )
            }
        } else {
            let vc = self.expr(value);
            let code = self.op_code(op, ty, &pc, vc, value.ty, line);
            format!("{} = {};", pc, code)
        };
        self.emit(out, &format!("{{ {}{} }}", pre, code));
        if let Some(k) = skip {
            self.emit(out, &format!("skip_{}: ;", k));
        }
    }

    /// The place of `place op= …` as a C lvalue of type `ty`, which is the
    /// place's type `pt` or one member of it.
    #[allow(clippy::too_many_arguments)]
    fn op_place(
        &mut self,
        place: &Place,
        pt: TyId,
        ty: TyId,
        temps: &[String],
        pre: &mut String,
        line: i64,
        skip: Option<u32>,
    ) -> String {
        let pc = if has_index(place) {
            let mut pos = 0;
            let ptr = self.place_ptr(place, temps, &mut pos, pre, line, skip);
            format!("(*{})", ptr)
        } else {
            self.place(place)
        };
        if pt == ty {
            pc
        } else {
            self.read_member(pc, ty)
        }
    }

    /// `cur op v` for `place op= v`, where `v` has type `vt`.
    fn op_code(
        &mut self,
        op: BinaryOp,
        ty: TyId,
        cur: &str,
        v: String,
        vt: TyId,
        line: i64,
    ) -> String {
        if matches!(op, BinaryOp::Shl | BinaryOp::Shr) || ty == Types::DURATION {
            self.binop(op, ty, cur, &v, line)
        } else {
            let v = self.conv(v, vt, ty);
            self.binop(op, ty, cur, &v, line)
        }
    }

    /// Whether running an expression changes no place and runs no code of
    /// the program, so a place read before it has the same value after it.
    fn quiet(&self, e: &Expr) -> bool {
        use CollOp::*;
        let here = match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Bytes(_)
            | ExprKind::Duration(_)
            | ExprKind::Null
            | ExprKind::Undefined
            | ExprKind::Const(_)
            | ExprKind::EnumCase(..)
            | ExprKind::FnRef(_)
            | ExprKind::Local(_)
            | ExprKind::Static(..)
            | ExprKind::Deref(_)
            | ExprKind::ObjField(..)
            | ExprKind::Field(..)
            | ExprKind::Index { .. }
            | ExprKind::Interp(_)
            | ExprKind::Unary(..)
            | ExprKind::Concat(..)
            | ExprKind::Coalesce(..)
            | ExprKind::Ternary(..)
            | ExprKind::Is(..)
            | ExprKind::Try(_)
            | ExprKind::Coerce(_)
            | ExprKind::Narrow(_)
            | ExprKind::Array(_) => true,
            ExprKind::Binary { operand, .. } => matches!(
                self.p.types.get(*operand),
                Ty::Int(_)
                    | Ty::Float(_)
                    | Ty::Bool
                    | Ty::String
                    | Ty::Bytes
                    | Ty::Duration
                    | Ty::Enum(_)
            ),
            ExprKind::Coll(op, _) => matches!(
                op,
                Len | IsEmpty | First | Last | Get | GetOr | Has | Slice | Join
            ),
            ExprKind::Builtin(b, _) => matches!(
                b,
                Builtin::Prim(_)
                    | Builtin::StrLen
                    | Builtin::StrIndex
                    | Builtin::Convert
                    | Builtin::Parse
                    | Builtin::EnumValue
            ),
            // `escape(x)` that is only a `replace` chain over x.
            ExprKind::Call(..) => self.fused_rep(e).is_some(),
            ExprKind::Match(m) => m.arms.iter().all(|a| matches!(a.body, ArmBody::Expr(_))),
            _ => false,
        };
        let mut all = here;
        for_each_child(e, &mut |x| all = all && self.quiet(x));
        all
    }

    fn stmt_kind(&mut self, s: &Stmt, out: &mut String) {
        let line = self.line(s.span);
        match &s.kind {
            StmtKind::Let { local, init } => {
                if self.boxed(self.locals[local.0 as usize].1) {
                    self.let_boxed(*local, init.as_ref(), out);
                    return;
                }
                if let Some(e) = init {
                    let (name, lt) = self.locals[local.0 as usize].clone();
                    self.lend_to(*local, e);
                    let c = self.owned_to(e, lt);
                    self.lend_args = None;
                    self.emit(out, &format!("{} = {};", name, c));
                }
                self.own_local(*local);
            }
            StmtKind::Assign { place, value } => {
                let pt = self.place_ty(place);
                if let Place::ObjField { obj, class, field } = place {
                    if self.p.classes[class.0 as usize].fields[*field].lent {
                        // Set once, in `construct`: the object refers to it.
                        let o = self.expr(obj);
                        let lv = self.obj_field(&o, *class, *field);
                        let c = self.expr_to(value, pt);
                        self.emit(out, &format!("{lv} = ppl_res_ref({c});"));
                        return;
                    }
                }
                if has_index(place) {
                    // The indexes run first, then the value; then each
                    // index is checked and its buffer made this place's own.
                    let skip = self.skip_label(place);
                    let mut pre = String::new();
                    let mut temps = vec![];
                    self.place_temps(place, &mut pre, &mut temps);
                    // The value is held by the pool until it is stored, so
                    // a miss that leaves lets go of it.
                    let c = self.owned_to(value, pt);
                    let (code, v) = self.pool_var(c, pt);
                    pre.push_str(&format!("{}; ", code));
                    let mut pos = 0;
                    let ptr = self.place_ptr(place, &temps, &mut pos, &mut pre, line, skip);
                    let v = self.take(&v, pt);
                    let (n, vc) = (self.tmp(), self.ct(pt));
                    // A resource place closes its old resource first; the
                    // old value is let go of.
                    let close = self.close_code(&format!("(*{})", ptr), pt);
                    let rl = self.rl_code(&format!("(*{})", ptr), pt);
                    self.emit(
                        out,
                        &format!(
                            "{{ {}{} {} = {}; {}{}*{} = {}; }}",
                            pre, vc, n, v, close, rl, ptr, n
                        ),
                    );
                    if let Some(k) = skip {
                        self.emit(out, &format!("skip_{}: ;", k));
                    }
                    return;
                }
                let pc = self.place(place);
                if let Place::Local(l) = place {
                    self.lend_to(*l, value);
                }
                let c = self.owned_to(value, pt);
                self.lend_args = None;
                if self.p.types.holds_resource(pt) || self.managed(pt) {
                    // The place's old resource closes first (section 9.6),
                    // and its old value is let go of.
                    let t = self.tmp();
                    let tc = self.ct(pt);
                    let close = self.close_code(&pc, pt);
                    let rl = self.rl_code(&pc, pt);
                    self.emit(
                        out,
                        &format!("{{ {} {} = {}; {}{}{} = {}; }}", tc, t, c, close, rl, pc, t),
                    );
                } else {
                    self.emit(out, &format!("{} = {};", pc, c));
                }
            }
            StmtKind::AssignOp {
                place,
                op,
                ty,
                value,
            } => self.assign_op(place, *op, *ty, value, s.span, out),
            StmtKind::Expr(e) => {
                let c = self.expr(e);
                self.emit(out, &format!("{};", c));
            }
            StmtKind::Block(b) => {
                self.emit(out, "{");
                self.indent += 1;
                self.block(b, out);
                self.indent -= 1;
                self.emit(out, "}");
            }
            StmtKind::If {
                cond,
                then,
                otherwise,
            } => {
                let c = self.cond(cond);
                self.emit(out, &format!("if ({}) {{", c));
                self.indent += 1;
                self.block(then, out);
                self.indent -= 1;
                if let Some(o) = otherwise {
                    self.emit(out, "} else {");
                    self.indent += 1;
                    self.block(o, out);
                    self.indent -= 1;
                }
                self.emit(out, "}");
            }
            StmtKind::Loop {
                cond,
                test_first,
                body,
                step,
            } => {
                let k = self.new_loop();
                self.emit(out, "for (;;) {");
                self.indent += 1;
                if let (true, Some(c)) = (*test_first, cond) {
                    let c = self.cond(c);
                    self.emit(out, &format!("if (!({})) break;", c));
                }
                self.emit(out, "{");
                self.indent += 1;
                self.block(body, out);
                self.indent -= 1;
                self.emit(out, "}");
                self.emit(out, &format!("cont_{}: ;", k));
                if let Some(st) = step {
                    self.block(st, out);
                }
                if let (false, Some(c)) = (*test_first, cond) {
                    let c = self.cond(c);
                    self.emit(out, &format!("if (!({})) break;", c));
                }
                self.indent -= 1;
                self.emit(out, "}");
                self.end_loop(k, out);
            }
            StmtKind::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                // Inclusive and counting up; empty when start > end.
                let k = self.new_loop();
                let (name, vt) = self.locals[var.0 as usize].clone();
                let vc = self.ct(vt);
                let (sc, ec) = (self.expr(start), self.expr(end));
                let (sc, ec) = (self.conv(sc, start.ty, vt), self.conv(ec, end.ty, vt));
                let (a, b) = (self.tmp(), self.tmp());
                self.emit(out, "{");
                self.indent += 1;
                self.emit(out, &format!("{vc} {a} = {sc};"));
                self.emit(out, &format!("{vc} {b} = {ec};"));
                self.emit(out, &format!("if ({a} <= {b}) for (;;) {{"));
                self.indent += 1;
                self.emit(out, &format!("{} = {};", name, a));
                self.emit(out, "{");
                self.indent += 1;
                self.block(body, out);
                self.indent -= 1;
                self.emit(out, "}");
                self.emit(out, &format!("cont_{}: ;", k));
                self.emit(out, &format!("if ({a} == {b}) break;"));
                self.emit(out, &format!("{a}++;"));
                self.indent -= 1;
                self.emit(out, "}");
                self.indent -= 1;
                self.emit(out, "}");
                self.end_loop(k, out);
            }
            StmtKind::ForString {
                var,
                index,
                string,
                body,
            } => {
                // Character by character, a character being one code point.
                // The loop holds the string and the variable a view of it.
                self.emit(out, "{");
                self.indent += 1;
                self.scopes.push(vec![]);
                let name = self.locals[var.0 as usize].0.clone();
                let sc = self.owned(string);
                let (code, s) = self.pool_var(sc, Types::STRING);
                self.emit(out, &format!("{};", code));
                self.own_local(*var);
                let k = self.new_loop();
                let (pos, n, len) = (self.tmp(), self.tmp(), self.tmp());
                self.emit(out, &format!("int64_t {pos} = 0, {n} = 0;"));
                self.emit(out, &format!("while ({pos} < {s}.len) {{"));
                self.indent += 1;
                self.emit(
                    out,
                    &format!("int64_t {len} = ppl_utf8_size((unsigned char){s}.p[{pos}]);"),
                );
                self.emit(
                    out,
                    &format!("if ({pos} + {len} > {s}.len) {len} = {s}.len - {pos};"),
                );
                self.emit(
                    out,
                    &format!("ppl_rl_str(&{name}); {name} = ppl_str_rt((ppl_str){{ {s}.p + {pos}, {len}, {s}.h }});"),
                );
                self.emit(out, &format!("{pos} += {len};"));
                if let Some(i) = index {
                    let iname = self.locals[i.0 as usize].0.clone();
                    self.emit(out, &format!("{} = {};", iname, n));
                }
                self.emit(out, "{");
                self.indent += 1;
                self.block(body, out);
                self.indent -= 1;
                self.emit(out, "}");
                self.emit(out, &format!("cont_{}: ;", k));
                self.emit(out, &format!("{n}++;"));
                self.indent -= 1;
                self.emit(out, "}");
                self.end_loop(k, out);
                let depth = self.scopes.len() - 1;
                let c = self.cleanup_from(depth);
                if !c.is_empty() {
                    self.emit(out, c.trim_end());
                }
                self.scopes.pop();
                self.indent -= 1;
                self.emit(out, "}");
            }
            StmtKind::ForColl {
                var,
                key,
                coll,
                body,
            } => self.for_coll(*var, *key, coll, body, out),
            StmtKind::Break(n) => {
                let i = self.loops.len() - *n as usize;
                let k = self.loops[i];
                let d = self.loop_scopes[i];
                let c = self.cleanup_from(d);
                self.emit(out, &format!("{}goto brk_{};", c, k));
            }
            StmtKind::Continue(n) => {
                let i = self.loops.len() - *n as usize;
                let k = self.loops[i];
                let d = self.loop_scopes[i];
                let c = self.cleanup_from(d);
                self.emit(out, &format!("{}goto cont_{};", c, k));
            }
            StmtKind::Close(l) => {
                let (name, t) = self.locals[l.0 as usize].clone();
                let c = self.close_code(&name, t);
                let f = self.forget_code(&name, t);
                self.emit(out, format!("{}{}", c, f).trim_end());
            }
            StmtKind::Return(e) => {
                // The value is worked out before the locals close and are
                // let go of, so the cleanup comes after it (it includes
                // the pool temporaries the value made). A local that is
                // returned moves its resource to the caller (section 9.6).
                let resource_local = |g: &Self, e: &Expr| -> Option<(String, TyId)> {
                    let mut core = e;
                    while let ExprKind::Coerce(y) | ExprKind::Narrow(y) = &core.kind {
                        core = y;
                    }
                    match core.kind {
                        ExprKind::Local(l) => {
                            let (name, lt) = g.locals[l.0 as usize].clone();
                            g.p.types.holds_resource(lt).then_some((name, lt))
                        }
                        _ => None,
                    }
                };
                if self.is_main {
                    match e {
                        Some(e) => {
                            let c = self.expr(e);
                            let cleanup = self.exit_cleanup();
                            let t = self.tmp();
                            self.emit(
                                out,
                                &format!(
                                    "{{ int64_t {} = {}; {}ppl_leak_check(); return ppl_finish({}); }}",
                                    t, c, cleanup, t
                                ),
                            );
                        }
                        None => {
                            let cleanup = self.exit_cleanup();
                            self.emit(out, &format!("{}ppl_leak_check(); return ppl_finish(0);", cleanup))
                        }
                    }
                    return;
                }
                let ret = self.ret;
                match e {
                    Some(e) if self.voidish(ret) => {
                        let c = self.expr(e);
                        let cleanup = self.exit_cleanup();
                        self.emit(out, &format!("{{ {}; {}return; }}", c, cleanup));
                    }
                    Some(e) => {
                        let c = self.owned_to(e, ret);
                        let mut cleanup = self.exit_cleanup();
                        if let Some((name, lt)) = resource_local(self, e) {
                            cleanup = format!("{}{}", self.forget_code(&name, lt), cleanup);
                        }
                        let t = self.tmp();
                        let rc = self.ct(ret);
                        self.emit(
                            out,
                            &format!("{{ {} {} = {}; {}return {}; }}", rc, t, c, cleanup, t),
                        );
                    }
                    None => {
                        let cleanup = self.exit_cleanup();
                        let r = self.void_return();
                        self.emit(out, &format!("{}{}", cleanup, r));
                    }
                }
            }
            StmtKind::Echo(es) => {
                for e in es {
                    let e = self.text_of(e);
                    let c = self.expr(e);
                    let t = self.text_b(c, e.ty);
                    self.emit(out, &format!("ppl_echo({});", t));
                }
            }
            StmtKind::Match(m) => {
                let code = self.match_code(m, None);
                self.emit(out, &format!("{{ {} }}", code));
            }
            StmtKind::Check(c) => {
                let code = self.check_code(c, None);
                self.emit(out, &format!("{{ {} }}", code));
            }
            StmtKind::Lock {
                targets,
                read,
                body,
            } => self.lock_stmt(targets, *read, body, line, out),
            StmtKind::Select(arms) => self.select(arms, line, out),
        }
    }

    /// A label to jump to when `discard` skips the write, if one is needed.
    fn skip_label(&mut self, place: &Place) -> Option<u32> {
        if has_discard(place) {
            self.label += 1;
            Some(self.label)
        } else {
            None
        }
    }

    /// `foreach` over an array, fixed-size array, map or set. It walks the
    /// collection as it was when the loop began (section 19.2): the loop
    /// holds the buffer, so a change made in the body copies it. The loop
    /// variables hold their values, each let go of when the next comes.
    fn for_coll(
        &mut self,
        var: LocalId,
        key: Option<LocalId>,
        coll: &Expr,
        body: &Block,
        out: &mut String,
    ) {
        let ct = coll.ty;
        let (name, vt) = self.locals[var.0 as usize].clone();
        let key = key.map(|l| (l, self.locals[l.0 as usize].clone()));
        self.emit(out, "{");
        self.indent += 1;
        self.scopes.push(vec![]);
        let cc = self.owned(coll);
        let (code, s) = self.pool_var(cc, ct);
        self.emit(out, &format!("{};", code));
        self.own_local(var);
        if let Some((l, _)) = &key {
            self.own_local(*l);
        }
        let k = self.new_loop();
        let i = self.tmp();
        let map = matches!(self.p.types.get(ct), Ty::Map(..) | Ty::Set(_));
        let set_var = |g: &mut Self, out: &mut String, n: &str, nt: TyId, v: String, t: TyId| {
            let c = g.conv_b(v, t, nt);
            let c = g.rt_val(c, nt);
            let rl = g.rl_code(n, nt);
            g.emit(out, &format!("{}{} = {};", rl, n, c));
        };
        if map {
            // The entry struct comes with the map's description.
            self.map_desc(ct);
            let en = format!("ppl_me_{}", ct.0);
            let (kt, val) = match *self.p.types.get(ct) {
                Ty::Map(kt, v) => (kt, Some(v)),
                Ty::Set(e) => (e, None),
                _ => unreachable!(),
            };
            let e = self.tmp();
            self.emit(
                out,
                &format!("for (int64_t {i} = 0; {s}.h && {i} < {s}.h->used; {i}++) {{"),
            );
            self.indent += 1;
            self.emit(out, &format!("{en} *{e} = &(({en} *)ppl_mdata({s}))[{i}];"));
            self.emit(out, &format!("if (!{e}->e.alive) continue;"));
            match val {
                Some(v) => {
                    if let Some((_, (kn, klt))) = &key {
                        set_var(self, out, kn, *klt, format!("{}->k", e), kt);
                    }
                    set_var(self, out, &name, vt, format!("{}->v", e), v);
                }
                None => set_var(self, out, &name, vt, format!("{}->k", e), kt),
            }
        } else {
            let e = self.elem_ty(ct);
            let ec = self.ct(e);
            let (data, n) = self.seq_view(&s, ct);
            self.emit(out, &format!("for (int64_t {i} = 0; {i} < {n}; {i}++) {{"));
            self.indent += 1;
            if let Some((_, (kn, klt))) = &key {
                let kc = self.conv(i.clone(), Types::INT, *klt);
                self.emit(out, &format!("{} = {};", kn, kc));
            }
            set_var(
                self,
                out,
                &name,
                vt,
                format!("(({} *){})[{}]", ec, data, i),
                e,
            );
        }
        self.emit(out, "{");
        self.indent += 1;
        self.block(body, out);
        self.indent -= 1;
        self.emit(out, "}");
        self.emit(out, &format!("cont_{}: ;", k));
        self.indent -= 1;
        self.emit(out, "}");
        self.end_loop(k, out);
        // Let go of the buffer the loop held and the last values.
        let depth = self.scopes.len() - 1;
        let c = self.cleanup_from(depth);
        if !c.is_empty() {
            self.emit(out, c.trim_end());
        }
        self.scopes.pop();
        self.indent -= 1;
        self.emit(out, "}");
    }

    fn new_loop(&mut self) -> u32 {
        self.label += 1;
        self.loops.push(self.label);
        self.loop_scopes.push(self.scopes.len());
        self.label
    }

    fn end_loop(&mut self, k: u32, out: &mut String) {
        self.loops.pop();
        self.loop_scopes.pop();
        self.emit(out, &format!("brk_{}: ;", k));
    }

    /// `return;` in the current function: plain, or the `void` member of
    /// `!void`.
    fn void_return(&mut self) -> String {
        let ret = self.ret;
        if self.p.types.is_union(ret) {
            let c = self.ct(ret);
            format!("return ({}){{ .tag = {} }};", c, Types::VOID.0)
        } else {
            "return;".into()
        }
    }

    fn arm_body(&mut self, body: &ArmBody, result: Option<(&str, TyId)>) -> String {
        match body {
            ArmBody::Expr(e) => match result {
                Some((r, rty)) => {
                    let c = self.owned_to(e, rty);
                    format!("{} = {};", r, c)
                }
                None => {
                    let c = self.expr(e);
                    format!("{};", c)
                }
            },
            ArmBody::Block(b) => self.block_inline(b),
        }
    }

    /// An `if (x ==)` as C statements; arms that give a value store it in
    /// `result` (section 6.6).
    pub(crate) fn match_code(&mut self, m: &Match, result: Option<(&str, TyId)>) -> String {
        let mut s = String::new();
        let subject = if m.guards {
            None
        } else {
            let values = m.arms.iter().flat_map(|a| &a.values);
            if self.managed(m.subject.ty) && !values.clone().all(|v| self.quiet(v)) {
                // Held, so code an arm's value runs cannot let go of it.
                let c = self.owned(&m.subject);
                let (code, t) = self.pool_var(c, m.subject.ty);
                s.push_str(&format!("{}; ", code));
                Some(t)
            } else {
                let t = self.tmp();
                let c = self.expr(&m.subject);
                let sc = self.ct(m.subject.ty);
                s.push_str(&format!("{} {} = {}; ", sc, t, c));
                Some(t)
            }
        };
        let mut first = true;
        let mut default = None;
        for arm in &m.arms {
            if arm.values.is_empty() {
                default = Some(arm);
                continue;
            }
            let mut conds = vec![];
            for v in &arm.values {
                let vc = self.expr(v);
                conds.push(match &subject {
                    None => vc,
                    Some(t) => {
                        let vc = self.conv_b(vc, v.ty, m.subject.ty);
                        self.eq(t, &vc, m.subject.ty)
                    }
                });
            }
            let body = self.arm_body(&arm.body, result);
            s.push_str(&format!(
                "{}if ({}) {{ {} }} ",
                if first { "" } else { "else " },
                conds.join(" || "),
                body
            ));
            first = false;
        }
        let tail = match default {
            Some(a) => Some(self.arm_body(&a.body, result)),
            None if result.is_some() => Some("ppl_unreachable();".to_string()),
            None => None,
        };
        if let Some(t) = tail {
            if first {
                s.push_str(&t);
            } else {
                s.push_str(&format!("else {{ {} }}", t));
            }
        }
        s
    }

    /// An `if (x is)` as C statements (section 7.4). In an expression the last
    /// arm takes whatever is left, since the checker proved the arms cover
    /// every member.
    pub(crate) fn check_code(&mut self, c: &Check, result: Option<(&str, TyId)>) -> String {
        let mut s = String::new();
        let (name, lty) = self.locals[c.local.0 as usize].clone();
        // A resource made for the `if` closes when it ends.
        self.scopes.push(vec![]);
        if let Some(init) = &c.init {
            let v = self.owned_to(init, lty);
            s.push_str(&format!("{} = {}; ", name, v));
            self.own_local(c.local);
        }
        let n = c.arms.len();
        for (k, arm) in c.arms.iter().enumerate() {
            let body = self.arm_body(&arm.body, result);
            if k == n - 1 && result.is_some() {
                if k == 0 {
                    s.push_str(&body);
                } else {
                    s.push_str(&format!("else {{ {} }}", body));
                }
            } else {
                let cond = self.is_cond(&name, lty, arm.ty);
                s.push_str(&format!(
                    "{}if ({}) {{ {} }} ",
                    if k == 0 { "" } else { "else " },
                    cond,
                    body
                ));
            }
        }
        let depth = self.scopes.len() - 1;
        let c = self.cleanup_from(depth);
        if !c.is_empty() {
            s.push_str(&format!("; {}", c));
        }
        self.scopes.pop();
        s
    }

    pub(crate) fn start_body(&mut self, body: &Body, fn_name: &str, ret: TyId, is_main: bool) {
        self.locals = body
            .locals
            .iter()
            .enumerate()
            .map(|(i, l)| (format!("v{}_{}", i, crate::ident(&l.name)), l.ty))
            .collect();
        self.kept = ppl_sema::kept_locals(&body.block);
        self.fn_name = fn_name.to_string();
        self.ret = ret;
        self.is_main = is_main;
        self.loops.clear();
        self.loop_scopes.clear();
        self.scopes.clear();
        self.indent = 1;
    }

    fn declare_locals(&mut self, skip: &[LocalId], out: &mut String) {
        for i in 0..self.locals.len() {
            if skip.contains(&LocalId(i as u32)) {
                continue;
            }
            let (name, ty) = self.locals[i].clone();
            if self.voidish(ty) {
                continue;
            }
            let c = self.ct(ty);
            self.emit(out, &format!("{} {} = {{0}};", c, name));
        }
    }

    /// The prototype and the definition of a function.
    pub(crate) fn function(&mut self, id: FnId, f: &Function) -> (String, String) {
        self.start_body(&f.body, &f.name, f.ret, false);
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| {
                let c = self.ct(p.ty);
                format!("{} {}", c, self.locals[p.local.0 as usize].0)
            })
            .collect();
        let rc = self.ct(f.ret);
        let proto = format!(
            "{}{} {}({})",
            self.linkage(),
            rc,
            self.fn_c_name(id),
            if params.is_empty() {
                "void".to_string()
            } else {
                params.join(", ")
            }
        );
        // A function that lends some parameters: its code goes
        // in `…_b`, which the calls the compiler sees use, and the usual
        // entry, which holds its arguments, calls it and lets go of them.
        let lends: Vec<bool> = (0..f.params.len()).map(|j| self.lends(id, j)).collect();
        let refs: Vec<bool> = (0..f.params.len()).map(|j| self.by_ref(id, j)).collect();
        let lend_any = lends.iter().chain(&refs).any(|&b| b);
        let (proto, entry) = if lend_any {
            let body_name = self.fn_b_name(id);
            let names: Vec<String> = f
                .params
                .iter()
                .map(|p| self.locals[p.local.0 as usize].0.clone())
                .collect();
            let given: Vec<String> = names
                .iter()
                .zip(&refs)
                .map(|(n, r)| if *r { format!("&{n}") } else { n.clone() })
                .collect();
            let call = format!("{}({})", body_name, given.join(", "));
            let mut rl = String::new();
            for (j, p) in f.params.iter().enumerate() {
                if lends[j] {
                    rl.push_str(&self.rl_code(&names[j], p.ty));
                }
            }
            let body = if rc == "void" {
                format!("    {};\n    {}\n", call, rl.trim_end())
            } else {
                format!(
                    "    {} r = {};\n    {}\n    return r;\n",
                    rc,
                    call,
                    rl.trim_end()
                )
            };
            let entry = format!("{} {{\n{}}}\n", proto, body);
            let mut bparams = params.clone();
            for (j, p) in f.params.iter().enumerate() {
                if refs[j] {
                    bparams[j] = format!("{} *{}", self.ct(p.ty), names[j]);
                    self.locals[p.local.0 as usize].0 = format!("(*{})", names[j]);
                }
            }
            let bproto = format!(
                "{}{} {}({})",
                self.linkage(),
                rc,
                body_name,
                bparams.join(", ")
            );
            (format!("{};\n{}", bproto, proto), Some((bproto, entry)))
        } else {
            (proto, None)
        };
        let head = match &entry {
            Some((bproto, _)) => bproto.clone(),
            None => proto.clone(),
        };
        let mut out = format!("/* fn {} */\n{} {{\n", f.name, head);
        let skip: Vec<LocalId> = f.params.iter().map(|p| p.local).collect();
        for p in &f.params {
            let name = self.locals[p.local.0 as usize].0.clone();
            self.emit(&mut out, &format!("(void){};", name));
        }
        self.declare_locals(&skip, &mut out);
        let pool_at = out.len();
        // `move` parameters own their resource until the function ends;
        // every parameter holds what it was given that is counted.
        self.scopes.push(vec![]);
        for (j, p) in f.params.iter().enumerate() {
            if p.moved {
                self.own_local(p.local);
            } else if lends[j] {
                // Lent: the caller keeps it alive and lets go of it.
            } else if self.managed(p.ty) {
                self.scopes[0].push(crate::mem::Cleanup::Held(p.local));
            }
        }
        self.block(&f.body.block, &mut out);
        let c = self.cleanup_from(0);
        if !c.is_empty() {
            self.emit(&mut out, c.trim_end());
        }
        self.scopes.pop();
        // Falling off the end: `!void` returns its `void` member; any
        // other non-void function was proved to return before this.
        if self.p.types.is_union(f.ret) && self.p.types.contains(f.ret, Types::VOID) {
            let r = self.void_return();
            self.emit(&mut out, &r);
        } else if !self.voidish(f.ret) {
            self.emit(&mut out, "ppl_unreachable();");
        }
        out.push_str("}\n");
        let pool = self.pool_decl_text();
        out.insert_str(pool_at, &pool);
        if let Some((_, entry)) = entry {
            out.push_str(&entry);
        }
        (proto, out)
    }

    pub(crate) fn main(&mut self) -> String {
        let p = self.p;
        let lib = p.lib_mode;
        self.start_body(&p.main, "main", Types::INT, true);
        let mut out = if lib {
            // A C library (section 15.6): the start file's statements run
            // once, before the first exported function runs.
            String::from("static int ppl_lib_main(void) {\n")
        } else {
            String::from("int main(int argc, char **argv) {\n")
        };
        if !lib {
            self.emit(&mut out, "ppl_stack_start();");
            self.emit(&mut out, "ppl_argc = argc;");
            self.emit(&mut out, "ppl_argv = argv;");
        }
        self.emit(&mut out, "ppl_files = ppl_file_table;");
        self.emit(
            &mut out,
            &format!("ppl_plain_error_type = {};", Types::ERROR.0),
        );
        self.declare_locals(&[], &mut out);
        let pool_at = out.len();
        self.scopes.push(vec![]);
        self.consts_init(&mut out);
        self.block(&p.main.block, &mut out);
        let c = self.cleanup_from(0);
        if !c.is_empty() {
            self.emit(&mut out, c.trim_end());
        }
        self.scopes.pop();
        let c = self.statics_cleanup();
        if !c.is_empty() {
            self.emit(&mut out, c.trim_end());
        }
        if !lib {
            self.emit(&mut out, "ppl_globals_end();");
            self.emit(&mut out, "ppl_leak_check();");
            self.emit(&mut out, "return ppl_finish(0);");
        } else {
            self.emit(&mut out, "return 0;");
        }
        out.push_str("}\n");
        let pool = self.pool_decl_text();
        out.insert_str(pool_at, &pool);
        if lib {
            out.push_str("\nstatic pthread_once_t ppl_lib_once = PTHREAD_ONCE_INIT;\n\nstatic void ppl_lib_start(void) {\n    (void)ppl_lib_main();\n}\n\n/* Runs the start file's statements the first time C calls into the\n * library, whichever thread calls. */\nstatic void ppl_lib_init(void) {\n    pthread_once(&ppl_lib_once, ppl_lib_start);\n}\n");
            return out;
        }
        let mut s = self.leak_check_fn();
        s.push_str(&out);
        s
    }

    /// Sets the constants, in the order they depend on each other, then
    /// runs the static initializers.
    pub(crate) fn consts_init(&mut self, out: &mut String) {
        let p = self.p;
        for c in self.const_order() {
            let k = &p.consts[c.0 as usize];
            let m = self.mark();
            let v = self.owned_to(&k.value, k.ty);
            let name = self.const_name(c);
            self.emit(out, &format!("{} = {};", name, v));
            let rl = self.take_temps(m);
            if !rl.is_empty() {
                self.emit(out, rl.trim_end());
            }
        }
        for &s in &p.static_inits {
            let name = self.fn_c_name(s);
            self.emit(out, &format!("{}();", name));
        }
    }

    /// `ppl_globals_end`: lets go of the constants and static properties
    /// and frees the runtime's own tables, so a memory checker finds
    /// nothing left when main returns. Skipped while threads still run,
    /// since they may be reading them.
    pub(crate) fn globals_end_fn(&mut self) -> String {
        let p = self.p;
        let mut b = String::from(
            "static void ppl_globals_end(void) {\n#ifdef PPL_THREADS\n    if (PPL_GET(ppl_threads_live) > 0) return;\n#endif\n",
        );
        for i in 0..p.consts.len() {
            let t = p.consts[i].ty;
            let name = self.const_name(ConstId(i as u32));
            let r = self.rl_code(&name, t);
            if !r.is_empty() {
                b.push_str(&format!("    {}\n", r.trim_end()));
            }
        }
        for (ci, c) in p.classes.iter().enumerate() {
            for (i, f) in c.statics.iter().enumerate() {
                if self.voidish(f.ty) {
                    continue;
                }
                let name = self.static_c(ppl_sema::types::ClassId(ci as u32), i);
                let r = self.rl_code(&name, f.ty);
                if !r.is_empty() {
                    b.push_str(&format!("    {}\n", r.trim_end()));
                }
            }
        }
        b.push_str("    ppl_rt_end();\n}\n\n");
        b
    }

    /// `ppl_leak_check`: when `PPL_LEAKCHECK` is set, reports on stderr
    /// how many blocks are still live after `ppl_globals_end`.
    fn leak_check_fn(&mut self) -> String {
        let mut b = self.globals_end_fn();
        b.push_str("static void ppl_leak_check(void) {\n    if (!getenv(\"PPL_LEAKCHECK\")) return;\n    ppl_cc_collect();\n    fflush(stdout);\n    fprintf(stderr, \"ppl leak check: %\" PRId64 \" live\\n\", ppl_live);\n}\n\n");
        b
    }

    /// Constants ordered so each comes after those it reads.
    pub(crate) fn const_order(&self) -> Vec<ConstId> {
        fn deps(e: &Expr, out: &mut Vec<ConstId>) {
            if let ExprKind::Const(c) = e.kind {
                out.push(c);
            }
            for_each_child(e, &mut |x| deps(x, out));
        }
        fn visit(c: ConstId, p: &Program, seen: &mut Vec<bool>, order: &mut Vec<ConstId>) {
            if seen[c.0 as usize] {
                return;
            }
            seen[c.0 as usize] = true;
            let mut ds = vec![];
            deps(&p.consts[c.0 as usize].value, &mut ds);
            for d in ds {
                visit(d, p, seen, order);
            }
            order.push(c);
        }
        let p = self.p;
        let mut seen = vec![false; p.consts.len()];
        let mut order = vec![];
        for i in 0..p.consts.len() {
            visit(ConstId(i as u32), p, &mut seen, &mut order);
        }
        order
    }
}

/// The local a place is, or is a record field of.
fn root_local(place: &Place) -> Option<LocalId> {
    match place {
        Place::Local(l) => Some(*l),
        Place::Field(inner, _) => root_local(inner),
        _ => None,
    }
}

/// Whether a place lies in an element of an array or map, whose buffer may
/// move.
fn holds_index(place: &Place) -> bool {
    match place {
        Place::Index { .. } => true,
        Place::Field(inner, _) => holds_index(inner),
        _ => false,
    }
}

/// Whether running `e` may change local `l`. Only a place written inside
/// `e` itself can: a function or closure called there has no way to reach
/// the caller's locals.
fn changes_local(e: &Expr, l: LocalId) -> bool {
    fn root(place: &Place) -> Option<LocalId> {
        match place {
            Place::Local(l) => Some(*l),
            Place::Field(inner, _) | Place::Index { base: inner, .. } => root(inner),
            _ => None,
        }
    }
    let here = match &e.kind {
        ExprKind::IncDec { place, .. }
        | ExprKind::CollMut { place, .. }
        | ExprKind::PlaceAddr(place) => root(place) == Some(l),
        ExprKind::Builtin(Builtin::CAddr, _) | ExprKind::LockTry { .. } => true,
        ExprKind::Match(m) => m.arms.iter().any(|a| matches!(a.body, ArmBody::Block(_))),
        ExprKind::Check(c) => c.arms.iter().any(|a| matches!(a.body, ArmBody::Block(_))),
        _ => false,
    };
    let mut any = here;
    for_each_child(e, &mut |x| any = any || changes_local(x, l));
    any
}

/// Calls `f` on each expression directly inside `e`.
fn for_each_child(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    match &e.kind {
        ExprKind::Interp(parts) => {
            for p in parts {
                if let InterpPart::Value(v) = p {
                    f(v);
                }
            }
        }
        ExprKind::Unary(_, x)
        | ExprKind::Is(x, _)
        | ExprKind::Field(x, _)
        | ExprKind::Try(x)
        | ExprKind::Move(x)
        | ExprKind::Coerce(x)
        | ExprKind::Narrow(x) => f(x),
        ExprKind::Binary { lhs, rhs, .. }
        | ExprKind::Concat(lhs, rhs)
        | ExprKind::Coalesce(lhs, rhs) => {
            f(lhs);
            f(rhs);
        }
        ExprKind::Ternary(a, b, c) => {
            f(a);
            f(b);
            f(c);
        }
        ExprKind::Call(_, xs)
        | ExprKind::Builtin(_, xs)
        | ExprKind::Record(_, xs)
        | ExprKind::Array(xs)
        | ExprKind::Set(xs)
        | ExprKind::Coll(_, xs)
        | ExprKind::New(_, xs)
        | ExprKind::Virtual { args: xs, .. }
        | ExprKind::IfaceCall { args: xs, .. }
        | ExprKind::Closure { captures: xs, .. }
        | ExprKind::Spawn(_, xs)
        | ExprKind::Sync(_, xs) => xs.iter().for_each(|x| f(x)),
        ExprKind::CallValue(c, xs) => {
            f(c);
            xs.iter().for_each(|x| f(x));
        }
        ExprKind::ObjField(x, ..) => f(x),
        ExprKind::LockTry {
            timeout: Some(t), ..
        } => f(t),
        ExprKind::Map(pairs) => pairs.iter().for_each(|(k, v)| {
            f(k);
            f(v);
        }),
        ExprKind::Index { object, index, .. } => {
            f(object);
            f(index);
        }
        ExprKind::CollMut { place, args, .. } => {
            place_exprs(place, f);
            args.iter().for_each(|x| f(x));
        }
        ExprKind::IncDec { place, .. } | ExprKind::PlaceAddr(place) => place_exprs(place, f),
        ExprKind::With(x, changes) => {
            f(x);
            changes.iter().for_each(|(_, v)| f(v));
        }
        ExprKind::Match(m) => {
            f(&m.subject);
            for a in &m.arms {
                a.values.iter().for_each(|v| f(v));
                if let ArmBody::Expr(x) = &a.body {
                    f(x);
                }
            }
        }
        ExprKind::Check(c) => {
            if let Some(i) = &c.init {
                f(i);
            }
            for a in &c.arms {
                if let ArmBody::Expr(x) = &a.body {
                    f(x);
                }
            }
        }
        _ => {}
    }
}

/// Calls `f` on each index expression in a place.
fn place_exprs(place: &Place, f: &mut dyn FnMut(&Expr)) {
    match place {
        Place::Local(_) | Place::Static(..) | Place::Deref(_) => {}
        Place::ObjField { obj, .. } => f(obj),
        Place::Field(inner, _) => place_exprs(inner, f),
        Place::Index { base, index, .. } => {
            place_exprs(base, f);
            f(index);
        }
    }
}

impl Gen<'_> {
    /// `s += …` where some parts replace bytes in a text: the
    /// length of every part is worked out first, s gets room once, and
    /// each part is written straight into it, so the replaced text is
    /// never a string of its own. The parts are borrowed; one may lie in
    /// s's own block, which s lets go of only after they are copied.
    fn add_rep(
        &mut self,
        pc: &str,
        parts: &[&Expr],
        reps: &[Option<(Vec<u8>, Vec<String>)>],
    ) -> String {
        let (mut code, items) = self.text_parts_v(parts);
        let n = parts.len();
        let v = self.tmp();
        code.push_str(&format!(
            "ppl_str {v}[{n}] = {{{}}}; int64_t {v}_a = 0; ",
            items.join(", ")
        ));
        for (i, r) in reps.iter().enumerate() {
            match r {
                Some((from, to)) => code.push_str(&format!(
                    "ppl_str {v}_t{i}[] = {{{}}}; bool {v}_h{i}; {v}_a += ppl_rep_len({v}[{i}], {}, {}, {v}_t{i}, &{v}_h{i}); ",
                    to.join(", "),
                    crate::c_bytes(from),
                    from.len()
                )),
                None => code.push_str(&format!("{v}_a += {v}[{i}].len; ")),
            }
        }
        code.push_str(&format!(
            "if ({v}_a) {{ ppl_str {v}_o; char *{v}_w = ppl_str_room(&{pc}, {n}, {v}, {v}_a, 16, &{v}_o); "
        ));
        for (i, r) in reps.iter().enumerate() {
            match r {
                Some((from, _)) => code.push_str(&format!(
                    "{v}_w = ppl_rep_put({v}_w, {v}[{i}], {}, {}, {v}_t{i}, {v}_h{i}); ",
                    crate::c_bytes(from),
                    from.len()
                )),
                None => code.push_str(&format!("{v}_w = ppl_str_put({v}_w, {v}[{i}]); ")),
            }
        }
        code.push_str(&format!(
            "(void){v}_w; ppl_str_done(&{pc}, {v}_a, {v}_o); }}"
        ));
        code
    }
}
