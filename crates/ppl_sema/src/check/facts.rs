//! What the checker learns from conditions and assignments: narrowed
//! types (section 7.3), and the facts that prove an index in range
//! (section 7.8).

use super::{BodyCx, Checker, Flow};
use crate::hir::LocalId;
use crate::types::{Ty, TyId};
use std::collections::BTreeMap;

/// An index or key the checker can follow: a local or a constant.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Key {
    Local(LocalId),
    Int(i128),
    Str(String),
}

/// A stable place holding a collection: a local, or a field path from one.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct Path {
    pub root: LocalId,
    pub fields: Vec<usize>,
}

impl Path {
    pub fn local(l: LocalId) -> Path {
        Path {
            root: l,
            fields: vec![],
        }
    }
}

/// A place whose type can narrow: a local, or one element of an array or
/// map in a stable place.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Slot {
    Local(LocalId),
    Elem(Path, Key),
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Fact {
    /// The slot has this type.
    Ty(Slot, TyId),
    /// The local is at least 0.
    NonNeg(LocalId),
    /// The index is below the array's length.
    Below(Key, Path),
}

pub(crate) type Facts = Vec<Fact>;

impl Key {
    fn mentions(&self, l: LocalId) -> bool {
        matches!(self, Key::Local(x) if *x == l)
    }
}

impl Slot {
    fn mentions(&self, l: LocalId) -> bool {
        match self {
            Slot::Local(x) => *x == l,
            Slot::Elem(p, k) => p.root == l || k.mentions(l),
        }
    }
}

/// Facts from `a` and then `b`; `b`'s narrowing wins where both narrow a slot.
pub(crate) fn merge_seq(a: &Facts, b: &Facts) -> Facts {
    let mut out: Facts = a
        .iter()
        .filter(|f| match f {
            Fact::Ty(s, _) => !b.iter().any(|g| matches!(g, Fact::Ty(x, _) if x == s)),
            _ => true,
        })
        .cloned()
        .collect();
    out.extend(b.iter().cloned());
    out
}

impl<'a> Checker<'a> {
    pub(crate) fn slot_declared(&self, cx: &BodyCx, s: &Slot) -> Option<TyId> {
        match s {
            Slot::Local(l) => Some(cx.declared_ty(*l)),
            Slot::Elem(..) => None,
        }
    }

    /// Whether `l` is locked together with another variable of its type.
    /// Both may name one `shared` value, which then changes through either,
    /// so nothing is known about what they hold.
    fn may_be_two_names(&self, cx: &BodyCx, l: LocalId) -> bool {
        let locked = |x: LocalId| cx.locks.iter().any(|(t, _)| *t == x);
        locked(l)
            && cx
                .locks
                .iter()
                .any(|(t, _)| *t != l && cx.declared_ty(*t) == cx.declared_ty(l))
    }

    pub(crate) fn apply(&mut self, cx: &mut BodyCx, facts: &Facts) {
        for f in facts {
            if let Fact::Ty(Slot::Elem(p, _), _) | Fact::Below(_, p) = f {
                if self.may_be_two_names(cx, p.root) {
                    continue;
                }
            }
            match f {
                Fact::Ty(s, t) => {
                    if Some(*t) == self.slot_declared(cx, s) {
                        cx.flow.narrow.remove(s);
                    } else {
                        cx.flow.narrow.insert(s.clone(), *t);
                    }
                }
                Fact::NonNeg(l) => {
                    cx.flow.nonneg.insert(*l);
                }
                Fact::Below(k, p) => {
                    cx.flow.below.insert((k.clone(), p.clone()));
                }
            }
        }
    }

    /// Facts that hold on either of two paths: a slot keeps a narrowing
    /// only when both paths narrow it, to the union of the two types.
    pub(crate) fn join_facts(&mut self, a: &Facts, b: &Facts) -> Facts {
        let mut out = vec![];
        for f in a {
            match f {
                Fact::Ty(s, ta) => {
                    if let Some(Fact::Ty(_, tb)) = b
                        .iter()
                        .rev()
                        .find(|g| matches!(g, Fact::Ty(x, _) if x == s))
                    {
                        let u = self.types.union(&[*ta, *tb]);
                        out.push(Fact::Ty(s.clone(), u));
                    }
                }
                other => {
                    if b.contains(other) {
                        out.push(other.clone());
                    }
                }
            }
        }
        out
    }

    /// Joins the states at the ends of two paths that meet.
    pub(crate) fn join(&mut self, a: Flow, b: Flow) -> Flow {
        if !a.reachable {
            return b;
        }
        if !b.reachable {
            return a;
        }
        let assigned = a.assigned.intersection(&b.assigned).copied().collect();
        let mut narrow = BTreeMap::new();
        for (s, ta) in &a.narrow {
            if let Some(tb) = b.narrow.get(s) {
                let u = self.types.union(&[*ta, *tb]);
                narrow.insert(s.clone(), u);
            }
        }
        let nonneg = a.nonneg.intersection(&b.nonneg).copied().collect();
        let below = a.below.intersection(&b.below).cloned().collect();
        Flow {
            narrow,
            nonneg,
            below,
            assigned,
            reachable: true,
        }
    }

    /// Ends a part of an expression that runs on some paths only, such as
    /// the right side of `&&`: afterwards only what holds whether or not
    /// it ran is known. `start` is the state before it.
    pub(crate) fn may_have_run(&mut self, cx: &mut BodyCx, start: Flow) {
        let end = std::mem::take(&mut cx.flow);
        cx.flow = self.join(start, end);
    }

    /// Of facts applied earlier, those that nothing has ended since.
    pub(crate) fn still_known(&self, cx: &BodyCx, facts: &Facts) -> Facts {
        facts
            .iter()
            .filter(|f| match f {
                Fact::Ty(s, t) => match cx.flow.narrow.get(s) {
                    Some(now) => now == t,
                    None => self.slot_declared(cx, s) == Some(*t),
                },
                Fact::NonNeg(l) => cx.flow.nonneg.contains(l),
                Fact::Below(k, p) => cx.flow.below.contains(&(k.clone(), p.clone())),
            })
            .cloned()
            .collect()
    }

    /// Everything known about `l` ends when it gets a new value.
    pub(crate) fn forget_local(&mut self, cx: &mut BodyCx, l: LocalId) {
        cx.flow.narrow.retain(|s, _| !s.mentions(l));
        cx.flow.nonneg.remove(&l);
        cx.flow.below.retain(|(k, p)| !k.mentions(l) && p.root != l);
    }

    /// Facts about the elements of the collection at `p` end when its
    /// length may change, or when something it lies in is assigned.
    pub(crate) fn forget_length(&mut self, cx: &mut BodyCx, p: &Path) {
        let under = |q: &Path| q.root == p.root && q.fields.starts_with(&p.fields);
        cx.flow
            .narrow
            .retain(|s, _| !matches!(s, Slot::Elem(q, _) if under(q)));
        cx.flow.below.retain(|(_, q)| !under(q));
    }

    /// After `a[k] = v`: the element at `k` holds a value of `vty`, and the
    /// narrowings of other elements that said more than “in range” end,
    /// since `k` may be one of them.
    pub(crate) fn after_elem_write(
        &mut self,
        cx: &mut BodyCx,
        p: &Path,
        k: Option<&Key>,
        elem_ty: TyId,
        vty: TyId,
    ) {
        let keep: Vec<(Slot, TyId)> = cx
            .flow
            .narrow
            .iter()
            .filter(|(s, t)| match s {
                Slot::Elem(q, _) if q == p => **t == elem_ty,
                _ => true,
            })
            .map(|(s, t)| (s.clone(), *t))
            .collect();
        cx.flow.narrow = keep.into_iter().collect();
        if let Some(k) = k.filter(|_| !self.may_be_two_names(cx, p.root)) {
            let t = self.types.intersect(elem_ty, vty);
            if t != crate::types::Types::NEVER && t != crate::types::Types::UNKNOWN {
                cx.flow.narrow.insert(Slot::Elem(p.clone(), k.clone()), t);
            }
        }
    }

    /// Whether `k` is known to be at least 0 here.
    pub(crate) fn key_nonneg(&self, cx: &BodyCx, k: &Key) -> bool {
        match k {
            Key::Int(v) => *v >= 0,
            Key::Local(l) => {
                cx.flow.nonneg.contains(l)
                    || matches!(self.types.get(cx.declared_ty(*l)), Ty::Int(i) if !i.signed())
            }
            Key::Str(_) => false,
        }
    }

    /// Whether `a[k]` is proven in range here (section 7.8). `len` is the
    /// length of a fixed-size array.
    pub(crate) fn proven_in_range(&self, cx: &BodyCx, p: &Path, k: &Key, len: Option<u64>) -> bool {
        if cx
            .flow
            .narrow
            .contains_key(&Slot::Elem(p.clone(), k.clone()))
        {
            return true;
        }
        if !self.key_nonneg(cx, k) {
            return false;
        }
        if let (Some(n), Key::Int(v)) = (len, k) {
            return *v < n as i128;
        }
        cx.flow.below.contains(&(k.clone(), p.clone()))
    }
}
