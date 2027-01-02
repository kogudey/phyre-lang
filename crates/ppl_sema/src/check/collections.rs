//! Arrays, maps, sets and fixed-size arrays: literals, indexing with the
//! proofs of section 7.8, the built-in methods of section 19.2, and what
//! loops do to the facts that prove an index in range.

use super::expr::{mk, unparen};
use super::facts::{Fact, Facts, Key, Path, Slot};
use super::{BodyCx, Checker, Global};
use crate::hir::{self, CollOp, ExprKind, LocalId, Miss, Place};
use crate::types::{Ty, TyId, Types};
use ppl_syntax::ast::{self, AssignOp, BinaryOp, UnaryOp};
use ppl_syntax::span::Span;

fn unknown(span: Span) -> hir::Expr {
    mk(ExprKind::Bool(false), Types::UNKNOWN, span)
}

/// How a loop body writes a variable, which decides what it keeps known
/// about that variable between passes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Write {
    /// `i++`, `++i`, `i += c` with `c` at least 0: it only goes up.
    Inc,
    /// An element or field is written; a collection keeps its length.
    Elem,
    /// A method such as `push` changes a collection's length.
    Length,
    /// `sort` or `reverse` moves elements.
    Reorder,
    /// Anything else, such as a new value.
    Other,
}

const LENGTH_METHODS: [&str; 7] = [
    "push", "pop", "insert", "remove", "clear", "add", "truncate",
];
const REORDER_METHODS: [&str; 2] = ["sort", "reverse"];

/// The writes found by `Checker::writes_in_expr` and its siblings: the
/// name of the variable at the root of each written place, and how.
pub(crate) type Writes = Vec<(String, Write)>;

/// How an assignment to a place, or a change inside it, writes the
/// variable at its root. `r.items = v` replaces a collection under `r`, so
/// its length may change; `a[i] = v` keeps the length of `a`.
fn part_write(place: &ast::Expr) -> Write {
    match &unparen(place).kind {
        ast::ExprKind::Index { .. } => Write::Elem,
        ast::ExprKind::Member { object, .. } => part_write(object),
        _ => Write::Length,
    }
}

impl<'a> Checker<'a> {
    /// Every write in a block, by the name of the variable at its root.
    /// The matches here list every kind of statement and expression, so a
    /// new kind cannot be forgotten.
    pub(crate) fn writes_in_block(&self, b: &ast::Block, out: &mut Writes) {
        for s in &b.stmts {
            self.writes_in_stmt(s, out);
        }
    }

    pub(crate) fn writes_in_stmt(&self, s: &ast::Stmt, out: &mut Writes) {
        use ast::StmtKind as S;
        match &s.kind {
            S::Assign { place, op, value } | S::DiscardAssign { place, op, value } => {
                let place = match &unparen(place).kind {
                    ast::ExprKind::Try(p, None) => &**p,
                    _ => place,
                };
                if let Some(n) = root_name(place) {
                    let w = if matches!(unparen(place).kind, ast::ExprKind::Ident(_)) {
                        if *op == AssignOp::Add && nonneg_literal(value) {
                            Write::Inc
                        } else {
                            Write::Other
                        }
                    } else {
                        part_write(place)
                    };
                    out.push((n, w));
                }
                self.writes_in_expr(place, out);
                self.writes_in_expr(value, out);
            }
            S::Var(v) => {
                if let Some(e) = &v.init {
                    self.writes_in_expr(e, out);
                }
            }
            S::Const(k) => {
                if let Some(v) = &k.value {
                    self.writes_in_expr(v, out);
                }
            }
            S::Block(b) => self.writes_in_block(b, out),
            S::If {
                branches,
                else_block,
            } => {
                for (c, b) in branches {
                    self.writes_in_expr(c, out);
                    self.writes_in_block(b, out);
                }
                if let Some(b) = else_block {
                    self.writes_in_block(b, out);
                }
            }
            S::While { cond, body } | S::DoWhile { body, cond } => {
                self.writes_in_expr(cond, out);
                self.writes_in_block(body, out);
            }
            S::For {
                init,
                cond,
                step,
                body,
            } => {
                for x in init.iter().chain(step.iter()) {
                    self.writes_in_stmt(x, out);
                }
                if let Some(c) = cond {
                    self.writes_in_expr(c, out);
                }
                self.writes_in_block(body, out);
            }
            S::Foreach { iter, body, .. } => {
                self.writes_in_expr(iter, out);
                self.writes_in_block(body, out);
            }
            S::Expr(e) | S::Discard(e) | S::Return(Some(e)) => self.writes_in_expr(e, out),
            S::Echo(es) | S::Wait(es) => {
                for e in es {
                    self.writes_in_expr(e, out);
                }
            }
            S::Lock(h, body) => {
                self.writes_in_lock(h, out);
                self.writes_in_block(body, out);
            }
            S::Select(arms) => {
                for a in arms {
                    self.writes_in_select_head(&a.kind, out);
                    self.writes_in_stmt(&a.body, out);
                }
            }
            // `close f;` ends the life of `f`, which has no facts to end.
            S::Close(_) => {}
            S::Return(None) | S::Break(_) | S::Continue(_) | S::Elided => {}
        }
    }

    fn writes_in_lock(&self, h: &ast::LockHead, out: &mut Writes) {
        if let Some(t) = &h.timeout {
            self.writes_in_expr(t, out);
        }
        for t in &h.targets {
            self.writes_in_expr(t, out);
        }
    }

    /// The writes a `select` arm makes before the `select` waits.
    pub(crate) fn writes_in_select_head(&self, k: &ast::SelectArmKind, out: &mut Writes) {
        match k {
            ast::SelectArmKind::Op { guard, op, .. } => {
                if let Some(g) = guard {
                    self.writes_in_expr(g, out);
                }
                self.writes_in_expr(op, out);
            }
            ast::SelectArmKind::Timeout(t) => self.writes_in_expr(t, out),
            ast::SelectArmKind::Default => {}
        }
    }

    /// Whether a call's callee names a C function, which can write its
    /// `out` and `mutates` arguments.
    fn names_c_fn(&self, callee: &ast::Expr) -> bool {
        let g = match &unparen(callee).kind {
            ast::ExprKind::Ident(n) => self.global(n),
            ast::ExprKind::Member { object, name } => match &unparen(object).kind {
                ast::ExprKind::Ident(m) => self.global(&format!("{}.{}", m, name.name)),
                _ => None,
            },
            _ => None,
        };
        matches!(g, Some(Global::Fn(f)) if self.c_imports.contains_key(&(f.0 as usize)))
    }

    pub(crate) fn writes_in_expr(&self, e: &ast::Expr, out: &mut Writes) {
        use ast::ExprKind as A;
        match &e.kind {
            A::Unary {
                op: op @ (UnaryOp::PreInc | UnaryOp::PreDec | UnaryOp::PostInc | UnaryOp::PostDec),
                expr,
            } => {
                if let Some(n) = root_name(expr) {
                    let w = if !matches!(unparen(expr).kind, A::Ident(_)) {
                        part_write(expr)
                    } else if matches!(op, UnaryOp::PreInc | UnaryOp::PostInc) {
                        Write::Inc
                    } else {
                        Write::Other
                    };
                    out.push((n, w));
                }
                self.writes_in_expr(expr, out);
            }
            A::OptChain { object, rest } => {
                self.writes_in_expr(object, out);
                self.writes_in_expr(rest, out);
            }
            A::ChainHole => {}
            A::Slice { object, start, end } => {
                self.writes_in_expr(object, out);
                for b in [start, end].into_iter().flatten() {
                    self.writes_in_expr(&b.expr, out);
                }
            }
            A::Try(expr, tail) => {
                self.writes_in_expr(expr, out);
                if let Some(ast::TryTail::Wrap(t) | ast::TryTail::As(t)) = tail.as_deref() {
                    self.writes_in_expr(t, out);
                }
            }
            A::Unary { expr, .. }
            | A::Paren(expr)
            | A::Move(expr)
            | A::Wait(expr)
            | A::Spawn(expr)
            | A::Is { expr, .. } => self.writes_in_expr(expr, out),
            A::Binary { lhs, rhs, .. } => {
                self.writes_in_expr(lhs, out);
                self.writes_in_expr(rhs, out);
            }
            A::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.writes_in_expr(cond, out);
                self.writes_in_expr(then, out);
                self.writes_in_expr(otherwise, out);
            }
            A::Call { callee, args, .. } => {
                if let A::Member { object, name } = &unparen(callee).kind {
                    let w = if LENGTH_METHODS.contains(&name.name.as_str()) {
                        Some(Write::Length)
                    } else if REORDER_METHODS.contains(&name.name.as_str()) {
                        Some(Write::Reorder)
                    } else {
                        None
                    };
                    if let (Some(w), Some(n)) = (w, root_name(object)) {
                        // A method on an element, such as `rows[i].push(x)`,
                        // keeps the outer collection's length.
                        let w = if part_write(object) == Write::Elem {
                            Write::Elem
                        } else {
                            w
                        };
                        out.push((n, w));
                    }
                }
                self.writes_in_expr(callee, out);
                let c = self.names_c_fn(callee);
                for a in args {
                    if let (true, A::Ident(n)) = (c, &unparen(&a.value).kind) {
                        out.push((n.clone(), Write::Other));
                    }
                    self.writes_in_expr(&a.value, out);
                }
            }
            A::New { class, args, .. } => {
                self.writes_in_expr(class, out);
                for a in args {
                    self.writes_in_expr(&a.value, out);
                }
            }
            A::Member { object, .. } => self.writes_in_expr(object, out),
            A::Generic { base, .. } => self.writes_in_expr(base, out),
            A::Index { object, index } => {
                self.writes_in_expr(object, out);
                self.writes_in_expr(index, out);
            }
            A::Array(xs) => {
                for x in xs {
                    self.writes_in_expr(x, out);
                }
            }
            A::Map(xs) => {
                for (k, v) in xs {
                    self.writes_in_expr(k, out);
                    self.writes_in_expr(v, out);
                }
            }
            A::With { object, fields } => {
                self.writes_in_expr(object, out);
                for f in fields {
                    self.writes_in_expr(&f.value, out);
                }
            }
            A::Match { subject, arms } | A::Check { subject, arms, .. } => {
                self.writes_in_expr(subject, out);
                for a in arms {
                    self.writes_in_labels(&a.labels, out);
                    match &a.body {
                        ast::ArmBody::Expr(x) => self.writes_in_expr(x, out),
                        ast::ArmBody::Stmt(s) => self.writes_in_stmt(s, out),
                    }
                }
            }
            A::Lock(h, body) => {
                self.writes_in_lock(h, out);
                self.writes_in_block(body, out);
            }
            // The block has its own copies of what it captures (section
            // 10.4), so it cannot write a variable outside it.
            A::Closure(_) | A::SpawnBlock { .. } => {}
            // `{a.b}` inside a string only reads, and a `<:name … :>`
            // block holds text.
            A::Str(_) | A::Dsl(_) => {}
            A::Int { .. }
            | A::Float { .. }
            | A::Duration { .. }
            | A::Bool(_)
            | A::Null
            | A::Undefined
            | A::RawStr(_)
            | A::Bytes(_)
            | A::Ident(_)
            | A::This
            | A::Parent
            | A::Elided
            | A::Error => {}
        }
    }

    /// The writes in the values an arm of an `if (x ==)` lists.
    pub(crate) fn writes_in_labels(&self, l: &ast::ArmLabels, out: &mut Writes) {
        match l {
            ast::ArmLabels::Values(vs) => {
                for v in vs {
                    self.writes_in_expr(v, out);
                }
            }
            ast::ArmLabels::Types(_) | ast::ArmLabels::Default => {}
        }
    }

    /// `place`, for a place that is used after `later` has run, such as the
    /// value assigned to it: an index counts as proven only when nothing in
    /// `later` can end the proof. The type of a narrowed local is worked
    /// out the same way when `reads` is set.
    pub(crate) fn place_before(
        &mut self,
        cx: &mut BodyCx,
        e: &ast::Expr,
        reads: bool,
        later: &[&ast::Expr],
    ) -> Option<(Place, TyId)> {
        let mut writes = vec![];
        for x in later {
            self.writes_in_expr(x, &mut writes);
        }
        if writes.is_empty() {
            let (p, t) = self.place(cx, e, reads)?;
            let t = self.narrowed_place(cx, &p, t, reads);
            return Some((p, t));
        }
        let before = cx.flow.known();
        self.forget_writes(cx, &writes);
        let r = self.place(cx, e, reads).map(|(p, t)| {
            let t = self.narrowed_place(cx, &p, t, reads);
            (p, t)
        });
        cx.flow.restore(before);
        let mut own = vec![];
        self.writes_in_expr(e, &mut own);
        self.forget_writes(cx, &own);
        r
    }

    /// The type of place `p`, declared as `t`, when it is read before it is
    /// written: what a local is narrowed to here. A collection inside a
    /// union cannot be changed in place, so it keeps the union's type and
    /// the caller reports it.
    fn narrowed_place(&self, cx: &BodyCx, p: &Place, t: TyId, reads: bool) -> TyId {
        let Place::Local(l) = p else { return t };
        let now = cx.current_ty(*l);
        let coll = self.types.is_collection(now) || matches!(self.types.get(now), Ty::Fixed(..));
        if !reads || (coll && self.types.is_union(t)) {
            t
        } else {
            now
        }
    }
}

fn nonneg_literal(e: &ast::Expr) -> bool {
    matches!(unparen(e).kind, ast::ExprKind::Int { .. })
}

/// The variable at the root of a place such as `p.address.street`.
pub(crate) fn root_name(e: &ast::Expr) -> Option<String> {
    match &unparen(e).kind {
        ast::ExprKind::Ident(n) => Some(n.clone()),
        ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } => {
            root_name(object)
        }
        _ => None,
    }
}

/// The stable place an expression reads: a local or a field path from one.
pub(crate) fn path_of(x: &hir::Expr) -> Option<Path> {
    match &x.kind {
        // Nothing else changes a `shared` value while its lock is held;
        // what is known about it ends with the lock.
        ExprKind::Local(l) | ExprKind::Deref(l) => Some(Path::local(*l)),
        ExprKind::Narrow(inner) => path_of(inner),
        ExprKind::Field(o, i) => {
            let mut p = path_of(o)?;
            p.fields.push(*i);
            Some(p)
        }
        _ => None,
    }
}

pub(crate) fn path_of_place(p: &Place) -> Option<Path> {
    match p {
        Place::Local(l) | Place::Deref(l) => Some(Path::local(*l)),
        Place::Field(b, i) => {
            let mut p = path_of_place(b)?;
            p.fields.push(*i);
            Some(p)
        }
        Place::Index { .. } | Place::ObjField { .. } | Place::Static(..) => None,
    }
}

/// The local at the root of a place.
pub(crate) fn place_root(p: &Place) -> Option<LocalId> {
    match p {
        Place::Local(l) | Place::Deref(l) => Some(*l),
        Place::Field(b, _) | Place::Index { base: b, .. } => place_root(b),
        Place::ObjField { .. } | Place::Static(..) => None,
    }
}

/// Sets the miss mode of every index in a place that is not proven, and
/// returns how many there are.
pub(crate) fn set_miss(p: &mut Place, m: Miss) -> usize {
    match p {
        Place::Local(_) | Place::ObjField { .. } | Place::Static(..) | Place::Deref(_) => 0,
        Place::Field(b, _) => set_miss(b, m),
        Place::Index { base, miss, .. } => {
            let here = if *miss != Miss::Proven {
                *miss = m;
                1
            } else {
                0
            };
            here + set_miss(base, m)
        }
    }
}

/// Whether a place has an index that is not proven.
pub(crate) fn place_has_unproven(p: &Place) -> bool {
    match p {
        Place::Local(_) | Place::ObjField { .. } | Place::Static(..) | Place::Deref(_) => false,
        Place::Field(b, _) => place_has_unproven(b),
        Place::Index { base, miss, .. } => *miss != Miss::Proven || place_has_unproven(base),
    }
}

/// Section 7.8 terms in a comparison: a key, `a.length`, or `a.length - 1`.
enum Term {
    Key(Key),
    Len(Path),
    LenMinus1(Path),
}

impl<'a> Checker<'a> {
    /// An index or key the checker can follow: a local, or a constant.
    pub(crate) fn key_of(&self, x: &hir::Expr) -> Option<Key> {
        match &x.kind {
            ExprKind::Local(l) => Some(Key::Local(*l)),
            ExprKind::Narrow(inner) | ExprKind::Coerce(inner) => self.key_of(inner),
            _ => match self.fold(x)? {
                hir::ConstValue::Int(v) => Some(Key::Int(v)),
                hir::ConstValue::Str(s) => Some(Key::Str(s)),
                _ => None,
            },
        }
    }

    /// The element slot `a[i]` reads, when `a` is a stable place and `i` a
    /// local or a constant.
    pub(crate) fn elem_slot(&self, x: &hir::Expr) -> Option<Slot> {
        match &x.kind {
            ExprKind::Narrow(inner) => self.elem_slot(inner),
            ExprKind::Index { object, index, .. } => {
                Some(Slot::Elem(path_of(object)?, self.key_of(index)?))
            }
            _ => None,
        }
    }

    pub(crate) fn index_error_ty(&mut self) -> TyId {
        let r = self.index_error;
        self.types.record_ty(r)
    }

    pub(crate) fn key_error_ty(&mut self) -> TyId {
        let r = self.key_error;
        self.types.record_ty(r)
    }

    /// Whether `t` holds `index_error`, `key_error` or `error`.
    pub(crate) fn has_miss(&mut self, t: TyId) -> bool {
        let (ie, ke) = (self.index_error_ty(), self.key_error_ty());
        let ms = self.types.members(t);
        ms.contains(&ie) || ms.contains(&ke) || ms.contains(&Types::ERROR)
    }

    /// Whether the value of `x` is known to be at least 0.
    pub(crate) fn expr_nonneg(&self, cx: &BodyCx, x: &hir::Expr) -> bool {
        match &x.kind {
            ExprKind::Narrow(inner) | ExprKind::Coerce(inner) => self.expr_nonneg(cx, inner),
            ExprKind::Coll(CollOp::Len, _) => true,
            ExprKind::Builtin(hir::Builtin::StrLen, _) => true,
            ExprKind::Binary {
                op: BinaryOp::Add | BinaryOp::Mul,
                lhs,
                rhs,
                ..
            } => self.expr_nonneg(cx, lhs) && self.expr_nonneg(cx, rhs),
            _ => {
                if matches!(self.types.get(x.ty), Ty::Int(i) if !i.signed()) {
                    return true;
                }
                match self.key_of(x) {
                    Some(k) => self.key_nonneg(cx, &k),
                    None => false,
                }
            }
        }
    }

    // ------------------------------------------------------------ types

    /// The collection type `expected` asks a literal for. A union names it
    /// when exactly one of its members is a collection of the right kind.
    fn coll_target(&self, expected: Option<TyId>, want: fn(&Ty) -> bool) -> Option<TyId> {
        let t = expected?;
        let ms: Vec<TyId> = self
            .types
            .members(t)
            .into_iter()
            .filter(|&m| want(self.types.get(m)))
            .collect();
        if ms.len() == 1 {
            Some(ms[0])
        } else {
            None
        }
    }

    /// The common type of some items, for a literal without an expected type.
    fn items_common(&mut self, xs: &[hir::Expr], what: &str) -> TyId {
        let mut ty = Types::NEVER;
        for x in xs {
            if x.ty == Types::UNKNOWN {
                return Types::UNKNOWN;
            }
            match self.types.common(ty, x.ty) {
                Some(t) => ty = t,
                None => {
                    let (a, b) = (self.types.show(ty), self.types.show(x.ty));
                    self.error(x.span, format!("the {} have different types, `{}` and `{}`; write the type, such as `array<{}|{}> xs = …`", what, a, b, a, b));
                    return Types::UNKNOWN;
                }
            }
        }
        match self.types.get(ty) {
            Ty::Null | Ty::Undefined => {
                self.error(
                    xs[0].span,
                    format!(
                        "the type of the {} cannot be worked out from `null` alone; write the type",
                        what
                    ),
                );
                Types::UNKNOWN
            }
            Ty::Void | Ty::Never => {
                self.error(xs[0].span, format!("these {} have no value", what));
                Types::UNKNOWN
            }
            _ => ty,
        }
    }

    // ------------------------------------------------------------ literals

    /// `[a, b, c]`: an array, a fixed-size array, or an empty map.
    pub(crate) fn array_lit(
        &mut self,
        cx: &mut BodyCx,
        items: &[ast::Expr],
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let target = self.coll_target(expected, |t| matches!(t, Ty::Array(_) | Ty::Fixed(..)));
        if items.is_empty() {
            if let Some(t) = target {
                if let Ty::Fixed(_, n) = self.types.get(t) {
                    let n = *n;
                    self.error(
                        span,
                        format!("this fixed-size array needs exactly {} elements", n),
                    );
                }
                return mk(ExprKind::Array(vec![]), t, span);
            }
            // `[]` also stands for an empty map.
            if let Some(t) = self.coll_target(expected, |t| matches!(t, Ty::Map(..))) {
                return mk(ExprKind::Map(vec![]), t, span);
            }
            self.error(
                span,
                "`[]` needs a type to be empty of; write it, such as `array<int> xs = [];`",
            );
            return unknown(span);
        }
        match target.map(|t| (t, self.types.get(t).clone())) {
            Some((t, Ty::Array(e))) | Some((t, Ty::Fixed(e, _))) => {
                let mut xs = vec![];
                for it in items {
                    let x = self.expr(cx, it, Some(e));
                    xs.push(self.coerce(x, e));
                }
                if let Ty::Fixed(_, n) = self.types.get(t) {
                    if xs.len() as u64 != *n {
                        let n = *n;
                        self.error(
                            span,
                            format!(
                                "this fixed-size array needs exactly {} elements, found {}",
                                n,
                                xs.len()
                            ),
                        );
                    }
                }
                mk(ExprKind::Array(xs), t, span)
            }
            _ => {
                let xs: Vec<hir::Expr> = items.iter().map(|it| self.expr(cx, it, None)).collect();
                let e = self.items_common(&xs, "elements");
                if e == Types::UNKNOWN {
                    return unknown(span);
                }
                let xs = xs.into_iter().map(|x| self.coerce(x, e)).collect();
                let t = self.types.array(e);
                mk(ExprKind::Array(xs), t, span)
            }
        }
    }

    /// `[k => v, …]`
    pub(crate) fn map_lit(
        &mut self,
        cx: &mut BodyCx,
        entries: &[(ast::Expr, ast::Expr)],
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let target = self.coll_target(expected, |t| matches!(t, Ty::Map(..)));
        if let Some(t) = target {
            let Ty::Map(k, v) = self.types.get(t).clone() else {
                unreachable!()
            };
            let mut xs = vec![];
            for (a, b) in entries {
                let ka = self.expr(cx, a, Some(k));
                let ka = self.coerce(ka, k);
                let vb = self.expr(cx, b, Some(v));
                let vb = self.coerce(vb, v);
                xs.push((ka, vb));
            }
            return mk(ExprKind::Map(xs), t, span);
        }
        let ks: Vec<hir::Expr> = entries
            .iter()
            .map(|(a, _)| self.expr(cx, a, None))
            .collect();
        let vs: Vec<hir::Expr> = entries
            .iter()
            .map(|(_, b)| self.expr(cx, b, None))
            .collect();
        let k = self.items_common(&ks, "keys");
        let v = self.items_common(&vs, "values");
        if k == Types::UNKNOWN || v == Types::UNKNOWN {
            return unknown(span);
        }
        if !self.key_ty_ok(k) {
            let s = self.types.show(k);
            self.error(span, format!("`{}` cannot be a map key (section 3.7)", s));
            return unknown(span);
        }
        let xs = ks
            .into_iter()
            .zip(vs)
            .map(|(a, b)| (self.coerce(a, k), self.coerce(b, v)))
            .collect();
        let t = self.types.map(k, v);
        mk(ExprKind::Map(xs), t, span)
    }

    /// `set(a, b, c)`
    pub(crate) fn set_lit(
        &mut self,
        cx: &mut BodyCx,
        args: &[ast::Arg],
        expected: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        for a in args {
            if let Some(n) = &a.name {
                self.error(n.span, "`set(…)` takes only values");
            }
        }
        let target = self.coll_target(expected, |t| matches!(t, Ty::Set(_)));
        if let Some(t) = target {
            let Ty::Set(e) = self.types.get(t).clone() else {
                unreachable!()
            };
            let xs: Vec<hir::Expr> = args
                .iter()
                .map(|a| {
                    let x = self.expr(cx, &a.value, Some(e));
                    self.coerce(x, e)
                })
                .collect();
            return mk(ExprKind::Set(xs), t, span);
        }
        if args.is_empty() {
            self.error(span, "`set()` needs a type to be empty of; write it, such as `set<string> tags = set();`");
            return unknown(span);
        }
        let xs: Vec<hir::Expr> = args.iter().map(|a| self.expr(cx, &a.value, None)).collect();
        let e = self.items_common(&xs, "elements");
        if e == Types::UNKNOWN {
            return unknown(span);
        }
        if !self.key_ty_ok(e) {
            let s = self.types.show(e);
            self.error(span, format!("`{}` cannot be in a set (section 3.7)", s));
            return unknown(span);
        }
        let xs = xs.into_iter().map(|x| self.coerce(x, e)).collect();
        let t = self.types.set(e);
        mk(ExprKind::Set(xs), t, span)
    }

    // ------------------------------------------------------------ indexing

    /// Checks an array index: an integer, and not a constant that can never
    /// be in range.
    fn array_index(&mut self, cx: &mut BodyCx, index: &ast::Expr, fixed: Option<u64>) -> hir::Expr {
        let i = self.expr(cx, index, Some(Types::INT));
        if i.ty == Types::UNKNOWN {
            return i;
        }
        if self.types.int_ty(i.ty).is_none() {
            let s = self.types.show(i.ty);
            self.error(
                index.span,
                format!("an array index must be an integer, found `{}`", s),
            );
            return unknown(index.span);
        }
        if let Some(Key::Int(v)) = self.key_of(&i) {
            if v < 0 {
                self.error(
                    index.span,
                    format!(
                        "index {} is negative, so it is never in range (section 7.8)",
                        v
                    ),
                );
                return unknown(index.span);
            } else if let Some(n) = fixed {
                if v as u128 >= n as u128 {
                    self.error(index.span, format!("index {} is out of range for this fixed-size array of length {} (section 7.8)", v, n));
                    return unknown(index.span);
                }
            }
        }
        i
    }

    /// `a[i]` or `m[k]`, read (section 7.8).
    pub(crate) fn index_expr(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        index: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let ot = o.ty;
        match self.types.get(ot).clone() {
            Ty::Array(e) | Ty::Fixed(e, _) => {
                let fixed = match self.types.get(ot) {
                    Ty::Fixed(_, n) => Some(*n),
                    _ => None,
                };
                let i = self.array_index(cx, index, fixed);
                if i.ty == Types::UNKNOWN {
                    return unknown(span);
                }
                let slot = path_of(&o).zip(self.key_of(&i));
                let proven = match &slot {
                    Some((p, k)) => self.proven_in_range(cx, p, k, fixed),
                    None => {
                        matches!((fixed, self.key_of(&i)), (Some(n), Some(Key::Int(v))) if v >= 0 && (v as u128) < n as u128)
                    }
                };
                let narrowed =
                    slot.and_then(|(p, k)| cx.flow.narrow.get(&Slot::Elem(p, k)).copied());
                let miss = self.index_error_ty();
                self.index_result(o, i, e, proven, narrowed, miss, span)
            }
            Ty::Map(k, v) => {
                let i = self.expr(cx, index, Some(k));
                if i.ty == Types::UNKNOWN {
                    return unknown(span);
                }
                if !self.types.assignable(i.ty, k) {
                    let (a, b) = (self.types.show(i.ty), self.types.show(k));
                    self.error(
                        index.span,
                        format!("this map's keys are `{}`, not `{}`", b, a),
                    );
                    return unknown(span);
                }
                let i = self.coerce(i, k);
                let narrowed = path_of(&o)
                    .zip(self.key_of(&i))
                    .and_then(|(p, k)| cx.flow.narrow.get(&Slot::Elem(p, k)).copied());
                let miss = self.key_error_ty();
                self.index_result(o, i, v, narrowed.is_some(), narrowed, miss, span)
            }
            Ty::Set(_) => {
                self.error(
                    span,
                    "a set has no index; use `has(x)` to test for an element",
                );
                unknown(span)
            }
            Ty::Union(_) => {
                let s = self.types.show(ot);
                self.error(
                    o.span,
                    format!("`{}` must be narrowed before it is indexed", s),
                );
                unknown(span)
            }
            _ => {
                let s = self.types.show(ot);
                self.error(o.span, format!("`{}` cannot be indexed", s));
                unknown(span)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn index_result(
        &mut self,
        o: hir::Expr,
        i: hir::Expr,
        elem: TyId,
        proven: bool,
        narrowed: Option<TyId>,
        miss: TyId,
        span: Span,
    ) -> hir::Expr {
        let ty = if proven {
            elem
        } else {
            self.types.union(&[elem, miss])
        };
        let x = mk(
            ExprKind::Index {
                object: Box::new(o),
                index: Box::new(i),
                proven,
            },
            ty,
            span,
        );
        match narrowed {
            Some(t) if proven && t != elem => mk(ExprKind::Narrow(Box::new(x)), t, span),
            _ => x,
        }
    }

    /// `a[i]` or `m[k]` as something to assign. An index that is not proven
    /// gets `Miss::Try` for now; the statement sets the real mode. `insert`
    /// is true for the target of a plain `m[k] = v`, which adds the key.
    pub(crate) fn index_place(
        &mut self,
        cx: &mut BodyCx,
        object: &ast::Expr,
        index: &ast::Expr,
        insert: bool,
    ) -> Option<(Place, TyId)> {
        let (bp, bt) = self.place_before(cx, object, true, &[index])?;
        match self.types.get(bt).clone() {
            Ty::Array(e) | Ty::Fixed(e, _) => {
                let fixed = match self.types.get(bt) {
                    Ty::Fixed(_, n) => Some(*n),
                    _ => None,
                };
                let i = self.array_index(cx, index, fixed);
                if i.ty == Types::UNKNOWN {
                    return None;
                }
                let proven = match (path_of_place(&bp), self.key_of(&i)) {
                    (Some(p), Some(k)) => self.proven_in_range(cx, &p, &k, fixed),
                    (None, Some(Key::Int(v))) => {
                        matches!(fixed, Some(n) if v >= 0 && (v as u128) < n as u128)
                    }
                    _ => false,
                };
                let miss = if proven { Miss::Proven } else { Miss::Try };
                Some((
                    Place::Index {
                        base: Box::new(bp),
                        index: Box::new(i),
                        miss,
                    },
                    e,
                ))
            }
            Ty::Map(k, v) => {
                let i = self.expr(cx, index, Some(k));
                if i.ty == Types::UNKNOWN {
                    return None;
                }
                if !self.types.assignable(i.ty, k) {
                    let (a, b) = (self.types.show(i.ty), self.types.show(k));
                    self.error(
                        index.span,
                        format!("this map's keys are `{}`, not `{}`", b, a),
                    );
                    return None;
                }
                let i = self.coerce(i, k);
                let proven = insert
                    || match (path_of_place(&bp), self.key_of(&i)) {
                        (Some(p), Some(key)) => cx.flow.narrow.contains_key(&Slot::Elem(p, key)),
                        _ => false,
                    };
                let miss = if proven { Miss::Proven } else { Miss::Try };
                Some((
                    Place::Index {
                        base: Box::new(bp),
                        index: Box::new(i),
                        miss,
                    },
                    v,
                ))
            }
            Ty::Set(_) => {
                self.error(
                    object.span,
                    "a set has no index; use `add(x)` and `remove(x)`",
                );
                None
            }
            Ty::String | Ty::Bytes => {
                self.error(
                    object.span,
                    "a string's characters cannot be assigned; build a new string instead",
                );
                None
            }
            Ty::Unknown => None,
            Ty::Union(_) => {
                self.error(object.span, "a collection inside a union cannot be changed in place; narrow it into its own variable first");
                None
            }
            _ => {
                let s = self.types.show(bt);
                self.error(object.span, format!("`{}` cannot be indexed", s));
                None
            }
        }
    }

    /// The miss errors that a place's unproven indexes can produce.
    pub(crate) fn place_miss_errors(&mut self, cx: &BodyCx, p: &Place) -> Vec<TyId> {
        let mut out = vec![];
        match p {
            Place::Local(_) | Place::ObjField { .. } | Place::Static(..) | Place::Deref(_) => {}
            Place::Field(b, _) => out.extend(self.place_miss_errors(cx, b)),
            Place::Index { base, miss, .. } => {
                if *miss != Miss::Proven {
                    let t = self.place_ty(cx, base);
                    let e = if matches!(self.types.get(t), Ty::Map(..)) {
                        self.key_error_ty()
                    } else {
                        self.index_error_ty()
                    };
                    out.push(e);
                }
                out.extend(self.place_miss_errors(cx, base));
            }
        }
        out
    }

    /// The type of what a place holds.
    pub(crate) fn place_ty(&self, cx: &BodyCx, p: &Place) -> TyId {
        match p {
            Place::Local(l) => cx.declared_ty(*l),
            Place::Field(b, i) => match self.types.get(self.place_ty(cx, b)) {
                Ty::Record(r) => self.records[r.0 as usize].fields[*i].ty,
                _ => Types::UNKNOWN,
            },
            Place::Index { base, .. } => match self.types.get(self.place_ty(cx, base)) {
                Ty::Array(e) | Ty::Fixed(e, _) => *e,
                Ty::Map(_, v) => *v,
                _ => Types::UNKNOWN,
            },
            Place::ObjField { class, field, .. } => {
                self.classes[class.0 as usize].fields[*field].ty
            }
            Place::Static(c, i) => self.classes[c.0 as usize].statics[*i].ty,
            Place::Deref(l) => self
                .types
                .handle_of(cx.declared_ty(*l))
                .map(|(_, t)| t)
                .unwrap_or(Types::UNKNOWN),
        }
    }

    /// What a write to `p` ends: facts about the elements under it.
    pub(crate) fn after_place_write(&mut self, cx: &mut BodyCx, p: &Place, vty: TyId) {
        match p {
            Place::Local(_) | Place::ObjField { .. } | Place::Static(..) => {}
            Place::Deref(l) => self.forget_local(cx, *l),
            Place::Field(..) => {
                if let Some(path) = path_of_place(p) {
                    self.forget_length(cx, &path);
                }
            }
            Place::Index { base, index, miss } => match path_of_place(base) {
                Some(path) => {
                    let elem = self.place_ty(cx, p);
                    // A write that may be skipped proves nothing.
                    let key = self.key_of(index).filter(|_| *miss != Miss::Discard);
                    self.after_elem_write(cx, &path, key.as_ref(), elem, vty);
                }
                None => {
                    if let Some(r) = place_root(p) {
                        self.drop_elem_narrowings(cx, r);
                    }
                }
            },
        }
    }

    /// Drops what is known about the elements of collections under a local.
    pub(crate) fn drop_elem_narrowings(&mut self, cx: &mut BodyCx, root: LocalId) {
        cx.flow
            .narrow
            .retain(|s, _| !matches!(s, Slot::Elem(q, _) if q.root == root));
    }

    /// What a local keeps when it goes up: whether it is at least 0, but
    /// not that it is below a length.
    pub(crate) fn after_increase(&mut self, cx: &mut BodyCx, l: LocalId) {
        cx.flow
            .narrow
            .retain(|s, _| !matches!(s, Slot::Elem(_, Key::Local(k)) if *k == l));
        cx.flow.below.retain(|(k, _)| *k != Key::Local(l));
    }

    /// Applies what a loop body's writes end before its first pass.
    pub(crate) fn forget_writes(&mut self, cx: &mut BodyCx, writes: &[(String, Write)]) {
        for (n, w) in writes {
            let Some(l) = cx.lookup(n) else { continue };
            match w {
                Write::Other => self.forget_local(cx, l),
                Write::Inc => {
                    cx.flow.narrow.remove(&Slot::Local(l));
                    self.after_increase(cx, l);
                }
                Write::Elem | Write::Reorder => self.drop_elem_narrowings(cx, l),
                Write::Length => self.forget_length(cx, &Path::local(l)),
            }
        }
    }

    // ------------------------------------------------------------ conditions

    fn term(&self, x: &hir::Expr) -> Option<Term> {
        match &x.kind {
            ExprKind::Narrow(inner) | ExprKind::Coerce(inner) => self.term(inner),
            ExprKind::Coll(CollOp::Len, args) => Some(Term::Len(path_of(&args[0])?)),
            ExprKind::Binary {
                op: BinaryOp::Sub,
                lhs,
                rhs,
                ..
            } => match (&lhs.kind, self.fold(rhs)) {
                (ExprKind::Coll(CollOp::Len, args), Some(hir::ConstValue::Int(1))) => {
                    Some(Term::LenMinus1(path_of(&args[0])?))
                }
                _ => None,
            },
            _ => Some(Term::Key(self.key_of(x)?)),
        }
    }

    /// What `a < b` (or `a <= b` when `or_equal`) proves.
    fn relation(&self, a: &Term, b: &Term, or_equal: bool) -> Facts {
        let mut out = vec![];
        match (a, b) {
            (Term::Key(k), Term::Len(p)) if !or_equal => {
                out.push(Fact::Below(k.clone(), p.clone()))
            }
            (Term::Key(k), Term::LenMinus1(p)) => out.push(Fact::Below(k.clone(), p.clone())),
            (Term::Key(Key::Int(c)), Term::Key(Key::Local(l)))
                if *c >= if or_equal { 0 } else { -1 } =>
            {
                out.push(Fact::NonNeg(*l))
            }
            _ => {}
        }
        out
    }

    /// The facts a checked condition gives where it is true and where it
    /// is false: comparisons with lengths, `is_empty()` and `has(k)`.
    pub(crate) fn coll_facts(&mut self, x: &hir::Expr) -> (Facts, Facts) {
        match &x.kind {
            ExprKind::Binary { op, lhs, rhs, .. }
                if matches!(
                    op,
                    BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
                ) =>
            {
                let (Some(a), Some(b)) = (self.term(lhs), self.term(rhs)) else {
                    return (vec![], vec![]);
                };
                match op {
                    BinaryOp::Lt => (self.relation(&a, &b, false), self.relation(&b, &a, true)),
                    BinaryOp::Le => (self.relation(&a, &b, true), self.relation(&b, &a, false)),
                    BinaryOp::Gt => (self.relation(&b, &a, false), self.relation(&a, &b, true)),
                    _ => (self.relation(&b, &a, true), self.relation(&a, &b, false)),
                }
            }
            ExprKind::Coll(CollOp::IsEmpty, args) => match path_of(&args[0]) {
                Some(p) if matches!(self.types.get(args[0].ty), Ty::Array(_)) => {
                    (vec![], vec![Fact::Below(Key::Int(0), p)])
                }
                _ => (vec![], vec![]),
            },
            ExprKind::Coll(CollOp::Has, args) => {
                let Ty::Map(_, v) = *self.types.get(args[0].ty) else {
                    return (vec![], vec![]);
                };
                match (path_of(&args[0]), self.key_of(&args[1])) {
                    (Some(p), Some(k)) => (vec![Fact::Ty(Slot::Elem(p, k), v)], vec![]),
                    _ => (vec![], vec![]),
                }
            }
            _ => (vec![], vec![]),
        }
    }

    // ------------------------------------------------------------ methods

    /// Whether a name is a method that changes a collection.
    pub(crate) fn is_mutating_method(name: &str) -> bool {
        LENGTH_METHODS.contains(&name) || REORDER_METHODS.contains(&name)
    }

    /// One positional argument of a method, converted to `ty`.
    fn method_arg(&mut self, cx: &mut BodyCx, a: &ast::Arg, ty: TyId, method: &str) -> hir::Expr {
        if let Some(n) = &a.name {
            self.error(
                n.span,
                format!("`{}` takes its arguments by position", method),
            );
        }
        let x = self.expr(cx, &a.value, Some(ty));
        if x.ty != Types::UNKNOWN && !self.types.assignable(x.ty, ty) {
            let (a, b) = (self.types.show(x.ty), self.types.show(ty));
            self.error(
                x.span,
                format!("`{}` takes `{}` here, found `{}`", method, b, a),
            );
            return unknown(x.span);
        }
        self.coerce(x, ty)
    }

    /// Checks the argument count and converts each argument.
    fn method_args(
        &mut self,
        cx: &mut BodyCx,
        args: &[ast::Arg],
        tys: &[TyId],
        min: usize,
        method: &str,
        span: Span,
    ) -> Option<Vec<hir::Expr>> {
        if args.len() < min || args.len() > tys.len() {
            let n = if min == tys.len() {
                format!("{}", min)
            } else {
                format!("{} to {}", min, tys.len())
            };
            self.error(
                span,
                format!(
                    "`{}` takes {} argument{}, found {}",
                    method,
                    n,
                    if tys.len() == 1 && min == 1 { "" } else { "s" },
                    args.len()
                ),
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return None;
        }
        Some(
            args.iter()
                .zip(tys)
                .map(|(a, &t)| self.method_arg(cx, a, t, method))
                .collect(),
        )
    }

    /// `a.map(f)`: the result's item type is what `f` returns.
    fn map_fn(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        e: TyId,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        if args.len() != 1 {
            self.error(span, "`map` takes one function, as in `map(fn(T x) => …)`");
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        }
        if let Some(n) = &args[0].name {
            self.error(n.span, "`map` takes its arguments by position");
        }
        let f = self.expr(cx, &args[0].value, None);
        let u = match self.types.get(f.ty).clone() {
            Ty::Func(ps, r, false) if ps.len() == 1 && ps[0] == e && r != Types::VOID => r,
            _ if f.ty == Types::UNKNOWN => return unknown(span),
            _ => {
                let (want, got) = (self.types.show(e), self.types.show(f.ty));
                self.error(
                    f.span,
                    format!(
                        "`map` takes a function from `{}` to a value, found `{}`",
                        want, got
                    ),
                );
                return unknown(span);
            }
        };
        let t = self.types.array(u);
        mk(ExprKind::Coll(CollOp::MapFn, vec![o, f]), t, span)
    }

    /// `a.reduce(start, f)`: the running value has the type of `start`.
    fn reduce_fn(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        e: TyId,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        if args.len() != 2 {
            self.error(span, "`reduce` takes a start value and a function");
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        }
        for a in args {
            if let Some(n) = &a.name {
                self.error(n.span, "`reduce` takes its arguments by position");
            }
        }
        let start = self.expr(cx, &args[0].value, None);
        let acc = start.ty;
        if acc == Types::UNKNOWN {
            let _ = self.expr(cx, &args[1].value, None);
            return unknown(span);
        }
        if acc == Types::VOID {
            self.error(start.span, "this has no value; its type is `void`");
            return unknown(span);
        }
        let ft = self.types.func(vec![acc, e], acc);
        let f = self.method_arg(cx, &args[1], ft, "reduce");
        mk(ExprKind::Coll(CollOp::Reduce, vec![o, start, f]), acc, span)
    }

    pub(crate) fn comparable(&self, t: TyId) -> bool {
        match self.types.get(t) {
            Ty::Int(_) | Ty::Float(_) | Ty::String | Ty::Bytes | Ty::Duration => true,
            Ty::Record(r) => self.records[r.0 as usize].compare.is_some(),
            _ => false,
        }
    }

    /// A method call that reads a collection (section 19.2). `o` is a
    /// collection, or a union that holds one.
    pub(crate) fn coll_method(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        name: &ast::Ident,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        if let Some(x) = self.vec_method(cx, &o, name, args, span) {
            return x;
        }
        let m = name.name.as_str();
        let ot = o.ty;
        let (op, tys, min, rt): (CollOp, Vec<TyId>, usize, TyId) =
            match (self.types.get(ot).clone(), m) {
                (Ty::Array(_) | Ty::Map(..) | Ty::Set(_) | Ty::Fixed(..), "is_empty") => {
                    (CollOp::IsEmpty, vec![], 0, Types::BOOL)
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "first" | "last") => {
                    let t = self.types.union(&[e, Types::NULL]);
                    (
                        if m == "first" {
                            CollOp::First
                        } else {
                            CollOp::Last
                        },
                        vec![],
                        0,
                        t,
                    )
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "get") => {
                    let t = self.types.union(&[e, Types::NULL]);
                    (CollOp::Get, vec![Types::INT], 1, t)
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "contains" | "index_of") => {
                    if !self.equatable(e) {
                        let s = self.types.show(e);
                        self.error(
                            name.span,
                            format!("`{}` compares with `==`, which `{}` does not have", m, s),
                        );
                        return unknown(span);
                    }
                    if m == "contains" {
                        (CollOp::Contains, vec![e], 1, Types::BOOL)
                    } else {
                        let t = self.types.union(&[Types::INT, Types::NULL]);
                        (CollOp::IndexOf, vec![e], 1, t)
                    }
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "slice") => {
                    let end = self.types.union(&[Types::INT, Types::NULL]);
                    let t = self.types.array(e);
                    (CollOp::Slice, vec![Types::INT, end], 1, t)
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "sorted") if !args.is_empty() => {
                    let by = self.types.func(vec![e, e], Types::INT);
                    let t = self.types.array(e);
                    (CollOp::Sorted, vec![by], 1, t)
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "map") => {
                    return self.map_fn(cx, o, e, args, span);
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "reduce") => {
                    return self.reduce_fn(cx, o, e, args, span);
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "filter") => {
                    let f = self.types.func(vec![e], Types::BOOL);
                    let t = self.types.array(e);
                    (CollOp::Filter, vec![f], 1, t)
                }
                (Ty::Map(k, v), "filter") => {
                    let f = self.types.func(vec![k, v], Types::BOOL);
                    (CollOp::Filter, vec![f], 1, ot)
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "find") => {
                    let f = self.types.func(vec![e], Types::BOOL);
                    let t = self.types.union(&[e, Types::NULL]);
                    (CollOp::Find, vec![f], 1, t)
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "any" | "all") => {
                    let f = self.types.func(vec![e], Types::BOOL);
                    let op = if m == "any" { CollOp::Any } else { CollOp::All };
                    (op, vec![f], 1, Types::BOOL)
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "sorted" | "reversed") => {
                    if m == "sorted" && !self.comparable(e) {
                        let s = self.types.show(e);
                        self.error(
                            name.span,
                            format!(
                                "`sorted()` compares with `<=>`, which `{}` does not have",
                                s
                            ),
                        );
                        return unknown(span);
                    }
                    let t = self.types.array(e);
                    (
                        if m == "sorted" {
                            CollOp::Sorted
                        } else {
                            CollOp::Reversed
                        },
                        vec![],
                        0,
                        t,
                    )
                }
                (Ty::Array(e) | Ty::Fixed(e, _), "join") => {
                    if e == Types::STRING || e == Types::BYTES {
                        (CollOp::Join, vec![e], 1, e)
                    } else {
                        let s = self.types.show(e);
                        self.error(
                            name.span,
                            format!(
                            "`join` works on `array<string>` and `array<bytes>`, not `array<{}>`",
                            s
                        ),
                        );
                        return unknown(span);
                    }
                }
                (Ty::Map(k, _), "has") => (CollOp::Has, vec![k], 1, Types::BOOL),
                (Ty::Set(e), "has") => (CollOp::Has, vec![e], 1, Types::BOOL),
                (Ty::Map(k, v), "get") => (CollOp::GetOr, vec![k, v], 2, v),
                (Ty::Map(k, _), "keys") => {
                    let t = self.types.array(k);
                    (CollOp::Keys, vec![], 0, t)
                }
                (Ty::Map(_, v), "values") => {
                    let t = self.types.array(v);
                    (CollOp::Values, vec![], 0, t)
                }
                (Ty::Set(e), "to_array") => {
                    let t = self.types.array(e);
                    (CollOp::ToArray, vec![], 0, t)
                }
                (Ty::Set(_), "union" | "intersect" | "difference") => {
                    let op = match m {
                        "union" => CollOp::Union,
                        "intersect" => CollOp::Intersect,
                        _ => CollOp::Difference,
                    };
                    (op, vec![ot], 1, ot)
                }
                (Ty::Array(_) | Ty::Map(..) | Ty::Set(_) | Ty::Fixed(..), _) => {
                    let s = self.types.show(ot);
                    self.error(
                        name.span,
                        format!("`{}` has no method `{}` (section 19.2)", s, m),
                    );
                    return unknown(span);
                }
                (Ty::Unknown, _) => return unknown(span),
                _ => {
                    let s = self.types.show(ot);
                    self.error(
                        o.span,
                        format!("`{}` must be narrowed before `.{}()`", s, m),
                    );
                    return unknown(span);
                }
            };
        let Some(mut xs) = self.method_args(cx, args, &tys, min, m, span) else {
            return unknown(span);
        };
        if op == CollOp::Slice && xs.len() == 1 {
            let n = mk(ExprKind::Null, Types::NULL, span);
            xs.push(self.coerce(n, tys[1]));
        }
        let mut all = vec![o];
        all.extend(xs);
        mk(ExprKind::Coll(op, all), rt, span)
    }

    /// `a.push(x)` and the other methods that change a collection in place.
    pub(crate) fn coll_mut_method(
        &mut self,
        cx: &mut BodyCx,
        object: &ast::Expr,
        name: &ast::Ident,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let m = name.name.as_str();
        // The arguments run before the collection is changed.
        let later: Vec<&ast::Expr> = args.iter().map(|a| &a.value).collect();
        let Some((place, ot)) = self.place_before(cx, object, true, &later) else {
            return unknown(span);
        };
        if place_has_unproven(&place) {
            self.error(object.span, "this index is not proven in range, so its element cannot be changed in place; test it with `is` first (section 7.8)");
            return unknown(span);
        }
        let (op, tys, min, rt): (CollOp, Vec<TyId>, usize, TyId) = match (
            self.types.get(ot).clone(),
            m,
        ) {
            (Ty::Array(e), "push") => {
                if args.is_empty() {
                    self.error(span, "`push` needs at least one item");
                    return unknown(span);
                }
                let op = if args.iter().any(|a| a.spread) { CollOp::PushAll } else { CollOp::Push };
                (op, vec![e; args.len()], 1, Types::VOID)
            }
            (Ty::Array(e), "pop") => {
                let t = self.types.union(&[e, Types::NULL]);
                (CollOp::Pop, vec![], 0, t)
            }
            (Ty::Array(e), "insert") => (CollOp::Insert, vec![Types::INT, e], 2, Types::VOID),
            (Ty::Array(e), "remove") => (CollOp::Remove, vec![Types::INT], 1, e),
            (Ty::Array(_), "truncate") => (CollOp::Truncate, vec![Types::INT], 1, Types::VOID),
            (Ty::Array(_) | Ty::Map(..) | Ty::Set(_), "clear") => {
                (CollOp::Clear, vec![], 0, Types::VOID)
            }
            (Ty::Array(e) | Ty::Fixed(e, _), "sort") if !args.is_empty() => {
                let by = self.types.func(vec![e, e], Types::INT);
                (CollOp::Sort, vec![by], 1, Types::VOID)
            }
            (Ty::Array(e) | Ty::Fixed(e, _), "sort") => {
                if !self.comparable(e) {
                    let s = self.types.show(e);
                    self.error(
                        name.span,
                        format!("`sort()` compares with `<=>`, which `{}` does not have", s),
                    );
                    return unknown(span);
                }
                (CollOp::Sort, vec![], 0, Types::VOID)
            }
            (Ty::Array(_) | Ty::Fixed(..), "reverse") => (CollOp::Reverse, vec![], 0, Types::VOID),
            (Ty::Map(k, v), "remove") => {
                let t = self.types.union(&[v, Types::NULL]);
                (CollOp::Remove, vec![k], 1, t)
            }
            (Ty::Set(e), "remove") => (CollOp::Remove, vec![e], 1, Types::BOOL),
            (Ty::Set(e), "add") => (CollOp::Add, vec![e], 1, Types::BOOL),
            (Ty::Unknown, _) => return unknown(span),
            (Ty::Fixed(..), _) => {
                self.error(
                    name.span,
                    format!(
                        "a fixed-size array keeps its length, so it has no `{}` (section 9.1)",
                        m
                    ),
                );
                return unknown(span);
            }
            (Ty::Array(_) | Ty::Map(..) | Ty::Set(_), _) => {
                let s = self.types.show(ot);
                self.error(
                    name.span,
                    format!("`{}` has no method `{}` (section 19.2)", s, m),
                );
                return unknown(span);
            }
            (Ty::Union(_), _) => {
                self.error(object.span, "a collection inside a union cannot be changed in place; narrow it into its own variable first");
                return unknown(span);
            }
            _ => {
                let s = self.types.show(ot);
                self.error(name.span, format!("`{}` has no method `{}`", s, m));
                return unknown(span);
            }
        };
        let xs = if op == CollOp::PushAll {
            // The items as one array (sections 10.3 and 19.2).
            if let Some(n) = args.iter().find_map(|a| a.name.as_ref()) {
                self.error(n.span, "`push` takes its arguments by position");
                return unknown(span);
            }
            let mut slots = vec![super::calls::Slot { name: "items".into(), ty: ot, default: None, fixed: false }];
            let (_, made) = self.variadic_args(cx, &mut slots, args, span);
            made.map(|(_, arr)| arr).into_iter().collect()
        } else {
            self.method_args(cx, args, &tys, min, m, span)
                .unwrap_or_default()
        };
        // What the change ends (section 7.8).
        match path_of_place(&place) {
            Some(p) if op.changes_length() => self.forget_length(cx, &p),
            Some(p) => {
                cx.flow.narrow.retain(|s, _| !matches!(s, Slot::Elem(q, _) if q.root == p.root && q.fields.starts_with(&p.fields)));
            }
            None => {
                if let Some(r) = place_root(&place) {
                    self.drop_elem_narrowings(cx, r);
                }
            }
        }
        mk(
            ExprKind::CollMut {
                place,
                op,
                args: xs,
            },
            rt,
            span,
        )
    }

    // ------------------------------------------------------------ foreach

    /// `foreach` over an array, fixed-size array, map or set (section 19.2).
    /// Returns `None` when `s` is not a collection.
    pub(crate) fn foreach_coll(
        &mut self,
        cx: &mut BodyCx,
        s: hir::Expr,
        key: Option<&ast::Ident>,
        value: &ast::Ident,
        body: &ast::Block,
        span: Span,
    ) -> Option<hir::Stmt> {
        let (kt, vt) = match self.types.get(s.ty).clone() {
            Ty::Array(e) | Ty::Fixed(e, _) => (Some(Types::INT), e),
            Ty::Map(k, v) => (Some(k), v),
            Ty::Set(e) => (None, e),
            _ => return None,
        };
        if kt.is_none() {
            if let Some(k) = key {
                self.error(
                    k.span,
                    "a set gives only values; write `foreach (s as item)`",
                );
            }
        }
        let mut writes = vec![];
        self.writes_in_block(body, &mut writes);
        self.forget_writes(cx, &writes);
        cx.scopes.push(std::collections::HashMap::new());
        let k = match (key, kt) {
            (Some(k), Some(t)) => {
                let l = self.declare_local(cx, k, t);
                cx.flow.assigned.insert(l);
                Some(l)
            }
            _ => None,
        };
        let var = self.declare_local(cx, value, vt);
        cx.flow.assigned.insert(var);
        let before = cx.flow.clone();
        // The index (or key) is in range in the body, unless the body
        // changes the collection's length, replaces it, or assigns the index.
        if let (Some(kl), Some(p)) = (k, path_of(&s)) {
            let root = cx.locals[p.root.0 as usize].name.clone();
            let kname = key.map(|k| k.name.clone()).unwrap_or_default();
            let spoiled = writes.iter().any(|(n, w)| {
                (*n == root && matches!(w, Write::Length | Write::Other)) || *n == kname
            });
            if !spoiled {
                let facts = match self.types.get(s.ty) {
                    Ty::Map(_, v) => vec![Fact::Ty(Slot::Elem(p, Key::Local(kl)), *v)],
                    _ => vec![Fact::NonNeg(kl), Fact::Below(Key::Local(kl), p)],
                };
                self.apply(cx, &facts);
            }
        }
        cx.loops.push(super::LoopInfo::default());
        let b = self.block_in_scope(cx, body);
        cx.loops.pop();
        cx.flow = before;
        cx.scopes.pop();
        Some(hir::Stmt {
            kind: hir::StmtKind::ForColl {
                var,
                key: k,
                coll: s,
                body: b,
            },
            span,
        })
    }
}
