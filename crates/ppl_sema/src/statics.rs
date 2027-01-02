//! The order static properties are set up in (section 13.2).
//!
//! Each class with static properties has one setup function, which runs
//! its initializers and `static` blocks in source order. A setup runs after
//! every other setup that writes a static it reads, directly or through
//! the functions it calls. Calls through a virtual table or an interface
//! count every method that may run, and a function value counts every
//! function the program turns into a value. Setups that do not depend on
//! each other keep the order of their classes in the source. A cycle is
//! an error that lists it.

use crate::effects::{Effects, StaticRef};
use crate::hir::*;
use crate::types::ClassId;
use ppl_syntax::diag::Diagnostic;
use std::collections::BTreeSet;

/// Puts `p.static_inits` in dependency order; returns the cycle errors.
pub(crate) fn order(p: &mut Program, eff: &Effects) -> Vec<Diagnostic> {
    // The setups, in source order, and which class each belongs to.
    let inits: Vec<FnId> = p.static_inits.clone();
    let owner: Vec<Option<ClassId>> = inits
        .iter()
        .map(|f| {
            let name = &p.fns[f.0 as usize].name;
            p.classes
                .iter()
                .position(|c| format!("{}.static", c.name) == *name)
                .map(|i| ClassId(i as u32))
        })
        .collect();
    let k = inits.len();
    let reads: Vec<BTreeSet<StaticRef>> = inits.iter().map(|f| eff.static_reads(*f)).collect();
    let writes: Vec<BTreeSet<StaticRef>> = inits.iter().map(|f| eff.static_writes(*f)).collect();
    // deps[a] holds b when setup a reads a static that setup b writes.
    let mut deps: Vec<Vec<(usize, StaticRef)>> = vec![vec![]; k];
    for a in 0..k {
        for b in 0..k {
            if a == b {
                continue;
            }
            // A setup writes its own class's statics even when the
            // initializer is a constant.
            let own: BTreeSet<StaticRef> = match owner[b] {
                Some(c) => (0..p.classes[c.0 as usize].statics.len())
                    .map(|i| (c, i))
                    .collect(),
                None => BTreeSet::new(),
            };
            if let Some(s) = reads[a]
                .iter()
                .find(|s| writes[b].contains(s) || own.contains(s))
            {
                deps[a].push((b, *s));
            }
        }
    }

    // Depth-first, visiting setups in source order.
    let mut state = vec![0u8; k];
    let mut out = vec![];
    let mut diags = vec![];
    let mut stack: Vec<usize> = vec![];
    for a in 0..k {
        visit(
            a, &deps, &mut state, &mut out, &mut stack, &mut diags, p, &inits,
        );
    }
    p.static_inits = out.into_iter().map(|i| inits[i]).collect();
    diags
}

#[allow(clippy::too_many_arguments)]
fn visit(
    a: usize,
    deps: &[Vec<(usize, StaticRef)>],
    state: &mut [u8],
    out: &mut Vec<usize>,
    stack: &mut Vec<usize>,
    diags: &mut Vec<Diagnostic>,
    p: &Program,
    inits: &[FnId],
) {
    match state[a] {
        2 => return,
        1 => {
            // A cycle: the part of the stack from `a` on.
            let at = stack.iter().position(|&x| x == a).unwrap_or(0);
            let cycle: Vec<usize> = stack[at..].to_vec();
            let mut steps = vec![];
            for (j, &x) in cycle.iter().enumerate() {
                let next = cycle[(j + 1) % cycle.len()];
                if let Some((_, (c, i))) = deps[x].iter().find(|(b, _)| *b == next) {
                    let reader = class_of(p, inits[x]);
                    let cls = &p.classes[c.0 as usize];
                    steps.push(format!(
                        "`{}` reads `{}.{}`",
                        reader, cls.name, cls.statics[*i].name
                    ));
                }
            }
            let name = class_of(p, inits[a]);
            let span = p
                .classes
                .iter()
                .find(|c| c.name == name)
                .and_then(|c| c.statics.first().map(|s| s.span))
                .unwrap_or(p.fns[inits[a].0 as usize].span);
            diags.push(Diagnostic::error(
                span,
                format!(
                    "the static properties depend on each other in a cycle, so none can be set up first: {} (section 13.2)",
                    steps.join(", ")
                ),
            ));
            return;
        }
        _ => {}
    }
    state[a] = 1;
    stack.push(a);
    for &(b, _) in &deps[a] {
        visit(b, deps, state, out, stack, diags, p, inits);
    }
    stack.pop();
    state[a] = 2;
    out.push(a);
}

fn class_of(p: &Program, f: FnId) -> String {
    p.fns[f.0 as usize]
        .name
        .trim_end_matches(".static")
        .to_string()
}

pub(crate) fn root(p: &Place) -> &Place {
    match p {
        Place::Field(inner, _) => root(inner),
        Place::Index { base, .. } => root(base),
        other => other,
    }
}

// ------------------------------------------------------------------ walks

fn walk_stmt<'a>(s: &'a Stmt, f: &mut dyn FnMut(&'a Expr), g: &mut dyn FnMut(&'a Place, bool)) {
    match &s.kind {
        StmtKind::Let { init, .. } => {
            if let Some(e) = init {
                walk_expr(e, f, g);
            }
        }
        StmtKind::Assign { place, value } | StmtKind::AssignOp { place, value, .. } => {
            g(place, matches!(s.kind, StmtKind::Assign { .. }));
            walk_place(place, f, g);
            walk_expr(value, f, g);
        }
        StmtKind::Expr(e) => walk_expr(e, f, g),
        StmtKind::Block(b) => walk_stmts(b, f, g),
        StmtKind::If {
            cond,
            then,
            otherwise,
        } => {
            walk_expr(cond, f, g);
            walk_stmts(then, f, g);
            if let Some(o) = otherwise {
                walk_stmts(o, f, g);
            }
        }
        StmtKind::Loop {
            cond, body, step, ..
        } => {
            if let Some(c) = cond {
                walk_expr(c, f, g);
            }
            walk_stmts(body, f, g);
            if let Some(st) = step {
                walk_stmts(st, f, g);
            }
        }
        StmtKind::ForRange {
            start, end, body, ..
        } => {
            walk_expr(start, f, g);
            walk_expr(end, f, g);
            walk_stmts(body, f, g);
        }
        StmtKind::ForString { string, body, .. } => {
            walk_expr(string, f, g);
            walk_stmts(body, f, g);
        }
        StmtKind::ForColl { coll, body, .. } => {
            walk_expr(coll, f, g);
            walk_stmts(body, f, g);
        }
        StmtKind::Return(Some(e)) => walk_expr(e, f, g),
        StmtKind::Echo(es) => es.iter().for_each(|e| walk_expr(e, f, g)),
        StmtKind::Match(m) => walk_match(m, f, g),
        StmtKind::Check(c) => walk_check(c, f, g),
        StmtKind::Lock { body, .. } => walk_stmts(body, f, g),
        StmtKind::Select(arms) => {
            for a in arms {
                match &a.kind {
                    SelectKind::Receive { guard, chan, .. } => {
                        if let Some(x) = guard {
                            walk_expr(x, f, g);
                        }
                        walk_expr(chan, f, g);
                    }
                    SelectKind::Send { guard, chan, value } => {
                        if let Some(x) = guard {
                            walk_expr(x, f, g);
                        }
                        walk_expr(chan, f, g);
                        walk_expr(value, f, g);
                    }
                    SelectKind::Timeout(x) => walk_expr(x, f, g),
                    SelectKind::Default => {}
                }
                walk_stmts(&a.body, f, g);
            }
        }
        StmtKind::Return(None)
        | StmtKind::Break(_)
        | StmtKind::Continue(_)
        | StmtKind::Close(_) => {}
    }
}

/// Calls `f` on every expression in a block and `g` on every place it
/// writes, with whether the place gets a whole new value (`=`).
pub(crate) fn walk_stmts<'a>(
    b: &'a Block,
    f: &mut dyn FnMut(&'a Expr),
    g: &mut dyn FnMut(&'a Place, bool),
) {
    for s in &b.stmts {
        walk_stmt(s, f, g);
    }
}

fn walk_match<'a>(m: &'a Match, f: &mut dyn FnMut(&'a Expr), g: &mut dyn FnMut(&'a Place, bool)) {
    walk_expr(&m.subject, f, g);
    for a in &m.arms {
        a.values.iter().for_each(|v| walk_expr(v, f, g));
        walk_arm(&a.body, f, g);
    }
}

fn walk_check<'a>(c: &'a Check, f: &mut dyn FnMut(&'a Expr), g: &mut dyn FnMut(&'a Place, bool)) {
    if let Some(i) = &c.init {
        walk_expr(i, f, g);
    }
    for a in &c.arms {
        walk_arm(&a.body, f, g);
    }
}

fn walk_arm<'a>(a: &'a ArmBody, f: &mut dyn FnMut(&'a Expr), g: &mut dyn FnMut(&'a Place, bool)) {
    match a {
        ArmBody::Expr(e) => walk_expr(e, f, g),
        ArmBody::Block(b) => walk_stmts(b, f, g),
    }
}

fn walk_place<'a>(p: &'a Place, f: &mut dyn FnMut(&'a Expr), g: &mut dyn FnMut(&'a Place, bool)) {
    match p {
        Place::Local(_) | Place::Static(..) | Place::Deref(_) => {}
        Place::Field(inner, _) => walk_place(inner, f, g),
        Place::Index { base, index, .. } => {
            walk_place(base, f, g);
            walk_expr(index, f, g);
        }
        Place::ObjField { obj, .. } => walk_expr(obj, f, g),
    }
}

/// Calls `f` on `e` and every expression inside it.
fn walk_expr<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr), g: &mut dyn FnMut(&'a Place, bool)) {
    f(e);
    match &e.kind {
        ExprKind::Interp(parts) => {
            for p in parts {
                if let InterpPart::Value(v) = p {
                    walk_expr(v, f, g);
                }
            }
        }
        ExprKind::Unary(_, x)
        | ExprKind::Is(x, _)
        | ExprKind::Field(x, _)
        | ExprKind::Try(x)
        | ExprKind::Fill(x)
        | ExprKind::Move(x)
        | ExprKind::Coerce(x)
        | ExprKind::Narrow(x)
        | ExprKind::ObjField(x, ..) => walk_expr(x, f, g),
        ExprKind::Binary { lhs, rhs, .. }
        | ExprKind::Concat(lhs, rhs)
        | ExprKind::Coalesce(lhs, rhs) => {
            walk_expr(lhs, f, g);
            walk_expr(rhs, f, g);
        }
        ExprKind::Ternary(a, b, c) => {
            walk_expr(a, f, g);
            walk_expr(b, f, g);
            walk_expr(c, f, g);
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
        | ExprKind::Sync(_, xs) => xs.iter().for_each(|x| walk_expr(x, f, g)),
        ExprKind::LockTry { timeout, body, .. } => {
            if let Some(t) = timeout {
                walk_expr(t, f, g);
            }
            walk_stmts(body, f, g);
        }
        ExprKind::CallValue(c, xs) => {
            walk_expr(c, f, g);
            xs.iter().for_each(|x| walk_expr(x, f, g));
        }
        ExprKind::Map(pairs) => pairs.iter().for_each(|(k, v)| {
            walk_expr(k, f, g);
            walk_expr(v, f, g);
        }),
        ExprKind::Index { object, index, .. } => {
            walk_expr(object, f, g);
            walk_expr(index, f, g);
        }
        ExprKind::CollMut { place, args, .. } => {
            g(place, false);
            walk_place(place, f, g);
            args.iter().for_each(|x| walk_expr(x, f, g));
        }
        ExprKind::IncDec { place, .. } | ExprKind::PlaceAddr(place) => {
            g(place, false);
            walk_place(place, f, g);
        }
        ExprKind::With(x, changes) => {
            walk_expr(x, f, g);
            changes.iter().for_each(|(_, v)| walk_expr(v, f, g));
        }
        ExprKind::Match(m) => walk_match(m, f, g),
        ExprKind::Check(c) => walk_check(c, f, g),
        _ => {}
    }
}

// ------------------------------------------------------------------ kept locals

/// Locals whose value never leaves them: every read of one is the
/// collection of a method that reads it, the array of an index or the
/// collection of a `foreach`; it is otherwise only replaced or changed in
/// place. An array made by `filter` or `slice` and kept in such a local may
/// share its source's items while the local lives.
pub fn kept_locals(b: &Block) -> std::collections::HashSet<LocalId> {
    use std::collections::HashMap;
    let mut all: HashMap<LocalId, usize> = HashMap::new();
    let mut ok: HashMap<LocalId, usize> = HashMap::new();
    let local = |e: &Expr| match e.kind {
        ExprKind::Local(l) => Some(l),
        _ => None,
    };
    walk_stmts(
        b,
        &mut |e: &Expr| match &e.kind {
            ExprKind::Local(l) => *all.entry(*l).or_default() += 1,
            ExprKind::Coll(_, xs) => {
                if let Some(l) = xs.first().and_then(local) {
                    *ok.entry(l).or_default() += 1;
                }
            }
            ExprKind::Index { object, .. } => {
                if let Some(l) = local(object) {
                    *ok.entry(l).or_default() += 1;
                }
            }
            _ => {}
        },
        &mut |_, _| {},
    );
    foreach_reads(b, &mut ok);
    all.into_iter()
        .filter(|(l, n)| ok.get(l) == Some(n))
        .map(|(l, _)| l)
        .collect()
}

/// Counts the `foreach` statements that walk a local directly. Those
/// inside an expression's block are left out, which only keeps more
/// locals from counting as kept.
fn foreach_reads(b: &Block, ok: &mut std::collections::HashMap<LocalId, usize>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::ForColl { coll, body, .. } => {
                if let ExprKind::Local(l) = coll.kind {
                    *ok.entry(l).or_default() += 1;
                }
                foreach_reads(body, ok);
            }
            StmtKind::Block(x) | StmtKind::Lock { body: x, .. } => foreach_reads(x, ok),
            StmtKind::If {
                then, otherwise, ..
            } => {
                foreach_reads(then, ok);
                if let Some(o) = otherwise {
                    foreach_reads(o, ok);
                }
            }
            StmtKind::Loop { body, step, .. } => {
                foreach_reads(body, ok);
                if let Some(st) = step {
                    foreach_reads(st, ok);
                }
            }
            StmtKind::ForRange { body, .. } | StmtKind::ForString { body, .. } => {
                foreach_reads(body, ok)
            }
            StmtKind::Match(m) => {
                for a in &m.arms {
                    if let ArmBody::Block(x) = &a.body {
                        foreach_reads(x, ok);
                    }
                }
            }
            StmtKind::Check(c) => {
                for a in &c.arms {
                    if let ArmBody::Block(x) = &a.body {
                        foreach_reads(x, ok);
                    }
                }
            }
            StmtKind::Select(arms) => arms.iter().for_each(|a| foreach_reads(&a.body, ok)),
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ parameter use

/// What the C back end needs to lend arguments to a function instead of
/// handing them over.
pub struct ParamUse {
    /// For each function, the locals its body writes: assigned, changed in
    /// place, passed to an `out` parameter, or moved.
    pub written: Vec<std::collections::HashSet<LocalId>>,
    /// For each function lifted from a closure, how many of its first
    /// parameters take the captured values.
    pub captures: std::collections::HashMap<FnId, usize>,
}

pub fn param_use(p: &Program) -> ParamUse {
    let mut captures = std::collections::HashMap::new();
    let mut written = Vec::with_capacity(p.fns.len());
    let scan = |b: &Block, caps: &mut std::collections::HashMap<FnId, usize>| {
        let mut w = std::collections::HashSet::new();
        let mut places = vec![];
        walk_stmts(
            b,
            &mut |e: &Expr| match &e.kind {
                ExprKind::Closure { f, captures } => {
                    caps.insert(*f, captures.len());
                }
                ExprKind::Move(x) => {
                    if let ExprKind::Local(l) = x.kind {
                        w.insert(l);
                    }
                }
                ExprKind::Builtin(Builtin::CAddr, xs) => {
                    for x in xs {
                        if let ExprKind::Local(l) = x.kind {
                            w.insert(l);
                        }
                    }
                }
                _ => {}
            },
            &mut |pl: &Place, _| places.push(pl.clone()),
        );
        for pl in &places {
            match root(pl) {
                Place::Local(l) | Place::Deref(l) => {
                    w.insert(*l);
                }
                _ => {}
            }
        }
        w
    };
    for f in &p.fns {
        written.push(scan(&f.body.block, &mut captures));
    }
    scan(&p.main.block, &mut captures);
    ParamUse { written, captures }
}
