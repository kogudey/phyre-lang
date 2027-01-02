//! Closures and function values (sections 10.4 and 10.5).
//!
//! A closure is lifted into a function of its own. Its first parameters
//! hold the captured values, in the order of the outer locals, and the
//! closure's own parameters follow. The value made where the closure is
//! written pairs that function with the captured values.

use std::collections::{BTreeSet, HashMap};

use ppl_syntax::ast;
use ppl_syntax::span::Span;

use super::{BodyCx, Checker};
use crate::hir::{self, ExprKind, FnId, LocalId, StmtKind};
use crate::types::{Ty, TyId, Types};

use super::expr::{mk, unknown};

impl<'a> Checker<'a> {
    pub(crate) fn closure(
        &mut self,
        outer: &mut BodyCx,
        c: &ast::Closure,
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let spawning = std::mem::replace(&mut self.spawning, false);
        let param_tys: Vec<TyId> = c.params.iter().map(|p| self.param_ty(p)).collect();
        for p in &c.params {
            if let Some(d) = &p.default {
                self.error(d.span, "a closure's parameters have no defaults");
            }
        }
        let expected_ret = expected.and_then(|t| match self.types.get(t) {
            Ty::Func(ps, r, _) if ps.len() == param_tys.len() => Some(*r),
            _ => None,
        });
        let declared_ret = c.ret.as_ref().map(|t| self.resolve_ty(t));

        // The inner body sees every outer local as a read-only copy.
        let mut cx = BodyCx::new(Types::VOID, false, "closure");
        cx.owner = outer.owner;
        cx.in_test = outer.in_test;
        cx.test_file = outer.test_file;
        let mut map: Vec<(LocalId, LocalId)> = vec![];
        let mut scope0: HashMap<String, LocalId> = HashMap::new();
        let mut visible: Vec<(String, LocalId)> = vec![];
        for s in &outer.scopes {
            for (n, &l) in s {
                visible.push((n.clone(), l));
            }
        }
        if let Some(t) = outer.this_local {
            visible.push(("this".into(), t));
        }
        visible.sort_by_key(|(_, l)| *l);
        for (n, ol) in visible {
            let ty = outer.current_ty(ol);
            let il = LocalId(cx.locals.len() as u32);
            cx.locals.push(hir::Local {
                name: n.clone(),
                ty,
                span: outer.locals[ol.0 as usize].span,
            });
            cx.params.insert(il);
            cx.readonly.insert(il);
            cx.captured.insert(il);
            cx.flow.assigned.insert(il);
            if Some(ol) == outer.this_local {
                cx.this_local = Some(il);
            } else {
                scope0.insert(n, il);
            }
            map.push((ol, il));
        }

        // A block closure may use only what `using (…)` lists.
        let block = matches!(c.body, ast::ClosureBody::Block(_));
        let mut listed: BTreeSet<LocalId> = BTreeSet::new();
        for cap in &c.captures {
            if cap.moved {
                self.unsupported(cap.name.span, "`move` captures");
            }
            match scope0.get(&cap.name.name) {
                Some(&l) => {
                    if !listed.insert(l) {
                        self.error(
                            cap.name.span,
                            format!("`{}` is listed twice", cap.name.name),
                        );
                    }
                }
                None if cap.name.name == "this" && cx.this_local.is_some() => {}
                None => self.error(
                    cap.name.span,
                    format!(
                        "`{}` is not a variable in the enclosing code, so it cannot be captured",
                        cap.name.name
                    ),
                ),
            }
        }
        if !block && !c.captures.is_empty() {
            self.error(
                span,
                "a short `=>` closure captures what it uses by itself; `using (…)` goes with a block closure",
            );
        }
        if block {
            for &l in scope0.values() {
                if !listed.contains(&l) {
                    cx.forbidden.insert(l);
                }
            }
        }
        // A parameter may reuse the name of an outer variable; the
        // closure then sees only the parameter.
        for p in &c.params {
            if let Some(l) = scope0.remove(&p.name.name) {
                cx.forbidden.remove(&l);
            }
        }
        cx.scopes = vec![scope0, HashMap::new()];

        let mut params: Vec<hir::Param> = vec![];
        let mut own = vec![];
        for (p, &ty) in c.params.iter().zip(&param_tys) {
            let local = self.declare_local(&mut cx, &p.name, ty);
            cx.params.insert(local);
            cx.flow.assigned.insert(local);
            own.push(hir::Param {
                name: p.name.name.clone(),
                ty,
                default: None,
                local,
                moved: false,
            });
        }

        let (ret, body) = match &c.body {
            ast::ClosureBody::Expr(e) => {
                let want = declared_ret.or(expected_ret);
                let x = self.expr(&mut cx, e, want);
                let ret = match want {
                    Some(r) => r,
                    None if x.ty == Types::NEVER => Types::VOID,
                    None => x.ty,
                };
                cx.ret = ret;
                let mut b = hir::Block::default();
                let es = e.span;
                if ret == Types::VOID {
                    self.ignored_result(&x, es);
                    b.stmts.push(hir::Stmt {
                        kind: StmtKind::Expr(x),
                        span: es,
                    });
                    b.stmts.push(hir::Stmt {
                        kind: StmtKind::Return(None),
                        span: es,
                    });
                } else {
                    if x.ty == Types::VOID {
                        self.error(es, "this has no value; its type is `void`");
                    }
                    let x = self.coerce(x, ret);
                    b.stmts.push(hir::Stmt {
                        kind: StmtKind::Return(Some(x)),
                        span: es,
                    });
                }
                (ret, b)
            }
            ast::ClosureBody::Block(blk) => {
                let ret = declared_ret.unwrap_or(Types::VOID);
                cx.ret = ret;
                let b = self.block_in_scope(&mut cx, blk);
                if cx.flow.reachable
                    && !self.types.contains(ret, Types::VOID)
                    && ret != Types::UNKNOWN
                {
                    let s = self.types.show(ret);
                    self.error(
                        Span {
                            lo: blk.span.hi.saturating_sub(1),
                            ..blk.span
                        },
                        format!("this closure can reach its end without returning a `{}`", s),
                    );
                }
                (ret, b)
            }
        };

        // Captures are the outer locals the body read, in local order.
        let mut captures = vec![];
        for &(ol, il) in &map {
            if !cx.used.contains(&il) {
                continue;
            }
            let x = if Some(ol) == outer.this_local {
                self.this_expr(outer, span)
            } else {
                self.read_local(outer, ol, span)
            };
            captures.push(x);
            params.push(hir::Param {
                name: cx.locals[il.0 as usize].name.clone(),
                ty: cx.locals[il.0 as usize].ty,
                default: None,
                local: il,
                moved: false,
            });
        }
        params.extend(own);

        let fty = self.types.func(param_tys, ret);
        let name = if spawning {
            format!("spawn@{}", self.line_of(span))
        } else {
            format!("closure@{}", self.line_of(span))
        };
        let id = self.add_fn(super::FnSrc::Done, name.clone());
        self.sigs[id.0 as usize].params = params
            .iter()
            .map(|p| super::ParamSig {
                name: p.name.clone(),
                ty: p.ty,
                default: None,
                moved: p.moved,
            })
            .collect();
        self.sigs[id.0 as usize].ret = ret;
        self.bodies[id.0 as usize] = Some(hir::Function {
            name,
            params,
            ret,
            body: hir::Body {
                locals: cx.locals,
                block: body,
            },
            span,
            no_body: false,
            extern_c: None,
        });
        mk(ExprKind::Closure { f: id, captures }, fty, span)
    }

    /// A named function used as a value.
    pub(crate) fn fn_ref(&mut self, f: FnId, span: Span) -> hir::Expr {
        if self.c_imports.contains_key(&(f.0 as usize)) {
            let n = self.sigs[f.0 as usize].name.clone();
            self.error(
                span,
                format!("`{}` is a C function: call it, or wrap it in a PPL function to pass it as a value", n),
            );
            return super::expr::unknown(span);
        }
        let sig = &self.sigs[f.0 as usize];
        // A function type does not say which parameters are `move`, so a
        // call through the value would only lend what `f` closes.
        if let Some(p) = sig.params.iter().find(|p| p.moved) {
            let (n, p) = (sig.name.clone(), p.name.clone());
            self.error(
                span,
                format!("`{}` takes ownership of `{}` with `move`, so it can only be called by name, not used as a value (section 9.6)", n, p),
            );
            return super::expr::unknown(span);
        }
        let ps: Vec<TyId> = sig.params.iter().map(|p| p.ty).collect();
        let ret = sig.ret;
        let v = self.variadic.contains(&(f.0 as usize));
        let ty = self.types.vfunc(ps, ret, v);
        mk(ExprKind::FnRef(f), ty, span)
    }

    /// Calls a function value: `callee` has already been checked.
    pub(crate) fn call_value(
        &mut self,
        cx: &mut BodyCx,
        callee: hir::Expr,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let (ps, ret, variadic) = match self.types.get(callee.ty) {
            Ty::Func(ps, r, v) => (ps.clone(), *r, *v),
            _ => {
                if callee.ty != Types::UNKNOWN {
                    let s = self.types.show(callee.ty);
                    self.error(span, format!("a value of type `{}` cannot be called", s));
                }
                for a in args {
                    self.expr(cx, &a.value, None);
                }
                return unknown(span);
            }
        };
        if variadic {
            return self.call_value_variadic(cx, callee, &ps, ret, args, span);
        }
        let mut xs = vec![];
        for (i, a) in args.iter().enumerate() {
            if let Some(n) = &a.name {
                self.error(
                    n.span,
                    "a function value takes its arguments by position, not by name",
                );
            }
            if a.spread {
                self.error(a.value.span, "`...` gives values to a variadic parameter, and this function value has none (section 10.3)");
            }
            let want = ps.get(i).copied();
            let x = self.expr(cx, &a.value, want);
            xs.push(match want {
                Some(t) => self.coerce(x, t),
                None => x,
            });
        }
        if args.len() != ps.len() {
            self.error(
                span,
                format!(
                    "this function value takes {} argument{}, but {} {} given",
                    ps.len(),
                    if ps.len() == 1 { "" } else { "s" },
                    args.len(),
                    if args.len() == 1 { "was" } else { "were" }
                ),
            );
            return unknown(span);
        }
        mk(ExprKind::CallValue(Box::new(callee), xs), ret, span)
    }

    /// A call of a function value whose last parameter is variadic: the
    /// fixed ones by position, then single values and `...` spreads that
    /// make the array (sections 10.3 and 10.5).
    fn call_value_variadic(
        &mut self,
        cx: &mut BodyCx,
        callee: hir::Expr,
        ps: &[TyId],
        ret: TyId,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        for a in args {
            if let Some(n) = &a.name {
                self.error(
                    n.span,
                    "a function value takes its arguments by position, not by name",
                );
            }
        }
        let mut slots: Vec<super::calls::Slot> = ps
            .iter()
            .map(|&t| super::calls::Slot {
                name: String::new(),
                ty: t,
                default: None,
                fixed: false,
            })
            .collect();
        let (kept, arr) = self.variadic_args(cx, &mut slots, args, span);
        let at = ps.len() - 1;
        let fixed: Vec<&ast::Arg> = kept.into_iter().filter(|a| !a.spread && a.name.is_none()).collect();
        if fixed.len() < at {
            self.error(
                span,
                format!(
                    "this function value takes {} argument{} before its variadic part, but {} {} given",
                    at,
                    if at == 1 { "" } else { "s" },
                    fixed.len(),
                    if fixed.len() == 1 { "was" } else { "were" }
                ),
            );
            return unknown(span);
        }
        let mut xs = vec![];
        for (i, a) in fixed.iter().enumerate() {
            let x = self.expr(cx, &a.value, Some(ps[i]));
            xs.push(self.coerce(x, ps[i]));
        }
        xs.push(match arr {
            Some((_, a)) => a,
            None => mk(ExprKind::Array(vec![]), ps[at], span),
        });
        mk(ExprKind::CallValue(Box::new(callee), xs), ret, span)
    }
}
