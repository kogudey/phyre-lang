//! Constant expressions (section 13.1): `const` values, parameter defaults,
//! record field initializers and enum case values.

use super::{BodyCx, Checker};
use crate::hir::{self, ConstValue, ExprKind};
use crate::types::{Ty, TyId, Types};
use ppl_syntax::ast;
use ppl_syntax::ast::{BinaryOp, UnaryOp};
use ppl_syntax::span::Span;

impl<'a> Checker<'a> {
    /// Checks `e` as a constant expression of type `ty`.
    pub(crate) fn const_expr(&mut self, e: &ast::Expr, ty: TyId) -> hir::Expr {
        let mut cx = BodyCx::new(Types::VOID, false, "");
        cx.in_const = true;
        let x = self.expr(&mut cx, e, Some(ty));
        let x = self.coerce(x, ty);
        if let Some(span) = self.first_non_const(&x) {
            self.error(span, "this must be a constant expression: literals, constants, enum cases, operators, and records, arrays, maps and sets of these (section 13.1)");
        }
        x
    }

    /// The value of a `const` written with one; a `const` without one has
    /// it from `@embed`, which the caller handles (section 13.1).
    pub(crate) fn const_decl_value(&mut self, k: &ast::ConstDecl, ty: TyId) -> hir::Expr {
        match &k.value {
            Some(v) => self.const_expr(v, ty),
            None => {
                self.error(k.name.span, "a `const` needs a value: `const T name = value;`, or `@embed(path)` before a module's or class's `const` to read it from a file (section 13.1)");
                hir::Expr {
                    kind: ExprKind::Bool(false),
                    ty: Types::UNKNOWN,
                    span: k.span,
                }
            }
        }
    }

    /// Works out the value of each case of the backed enums (section 3.5).
    pub(crate) fn check_enum_values(&mut self) {
        for i in 0..self.enum_ast.len() {
            let Some(backing) = self.enums[i].backing else {
                continue;
            };
            let ast = self.enum_ast[i];
            for (j, c) in ast.cases.iter().enumerate() {
                let Some(v) = &c.value else { continue };
                let e = self.const_expr(v, backing);
                let folded = self.fold(&e);
                if folded.is_none() && e.ty != Types::UNKNOWN {
                    self.error(v.span, "an enum case value must be a literal or a constant the compiler can work out");
                }
                let earlier = &self.enums[i].cases[..j];
                if folded.is_some() && earlier.iter().any(|x| x.value == folded) {
                    self.error(v.span, "two cases of this enum have the same value");
                }
                self.enums[i].cases[j].value = folded;
            }
        }
    }

    /// The value of a named constant, also before constants are checked:
    /// then only an integer literal is known.
    pub(crate) fn fold_const(&self, c: hir::ConstId) -> Option<ConstValue> {
        let k = &self.consts[c.0 as usize];
        if k.ty != Types::UNKNOWN {
            return self.fold(&k.value);
        }
        let mut e = self.const_ast[c.0 as usize].value.as_ref()?;
        while let ast::ExprKind::Paren(x) = &e.kind {
            e = x;
        }
        match &e.kind {
            ast::ExprKind::Int { value, .. } => {
                Some(ConstValue::Int(i128::try_from(*value).unwrap_or(i128::MAX)))
            }
            _ => None,
        }
    }

    /// Works out the value of a constant expression of a primitive type,
    /// where that is simple: integers, floats, booleans and strings.
    pub(crate) fn fold(&self, e: &hir::Expr) -> Option<ConstValue> {
        self.fold_in(e, &mut vec![])
    }

    /// `fold`, with the constants being worked out in `seen`: a constant
    /// that depends on itself through others has no value (its cycle is
    /// reported by `check_const_cycles`).
    fn fold_in(&self, e: &hir::Expr, seen: &mut Vec<hir::ConstId>) -> Option<ConstValue> {
        match &e.kind {
            ExprKind::Int(v) => Some(ConstValue::Int(*v)),
            ExprKind::Float(v) => Some(ConstValue::Float(*v)),
            ExprKind::Bool(v) => Some(ConstValue::Bool(*v)),
            ExprKind::Str(v) => Some(ConstValue::Str(v.clone())),
            ExprKind::Coerce(x) => match self.fold_in(x, seen)? {
                ConstValue::Int(v) if matches!(self.types.get(e.ty), Ty::Float(_)) => {
                    Some(ConstValue::Float(v as f64))
                }
                other => Some(other),
            },
            ExprKind::Const(c) => {
                let k = &self.consts[c.0 as usize];
                if contains_const(&k.value, *c) || seen.contains(c) {
                    None
                } else {
                    seen.push(*c);
                    let v = self.fold_in(&k.value, seen);
                    seen.pop();
                    v
                }
            }
            ExprKind::Unary(UnaryOp::Neg, x) => match self.fold_in(x, seen)? {
                // Folding never hides an overflow.
                ConstValue::Int(v) => {
                    let it = self.types.int_ty(e.ty)?;
                    (-v >= it.min() && -v <= it.max()).then_some(ConstValue::Int(-v))
                }
                ConstValue::Float(v) => Some(ConstValue::Float(-v)),
                _ => None,
            },
            ExprKind::Unary(UnaryOp::Not, x) => match self.fold_in(x, seen)? {
                ConstValue::Bool(v) => Some(ConstValue::Bool(!v)),
                _ => None,
            },
            ExprKind::Concat(a, b) => {
                let a = self.fold_in(a, seen)?;
                let b = self.fold_in(b, seen)?;
                Some(ConstValue::Str(format!(
                    "{}{}",
                    show_const(&a),
                    show_const(&b)
                )))
            }
            ExprKind::Binary { op, lhs, rhs, .. } => {
                let (a, b) = (self.fold_in(lhs, seen)?, self.fold_in(rhs, seen)?);
                let int_ty = self.types.int_ty(e.ty);
                match (a, b) {
                    (ConstValue::Int(a), ConstValue::Int(b)) => {
                        let v = match op {
                            BinaryOp::Add => a.checked_add(b)?,
                            BinaryOp::Sub => a.checked_sub(b)?,
                            BinaryOp::Mul => a.checked_mul(b)?,
                            BinaryOp::Div if b != 0 => a / b,
                            BinaryOp::Rem if b != 0 => a % b,
                            BinaryOp::BitAnd => a & b,
                            BinaryOp::BitOr => a | b,
                            BinaryOp::BitXor => a ^ b,
                            BinaryOp::Shl if (0..64).contains(&b) => a.checked_shl(b as u32)?,
                            BinaryOp::Shr if (0..64).contains(&b) => a >> b,
                            _ => return None,
                        };
                        // Folding never hides an overflow.
                        let it = int_ty?;
                        if v < it.min() || v > it.max() {
                            return None;
                        }
                        Some(ConstValue::Int(v))
                    }
                    (ConstValue::Str(a), ConstValue::Str(b)) if *op == BinaryOp::Add => {
                        Some(ConstValue::Str(a + &b))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Constants that refer to themselves, directly or through others.
    pub(crate) fn check_const_cycles(&mut self) {
        for i in 0..self.consts.len() {
            let id = hir::ConstId(i as u32);
            let mut seen = vec![];
            if self.reaches(&self.consts[i].value, id, &mut seen) {
                let span = self.consts[i].span;
                let name = self.consts[i].name.clone();
                self.error(span, format!("constant `{}` depends on itself", name));
            }
        }
    }

    /// The first part of `e` that a constant expression may not hold.
    fn first_non_const(&self, e: &hir::Expr) -> Option<Span> {
        let mut bad = None;
        visit(e, &mut |x| {
            if bad.is_some() {
                return;
            }
            let ok = matches!(
                x.kind,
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
                    | ExprKind::Unary(..)
                    | ExprKind::Binary { .. }
                    | ExprKind::Concat(..)
                    | ExprKind::Ternary(..)
                    | ExprKind::Record(..)
                    | ExprKind::Coerce(_)
                    // A literal whose items are constants is one too
                    // (section 13.1); `visit` checks the items.
                    | ExprKind::Array(_)
                    | ExprKind::Set(_)
                    | ExprKind::Map(_)
            );
            if !ok {
                bad = Some(x.span);
            }
        });
        bad
    }

    fn reaches(&self, e: &hir::Expr, target: hir::ConstId, seen: &mut Vec<hir::ConstId>) -> bool {
        let mut found = false;
        visit(e, &mut |x| {
            if let ExprKind::Const(c) = x.kind {
                if c == target {
                    found = true;
                } else if !seen.contains(&c) {
                    seen.push(c);
                    if self.reaches(&self.consts[c.0 as usize].value, target, seen) {
                        found = true;
                    }
                }
            }
        });
        found
    }
}

fn show_const(v: &ConstValue) -> String {
    match v {
        ConstValue::Int(i) => i.to_string(),
        ConstValue::Float(f) => f.to_string(),
        ConstValue::Bool(b) => b.to_string(),
        ConstValue::Str(s) => s.clone(),
    }
}

fn contains_const(e: &hir::Expr, c: hir::ConstId) -> bool {
    let mut found = false;
    visit(e, &mut |x| {
        if matches!(x.kind, ExprKind::Const(k) if k == c) {
            found = true;
        }
    });
    found
}

/// Calls `f` on `e` and every expression inside it that a constant
/// expression can hold.
fn visit(e: &hir::Expr, f: &mut dyn FnMut(&hir::Expr)) {
    f(e);
    match &e.kind {
        ExprKind::Unary(_, x)
        | ExprKind::Coerce(x)
        | ExprKind::Narrow(x)
        | ExprKind::Field(x, _) => visit(x, f),
        ExprKind::Binary { lhs, rhs, .. } => {
            visit(lhs, f);
            visit(rhs, f);
        }
        ExprKind::Concat(a, b) | ExprKind::Coalesce(a, b) => {
            visit(a, f);
            visit(b, f);
        }
        ExprKind::Ternary(a, b, c) => {
            visit(a, f);
            visit(b, f);
            visit(c, f);
        }
        ExprKind::Record(_, xs) | ExprKind::Builtin(_, xs) | ExprKind::Array(xs) => {
            xs.iter().for_each(|x| visit(x, f))
        }
        _ => {}
    }
}
