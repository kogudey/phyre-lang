//! Objects that refer to a resource, and threads (section 9.2).
//!
//! An object may refer to a resource that it does not own. Two threads
//! could then use one resource at the same time, each through its own way
//! to it, and no pass could see that both ways lead to the same resource.
//! So a resource that some class refers to, and everything that can lead
//! to one, stays in the thread that made it.

use crate::effects::Effects;
use crate::hir::*;
use crate::statics::walk_stmts;
use crate::types::{ClassId, Ty, TyId};
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::span::Span;
use std::collections::{BTreeSet, HashMap};

struct Pass<'p> {
    p: &'p Program,
    /// What the closures of the program captured: a function value may
    /// hold any of it.
    captured: Vec<TyId>,
    /// The classes that refer to a resource, and the resources referred to.
    bound: BTreeSet<ClassId>,
    known: HashMap<TyId, Option<ClassId>>,
}

/// The classes that implement `i`.
fn implementers(p: &Program, i: crate::types::IfaceId) -> impl Iterator<Item = ClassId> + '_ {
    p.classes
        .iter()
        .enumerate()
        .filter(move |(_, c)| c.itabs.iter().any(|(x, _)| *x == i))
        .map(|(k, _)| ClassId(k as u32))
}

impl Pass<'_> {
    /// A class in `bound` that a value of type `t` may reach.
    fn reaches(&mut self, t: TyId) -> Option<ClassId> {
        if let Some(r) = self.known.get(&t) {
            return *r;
        }
        let p = self.p;
        let mut seen = BTreeSet::new();
        let mut classes = BTreeSet::new();
        let mut types = vec![t];
        let mut found = None;
        while let Some(t) = types.pop() {
            if found.is_some() {
                break;
            }
            if !seen.insert(t) {
                continue;
            }
            let mut todo: Vec<ClassId> = vec![];
            match p.types.get(t) {
                Ty::Class(c) => todo.push(*c),
                Ty::Iface(i) => todo.extend(implementers(p, *i)),
                Ty::Func(..) => types.extend(self.captured.iter().copied()),
                Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) | Ty::Handle(_, e) => types.push(*e),
                Ty::Map(k, v) => types.extend([*k, *v]),
                Ty::Union(ms) => types.extend(ms.iter().copied()),
                Ty::Record(r) => types.extend(p.records[r.0 as usize].fields.iter().map(|f| f.ty)),
                _ => {}
            }
            while let Some(c) = todo.pop() {
                if !classes.insert(c) {
                    continue;
                }
                if self.bound.contains(&c) {
                    found = Some(c);
                    break;
                }
                let cl = &p.classes[c.0 as usize];
                types.extend(cl.fields.iter().map(|f| f.ty));
                todo.extend(cl.parent);
                for (k, x) in p.classes.iter().enumerate() {
                    if x.parent == Some(c) {
                        todo.push(ClassId(k as u32));
                    }
                }
            }
        }
        self.known.insert(t, found);
        found
    }
}

pub(crate) fn check(p: &Program, eff: &Effects) -> Vec<Diagnostic> {
    let mut bound = BTreeSet::new();
    for (k, c) in p.classes.iter().enumerate() {
        for f in c.fields.iter().filter(|f| f.lent) {
            bound.insert(ClassId(k as u32));
            match p.types.get(f.ty) {
                Ty::Class(r) => {
                    bound.insert(*r);
                }
                Ty::Iface(i) => bound.extend(implementers(p, *i)),
                _ => {}
            }
        }
    }
    let mut out = vec![];
    if bound.is_empty() {
        return out;
    }
    let mut captured = vec![];
    let mut spawns: Vec<(FnId, Vec<(TyId, Span)>, Span)> = vec![];
    for b in p.fns.iter().map(|f| &f.body).chain([&p.main]) {
        walk_stmts(
            &b.block,
            &mut |e| match &e.kind {
                ExprKind::Closure { captures, .. } => captured.extend(captures.iter().map(|c| c.ty)),
                ExprKind::Spawn(f, args) => spawns.push((
                    *f,
                    args.iter().map(|a| (a.ty, a.span)).collect(),
                    e.span,
                )),
                _ => {}
            },
            &mut |_, _| {},
        );
    }
    let mut pass = Pass {
        p,
        captured,
        bound,
        known: HashMap::new(),
    };
    let mut seen = BTreeSet::new();
    for (f, args, span) in spawns {
        let statics = eff.static_reads(f);
        let given = args.into_iter().chain(
            statics
                .iter()
                .map(|(c, i)| (p.classes[c.0 as usize].statics[*i].ty, span)),
        );
        for (t, at) in given {
            let Some(c) = pass.reaches(t) else { continue };
            if !seen.insert((at.file.0, at.lo, at.hi)) {
                continue;
            }
            let c = &p.classes[c.0 as usize];
            let why = if c.resource {
                format!("an object may refer to a `{}`", c.name)
            } else {
                format!("a `{}` refers to a resource", c.name)
            };
            out.push(Diagnostic::error(
                at,
                format!("this thread is given a `{}`, and {}, which stays in the thread that made it; make it inside the thread (section 9.2)", p.types.show(t), why),
            ));
        }
    }
    out
}
