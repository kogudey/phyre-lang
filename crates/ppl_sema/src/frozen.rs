//! Changes to what a `static readonly` property holds (section 13.2).
//!
//! A class object is shared by everything that refers to it, so such an
//! object can also be changed through a local variable, a parameter or a
//! method. This pass works out, for each function, which of its locals may
//! refer to objects that came from such a property or from a parameter,
//! which parameters' objects it may change, and where its result may come
//! from. Functions are gone through again until nothing changes.
//!
//! Only objects count. An array, map or record is a value: a variable
//! that takes one has its own, and may change which objects are in it.
//! What is stored in a field of another object, sent through a channel or
//! given to a function value is not followed.

use crate::effects::{calls_of, StaticRef};
use crate::hir::*;
use crate::loans::static_name;
use crate::setup::{call_args, readonly_root};
use crate::statics::{root, walk_stmts};
use crate::types::{Ty, TyId};
use ppl_syntax::diag::Diagnostic;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Where an object may come from.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Param(usize),
    Static(StaticRef),
}

type Sources = BTreeSet<Source>;

#[derive(Clone, Default, PartialEq)]
struct Summary {
    /// The parameters whose objects it may change, also through calls.
    changes: BTreeSet<usize>,
    result: Sources,
}

struct Frozen<'p> {
    p: &'p Program,
    sums: Vec<Summary>,
    /// Whether a value of the type may hold class objects.
    objects: HashMap<TyId, bool>,
}

pub(crate) fn check(p: &Program) -> Vec<Diagnostic> {
    let mut f = Frozen {
        p,
        sums: vec![Summary::default(); p.fns.len()],
        objects: HashMap::new(),
    };
    let mut statics = p.classes.iter().flat_map(|c| &c.statics);
    if !statics.any(|x| x.readonly && f.objects(x.ty)) {
        return vec![];
    }
    loop {
        let mut grew = false;
        for (i, x) in p.fns.iter().enumerate() {
            if x.no_body {
                continue;
            }
            let s = f.body(&x.body, &x.params, &mut |_, _, _| {});
            grew |= s != f.sums[i];
            f.sums[i] = s;
        }
        if !grew {
            break;
        }
    }
    let mut found: BTreeMap<(u32, u32, u32), Diagnostic> = BTreeMap::new();
    let names = p.fns.iter().map(|f| f.name.as_str()).chain([""]);
    let bodies = p.fns.iter().map(|f| (&f.body, &f.params[..]));
    for (name, (body, params)) in names.zip(bodies.chain([(&p.main, &[][..])])) {
        let mut report = |e: &Expr, s: StaticRef, by: Option<FnId>| {
            // The setup of a class may still change what it makes.
            if name == format!("{}.static", p.classes[s.0 .0 as usize].name) {
                return;
            }
            let n = static_name(p, s);
            let msg = match by {
                Some(f) => format!(
                    "`{}` is `static readonly`, and `{}` may change what it holds (section 13.2)",
                    n, p.fns[f.0 as usize].name
                ),
                None if readonly_root(p, e).is_some() => format!("`{}` is `static readonly`, so what it holds cannot be changed after it is set up (section 13.2)", n),
                None => format!("this object may come from `{}`, which is `static readonly`, so it cannot be changed (section 13.2)", n),
            };
            let span = e.span;
            found
                .entry((span.file.0, span.lo, span.hi))
                .or_insert_with(|| Diagnostic::error(span, msg));
        };
        f.body(body, params, &mut report);
    }
    found.into_values().collect()
}

impl<'p> Frozen<'p> {
    fn objects(&mut self, t: TyId) -> bool {
        if let Some(&r) = self.objects.get(&t) {
            return r;
        }
        // A record cannot hold itself except in a collection, whose other
        // parts then decide.
        self.objects.insert(t, false);
        let p = self.p;
        let r = match p.types.get(t) {
            Ty::Class(_) | Ty::Iface(_) => true,
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => self.objects(*e),
            Ty::Map(_, v) => self.objects(*v),
            Ty::Union(ms) => ms.iter().any(|&m| self.objects(m)),
            Ty::Record(r) => p.records[r.0 as usize]
                .fields
                .iter()
                .any(|f| self.objects(f.ty)),
            _ => false,
        };
        self.objects.insert(t, r);
        r
    }

    /// Goes through a body and gives its summary; `report` gets each change
    /// of what a `static readonly` property holds, with the function that
    /// makes it when that is a call.
    fn body(
        &mut self,
        b: &Body,
        params: &[Param],
        report: &mut dyn FnMut(&Expr, StaticRef, Option<FnId>),
    ) -> Summary {
        let mut locals: Vec<Sources> = vec![Sources::new(); b.locals.len()];
        for (j, x) in params.iter().enumerate() {
            if self.objects(x.ty) {
                locals[x.local.0 as usize].insert(Source::Param(j));
            }
        }
        // What each local may be given, whatever the order of the
        // statements, and what may be changed: an object, or an argument
        // of a call that changes it.
        let mut gets: Vec<(LocalId, &Expr)> = vec![];
        let mut returns: Vec<&Expr> = vec![];
        each_stmt(&b.block, &mut |s| match &s.kind {
            StmtKind::Let {
                local,
                init: Some(e),
            }
            | StmtKind::ForColl {
                var: local,
                coll: e,
                ..
            } => gets.push((*local, e)),
            StmtKind::Assign { place, value } => {
                if let Place::Local(l) = root(place) {
                    gets.push((*l, value));
                }
            }
            StmtKind::Check(c) => gets.extend(c.init.iter().map(|e| (c.local, e))),
            StmtKind::Return(Some(e)) => returns.push(e),
            _ => {}
        });
        let mut changes: Vec<(&Expr, Option<FnId>)> = vec![];
        let mut writes: Vec<(&Expr, Option<FnId>)> = vec![];
        let p = self.p;
        let sums = &self.sums;
        walk_stmts(
            &b.block,
            &mut |e| match &e.kind {
                ExprKind::Check(c) => gets.extend(c.init.iter().map(|e| (c.local, e))),
                ExprKind::CollMut { place, args, .. } => {
                    if let Place::Local(l) = root(place) {
                        gets.extend(args.iter().map(|a| (*l, a)));
                    }
                }
                ExprKind::Closure { f, captures } => {
                    for (k, a) in captures.iter().enumerate() {
                        if sums[f.0 as usize].changes.contains(&k) {
                            changes.push((a, None));
                        }
                    }
                }
                _ => {
                    let Some((args, first)) = call_args(e) else {
                        return;
                    };
                    for f in calls_of(p, e) {
                        for (k, a) in args.iter().enumerate() {
                            if sums[f.0 as usize].changes.contains(&(k + first)) {
                                changes.push((a, Some(f)));
                            }
                        }
                    }
                }
            },
            &mut |pl, _| {
                if let Place::ObjField { obj, .. } = root(pl) {
                    writes.push((&**obj, None));
                }
            },
        );
        loop {
            let mut grew = false;
            for (l, e) in &gets {
                let l = l.0 as usize;
                let n = locals[l].len();
                let s = self.value(e, &locals);
                locals[l].extend(s);
                grew |= locals[l].len() > n;
            }
            if !grew {
                break;
            }
        }
        let mut out = Summary::default();
        for e in returns {
            out.result.extend(self.value(e, &locals));
        }
        for (e, by) in writes.into_iter().chain(changes) {
            for s in self.value(e, &locals) {
                match s {
                    Source::Param(j) => {
                        out.changes.insert(j);
                    }
                    Source::Static(s) => report(e, s, by),
                }
            }
        }
        out
    }

    /// Where the objects in the value of `e` may come from.
    fn value(&mut self, e: &Expr, locals: &[Sources]) -> Sources {
        let mut out = Sources::new();
        if !self.objects(e.ty) {
            return out;
        }
        let mut from: Vec<&Expr> = vec![];
        match &e.kind {
            ExprKind::Local(l) => out.extend(&locals[l.0 as usize]),
            ExprKind::Static(c, i) => {
                if self.p.classes[c.0 as usize].statics[*i].readonly {
                    out.insert(Source::Static((*c, *i)));
                }
            }
            ExprKind::ObjField(x, ..)
            | ExprKind::Field(x, _)
            | ExprKind::Index { object: x, .. }
            | ExprKind::Coerce(x)
            | ExprKind::Narrow(x)
            | ExprKind::Try(x)
            | ExprKind::Move(x)
            | ExprKind::Fill(x) => from.push(x),
            ExprKind::Ternary(_, a, b) | ExprKind::Coalesce(a, b) => from.extend([&**a, &**b]),
            ExprKind::Array(xs) | ExprKind::Set(xs) | ExprKind::Record(_, xs) => from.extend(xs),
            ExprKind::Map(kvs) => from.extend(kvs.iter().map(|(_, v)| v)),
            ExprKind::With(x, fs) => {
                from.push(x);
                from.extend(fs.iter().map(|(_, v)| v));
            }
            // These give what a function value gives.
            ExprKind::Coll(CollOp::MapFn | CollOp::Reduce, _) => {}
            ExprKind::Coll(_, xs) => from.extend(xs),
            // `pop` and `remove` give an element.
            ExprKind::CollMut { place, .. } => match root(place) {
                Place::Local(l) => out.extend(&locals[l.0 as usize]),
                Place::ObjField { obj, .. } => from.push(obj),
                _ => {}
            },
            ExprKind::Match(m) => from.extend(m.arms.iter().filter_map(|a| arm_value(&a.body))),
            ExprKind::Check(c) => from.extend(c.arms.iter().filter_map(|a| arm_value(&a.body))),
            ExprKind::Call(_, args)
            | ExprKind::Virtual { args, .. }
            | ExprKind::IfaceCall { args, .. } => {
                // Each argument once, however many functions give it back:
                // a chain of calls is gone through link by link.
                let mut results = Sources::new();
                for f in calls_of(self.p, e) {
                    results.extend(&self.sums[f.0 as usize].result);
                }
                for s in results {
                    match s {
                        Source::Param(j) => from.extend(args.get(j)),
                        s => {
                            out.insert(s);
                        }
                    }
                }
            }
            _ => {}
        }
        for x in from {
            out.extend(self.value(x, locals));
        }
        out
    }
}

fn arm_value(a: &ArmBody) -> Option<&Expr> {
    match a {
        ArmBody::Expr(e) => Some(e),
        ArmBody::Block(_) => None,
    }
}

/// Calls `h` on every statement of a block, also those in blocks inside
/// its expressions.
fn each_stmt<'a>(b: &'a Block, h: &mut dyn FnMut(&'a Stmt)) {
    nested(b, h);
    let mut inner: Vec<&'a Block> = vec![];
    walk_stmts(
        b,
        &mut |e| match &e.kind {
            ExprKind::Match(m) => inner.extend(m.arms.iter().filter_map(|a| arm_block(&a.body))),
            ExprKind::Check(c) => inner.extend(c.arms.iter().filter_map(|a| arm_block(&a.body))),
            ExprKind::LockTry { body, .. } => inner.push(body),
            _ => {}
        },
        &mut |_, _| {},
    );
    inner.into_iter().for_each(|b| nested(b, h));
}

fn arm_block(a: &ArmBody) -> Option<&Block> {
    match a {
        ArmBody::Block(b) => Some(b),
        ArmBody::Expr(_) => None,
    }
}

/// Calls `h` on the statements of a block and of the blocks of those.
fn nested<'a>(b: &'a Block, h: &mut dyn FnMut(&'a Stmt)) {
    for s in &b.stmts {
        h(s);
        match &s.kind {
            StmtKind::Block(b)
            | StmtKind::ForRange { body: b, .. }
            | StmtKind::ForString { body: b, .. }
            | StmtKind::ForColl { body: b, .. }
            | StmtKind::Lock { body: b, .. } => nested(b, h),
            StmtKind::If {
                then, otherwise, ..
            } => {
                nested(then, h);
                otherwise.iter().for_each(|b| nested(b, h));
            }
            StmtKind::Loop { body, step, .. } => {
                nested(body, h);
                step.iter().for_each(|b| nested(b, h));
            }
            StmtKind::Match(m) => m
                .arms
                .iter()
                .filter_map(|a| arm_block(&a.body))
                .for_each(|b| nested(b, h)),
            StmtKind::Check(c) => c
                .arms
                .iter()
                .filter_map(|a| arm_block(&a.body))
                .for_each(|b| nested(b, h)),
            StmtKind::Select(arms) => arms.iter().for_each(|a| nested(&a.body, h)),
            StmtKind::Let { .. }
            | StmtKind::Assign { .. }
            | StmtKind::AssignOp { .. }
            | StmtKind::Expr(_)
            | StmtKind::Break(_)
            | StmtKind::Continue(_)
            | StmtKind::Return(_)
            | StmtKind::Close(_)
            | StmtKind::Echo(_) => {}
        }
    }
}
