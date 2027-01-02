//! What each function may do, through everything it calls: the static
//! properties it reads and writes, the fields it reads, and the resource
//! fields it gives a new value, which closes the old one.
//!
//! Calls through a virtual table or an interface count every method that
//! may run, and a function value counts every function the program turns
//! into a value. A C function may call back the functions the program gave
//! to C or exports (section 15.6). Code that runs without being written counts too: the
//! `destruct` of a resource that a scope closes, and the `compare` of the
//! records that `sort()` compares.

use crate::hir::*;
use crate::statics::{root, walk_stmts};
use crate::types::{ClassId, Ty, TyId};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type StaticRef = (ClassId, usize);
pub(crate) type FieldRef = (ClassId, usize);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fact {
    ReadsStatic(StaticRef),
    WritesStatic(StaticRef),
    ReadsField(FieldRef),
    /// The field holds a resource and gets a new one.
    DropsField(FieldRef),
    /// Calls a function whose result holds an argument (`@holds`), or
    /// lends a resource to a thread: the passes that follow either see
    /// each parameter by itself.
    Keeps,
}

pub(crate) struct Effects {
    /// Stands for a call of any function value, where a `FnId` is asked.
    pub any: FnId,
    /// The functions and closures the program uses as values.
    pub values: BTreeSet<FnId>,
    /// C may call back functions of the program.
    from_c: bool,
    facts: Vec<Fact>,
    index: BTreeMap<Fact, usize>,
    /// For each function, and the start file last, a bit for each fact.
    has: Vec<Vec<u64>>,
}

impl Effects {
    pub fn of(p: &Program) -> Effects {
        let n = p.fns.len();
        let mut values: BTreeSet<FnId> = p.c_exports.iter().copied().collect();
        let mut from_c = !values.is_empty();
        for b in p.fns.iter().map(|f| &f.body).chain([&p.main]) {
            walk_stmts(
                &b.block,
                &mut |e| from_c |= matches!(e.kind, ExprKind::Builtin(Builtin::CFnPtr, _)),
                &mut |_, _| {},
            );
        }
        let mut direct: Vec<(BTreeSet<Fact>, BTreeSet<usize>)> = vec![];
        for f in &p.fns {
            direct.push(Effects::direct(p, &f.body, &f.params, n + 1, from_c, &mut values));
        }
        direct.push(Effects::direct(p, &p.main, &[], n + 1, from_c, &mut values));
        for (i, f) in p.fns.iter().enumerate() {
            // Giving a new object its first resource closes nothing.
            if let Some(c) = p.classes.iter().position(|c| c.ctor.0 as usize == i) {
                let c = ClassId(c as u32);
                let mut own = BTreeSet::new();
                let mut other = BTreeSet::new();
                places(&f.body.block, &mut |pl| {
                    if let Place::ObjField { obj, class, field } = pl {
                        let this = f.params.first().map(|x| x.local);
                        let first = *class == c
                            && matches!(&obj.kind, ExprKind::Local(l) if Some(*l) == this);
                        if first { &mut own } else { &mut other }
                            .insert(Fact::DropsField((*class, *field)));
                    }
                });
                direct[i].0.retain(|x| !own.contains(x) || other.contains(x));
            }
        }
        // Node `n + 1` stands for a call of any function value.
        direct.push((BTreeSet::new(), values.iter().map(|f| f.0 as usize).collect()));

        let mut facts: Vec<Fact> = direct.iter().flat_map(|d| d.0.iter().copied()).collect();
        facts.sort();
        facts.dedup();
        let index: BTreeMap<Fact, usize> = facts.iter().enumerate().map(|(i, f)| (*f, i)).collect();
        let words = facts.len().div_ceil(64);
        let mut has: Vec<Vec<u64>> = vec![vec![0; words]; direct.len()];
        let mut callers: Vec<Vec<usize>> = vec![vec![]; direct.len()];
        for (i, (fs, calls)) in direct.iter().enumerate() {
            for f in fs {
                let k = index[f];
                has[i][k / 64] |= 1 << (k % 64);
            }
            for &c in calls {
                callers[c].push(i);
            }
        }
        let mut todo: Vec<usize> = (0..direct.len()).collect();
        while let Some(i) = todo.pop() {
            for &c in &callers[i] {
                if c == i {
                    continue;
                }
                let mut grew = false;
                for w in 0..words {
                    let v = has[c][w] | has[i][w];
                    grew |= v != has[c][w];
                    has[c][w] = v;
                }
                if grew {
                    todo.push(c);
                }
            }
        }
        Effects {
            any: FnId(n as u32 + 1),
            values,
            from_c,
            facts,
            index,
            has,
        }
    }

    /// What a body does by itself, and the functions it may call; `any` is
    /// the number that stands for any function value.
    fn direct(
        p: &Program,
        b: &Body,
        params: &[Param],
        any: usize,
        from_c: bool,
        values: &mut BTreeSet<FnId>,
    ) -> (BTreeSet<Fact>, BTreeSet<usize>) {
        let mut fs = BTreeSet::new();
        let mut calls = BTreeSet::new();
        let fnode = |f: FnId| f.0 as usize;
        // Resources this body owns are closed in it; a lent one is not.
        for (i, l) in b.locals.iter().enumerate() {
            let lent = params.iter().any(|x| x.local.0 as usize == i && !x.moved);
            if !lent {
                calls.extend(destructs(p, l.ty).into_iter().map(fnode));
            }
        }
        walk_stmts(
            &b.block,
            &mut |x| {
                for f in calls_of(p, x) {
                    if p.holds.contains_key(&f.0) {
                        fs.insert(Fact::Keeps);
                    }
                    calls.insert(fnode(f));
                }
                if calls_value(p, x, from_c) {
                    calls.insert(any);
                }
                match &x.kind {
                    ExprKind::Spawn(_, xs) => {
                        let lent = |a: &Expr| {
                            p.types.holds_resource(a.ty)
                                && p.types.handle_of(a.ty).is_none()
                                && !crate::loans::lent_by(p, a).is_empty()
                        };
                        if xs.iter().any(lent) {
                            fs.insert(Fact::Keeps);
                        }
                    }
                    ExprKind::Static(c, i) => {
                        fs.insert(Fact::ReadsStatic((*c, *i)));
                    }
                    ExprKind::ObjField(_, c, i) => {
                        fs.insert(Fact::ReadsField((*c, *i)));
                    }
                    ExprKind::FnRef(f) | ExprKind::Closure { f, .. } => {
                        values.insert(*f);
                    }
                    _ => {}
                }
            },
            &mut |_, _| {},
        );
        walk_stmts(
            &b.block,
            &mut |_| {},
            &mut |pl, whole| {
                match root(pl) {
                    Place::Static(c, i) => {
                        fs.insert(Fact::WritesStatic((*c, *i)));
                        // A change inside a static reads it as well.
                        if !whole || !matches!(pl, Place::Static(..)) {
                            fs.insert(Fact::ReadsStatic((*c, *i)));
                        }
                    }
                    Place::ObjField { class, field, .. } => {
                        let ty = p.classes[class.0 as usize].fields[*field].ty;
                        if whole && matches!(pl, Place::ObjField { .. }) {
                            let lent = p.classes[class.0 as usize].fields[*field].lent;
                            if p.types.holds_resource(ty) && !lent {
                                fs.insert(Fact::DropsField((*class, *field)));
                                calls.extend(destructs(p, ty).into_iter().map(fnode));
                            }
                        } else {
                            fs.insert(Fact::ReadsField((*class, *field)));
                        }
                    }
                    Place::Deref(_) | Place::Local(_) => {}
                    Place::Field(..) | Place::Index { .. } => {}
                }
                if let Place::Static(c, i) = pl {
                    let ty = p.classes[c.0 as usize].statics[*i].ty;
                    calls.extend(destructs(p, ty).into_iter().map(fnode));
                }
            },
        );
        (fs, calls)
    }

    /// `any` when `e` calls a function value, or gives one to a method
    /// such as `map` that calls it.
    pub fn any_value(&self, p: &Program, e: &Expr) -> Option<FnId> {
        calls_value(p, e, self.from_c).then_some(self.any)
    }

    fn all(&self, f: usize) -> impl Iterator<Item = Fact> + '_ {
        self.facts
            .iter()
            .enumerate()
            .filter(move |(k, _)| self.has[f][k / 64] >> (k % 64) & 1 == 1)
            .map(|(_, x)| *x)
    }

    fn does(&self, f: FnId, x: Fact) -> bool {
        self.index
            .get(&x)
            .is_some_and(|k| self.has[f.0 as usize][k / 64] >> (k % 64) & 1 == 1)
    }

    pub fn static_reads(&self, f: FnId) -> BTreeSet<StaticRef> {
        self.all(f.0 as usize)
            .filter_map(|x| match x {
                Fact::ReadsStatic(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    pub fn static_writes(&self, f: FnId) -> BTreeSet<StaticRef> {
        self.all(f.0 as usize)
            .filter_map(|x| match x {
                Fact::WritesStatic(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    pub fn reads_static(&self, f: FnId, s: StaticRef) -> bool {
        self.does(f, Fact::ReadsStatic(s))
    }

    pub fn writes_static(&self, f: FnId, s: StaticRef) -> bool {
        self.does(f, Fact::WritesStatic(s))
    }

    pub fn reads_field(&self, f: FnId, x: FieldRef) -> bool {
        self.does(f, Fact::ReadsField(x))
    }

    pub fn drops_field(&self, f: FnId, x: FieldRef) -> bool {
        self.does(f, Fact::DropsField(x))
    }

    pub fn keeps(&self, f: FnId) -> bool {
        self.does(f, Fact::Keeps)
    }
}

fn places(b: &Block, g: &mut dyn FnMut(&Place)) {
    walk_stmts(b, &mut |_| {}, &mut |pl, _| g(pl));
}

/// Whether `e` calls a function value itself. `map`, `filter`, `sort(by)`
/// and the like call the function they are given.
fn calls_value(p: &Program, e: &Expr, from_c: bool) -> bool {
    match &e.kind {
        ExprKind::Call(f, _) => from_c && p.c_imports.contains_key(&f.0),
        ExprKind::CallValue(..) => true,
        ExprKind::Coll(_, xs) | ExprKind::CollMut { args: xs, .. } => xs
            .iter()
            .any(|a| matches!(p.types.get(a.ty), Ty::Func(..))),
        _ => false,
    }
}

/// The functions an expression may call by itself. A call of a function
/// value is not here: it may be any function that is used as a value.
pub(crate) fn calls_of(p: &Program, x: &Expr) -> Vec<FnId> {
    match &x.kind {
        ExprKind::Call(f, _) | ExprKind::Spawn(f, _) => vec![*f],
        ExprKind::New(c, _) => vec![p.classes[c.0 as usize].ctor],
        ExprKind::Virtual { slot, class, .. } => {
            let decl = p.classes[class.0 as usize].slot_decl.get(*slot);
            p.classes
                .iter()
                .filter(|cl| cl.slot_decl.get(*slot) == decl)
                .filter_map(|cl| cl.vtable.get(*slot).copied().flatten())
                .collect()
        }
        ExprKind::IfaceCall { iface, method, .. } => p
            .classes
            .iter()
            .flat_map(|cl| &cl.itabs)
            .filter(|(i, _)| i == iface)
            .filter_map(|(_, fs)| fs.get(*method).copied())
            .collect(),
        ExprKind::Coll(CollOp::Sorted, xs) => xs.first().map_or(vec![], |a| compares(p, a.ty)),
        // A place does not keep its type, so any `compare` may run.
        ExprKind::CollMut {
            op: CollOp::Sort, ..
        } => p.records.iter().filter_map(|r| r.compare).collect(),
        _ => vec![],
    }
}

/// The `compare` of the elements of a collection.
fn compares(p: &Program, t: TyId) -> Vec<FnId> {
    match p.types.get(t) {
        Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => match p.types.get(*e) {
            Ty::Record(r) => p.records[r.0 as usize].compare.into_iter().collect(),
            _ => vec![],
        },
        _ => vec![],
    }
}

/// The `destruct` blocks that run when a value of type `t` is closed: its
/// own and those of the resources in its fields.
pub(crate) fn destructs(p: &Program, t: TyId) -> Vec<FnId> {
    let mut out = vec![];
    if !p.types.holds_resource(t) {
        return out;
    }
    let mut seen = BTreeSet::new();
    let mut todo: Vec<TyId> = vec![t];
    while let Some(t) = todo.pop() {
        for (_, c) in p.types.resource_members(t) {
            let cs: Vec<usize> = match c {
                Some(c) => vec![c.0 as usize],
                // A resource behind an interface may be any of them.
                None => (0..p.classes.len())
                    .filter(|&i| p.classes[i].resource)
                    .collect(),
            };
            for c in cs {
                if seen.insert(c) {
                    out.extend(p.classes[c].destruct);
                    todo.extend(p.classes[c].fields.iter().map(|f| f.ty));
                }
            }
        }
    }
    out
}
