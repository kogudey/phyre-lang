//! What a resource, channel or `shared` value lent to a call or a thread
//! depends on: the variable or static property it is reached from, and the
//! fields on the way. While it is lent, none of those may be moved, closed
//! or given a new value, since that would close it (section 9.6).

use crate::effects::{Effects, FieldRef, StaticRef};
use crate::hir::*;
use crate::types::TyId;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Root {
    Local(LocalId),
    Static(StaticRef),
}

#[derive(Clone, PartialEq)]
pub(crate) struct Lent {
    pub root: Root,
    pub path: Vec<FieldRef>,
}

impl Lent {
    /// `app.db`, as it is written in the source.
    pub fn name(&self, p: &Program, locals: &[Local]) -> String {
        let mut n = match self.root {
            Root::Local(l) => locals[l.0 as usize].name.clone(),
            Root::Static(s) => static_name(p, s),
        };
        for (c, i) in &self.path {
            n.push('.');
            n.push_str(&p.classes[c.0 as usize].fields[*i].name);
        }
        n
    }

    /// Whether running `f` may give something on the way a new value.
    pub fn replaced_by(&self, eff: &Effects, f: FnId) -> bool {
        self.path.iter().any(|x| eff.drops_field(f, *x))
            || matches!(self.root, Root::Static(s) if eff.writes_static(f, s))
    }

    /// Whether one of the two contains the other, or they are the same.
    pub fn overlaps(&self, other: &Lent) -> bool {
        let n = self.path.len().min(other.path.len());
        self.root == other.root && self.path[..n] == other.path[..n]
    }
}

/// A static property as the source names it; a module variable has no class.
pub(crate) fn static_name(p: &Program, (c, i): StaticRef) -> String {
    let c = &p.classes[c.0 as usize];
    if crate::check::is_modvar_class(&c.name) {
        c.statics[i].name.clone()
    } else {
        format!("{}.{}", c.name, c.statics[i].name)
    }
}

/// Whether a value of type `t` is lent rather than copied or counted.
pub(crate) fn lends(p: &Program, t: TyId) -> bool {
    p.types.holds_resource(t) || p.types.handle_of(t).is_some()
}

/// What `e` lends when it is passed on; `c ? a : b` may lend either.
/// Empty for a value that is copied, counted or handed over.
pub(crate) fn lent_by(p: &Program, e: &Expr) -> Vec<Lent> {
    let mut out = vec![];
    if lends(p, e.ty) {
        find(e, &[], &mut out);
    }
    out
}

/// The same for a place that is written: the resource it is a field of.
pub(crate) fn lent_by_place(p: &Program, pl: &Place) -> Vec<Lent> {
    match pl {
        Place::Local(_) | Place::Static(..) | Place::Deref(_) => vec![],
        Place::Field(inner, _) => lent_by_place(p, inner),
        Place::Index { base, .. } => lent_by_place(p, base),
        Place::ObjField { obj, .. } => lent_by(p, obj),
    }
}

/// Adds what `e` followed by the fields in `rest` (last one first) lends.
fn find(e: &Expr, rest: &[FieldRef], out: &mut Vec<Lent>) {
    let mut add = |root| {
        let l = Lent {
            root,
            path: rest.iter().rev().copied().collect(),
        };
        if !out.contains(&l) {
            out.push(l);
        }
    };
    match &e.kind {
        ExprKind::Local(l) | ExprKind::Deref(l) => add(Root::Local(*l)),
        ExprKind::Static(c, i) => add(Root::Static((*c, *i))),
        ExprKind::ObjField(x, c, i) => {
            let mut rest = rest.to_vec();
            rest.push((*c, *i));
            find(x, &rest, out);
        }
        ExprKind::Coerce(x) | ExprKind::Narrow(x) | ExprKind::Try(x) => find(x, rest, out),
        ExprKind::Ternary(_, a, b) | ExprKind::Coalesce(a, b) => {
            find(a, rest, out);
            find(b, rest, out);
        }
        ExprKind::Match(m) => {
            for a in &m.arms {
                if let ArmBody::Expr(x) = &a.body {
                    find(x, rest, out);
                }
            }
        }
        ExprKind::Check(c) => {
            for a in &c.arms {
                if let ArmBody::Expr(x) = &a.body {
                    find(x, rest, out);
                }
            }
        }
        // Handed over, or a value made here.
        _ => {}
    }
}
