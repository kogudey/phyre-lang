//! Who owns each resource (section 9.6).
//!
//! This pass reads the checked program. A resource has one owner: a local,
//! a `move` parameter, a resource's field or a static property. Handing it
//! to another owner needs `move`, after which the old variable is empty.
//! Passing it to an ordinary parameter, calling its methods or reading its
//! fields lends it. The pass follows each function's paths and reports a
//! use of a variable whose resource was moved away or closed on some path
//! to that use, including an earlier pass of the same loop.
//!
//! It also checks `@holds` (section 9.6): a value returned by a function
//! marked `@holds(x, names…)` holds the argument for `x` until the value is
//! closed, moved into a call that closes it, or its scope ends. Until
//! then, using what it holds is an error.
//!
//! What a call is lent must stay where it is until the call returns. While
//! the later arguments and the call itself run, the variable it is in is
//! not moved or closed, and no field or static on the way to it gets a new
//! resource, also not by a function called from there (see `effects`).

use crate::effects::{calls_of, destructs, Effects, FieldRef};
use crate::hir::*;
use crate::loans::{lent_by, lent_by_place, static_name, Lent, Root};
use crate::types::{ClassId, Handle, Ty, TyId, Types};
use ppl_syntax::ast::BinaryOp;
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::span::{SourceMap, Span};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Moved,
    Closed,
}

#[derive(Clone, Copy)]
struct Gone {
    how: How,
    at: Span,
    /// Gone on some paths to here, not all.
    maybe: bool,
}

/// What a value holds: the resource at `root` and then `path` (a chain of
/// resource fields), as a whole or only the methods in `blocked`.
#[derive(Clone, PartialEq)]
struct Hold {
    root: LocalId,
    path: Vec<(ClassId, usize)>,
    /// The methods named in `@holds`; empty when the whole value is held.
    names: Vec<FnId>,
    /// The methods that cannot be called while the hold lasts: the named
    /// ones and every method that reaches them.
    blocked: BTreeSet<FnId>,
    /// The function whose result holds it, and where it was called.
    by: FnId,
    at: Span,
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Any use of the value itself: passing it, moving or closing it.
    Plain,
    /// Reading or writing one of its fields, or anything inside it.
    Field,
    /// Calling one of its methods.
    Method(FnId),
}

#[derive(Clone)]
struct State {
    gone: BTreeMap<LocalId, Gone>,
    /// The values each local holds (section 9.6).
    holds: BTreeMap<LocalId, Vec<Hold>>,
    reachable: bool,
}

impl State {
    fn dead() -> State {
        State {
            gone: BTreeMap::new(),
            holds: BTreeMap::new(),
            reachable: false,
        }
    }
}

/// Where paths meet: a local gone on one path and not the other may be gone.
fn join(a: State, b: State) -> State {
    if !a.reachable {
        return b;
    }
    if !b.reachable {
        return a;
    }
    let mut gone = BTreeMap::new();
    // A hold on either path may still be there.
    let mut holds = a.holds.clone();
    for (k, hs) in &b.holds {
        let v = holds.entry(*k).or_default();
        for h in hs {
            if !v.contains(h) {
                v.push(h.clone());
            }
        }
    }
    let keys: BTreeSet<LocalId> = a.gone.keys().chain(b.gone.keys()).copied().collect();
    for k in keys {
        let g = match (a.gone.get(&k), b.gone.get(&k)) {
            (Some(x), Some(y)) => Gone {
                maybe: x.maybe || y.maybe,
                ..*x
            },
            (Some(x), None) | (None, Some(x)) => Gone { maybe: true, ..*x },
            (None, None) => continue,
        };
        gone.insert(k, g);
    }
    State {
        gone,
        holds,
        reachable: true,
    }
}

struct Loop {
    breaks: State,
    continues: State,
}

struct Pass<'p> {
    p: &'p Program,
    src: &'p SourceMap,
    diags: Vec<Diagnostic>,
    locals: &'p [Local],
    /// Parameters lent to this function: `this` and those without `move`.
    lent: BTreeSet<LocalId>,
    loops: Vec<Loop>,
    /// Spans already reported, so a loop's second walk adds nothing new.
    seen: BTreeSet<(u32, u32, u32)>,
    /// The first walk only gathers facts for the second and reports nothing.
    quiet: bool,
    /// The function being walked; `None` for the start file.
    fid: Option<FnId>,
    params: &'p [Param],
    /// The locals declared in each enclosing block.
    scopes: Vec<Vec<LocalId>>,
    /// `move` parameters a function moves on or returns: `(function,
    /// parameter)`. Moving a value that holds something into any other
    /// `move` parameter ends the hold, since the callee closes it.
    escapes: BTreeSet<(u32, usize)>,
    /// The methods each resource method calls on `this`, and those that
    /// pass `this` on, so what they reach cannot be followed.
    calls: HashMap<FnId, BTreeSet<FnId>>,
    opaque: BTreeSet<FnId>,
    /// Set while the arguments of `spawn` are walked.
    spawning: bool,
    /// After the first walk: the methods each method may reach, itself
    /// included; `None` when that cannot be followed.
    reach: HashMap<FnId, Option<BTreeSet<FnId>>>,
    class_methods: HashMap<ClassId, Vec<FnId>>,
    eff: &'p Effects,
    /// What the calls and assignments being made now are lent.
    active: Vec<Lent>,
}

/// Checks the ownership rules for every function, the start file and
/// the types the program declares; returns the errors found.
pub(crate) fn check(p: &Program, eff: &Effects, src: &SourceMap) -> Vec<Diagnostic> {
    let mut class_methods: HashMap<ClassId, Vec<FnId>> = HashMap::new();
    let mut ms: Vec<(&u32, &ClassId)> = p.methods_of.iter().collect();
    ms.sort();
    for (f, c) in ms {
        class_methods.entry(*c).or_default().push(FnId(*f));
    }
    let mut pass = Pass {
        p,
        src,
        diags: vec![],
        locals: &[],
        lent: BTreeSet::new(),
        loops: vec![],
        seen: BTreeSet::new(),
        quiet: true,
        fid: None,
        params: &[],
        scopes: vec![],
        escapes: BTreeSet::new(),
        calls: HashMap::new(),
        opaque: BTreeSet::new(),
        reach: HashMap::new(),
        class_methods,
        spawning: false,
        eff,
        active: vec![],
    };
    // The first walk learns which `move` parameters escape and what each
    // method calls on `this`; the second reports.
    pass.walk_all();
    pass.reach();
    pass.quiet = false;
    pass.seen.clear();
    pass.declarations();
    pass.walk_all();
    pass.diags
}

impl<'p> Pass<'p> {
    fn types(&self) -> &'p Types {
        &self.p.types
    }

    fn walk_all(&mut self) {
        let p = self.p;
        for (i, f) in p.fns.iter().enumerate() {
            if f.no_body {
                continue;
            }
            self.fid = Some(FnId(i as u32));
            self.body(&f.body, &f.params, f.ret, f.span);
        }
        self.fid = None;
        self.body(&p.main, &[], Types::VOID, Span::default());
    }

    /// What each resource method may reach through calls on `this`.
    fn reach(&mut self) {
        let fs: Vec<FnId> = self.p.methods_of.keys().map(|f| FnId(*f)).collect();
        for f in fs {
            let mut seen = BTreeSet::new();
            let mut todo = vec![f];
            let mut open = false;
            while let Some(g) = todo.pop() {
                if !seen.insert(g) {
                    continue;
                }
                if self.opaque.contains(&g) {
                    open = true;
                    break;
                }
                if let Some(cs) = self.calls.get(&g) {
                    todo.extend(cs.iter().copied());
                }
            }
            self.reach.insert(f, if open { None } else { Some(seen) });
        }
    }

    /// The methods of `c` blocked by holding `names` of it.
    fn blocked(&self, c: ClassId, names: &[FnId]) -> BTreeSet<FnId> {
        let mut out: BTreeSet<FnId> = names.iter().copied().collect();
        for m in self.class_methods.get(&c).into_iter().flatten() {
            match self.reach.get(m) {
                Some(Some(r)) if !names.iter().any(|n| r.contains(n)) => {}
                _ => {
                    out.insert(*m);
                }
            }
        }
        out
    }

    fn error(&mut self, span: Span, msg: String) {
        if self.quiet {
            return;
        }
        if self.seen.insert((span.file.0, span.lo, span.hi)) {
            self.diags.push(Diagnostic::error(span, msg));
        }
    }

    fn line(&self, span: Span) -> usize {
        self.src.get(span.file).line_col(span.lo).0
    }

    fn name(&self, l: LocalId) -> String {
        self.locals[l.0 as usize].name.clone()
    }

    fn resource(&self, t: TyId) -> bool {
        self.types().holds_resource(t)
    }

    // ------------------------------------------------------- declarations

    /// Where a resource may be kept (section 9.7).
    fn declarations(&mut self) {
        let p = self.p;
        // A call through an interface or a parent class sees only the
        // method declared there, so what the result holds would be lost.
        for c in &p.classes {
            let through: Vec<FnId> = c
                .itabs
                .iter()
                .flat_map(|(_, fs)| fs.iter().copied())
                .chain(c.vtable.iter().enumerate().filter_map(|(k, f)| {
                    let decl = c.slot_decl[k];
                    f.filter(|f| *f != decl && !p.holds.contains_key(&decl.0))
                }))
                .collect();
            for f in through {
                if p.holds.contains_key(&f.0) {
                    let f = &p.fns[f.0 as usize];
                    self.error(
                        f.span,
                        format!("`{}` is marked `@holds`, so it cannot implement a method of an interface or replace a method of a parent class: a call through those could not follow the hold (section 9.6)", f.name),
                    );
                }
            }
        }
        // Record fields cannot hold objects at all, so the checker
        // already reports a resource there (section 9.1).
        for c in &p.classes {
            for f in &c.fields {
                if self.types().resource_inside(f.ty) {
                    self.inside(f.span);
                } else if !c.resource && !f.lent && self.resource(f.ty) {
                    self.error(
                        f.span,
                        format!("class field `{}` cannot hold a resource; a class refers to one only through a `readonly` parameter of its `construct`, of any visibility (section 9.2)", f.name),
                    );
                }
            }
            for f in &c.statics {
                if self.types().resource_inside(f.ty) {
                    self.inside(f.span);
                }
            }
        }
    }

    /// The classes of the resources a value of type `t` may be.
    fn resource_classes(&self, t: TyId) -> Vec<ClassId> {
        let mut out = vec![];
        for (m, c) in self.types().resource_members(t) {
            match (c, self.types().get(m)) {
                (Some(c), _) => out.push(c),
                (None, Ty::Iface(i)) => {
                    for (k, r) in self.p.classes.iter().enumerate() {
                        if r.itabs.iter().any(|(x, _)| x == i) {
                            out.push(ClassId(k as u32));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The `@holds` annotations that may hold a resource of class `c`.
    fn holds_on(&self, c: ClassId) -> Vec<&'p HoldDecl> {
        let p = self.p;
        let mut out = vec![];
        for (f, ds) in &p.holds {
            for d in ds {
                let t = p.fns[*f as usize].params.get(d.param).map(|x| x.ty);
                if t.is_some_and(|t| self.resource_classes(t).contains(&c)) {
                    out.push(d);
                }
            }
        }
        out
    }

    /// Whether something may hold a resource that one of class `c` owns,
    /// at any depth.
    fn holds_inside(&self, c: ClassId) -> bool {
        let mut seen = BTreeSet::new();
        let mut todo = vec![c];
        while let Some(x) = todo.pop() {
            if !seen.insert(x) {
                continue;
            }
            if x != c && !self.holds_on(x).is_empty() {
                return true;
            }
            for f in &self.p.classes[x.0 as usize].fields {
                todo.extend(self.resource_classes(f.ty));
            }
        }
        false
    }

    /// A use of `e`, a resource reached through an object that refers to
    /// one. What holds it is not known here, so nothing that a hold would
    /// forbid is allowed (section 9.6).
    fn lent_use(&mut self, e: &Expr, how: Use, span: Span) {
        let mut core = e;
        while let ExprKind::Coerce(x) | ExprKind::Narrow(x) = &core.kind {
            core = x;
        }
        match &core.kind {
            ExprKind::Ternary(_, a, b) => {
                self.lent_use(a, how, span);
                self.lent_use(b, how, span);
            }
            ExprKind::ObjField(o, k, i) => self.lent_field(o, (*k, *i), e.ty, how, span),
            _ => {}
        }
    }

    /// The same for the field `last` of the object or resource `obj`, used
    /// as a value of type `t`.
    fn lent_field(&mut self, obj: &Expr, last: (ClassId, usize), t: TyId, how: Use, span: Span) {
        if self.quiet || self.p.holds.is_empty() {
            return;
        }
        let p = self.p;
        let mut by = None;
        let (mut at, mut x) = (last, obj);
        loop {
            let f = &p.classes[at.0 .0 as usize].fields[at.1];
            if f.lent {
                by = Some(f.name.clone());
            }
            match &x.kind {
                ExprKind::Coerce(y) | ExprKind::Narrow(y) => {
                    x = y;
                    continue;
                }
                ExprKind::ObjField(o, k, i) => (at, x) = ((*k, *i), o),
                _ => break,
            }
        }
        let Some(by) = by else { return };
        for c in self.resource_classes(t) {
            let bad = self.holds_on(c).iter().any(|d| match how {
                Use::Plain => true,
                Use::Field => d.names.is_empty(),
                Use::Method(g) => d.names.is_empty() || self.blocked(c, &d.names).contains(&g),
            }) || (!matches!(how, Use::Field) && self.holds_inside(c));
            if bad {
                let what = match how {
                    Use::Method(g) => format!("`{}` cannot be called", self.method_name(g)),
                    _ => "this resource cannot be used".to_string(),
                };
                let cn = &p.classes[c.0 as usize].name;
                self.error(
                    span,
                    format!("{what} through `{by}`: something may hold this `{cn}` or what is in it (`@holds`), and that cannot be followed through an object; use the resource itself (section 9.6)"),
                );
                return;
            }
        }
    }

    fn inside(&mut self, span: Span) {
        self.error(
            span,
            "an array, map, set or function type that holds a resource is not supported by this compiler yet (section 9.6)".into(),
        );
    }

    // ------------------------------------------------------- bodies

    fn body(&mut self, b: &'p Body, params: &'p [Param], ret: TyId, span: Span) {
        self.locals = &b.locals;
        self.params = params;
        self.scopes.clear();
        self.lent = params
            .iter()
            .filter(|p| !p.moved)
            .map(|p| p.local)
            .collect();
        self.loops.clear();
        for l in &b.locals {
            if self.types().resource_inside(l.ty) {
                self.inside(l.span);
            }
        }
        if self.types().resource_inside(ret) {
            self.inside(span);
        }
        let mut st = State {
            gone: BTreeMap::new(),
            holds: BTreeMap::new(),
            reachable: true,
        };
        self.block(&b.block, &mut st);
    }

    fn block(&mut self, b: &Block, st: &mut State) {
        self.scopes.push(vec![]);
        for s in &b.stmts {
            self.stmt(s, st);
        }
        // The block's locals close here, and what they held is free.
        self.scopes.pop();
        self.prune(st);
    }

    fn declare(&mut self, l: LocalId) {
        if let Some(s) = self.scopes.last_mut() {
            s.push(l);
        }
    }

    /// Drops the holds of locals whose block has ended.
    fn prune(&self, st: &mut State) {
        let live: BTreeSet<LocalId> = self.scopes.iter().flatten().copied().collect();
        st.holds.retain(|l, _| live.contains(l));
    }

    fn stmt(&mut self, s: &Stmt, st: &mut State) {
        match &s.kind {
            StmtKind::Let { local, init } => {
                self.declare(*local);
                let hs = match init {
                    Some(e) => self.value(e, true, false, st),
                    None => vec![],
                };
                st.gone.remove(local);
                self.keep_holds(*local, hs, s.span, st);
            }
            StmtKind::Assign { place, value } => {
                let pt = self.place_ty(place);
                // An object only refers to the resource it is given.
                let refers = matches!(place, Place::ObjField { class, field, .. }
                    if !self.p.classes[class.0 as usize].resource
                        && (self.p.classes[class.0 as usize].fields[*field].lent
                            || matches!(value.kind, ExprKind::Local(_))));
                let owning = self.resource(pt) && !refers;
                self.place(place, st);
                let mark = self.lend(lent_by_place(self.p, place));
                let hs = self.value(value, owning, false, st);
                self.active.truncate(mark);
                if owning {
                    self.replaced(place, pt, s.span, st);
                }
                match place {
                    Place::Local(l) if owning => {
                        // The old value is closed, so it must not be held.
                        self.held_use(*l, &[], Use::Plain, s.span, st);
                        self.keep_holds(*l, hs, s.span, st)
                    }
                    _ => self.no_store(&hs, value.span),
                }
                if let Place::Local(l) = place {
                    if owning && self.lent.contains(l) {
                        let n = self.name(*l);
                        self.error(
                            s.span,
                            format!("`{}` is lent to this function, so it cannot be given a new resource; declare the parameter `move {}` to own it (section 9.6)", n, n),
                        );
                    }
                    st.gone.remove(l);
                }
            }
            StmtKind::AssignOp { place, value, .. } => {
                self.place(place, st);
                let mark = self.lend(lent_by_place(self.p, place));
                self.value(value, false, false, st);
                self.active.truncate(mark);
            }
            StmtKind::Expr(e) => {
                // `new c();` alone is already reported as an unused value.
                let alone = matches!(e.kind, ExprKind::New(..));
                self.value(e, alone, false, st);
                if e.ty == Types::NEVER {
                    *st = State::dead();
                }
            }
            StmtKind::Block(b) => self.block(b, st),
            StmtKind::If {
                cond,
                then,
                otherwise,
            } => {
                self.value(cond, false, false, st);
                let mut a = st.clone();
                self.block(then, &mut a);
                let mut b = st.clone();
                if let Some(o) = otherwise {
                    self.block(o, &mut b);
                }
                *st = join(a, b);
            }
            StmtKind::Loop {
                cond,
                test_first,
                body,
                step,
            } => {
                let cond = cond.as_ref();
                self.looped(st, |me, st| {
                    if *test_first {
                        if let Some(c) = cond {
                            me.value(c, false, false, st);
                        }
                    }
                    let head = st.clone();
                    me.block(body, st);
                    let mut cont = std::mem::replace(
                        &mut me.loops.last_mut().unwrap().continues,
                        State::dead(),
                    );
                    me.prune(&mut cont);
                    *st = join(st.clone(), cont);
                    if let Some(s) = step {
                        me.block(s, st);
                    }
                    if !*test_first {
                        if let Some(c) = cond {
                            me.value(c, false, false, st);
                        }
                    }
                    // Leaving: when the condition fails, at the top or
                    // after the body.
                    let out = if cond.is_some() {
                        join(head, st.clone())
                    } else {
                        State::dead()
                    };
                    out
                });
            }
            StmtKind::ForRange {
                start, end, body, ..
            } => {
                self.value(start, false, false, st);
                self.value(end, false, false, st);
                self.foreach(body, st);
            }
            StmtKind::ForString { string, body, .. } => {
                self.value(string, false, false, st);
                self.foreach(body, st);
            }
            StmtKind::ForColl { coll, body, .. } => {
                self.value(coll, false, false, st);
                self.foreach(body, st);
            }
            StmtKind::Break(n) if (*n as usize) <= self.loops.len() && *n > 0 => {
                let k = self.loops.len() - *n as usize;
                let b = std::mem::replace(&mut self.loops[k].breaks, State::dead());
                self.loops[k].breaks = join(b, st.clone());
                *st = State::dead();
            }
            StmtKind::Continue(n) if (*n as usize) <= self.loops.len() && *n > 0 => {
                let k = self.loops.len() - *n as usize;
                let b = std::mem::replace(&mut self.loops[k].continues, State::dead());
                self.loops[k].continues = join(b, st.clone());
                *st = State::dead();
            }
            StmtKind::Break(_) | StmtKind::Continue(_) => *st = State::dead(),
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    let hs = self.value(e, true, true, st);
                    if st.reachable {
                        self.returned(&hs, e.span);
                    }
                }
                *st = State::dead();
            }
            StmtKind::Close(l) => {
                self.use_local(*l, s.span, st);
                self.held_use(*l, &[], Use::Plain, s.span, st);
                self.lent_gone(*l, "closed", s.span, st);
                let ty = self.locals[l.0 as usize].ty;
                self.runs(&destructs(self.p, ty), s.span, st);
                // Closing a value ends what it holds.
                st.holds.remove(l);
                if self.lent.contains(l) {
                    let n = self.name(*l);
                    self.error(
                        s.span,
                        format!("`{}` is lent to this function, so it cannot be closed here; its owner closes it (section 9.6)", n),
                    );
                } else {
                    st.gone.insert(
                        *l,
                        Gone {
                            how: How::Closed,
                            at: s.span,
                            maybe: false,
                        },
                    );
                }
            }
            StmtKind::Echo(es) => {
                for e in es {
                    self.value(e, false, false, st);
                }
            }
            StmtKind::Match(m) => {
                self.match_(m, false, st);
            }
            StmtKind::Check(c) => {
                self.check(c, false, st);
            }
            StmtKind::Lock { body, .. } => self.block(body, st),
            StmtKind::Select(arms) => {
                for a in arms {
                    match &a.kind {
                        SelectKind::Receive { guard, chan, .. } => {
                            if let Some(x) = guard {
                                self.value(x, false, false, st);
                            }
                            self.value(chan, false, false, st);
                        }
                        SelectKind::Send { guard, chan, value } => {
                            if let Some(x) = guard {
                                self.value(x, false, false, st);
                            }
                            self.value(chan, false, false, st);
                            self.value(value, false, false, st);
                        }
                        SelectKind::Timeout(x) => {
                            self.value(x, false, false, st);
                        }
                        SelectKind::Default => {}
                    }
                }
                let mut out = State::dead();
                for a in arms {
                    let mut s = st.clone();
                    self.block(&a.body, &mut s);
                    out = join(out, s);
                }
                *st = out;
            }
        }
    }

    /// A `foreach` body, which may run any number of times.
    fn foreach(&mut self, body: &Block, st: &mut State) {
        self.looped(st, |me, st| {
            let head = st.clone();
            me.block(body, st);
            let mut cont =
                std::mem::replace(&mut me.loops.last_mut().unwrap().continues, State::dead());
            me.prune(&mut cont);
            *st = join(st.clone(), cont);
            join(head, st.clone())
        });
    }

    /// Walks a loop twice: the second time from the state at the end of
    /// the first, so a resource moved in one pass and used in the next is
    /// found. `walk` returns the state when the loop ends normally.
    fn looped(&mut self, st: &mut State, walk: impl Fn(&mut Self, &mut State) -> State) {
        let entry = st.clone();
        let mut out = State::dead();
        let mut cur = entry.clone();
        for round in 0..2 {
            self.loops.push(Loop {
                breaks: State::dead(),
                continues: State::dead(),
            });
            let mut s = cur.clone();
            let normal = walk(self, &mut s);
            let mut l = self.loops.pop().unwrap();
            self.prune(&mut l.breaks);
            out = join(normal, l.breaks);
            if round == 0 {
                cur = join(entry.clone(), s);
            }
        }
        *st = out;
    }

    fn match_(&mut self, m: &Match, own: bool, st: &mut State) -> Vec<Hold> {
        self.value(&m.subject, false, false, st);
        let mut out = State::dead();
        let mut has_default = false;
        let mut hs = vec![];
        for a in &m.arms {
            for v in &a.values {
                self.value(v, false, false, st);
            }
            has_default |= a.values.is_empty();
            let mut s = st.clone();
            merge(&mut hs, self.arm(&a.body, own, &mut s));
            out = join(out, s);
        }
        if !has_default {
            out = join(out, st.clone());
        }
        *st = out;
        hs
    }

    fn check(&mut self, c: &Check, own: bool, st: &mut State) -> Vec<Hold> {
        if let Some(i) = &c.init {
            self.declare(c.local);
            let hs = self.value(i, true, false, st);
            st.gone.remove(&c.local);
            self.keep_holds(c.local, hs, i.span, st);
        } else {
            self.use_local(c.local, Span::default(), st);
            self.held_use(c.local, &[], Use::Plain, Span::default(), st);
        }
        let mut out = State::dead();
        let mut hs = vec![];
        for a in &c.arms {
            let mut s = st.clone();
            if !self.types().holds_resource(a.ty) {
                // In an `error:` or `null:` arm there is no result, so it
                // holds nothing.
                s.holds.remove(&c.local);
            }
            merge(&mut hs, self.arm(&a.body, own, &mut s));
            if let (ArmBody::Expr(e), true) = (&a.body, c.init.is_some()) {
                let root = Root::Local(c.local);
                if !own && lent_by(self.p, e).iter().any(|l| l.root == root) {
                    let n = self.name(c.local);
                    self.error(
                        e.span,
                        format!("`{}` is closed when this `if` ends, so it cannot be lent to what is outside it; store it in a variable first (section 9.6)", n),
                    );
                }
            }
            out = join(out, s);
        }
        *st = out;
        if c.init.is_some() {
            // The binding exists only inside the `if`, which closes it.
            st.holds.remove(&c.local);
        }
        hs
    }

    fn arm(&mut self, body: &ArmBody, own: bool, st: &mut State) -> Vec<Hold> {
        match body {
            ArmBody::Expr(e) => {
                let hs = self.value(e, own, false, st);
                if e.ty == Types::NEVER {
                    *st = State::dead();
                }
                hs
            }
            ArmBody::Block(b) => {
                self.block(b, st);
                vec![]
            }
        }
    }

    // ------------------------------------------------------- places

    fn place_ty(&self, place: &Place) -> TyId {
        match place {
            Place::Local(l) => self.locals[l.0 as usize].ty,
            Place::Field(inner, i) => match self.types().get(self.place_ty(inner)) {
                Ty::Record(r) => self.p.records[r.0 as usize].fields[*i].ty,
                _ => Types::UNKNOWN,
            },
            Place::Index { .. } => Types::UNKNOWN,
            Place::ObjField { class, field, .. } => {
                self.p.classes[class.0 as usize].fields[*field].ty
            }
            Place::Static(c, i) => self.p.classes[c.0 as usize].statics[*i].ty,
            Place::Deref(l) => self
                .types()
                .handle_of(self.locals[l.0 as usize].ty)
                .map(|(_, t)| t)
                .unwrap_or(Types::UNKNOWN),
        }
    }

    fn place(&mut self, place: &Place, st: &mut State) {
        match place {
            Place::Local(_) | Place::Static(..) | Place::Deref(_) => {}
            Place::Field(inner, _) => self.place(inner, st),
            Place::Index { base, index, .. } => {
                self.place(base, st);
                self.value(index, false, false, st);
            }
            Place::ObjField { obj, class, field } => {
                self.lent_use(obj, Use::Field, obj.span);
                // Writing a field closes the resource it held.
                let f = &self.p.classes[class.0 as usize].fields[*field];
                if !f.lent {
                    self.lent_field(obj, (*class, *field), f.ty, Use::Plain, obj.span);
                }
                match self.path_of(obj) {
                    Some((root, mut path)) => {
                        self.use_local(root, obj.span, st);
                        path.push((*class, *field));
                        self.held_use(root, &path, Use::Field, obj.span, st);
                    }
                    None => {
                        self.value(obj, false, false, st);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------- values

    /// A read of a local: it must still hold its resource.
    fn use_local(&mut self, l: LocalId, span: Span, st: &mut State) {
        if !st.reachable {
            return;
        }
        if let Some(g) = st.gone.get(&l).copied() {
            let n = self.name(l);
            let what = match g.how {
                How::Moved => "moved away",
                How::Closed => "closed",
            };
            let msg = if g.maybe {
                format!(
                    "`{}` may have been {} on line {}, so it may be empty here (section 9.6)",
                    n,
                    what,
                    self.line(g.at)
                )
            } else {
                format!(
                    "`{}` was {} on line {}, so it is empty here (section 9.6)",
                    n,
                    what,
                    self.line(g.at)
                )
            };
            self.error(span, msg);
            // Report it once.
            st.gone.remove(&l);
        }
    }

    /// Checks an expression. `own` is true where the value gets a new
    /// owner: a variable's initializer, an assignment to a resource place,
    /// a `move` parameter or a `return` (`ret`).
    fn value(&mut self, e: &Expr, own: bool, ret: bool, st: &mut State) -> Vec<Hold> {
        // Conversions and narrowing keep the value.
        let mut core = e;
        while let ExprKind::Coerce(x) | ExprKind::Narrow(x) = &core.kind {
            core = x;
        }
        let res = self.resource(core.ty);
        match &core.kind {
            ExprKind::Move(x) => {
                let mut inner = &**x;
                while let ExprKind::Coerce(y) | ExprKind::Narrow(y) = &inner.kind {
                    inner = y;
                }
                if !own {
                    self.error(
                        core.span,
                        "nothing takes ownership here, so there is nothing to `move` to; a resource passed to an ordinary parameter is lent (section 9.6)".into(),
                    );
                }
                match &inner.kind {
                    ExprKind::Local(l) if res => {
                        self.use_local(*l, inner.span, st);
                        self.held_use(*l, &[], Use::Plain, inner.span, st);
                        self.escape(*l);
                        if self.lent.contains(l) {
                            let n = self.name(*l);
                            self.error(
                                inner.span,
                                format!("`{}` is lent to this function, so it cannot be moved; declare the parameter `move {}` to own it (section 9.6)", n, n),
                            );
                        } else if own && st.reachable {
                            self.lent_gone(*l, "moved", inner.span, st);
                            st.gone.insert(
                                *l,
                                Gone {
                                    how: How::Moved,
                                    at: core.span,
                                    maybe: false,
                                },
                            );
                            // What it holds goes with it.
                            return st.holds.remove(l).unwrap_or_default();
                        }
                        vec![]
                    }
                    _ if !res => {
                        self.error(
                            core.span,
                            format!(
                                "`move` hands over a resource, but this is `{}` (section 9.6)",
                                self.types().show(core.ty)
                            ),
                        );
                        self.value(inner, false, false, st);
                        vec![]
                    }
                    _ => {
                        self.error(
                            core.span,
                            "only a variable can be moved; a resource in a field stays with its owner (section 9.6)".into(),
                        );
                        self.value(inner, false, false, st);
                        vec![]
                    }
                }
            }
            ExprKind::Local(l) => {
                self.use_local(*l, core.span, st);
                self.held_use(*l, &[], Use::Plain, core.span, st);
                if own && self.types().joins(core.ty) {
                    // The thread is used once, so this hands it over.
                    return st.holds.remove(l).unwrap_or_default();
                }
                if res && own {
                    let n = self.name(*l);
                    if self.lent.contains(l) {
                        let what = if ret { "returned" } else { "stored" };
                        self.error(
                            core.span,
                            format!("`{}` is lent to this function, so it cannot be {}; declare the parameter `move {}` to own it (section 9.6)", n, what, n),
                        );
                    } else if ret {
                        // Returning a local moves it to the caller.
                        self.escape(*l);
                        if st.reachable {
                            st.gone.insert(
                                *l,
                                Gone {
                                    how: How::Moved,
                                    at: core.span,
                                    maybe: false,
                                },
                            );
                            return st.holds.remove(l).unwrap_or_default();
                        }
                    } else {
                        self.error(
                            core.span,
                            format!("a resource has one owner: write `move {}` to hand it over (section 9.6)", n),
                        );
                    }
                }
                vec![]
            }
            ExprKind::ObjField(x, ..) => {
                self.lent_use(x, Use::Field, core.span);
                match self.path_of(core) {
                    Some((root, path)) => {
                        self.use_local(root, x.span, st);
                        self.held_use(root, &path, Use::Field, core.span, st);
                    }
                    None => {
                        self.value(x, false, false, st);
                    }
                }
                if res && own {
                    self.error(
                        core.span,
                        "a resource in a field cannot be copied or moved out; it stays with its owner (section 9.6)".into(),
                    );
                }
                vec![]
            }
            ExprKind::Field(x, _) => {
                self.value(x, false, false, st);
                if res && own {
                    self.error(
                        core.span,
                        "a resource in a field cannot be copied or moved out; it stays with its owner (section 9.6)".into(),
                    );
                }
                vec![]
            }
            ExprKind::Static(..) => {
                if res && own {
                    self.error(
                        core.span,
                        "a resource in a static property cannot be copied or moved out; it stays with its owner (section 9.6)".into(),
                    );
                }
                vec![]
            }
            // A `shared` resource, inside a `lock` that names it.
            ExprKind::Deref(l) => {
                if res && own {
                    let n = self.name(*l);
                    self.error(
                        core.span,
                        format!("`{}` is shared, so its resource cannot be copied or moved out; it stays with its owner (section 11.4)", n),
                    );
                }
                vec![]
            }
            ExprKind::Ternary(c, a, b) => {
                self.value(c, false, false, st);
                // Only `return x` moves a variable without `move`.
                let mut sa = st.clone();
                let mut hs = self.value(a, own && res, false, &mut sa);
                let mut sb = st.clone();
                merge(&mut hs, self.value(b, own && res, false, &mut sb));
                *st = join(sa, sb);
                hs
            }
            ExprKind::Coalesce(a, b) => {
                let mut hs = self.value(a, own && res, false, st);
                let mut sb = st.clone();
                merge(&mut hs, self.value(b, own && res, false, &mut sb));
                *st = join(st.clone(), sb);
                hs
            }
            ExprKind::Binary {
                op: BinaryOp::And | BinaryOp::Or,
                lhs,
                rhs,
                ..
            } => {
                self.value(lhs, false, false, st);
                let mut s = st.clone();
                self.value(rhs, false, false, &mut s);
                *st = join(st.clone(), s);
                vec![]
            }
            ExprKind::Try(x) => self.value(x, own, ret, st),
            ExprKind::Match(m) => self.match_(m, own && res, st),
            ExprKind::Check(c) => self.check(c, own && res, st),
            ExprKind::Call(f, args) => {
                let hs = self.call(*f, args, core, st);
                self.fresh(core, own, res);
                hs
            }
            ExprKind::New(c, args) => {
                let ctor = self.p.classes[c.0 as usize].ctor;
                let moved: Vec<bool> = self.p.fns[ctor.0 as usize]
                    .params
                    .iter()
                    .skip(1)
                    .map(|p| p.moved)
                    .collect();
                let mark = self.active.len();
                self.args(args, &moved, Some((ctor, 1)), st);
                self.called(core, mark, st);
                self.fresh(core, own, res);
                vec![]
            }
            ExprKind::Virtual { class, slot, args } => {
                let c = &self.p.classes[class.0 as usize];
                // A resource cannot be extended, so its slot has one method.
                let f = match (c.resource, c.vtable.get(*slot)) {
                    (true, Some(Some(f))) => *f,
                    _ => c.slot_decl[*slot],
                };
                let hs = self.call(f, args, core, st);
                self.fresh(core, own, res);
                hs
            }
            ExprKind::IfaceCall {
                iface,
                method,
                args,
            } => {
                let mut moved = vec![false];
                moved.extend(
                    self.p.ifaces[iface.0 as usize].methods[*method]
                        .moved
                        .iter()
                        .copied(),
                );
                let mark = self.active.len();
                self.args(args, &moved, None, st);
                self.called(core, mark, st);
                self.fresh(core, own, res);
                vec![]
            }
            ExprKind::Spawn(f, args) => {
                let moved: Vec<bool> = self.p.fns[f.0 as usize]
                    .params
                    .iter()
                    .map(|p| p.moved)
                    .collect();
                self.spawning = true;
                let mark = self.active.len();
                self.args(args, &moved, Some((*f, 0)), st);
                self.spawning = false;
                self.called(core, mark, st);
                // The thread holds it, and then the result of `wait` does.
                self.result_holds(*f, args, core.span)
            }
            ExprKind::Wait(l) => st.holds.remove(l).unwrap_or_default(),
            ExprKind::LockTry { timeout, body, .. } => {
                if let Some(t) = timeout {
                    self.value(t, false, false, st);
                }
                // The body runs only when the lock was taken.
                let mut s = st.clone();
                self.block(body, &mut s);
                *st = join(st.clone(), s);
                vec![]
            }
            ExprKind::CallValue(f, args) => {
                self.value(f, false, false, st);
                let mark = self.active.len();
                self.args(args, &[], None, st);
                self.called(core, mark, st);
                self.fresh(core, own, res);
                vec![]
            }
            ExprKind::FnRef(f) if self.p.holds.contains_key(&f.0) => {
                let n = self.p.fns[f.0 as usize].name.clone();
                self.error(
                    core.span,
                    format!("the result of `{}` holds an argument (`@holds`), which can only be followed when it is called by name, so it cannot be used as a value (section 9.6)", n),
                );
                vec![]
            }
            ExprKind::Closure { captures, .. } => {
                for c in captures {
                    if self.resource(c.ty) {
                        self.error(
                            c.span,
                            "a closure cannot capture a resource yet; pass it as an argument instead (section 9.6)".into(),
                        );
                    }
                    self.value(c, false, false, st);
                }
                vec![]
            }
            _ => {
                let mut kids = vec![];
                children(core, &mut |x| kids.push(x));
                let mark = self.active.len();
                if let ExprKind::CollMut { place, .. } = &core.kind {
                    self.lend(lent_by_place(self.p, place));
                }
                for k in kids {
                    let hs = self.value(k, false, false, st);
                    if self.types().joins(k.ty) {
                        self.no_store(&hs, k.span);
                    }
                }
                self.called(core, mark, st);
                self.fresh(core, own, res);
                vec![]
            }
        }
    }

    /// Arguments: lent, or owned by the callee where it says `move`.
    /// `callee` is the function and the parameter the first argument goes
    /// to, when it is known.
    fn args(
        &mut self,
        args: &[Expr],
        moved: &[bool],
        callee: Option<(FnId, usize)>,
        st: &mut State,
    ) {
        let method = callee.is_some_and(|(f, k)| k == 0 && self.p.methods_of.contains_key(&f.0));
        for (i, a) in args.iter().enumerate() {
            if i > 0 || !method {
                self.lent_use(a, Use::Plain, a.span);
            }
            let m = moved.get(i).copied().unwrap_or(false);
            if m && !is_move(a) && self.resource(a.ty) {
                // A new resource made for the call is handed over as is.
                let mut core = a;
                while let ExprKind::Coerce(x) | ExprKind::Narrow(x) = &core.kind {
                    core = x;
                }
                if let ExprKind::Local(l) = core.kind {
                    let n = self.name(l);
                    self.error(
                        a.span,
                        format!(
                            "this parameter takes ownership: write `move {}` (section 9.6)",
                            n
                        ),
                    );
                    self.use_local(l, core.span, st);
                    continue;
                }
            }
            let hs = self.value(a, m, false, st);
            if !hs.is_empty() && st.reachable {
                self.moved_holder(&hs, callee.map(|(f, k)| (f, k + i)), a.span);
            }
            if !m {
                self.lend(lent_by(self.p, a));
            }
        }
    }

    // ------------------------------------------------------- loans

    /// Notes that `ls` are lent from here on; gives how many were before.
    fn lend(&mut self, ls: Vec<Lent>) -> usize {
        let mark = self.active.len();
        self.active.extend(ls);
        mark
    }

    /// The call `e` runs, with what was lent since `mark`; its loans end.
    fn called(&mut self, e: &Expr, mark: usize, st: &State) {
        let mut fs = calls_of(self.p, e);
        fs.extend(self.eff.any_value(self.p, e));
        self.runs(&fs, e.span, st);
        // Holds, and what a thread is lent, are followed for each parameter
        // by itself, so two of them must not be the same resource.
        let mine = self.active.split_off(mark);
        for (i, a) in mine.iter().enumerate() {
            let Root::Local(l) = a.root else { continue };
            let t = self.locals[l.0 as usize].ty;
            let shared = matches!(self.types().handle_of(t), Some((Handle::Shared, x)) if self.resource(x));
            if st.reachable && shared && mine[..i].contains(a) {
                let n = self.name(l);
                self.error(
                    e.span,
                    format!("this call is lent the `shared` resource `{}` twice, and it could close it through one parameter while it uses the other; pass it only once (section 11.4)", n),
                );
            }
        }
        if !st.reachable || !fs.iter().any(|f| self.eff.keeps(*f)) {
            return;
        }
        for (i, a) in mine.iter().enumerate() {
            let an = a.name(self.p, self.locals);
            if let Some(b) = mine[..i].iter().find(|b| a.overlaps(b)) {
                let bn = b.name(self.p, self.locals);
                self.error(
                    e.span,
                    format!("this call is lent `{}` and `{}`, which are or contain the same resource, and it uses `@holds` or lends a resource to a thread, which could not be followed through both; pass only one (section 9.6)", bn, an),
                );
            }
            if let Root::Static(s) = a.root {
                if fs.iter().any(|f| self.eff.reads_static(*f, s)) {
                    self.error(
                        e.span,
                        format!("this call is lent `{}` and also uses `{}` itself, and it uses `@holds` or lends a resource to a thread, which could not be followed through both (section 9.6)", an, static_name(self.p, s)),
                    );
                }
            }
        }
    }

    /// Running `fs` here must not close what is lent or held.
    fn runs(&mut self, fs: &[FnId], span: Span, st: &State) {
        if !st.reachable || self.quiet {
            return;
        }
        for &f in fs {
            if let Some(l) = self.active.iter().find(|l| l.replaced_by(self.eff, f)) {
                let n = l.name(self.p, self.locals);
                let what = self.running(f);
                self.error(
                    span,
                    format!("{} may give `{}`, or what it is in, a new resource, which would close the one in use here (section 9.6)", what, n),
                );
                return;
            }
            // What a lent parameter contains may be reached another way.
            let held = st.holds.iter().find_map(|(x, hs)| {
                hs.iter()
                    .find(|h| {
                        self.lent.contains(&h.root)
                            && h.path.iter().any(|x| self.eff.drops_field(f, *x))
                    })
                    .map(|h| (*x, h))
            });
            if let Some((holder, h)) = held {
                let (n, hn) = (self.path_name(h.root, &h.path), self.name(holder));
                let what = self.running(f);
                self.error(
                    span,
                    format!("{} may give `{}` a new resource, which would close the one `{}` holds (section 9.6)", what, n, hn),
                );
                return;
            }
        }
    }

    fn running(&self, f: FnId) -> String {
        if f == self.eff.any {
            return "the function called here".into();
        }
        format!("`{}`", self.p.fns[f.0 as usize].name)
    }

    /// Local `l` is moved or closed: it must not be lent at the time.
    fn lent_gone(&mut self, l: LocalId, what: &str, span: Span, st: &State) {
        if !st.reachable {
            return;
        }
        if self.active.iter().any(|x| x.root == Root::Local(l)) {
            let n = self.name(l);
            self.error(
                span,
                format!("`{}` is lent to this call by another argument, so it cannot be {} here (section 9.6)", n, what),
            );
        }
    }

    /// `place`, of type `t`, gets a new resource: its old one closes.
    fn replaced(&mut self, place: &Place, t: TyId, span: Span, st: &State) {
        if !st.reachable {
            return;
        }
        let field: Option<FieldRef> = match place {
            Place::ObjField { class, field, .. } => Some((*class, *field)),
            _ => None,
        };
        let root = match place {
            Place::Local(l) | Place::Deref(l) => Some(Root::Local(*l)),
            Place::Static(c, i) => Some(Root::Static((*c, *i))),
            _ => None,
        };
        let hit = self
            .active
            .iter()
            .find(|l| Some(l.root) == root || field.is_some_and(|f| l.path.contains(&f)));
        if let Some(l) = hit {
            let n = l.name(self.p, self.locals);
            self.error(
                span,
                format!("`{}` is lent to this call by another argument, so it cannot be given a new resource here (section 9.6)", n),
            );
        }
        self.runs(&destructs(self.p, t), span, st);
    }

    // ------------------------------------------------------- holds

    /// A call of `f`: a method's receiver is checked as a method call on
    /// it, then the other arguments; gives what the result holds.
    fn call(&mut self, f: FnId, args: &[Expr], e: &Expr, st: &mut State) -> Vec<Hold> {
        let p = self.p;
        let span = e.span;
        let mark = self.active.len();
        let moved: Vec<bool> = p.fns[f.0 as usize].params.iter().map(|x| x.moved).collect();
        let mut first = 0;
        if p.methods_of.contains_key(&f.0) {
            if let Some(recv) = args.first() {
                self.lent_use(recv, Use::Method(f), recv.span);
                if let Some((root, path)) = self.path_of(recv) {
                    self.use_local(root, recv.span, st);
                    self.held_use(root, &path, Use::Method(f), recv.span, st);
                    self.lend(lent_by(p, recv));
                    first = 1;
                }
            }
        }
        self.args(
            &args[first..],
            &moved[first.min(moved.len())..],
            Some((f, first)),
            st,
        );
        self.called(e, mark, st);
        self.result_holds(f, args, span)
    }

    /// What the result of `f` holds when it is called with `args`.
    fn result_holds(&mut self, f: FnId, args: &[Expr], span: Span) -> Vec<Hold> {
        let p = self.p;
        let mut out = vec![];
        let Some(decls) = p.holds.get(&f.0) else {
            return out;
        };
        for d in decls {
            let Some(a) = args.get(d.param) else { continue };
            let found = self.path_of(a).filter(|(_, path)| {
                path.iter().all(|(c, i)| !p.classes[c.0 as usize].fields[*i].lent)
            });
            match found {
                Some((root, path)) => {
                    let mut core = a;
                    while let ExprKind::Coerce(x) | ExprKind::Narrow(x) = &core.kind {
                        core = x;
                    }
                    let class = match p.types.get(core.ty) {
                        Ty::Class(c) => Some(*c),
                        _ => None,
                    };
                    let blocked = match class {
                        Some(c) if !d.names.is_empty() => self.blocked(c, &d.names),
                        _ => BTreeSet::new(),
                    };
                    out.push(Hold {
                        root,
                        path,
                        names: d.names.clone(),
                        blocked,
                        by: f,
                        at: span,
                    });
                }
                None => {
                    let fname = p.fns[f.0 as usize].name.clone();
                    self.error(
                        a.span,
                        format!("the result of `{}` holds this argument, so it must be a variable or a field of one, where the hold can be followed (section 9.6)", fname),
                    );
                }
            }
        }
        out
    }

    /// `x`, or `x.f.g` through resource fields: the local and the fields.
    fn path_of(&self, e: &Expr) -> Option<(LocalId, Vec<(ClassId, usize)>)> {
        let mut core = e;
        while let ExprKind::Coerce(x) | ExprKind::Narrow(x) = &core.kind {
            core = x;
        }
        match &core.kind {
            ExprKind::Local(l) => Some((*l, vec![])),
            ExprKind::ObjField(x, c, i) => {
                let (root, mut path) = self.path_of(x)?;
                path.push((*c, *i));
                Some((root, path))
            }
            _ => None,
        }
    }

    fn path_name(&self, root: LocalId, path: &[(ClassId, usize)]) -> String {
        let mut n = self.name(root);
        for (c, i) in path {
            n.push('.');
            n.push_str(&self.p.classes[c.0 as usize].fields[*i].name);
        }
        n
    }

    fn method_name(&self, f: FnId) -> String {
        let n = &self.p.fns[f.0 as usize].name;
        n.rsplit('.').next().unwrap_or(n).to_string()
    }

    /// A use of `root.path`: an error while something holds it. In a
    /// resource method, also notes what the method does with `this`.
    fn held_use(
        &mut self,
        root: LocalId,
        path: &[(ClassId, usize)],
        how: Use,
        span: Span,
        st: &mut State,
    ) {
        if self.quiet {
            if let Some(f) = self.fid {
                if let Some(c) = self.p.methods_of.get(&f.0) {
                    let this = self.params.first().map(|p| p.local);
                    if this == Some(root)
                        && path.is_empty()
                        && self.p.classes[c.0 as usize].resource
                    {
                        match how {
                            Use::Method(g) if self.p.methods_of.get(&g.0) == Some(c) => {
                                self.calls.entry(f).or_default().insert(g);
                            }
                            Use::Field => {}
                            _ => {
                                self.opaque.insert(f);
                            }
                        }
                    }
                }
            }
            return;
        }
        if !st.reachable {
            return;
        }
        let mut found = None;
        'outer: for (holder, hs) in &st.holds {
            for h in hs {
                if h.root != root {
                    continue;
                }
                let n = h.path.len().min(path.len());
                if h.path[..n] != path[..n] {
                    continue;
                }
                let whole = h.names.is_empty();
                let ok = if path.len() > h.path.len() {
                    // A field of what is held, or something inside it.
                    !whole
                } else if path.len() == h.path.len() {
                    match how {
                        Use::Method(g) => !whole && !h.blocked.contains(&g),
                        _ => false,
                    }
                } else {
                    // The value that contains what is held.
                    false
                };
                if !ok {
                    found = Some((*holder, h.clone()));
                    break 'outer;
                }
            }
        }
        let Some((holder, h)) = found else { return };
        let held = self.path_name(h.root, &h.path);
        let hn = self.name(holder);
        let by = self.method_name(h.by);
        let until = format!(
            "`{}` holds it from line {} (`{}`) until {} (section 9.6)",
            hn,
            self.line(h.at),
            by,
            if self.types().joins(self.locals[holder.0 as usize].ty) {
                "that thread is waited for and its result is closed".to_string()
            } else {
                format!("`{}` is closed or its block ends", hn)
            }
        );
        let msg = match how {
            Use::Method(g) if !h.names.is_empty() && path.len() == h.path.len() => {
                let gn = self.method_name(g);
                let direct = h.names.contains(&g);
                let reached = self
                    .reach
                    .get(&g)
                    .and_then(|r| r.as_ref())
                    .and_then(|r| h.names.iter().find(|n| r.contains(n)).copied());
                if direct {
                    format!("`{}.{}` is held: {}", held, gn, until)
                } else if let Some(n) = reached {
                    format!(
                        "`{}.{}` calls `{}.{}`, which is held: {}",
                        held,
                        gn,
                        held,
                        self.method_name(n),
                        until
                    )
                } else {
                    format!(
                        "`{}.{}` passes `this` on, so it may reach what is held, and `{}.{}` is held: {}",
                        held,
                        gn,
                        held,
                        self.method_name(h.names[0]),
                        until
                    )
                }
            }
            _ if !h.names.is_empty() && path.len() < h.path.len() => format!(
                "`{}` contains `{}`, which is held, and this use may reach it: {}",
                self.path_name(root, path),
                held,
                until
            ),
            _ if !h.names.is_empty() => {
                let names: Vec<String> = h.names.iter().map(|n| self.method_name(*n)).collect();
                format!(
                    "`{}` cannot be used as a whole while `{}` holds its `{}`; its fields, and methods that do not reach `{}`, can still be used: {}",
                    held,
                    hn,
                    names.join("`, `"),
                    names.join("`, `"),
                    until
                )
            }
            _ if path.len() > h.path.len() => format!(
                "`{}` is part of `{}`, which is held: {}",
                self.path_name(root, path),
                held,
                until
            ),
            Use::Method(g) => format!(
                "`{}` is held, so `{}.{}` cannot be called: {}",
                held,
                held,
                self.method_name(g),
                until
            ),
            _ => format!("`{}` is held, so it cannot be used: {}", held, until),
        };
        self.error(span, msg);
    }

    /// `local` now holds `hs`, in place of what it held before.
    fn keep_holds(&mut self, local: LocalId, hs: Vec<Hold>, span: Span, st: &mut State) {
        if !st.reachable {
            return;
        }
        st.holds.remove(&local);
        if hs.is_empty() {
            return;
        }
        for h in &hs {
            // A local declared first closes last, so it would hold a
            // value that is already closed.
            if h.root.0 > local.0 {
                let ln = self.name(local);
                let rn = self.name(h.root);
                self.error(
                    span,
                    format!("`{}` is declared before `{}`, so it would still hold `{}` after `{}` is closed; declare `{}` after `{}` (section 9.6)", ln, rn, rn, rn, ln, rn),
                );
            }
        }
        st.holds.insert(local, hs);
    }

    /// A value that holds something, stored where it cannot be followed.
    fn no_store(&mut self, hs: &[Hold], span: Span) {
        if let Some(h) = hs.first() {
            let held = self.path_name(h.root, &h.path);
            self.error(
                span,
                format!("this value holds `{}`, so it can be kept only in a local variable, where the hold can be followed (section 9.6)", held),
            );
        }
    }

    /// A value that holds something, returned: the function must say so.
    fn returned(&mut self, hs: &[Hold], span: Span) {
        let Some(f) = self.fid else { return };
        let p = self.p;
        let fname = p.fns[f.0 as usize].name.clone();
        for h in hs {
            let held = self.path_name(h.root, &h.path);
            let Some(k) = self.params.iter().position(|x| x.local == h.root) else {
                self.error(
                    span,
                    format!("this value holds `{}`, which is closed when `{}` ends, so it cannot be returned (section 9.6)", held, fname),
                );
                continue;
            };
            let pn = self.params[k].name.clone();
            let decl = p
                .holds
                .get(&f.0)
                .and_then(|ds| ds.iter().find(|d| d.param == k));
            let ok = match decl {
                None => false,
                Some(d) if d.names.is_empty() => true,
                Some(d) => {
                    !h.names.is_empty()
                        && h.path.is_empty()
                        && match p.types.get(self.locals[h.root.0 as usize].ty) {
                            Ty::Class(c) => h.blocked.is_subset(&self.blocked(*c, &d.names)),
                            _ => false,
                        }
                }
            };
            if !ok {
                let want = if h.names.is_empty() || !h.path.is_empty() {
                    pn.clone()
                } else {
                    let ns: Vec<String> = h.names.iter().map(|n| self.method_name(*n)).collect();
                    format!("{}, {}", pn, ns.join(", "))
                };
                let msg = if decl.is_none() {
                    format!("this value holds `{}`, so `{}` must say so with `@holds({})` (section 9.6)", held, fname, want)
                } else {
                    format!("this value holds more of `{}` than the `@holds` of `{}` says; write `@holds({})` (section 9.6)", pn, fname, want)
                };
                self.error(span, msg);
            }
        }
    }

    /// A value that holds something, moved into parameter `to`: the hold
    /// ends there when the callee closes it.
    fn moved_holder(&mut self, hs: &[Hold], to: Option<(FnId, usize)>, span: Span) {
        let held = self.path_name(hs[0].root, &hs[0].path);
        if self.spawning {
            self.error(
                span,
                format!(
                    "this value holds `{}`, so it cannot be moved to another thread (section 9.6)",
                    held
                ),
            );
            return;
        }
        match to {
            Some((f, k)) if !self.escapes.contains(&(f.0, k)) => {}
            Some((f, _)) => {
                let fname = self.p.fns[f.0 as usize].name.clone();
                self.error(
                    span,
                    format!("this value holds `{}`, and `{}` keeps what this parameter gets, so the hold could not be followed; close it with `close` instead (section 9.6)", held, fname),
                );
            }
            None => self.error(
                span,
                format!("this value holds `{}`, and the function called here is not known before the program runs, so the hold could not be followed (section 9.6)", held),
            ),
        }
    }

    /// Notes a `move` parameter of the current function that is moved on
    /// or returned.
    fn escape(&mut self, l: LocalId) {
        let Some(f) = self.fid else { return };
        if let Some(k) = self.params.iter().position(|p| p.local == l && p.moved) {
            self.escapes.insert((f.0, k));
        }
    }

    /// A value made here, such as a call's result: it needs an owner.
    fn fresh(&mut self, e: &Expr, own: bool, res: bool) {
        if res && !own && !matches!(e.kind, ExprKind::Null | ExprKind::Undefined) {
            self.error(
                e.span,
                "this makes a resource that nothing owns; store it in a variable first, so it is closed when the variable's scope ends (section 9.6)".into(),
            );
        }
    }
}

fn merge(a: &mut Vec<Hold>, b: Vec<Hold>) {
    for h in b {
        if !a.contains(&h) {
            a.push(h);
        }
    }
}

fn is_move(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Move(_) => true,
        ExprKind::Coerce(x) | ExprKind::Narrow(x) => is_move(x),
        _ => false,
    }
}

/// Calls `f` on each expression directly inside `e` that the walk above
/// does not handle itself.
fn children<'e>(e: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    match &e.kind {
        ExprKind::Interp(parts) => {
            for p in parts {
                if let InterpPart::Value(v) = p {
                    f(v);
                }
            }
        }
        ExprKind::Unary(_, x) | ExprKind::Is(x, _) | ExprKind::Fill(x) => f(x),
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Concat(lhs, rhs) => {
            f(lhs);
            f(rhs);
        }
        ExprKind::Builtin(_, xs)
        | ExprKind::Record(_, xs)
        | ExprKind::Array(xs)
        | ExprKind::Set(xs)
        | ExprKind::Coll(_, xs)
        | ExprKind::Sync(_, xs) => xs.iter().for_each(|x| f(x)),
        ExprKind::Map(pairs) => pairs.iter().for_each(|(k, v)| {
            f(k);
            f(v);
        }),
        ExprKind::Index { object, index, .. } => {
            f(object);
            f(index);
        }
        ExprKind::CollMut { place, args, .. } => {
            place_exprs(place, f);
            args.iter().for_each(|x| f(x));
        }
        ExprKind::IncDec { place, .. } | ExprKind::PlaceAddr(place) => place_exprs(place, f),
        ExprKind::With(x, changes) => {
            f(x);
            changes.iter().for_each(|(_, v)| f(v));
        }
        _ => {}
    }
}

fn place_exprs<'e>(place: &'e Place, f: &mut dyn FnMut(&'e Expr)) {
    match place {
        Place::Local(_) | Place::Static(..) | Place::Deref(_) => {}
        Place::ObjField { obj, .. } => f(obj),
        Place::Field(inner, _) => place_exprs(inner, f),
        Place::Index { base, index, .. } => {
            place_exprs(base, f);
            f(index);
        }
    }
}
