//! Arithmetic on arrays of numbers (Numeric work, B3 and B4).
//!
//! `a + b * c` on arrays checks to one `VecMap` builtin whose first
//! argument is the work in postfix and whose other arguments are the
//! arrays and numbers it reads, so the C back end writes one loop and no
//! arrays in between. The methods `sum`, `product`, `min`, `max` and `dot`
//! check to `VecReduce`.

use super::expr::{mk, unknown};
use super::{BodyCx, Checker};
use crate::hir::{self, Builtin, ExprKind};
use crate::types::{Ty, TyId, Types};
use ppl_syntax::ast::{self, BinaryOp};
use ppl_syntax::span::Span;

/// The postfix token of an operator that works element by element.
pub(crate) fn vec_op(op: BinaryOp) -> Option<&'static str> {
    Some(match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Rem => "%",
        BinaryOp::Pow => "**",
        _ => return None,
    })
}

/// Whether a place written as `x`, `this.x` or `a.b.c` reads the same
/// value again when it is checked as an expression.
pub(crate) fn plain_place(e: &ast::Expr) -> bool {
    match &super::expr::unparen(e).kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Member { object, .. } => plain_place(object),
        _ => false,
    }
}

impl<'a> Checker<'a> {
    /// The element type of an array of numbers.
    pub(crate) fn num_elem(&self, t: TyId) -> Option<TyId> {
        match *self.types.get(t) {
            Ty::Array(e) if self.types.is_numeric(e) => Some(e),
            _ => None,
        }
    }

    /// Whether `a op b` is arithmetic on arrays: an operator that works
    /// element by element, at least one array of numbers, and a number or
    /// an array of numbers on the other side.
    pub(crate) fn is_vec_binary(&self, op: BinaryOp, a: TyId, b: TyId) -> bool {
        let num = |t: TyId| self.types.is_numeric(t) || self.num_elem(t).is_some();
        vec_op(op).is_some()
            && (self.num_elem(a).is_some() || self.num_elem(b).is_some())
            && num(a)
            && num(b)
    }

    /// `a op b` on arrays of numbers. The elements are worked out in the
    /// wider of the two element types (section 3.11); `int` and `float`
    /// do not mix.
    pub(crate) fn vec_binary(
        &mut self,
        op: BinaryOp,
        a: hir::Expr,
        b: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let ea = self.num_elem(a.ty).unwrap_or(a.ty);
        let eb = self.num_elem(b.ty).unwrap_or(b.ty);
        let Some(r) = self.types.common(ea, eb) else {
            let (sa, sb) = (self.types.show(a.ty), self.types.show(b.ty));
            self.error(
                span,
                format!(
                    "`{}` does not apply to `{}` and `{}`; the elements must have one type, or one that widens to the other (section 3.11)",
                    op.as_str(),
                    sa,
                    sb
                ),
            );
            return unknown(span);
        };
        let a = if self.num_elem(a.ty).is_some() { a } else { self.coerce(a, r) };
        let b = if self.num_elem(b.ty).is_some() { b } else { self.coerce(b, r) };
        let rt = self.types.array(r);
        let mut prog = vec![];
        let mut leaves = vec![];
        vec_leaf(a, rt, &mut prog, &mut leaves);
        vec_leaf(b, rt, &mut prog, &mut leaves);
        prog.push(vec_op(op).expect("an element operator").to_string());
        vec_map(prog, leaves, rt, span)
    }

    /// `-a` on an array of signed integers or floats.
    pub(crate) fn vec_neg(&mut self, x: hir::Expr, span: Span) -> hir::Expr {
        let e = self.num_elem(x.ty).expect("an array of numbers");
        let ok = match self.types.get(e) {
            Ty::Int(i) => i.signed(),
            _ => true,
        };
        if !ok {
            let s = self.types.show(x.ty);
            self.error(span, format!("unary `-` does not apply to `{}`", s));
            return unknown(span);
        }
        let rt = x.ty;
        let mut prog = vec![];
        let mut leaves = vec![];
        vec_leaf(x, rt, &mut prog, &mut leaves);
        prog.push("neg".into());
        vec_map(prog, leaves, rt, span)
    }

    /// `a.sum()`, `a.product()`, `a.min()`, `a.max()` and `a.dot(b)` on an
    /// array; `None` for any other method.
    pub(crate) fn vec_method(
        &mut self,
        cx: &mut BodyCx,
        o: &hir::Expr,
        name: &ast::Ident,
        args: &[ast::Arg],
        span: Span,
    ) -> Option<hir::Expr> {
        let m = name.name.as_str();
        if !matches!(m, "sum" | "product" | "min" | "max" | "dot") {
            return None;
        }
        let Ty::Array(_) = self.types.get(o.ty) else {
            return None;
        };
        let Some(e) = self.num_elem(o.ty) else {
            let s = self.types.show(o.ty);
            self.error(
                name.span,
                format!("`{}` works on an array of numbers, not `{}` (Numeric work, B3)", m, s),
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return Some(unknown(span));
        };
        let want = if m == "dot" { 1 } else { 0 };
        if args.len() != want || args.iter().any(|a| a.name.is_some() || a.spread || a.moved) {
            self.error(
                span,
                if want == 0 {
                    format!("`{}()` takes no arguments", m)
                } else {
                    "`dot` takes one array, as `a.dot(b)`".to_string()
                },
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return Some(unknown(span));
        }
        let tag = mk(ExprKind::Str(m.to_string()), Types::STRING, span);
        if m != "dot" {
            return Some(mk(
                ExprKind::Builtin(Builtin::VecReduce, vec![tag, o.clone()]),
                e,
                span,
            ));
        }
        let x = self.expr(cx, &args[0].value, Some(o.ty));
        if x.ty == Types::UNKNOWN {
            return Some(unknown(span));
        }
        let r = self
            .num_elem(x.ty)
            .and_then(|e2| self.types.common(e, e2));
        let Some(r) = r else {
            let (so, sx) = (self.types.show(o.ty), self.types.show(x.ty));
            self.error(
                args[0].value.span,
                format!(
                    "`dot` needs an array whose elements work with those of `{}`, found `{}` (section 3.11)",
                    so, sx
                ),
            );
            return Some(unknown(span));
        };
        Some(mk(
            ExprKind::Builtin(Builtin::VecReduce, vec![tag, o.clone(), x]),
            r,
            span,
        ))
    }
}

/// Adds `x` to the work: a `VecMap` of the same type joins in, and
/// anything else is read as it is.
fn vec_leaf(x: hir::Expr, rt: TyId, prog: &mut Vec<String>, leaves: &mut Vec<hir::Expr>) {
    if x.ty == rt {
        if let ExprKind::Builtin(Builtin::VecMap, xs) = &x.kind {
            if let ExprKind::Str(p) = &xs[0].kind {
                let base = leaves.len();
                for t in p.split(' ') {
                    match t.parse::<usize>() {
                        Ok(k) => prog.push((k + base).to_string()),
                        Err(_) => prog.push(t.to_string()),
                    }
                }
                leaves.extend(xs[1..].iter().cloned());
                return;
            }
        }
    }
    prog.push(leaves.len().to_string());
    leaves.push(x);
}

fn vec_map(prog: Vec<String>, leaves: Vec<hir::Expr>, rt: TyId, span: Span) -> hir::Expr {
    let mut xs = vec![mk(ExprKind::Str(prog.join(" ")), Types::STRING, span)];
    xs.extend(leaves);
    mk(ExprKind::Builtin(Builtin::VecMap, xs), rt, span)
}
