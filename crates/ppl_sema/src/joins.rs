//! The joining rule (section 11.3).
//!
//! This pass reads the checked program. A `thread<T>` local, or an array
//! of threads, must be waited for or returned before its scope ends. A
//! thread handle is used once: by `wait`, by `return`, by handing it to
//! another variable or by adding it to an array of threads. Leaving the
//! function early through `return` or `try` is allowed; the compiled code
//! waits for the threads still running there. A thread that uses data its
//! function owns (a `shared` variable, an atomic, a channel or a lent
//! resource) cannot be returned, and cannot be kept in a variable that
//! outlives that data.
//!
//! While a thread runs, the function must leave alone what the thread was
//! lent: a resource or channel is not closed, moved or given a new value,
//! a resource that is not `shared` is not used at all, and class objects are not changed by either side (sections 11.1 and
//! 12.6, see `sharing`). Static properties are not `shared`, so a thread
//! must not set one, and the function must not set one the thread reads.

use crate::effects::{calls_of, destructs, Effects, StaticRef};
use crate::hir::*;
use crate::loans::{lent_by, static_name, Lent, Root};
use crate::sharing::{at, At, Sharing, Started};
use crate::types::{TyId, Types};
use ppl_syntax::ast::BinaryOp;
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::span::{SourceMap, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    /// Holds a running thread, or threads.
    Live,
    /// Waited for, returned or handed over at `at`.
    Done { at: Span, waited: bool },
    /// Declared without a value.
    Empty,
}

#[derive(Clone)]
struct Slot {
    status: Status,
    /// Not the same on every path to here.
    maybe: bool,
    /// What the running threads use, as numbers of `Pass::uses`.
    loans: BTreeSet<usize>,
}

/// What one thread uses while it runs.
struct Loan {
    /// The `spawn` or call it comes from.
    from: At,
    /// The resources and channels lent to it.
    lent: Vec<Lent>,
    /// Those only it may use while it runs: resources that are not a
    /// channel and not `shared`.
    alone: Vec<Lent>,
    objects: Started,
}

#[derive(Clone)]
struct State {
    slots: BTreeMap<LocalId, Slot>,
    reachable: bool,
}

impl State {
    fn dead() -> State {
        State {
            slots: BTreeMap::new(),
            reachable: false,
        }
    }
}

fn join(a: State, b: State) -> State {
    if !a.reachable {
        return b;
    }
    if !b.reachable {
        return a;
    }
    let mut slots = BTreeMap::new();
    let keys: BTreeSet<LocalId> = a.slots.keys().chain(b.slots.keys()).copied().collect();
    for k in keys {
        let s = match (a.slots.get(&k), b.slots.get(&k)) {
            (Some(x), Some(y)) => Slot {
                status: x.status,
                maybe: x.maybe || y.maybe || !same(x.status, y.status),
                loans: x.loans.union(&y.loans).copied().collect(),
            },
            (Some(x), None) | (None, Some(x)) => x.clone(),
            (None, None) => continue,
        };
        slots.insert(k, s);
    }
    State {
        slots,
        reachable: true,
    }
}

fn same(a: Status, b: Status) -> bool {
    matches!(
        (a, b),
        (Status::Live, Status::Live)
            | (Status::Done { .. }, Status::Done { .. })
            | (Status::Empty, Status::Empty)
    )
}

/// What a thread value uses that its function owns: the deepest scope of
/// those locals, or `None` when it uses nothing of the kind.
type Borrow = Option<(usize, LocalId)>;

struct Loop {
    breaks: State,
    continues: State,
    /// How many scopes were open when the loop began.
    depth: usize,
}

struct Pass<'p> {
    p: &'p Program,
    src: &'p SourceMap,
    diags: Vec<Diagnostic>,
    locals: &'p [Local],
    /// The scope depth each local was declared at; parameters are at 0.
    depth: BTreeMap<LocalId, usize>,
    /// The thread locals each open scope declared.
    scopes: Vec<Vec<LocalId>>,
    /// What the threads in each local use.
    borrows: BTreeMap<LocalId, (usize, LocalId)>,
    /// Parameters that lend a resource, so a thread using one borrows.
    lent: BTreeSet<LocalId>,
    loops: Vec<Loop>,
    seen: BTreeSet<(u32, u32, u32)>,
    eff: &'p Effects,
    sharing: &'p Sharing,
    loans: Vec<Loan>,
    /// What the thread value gone through last uses.
    taken: BTreeSet<usize>,
    /// The expression gone through is the `x` of `x.f`.
    in_path: bool,
    /// This statement already used what a thread was lent.
    clash: bool,
}

pub(crate) fn check(
    p: &Program,
    eff: &Effects,
    sharing: &Sharing,
    src: &SourceMap,
) -> Vec<Diagnostic> {
    let mut pass = Pass {
        p,
        src,
        diags: vec![],
        locals: &[],
        depth: BTreeMap::new(),
        scopes: vec![],
        borrows: BTreeMap::new(),
        lent: BTreeSet::new(),
        loops: vec![],
        seen: BTreeSet::new(),
        eff,
        sharing,
        loans: vec![],
        taken: BTreeSet::new(),
        in_path: false,
        clash: false,
    };
    for f in &p.fns {
        if f.no_body {
            continue;
        }
        pass.body(&f.body, &f.params);
    }
    pass.body(&p.main, &[]);
    pass.diags
}

impl<'p> Pass<'p> {
    fn error(&mut self, span: Span, msg: String) {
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

    fn ty(&self, l: LocalId) -> TyId {
        self.locals[l.0 as usize].ty
    }

    fn joins(&self, t: TyId) -> bool {
        self.p.types.joins(t)
    }

    fn body(&mut self, b: &'p Body, params: &[Param]) {
        self.locals = &b.locals;
        self.depth.clear();
        self.borrows.clear();
        self.lent.clear();
        self.loops.clear();
        self.loans.clear();
        self.scopes = vec![vec![]];
        for p in params {
            self.depth.insert(p.local, 0);
            if !p.moved && self.p.types.holds_resource(p.ty) {
                self.lent.insert(p.local);
            }
        }
        let mut st = State {
            slots: BTreeMap::new(),
            reachable: true,
        };
        self.block(&b.block, &mut st);
    }

    fn block(&mut self, b: &Block, st: &mut State) {
        let key = at(b);
        self.scopes.push(vec![]);
        for s in &b.stmts {
            self.stmt(s, st);
        }
        let end = b.stmts.last().map(|s| Span {
            lo: s.span.hi,
            ..s.span
        });
        let mine = self.scopes.pop().unwrap_or_default();
        if let Some(at) = end {
            self.scope_end(&mine, at, st, "its scope ends");
            self.touched(key, at, st);
            for s in &b.stmts {
                if let StmtKind::Let { local, .. } = &s.kind {
                    self.runs(&destructs(self.p, self.ty(*local)), at, st);
                }
            }
        }
    }

    /// Reports the thread locals in `ls` still running at `at`.
    fn scope_end(&mut self, ls: &[LocalId], at: Span, st: &State, how: &str) {
        if !st.reachable {
            return;
        }
        for &l in ls {
            if let Some(s) = st.slots.get(&l) {
                let what = if matches!(self.p.types.get(self.ty(l)), crate::types::Ty::Array(_)) {
                    "the threads in"
                } else {
                    "the thread in"
                };
                let n = self.name(l);
                match (s.status, s.maybe) {
                    (Status::Live, false) => self.error(
                        at,
                        format!("{} `{}` must be waited for or returned before {} (section 11.3)", what, n, how),
                    ),
                    (_, true) => self.error(
                        at,
                        format!("{} `{}` may still be running when {}; wait for it on every path (section 11.3)", what, n, how),
                    ),
                    _ => {}
                }
            }
        }
    }

    fn stmt(&mut self, s: &Stmt, st: &mut State) {
        self.clash = false;
        if let StmtKind::Close(l) = &s.kind {
            self.lent_gone(*l, "closed", s.span, st);
        }
        self.touched(at(s), s.span, st);
        match &s.kind {
            StmtKind::Let { local, init } => {
                let d = self.scopes.len();
                self.depth.insert(*local, d);
                if self.joins(self.ty(*local)) {
                    if let Some(last) = self.scopes.last_mut() {
                        last.push(*local);
                    }
                    self.taken.clear();
                    let status = match init {
                        Some(e) => {
                            let b = self.owned(e, st);
                            self.keep(*local, b, e.span);
                            if init_is_value(e) {
                                Status::Live
                            } else {
                                Status::Empty
                            }
                        }
                        None => Status::Empty,
                    };
                    st.slots.insert(
                        *local,
                        Slot {
                            status,
                            maybe: false,
                            loans: std::mem::take(&mut self.taken),
                        },
                    );
                } else if let Some(e) = init {
                    self.expr(e, st);
                }
            }
            StmtKind::Assign { place, value } => {
                if let Place::Local(l) = place {
                    if self.joins(self.ty(*l)) {
                        if let Some(sl) = st.slots.get(l).cloned() {
                            if st.reachable && (sl.status == Status::Live || sl.maybe) {
                                let n = self.name(*l);
                                self.error(
                                    s.span,
                                    format!("`{}` may still hold a running thread; wait for it before giving `{}` a new one (section 11.3)", n, n),
                                );
                            }
                        }
                        self.taken.clear();
                        let b = self.owned(value, st);
                        self.keep(*l, b, value.span);
                        st.slots.insert(
                            *l,
                            Slot {
                                status: Status::Live,
                                maybe: false,
                                loans: std::mem::take(&mut self.taken),
                            },
                        );
                        return;
                    }
                }
                self.place(place, st);
                self.expr(value, st);
                self.written(place, true, s.span, st);
            }
            StmtKind::AssignOp { place, value, .. } => {
                self.place(place, st);
                self.expr(value, st);
                self.written(place, false, s.span, st);
            }
            StmtKind::Expr(e) => {
                self.expr(e, st);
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
                self.expr(cond, st);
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
                            me.expr(c, st);
                        }
                    }
                    let head = st.clone();
                    me.block(body, st);
                    let cont = std::mem::replace(
                        &mut me.loops.last_mut().unwrap().continues,
                        State::dead(),
                    );
                    *st = join(st.clone(), cont);
                    if let Some(s) = step {
                        me.block(s, st);
                    }
                    if !*test_first {
                        if let Some(c) = cond {
                            me.expr(c, st);
                        }
                    }
                    if cond.is_some() {
                        join(head, st.clone())
                    } else {
                        State::dead()
                    }
                });
            }
            StmtKind::ForRange {
                start, end, body, ..
            } => {
                self.expr(start, st);
                self.expr(end, st);
                self.foreach(body, st);
            }
            StmtKind::ForString { string, body, .. } => {
                self.expr(string, st);
                self.foreach(body, st);
            }
            StmtKind::ForColl { coll, body, .. } => {
                self.expr(coll, st);
                self.foreach(body, st);
            }
            StmtKind::Break(n) | StmtKind::Continue(n)
                if (*n as usize) <= self.loops.len() && *n > 0 =>
            {
                let k = self.loops.len() - *n as usize;
                let from = self.loops[k].depth;
                let leaving: Vec<LocalId> = self.scopes[from.min(self.scopes.len())..]
                    .iter()
                    .flatten()
                    .copied()
                    .collect();
                let how = if matches!(s.kind, StmtKind::Break(_)) {
                    "`break` leaves its scope"
                } else {
                    "`continue` leaves its scope"
                };
                self.scope_end(&leaving, s.span, st, how);
                let lp = &mut self.loops[k];
                if matches!(s.kind, StmtKind::Break(_)) {
                    let b = std::mem::replace(&mut lp.breaks, State::dead());
                    lp.breaks = join(b, st.clone());
                } else {
                    let b = std::mem::replace(&mut lp.continues, State::dead());
                    lp.continues = join(b, st.clone());
                }
                *st = State::dead();
            }
            StmtKind::Break(_) | StmtKind::Continue(_) => *st = State::dead(),
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    if self.joins(e.ty) {
                        self.taken.clear();
                        if let Some((_, l)) = self.owned(e, st) {
                            let n = self.name(l);
                            self.error(
                                e.span,
                                format!("this thread uses `{}`, which belongs to this function, so it cannot be returned (section 11.3)", n),
                            );
                        }
                        let changes = self.taken.iter().any(|i| {
                            let l = &self.loans[*i].objects;
                            l.borrowed.iter().any(|b| !b.changed.is_empty())
                        });
                        if changes {
                            self.error(
                                e.span,
                                "this thread may change objects that can still be reached elsewhere, so it cannot be returned (section 11.1)".into(),
                            );
                        }
                    } else {
                        self.expr(e, st);
                    }
                }
                // Threads still running here are waited for on the way out.
                *st = State::dead();
            }
            StmtKind::Close(l) => self.runs(&destructs(self.p, self.ty(*l)), s.span, st),
            StmtKind::Echo(es) => {
                for e in es {
                    self.expr(e, st);
                }
            }
            StmtKind::Match(m) => self.match_(m, st),
            StmtKind::Check(c) => self.check(c, st),
            StmtKind::Lock { body, .. } => self.block(body, st),
            StmtKind::Select(arms) => {
                for a in arms {
                    match &a.kind {
                        SelectKind::Receive { guard, chan, .. } => {
                            if let Some(g) = guard {
                                self.expr(g, st);
                            }
                            self.expr(chan, st);
                        }
                        SelectKind::Send { guard, chan, value } => {
                            if let Some(g) = guard {
                                self.expr(g, st);
                            }
                            self.expr(chan, st);
                            self.expr(value, st);
                        }
                        SelectKind::Timeout(d) => self.expr(d, st),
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

    fn foreach(&mut self, body: &Block, st: &mut State) {
        self.looped(st, |me, st| {
            let head = st.clone();
            me.block(body, st);
            let cont =
                std::mem::replace(&mut me.loops.last_mut().unwrap().continues, State::dead());
            *st = join(st.clone(), cont);
            join(head, st.clone())
        });
    }

    fn looped(&mut self, st: &mut State, walk: impl Fn(&mut Self, &mut State) -> State) {
        let entry = st.clone();
        let mut out = State::dead();
        let mut cur = entry.clone();
        for round in 0..2 {
            self.loops.push(Loop {
                breaks: State::dead(),
                continues: State::dead(),
                depth: self.scopes.len(),
            });
            let mut s = cur.clone();
            let normal = walk(self, &mut s);
            let l = self.loops.pop().unwrap();
            out = join(normal, l.breaks);
            if round == 0 {
                cur = join(entry.clone(), s);
            }
        }
        *st = out;
    }

    fn match_(&mut self, m: &Match, st: &mut State) {
        self.expr(&m.subject, st);
        let mut out = State::dead();
        let mut has_default = false;
        for a in &m.arms {
            for v in &a.values {
                self.expr(v, st);
            }
            has_default |= a.values.is_empty();
            let mut s = st.clone();
            self.arm(&a.body, &mut s);
            out = join(out, s);
        }
        if !has_default {
            out = join(out, st.clone());
        }
        *st = out;
    }

    fn check(&mut self, c: &Check, st: &mut State) {
        if let Some(i) = &c.init {
            self.expr(i, st);
        }
        let mut out = State::dead();
        for a in &c.arms {
            let mut s = st.clone();
            self.arm(&a.body, &mut s);
            out = join(out, s);
        }
        *st = out;
    }

    fn arm(&mut self, body: &ArmBody, st: &mut State) {
        match body {
            ArmBody::Expr(e) => {
                self.expr(e, st);
                if e.ty == Types::NEVER {
                    *st = State::dead();
                }
            }
            ArmBody::Block(b) => self.block(b, st),
        }
    }

    fn place(&mut self, place: &Place, st: &mut State) {
        match place {
            Place::Local(_) | Place::Static(..) | Place::Deref(_) => {}
            Place::Field(inner, _) => self.place(inner, st),
            Place::Index { base, index, .. } => {
                self.place(base, st);
                self.expr(index, st);
            }
            Place::ObjField { obj, class, field } => {
                if let Some(mut x) = path_of(obj) {
                    x.path.push((*class, *field));
                    self.used_at(&x, obj.span, st);
                    self.in_path = true;
                }
                self.expr(obj, st)
            }
        }
    }

    // ------------------------------------------------------- running threads

    /// The threads that may run now: the variable each is in, and its loan.
    fn running(&self, st: &State) -> Vec<(LocalId, usize)> {
        if !st.reachable {
            return vec![];
        }
        st.slots
            .iter()
            .filter(|(_, s)| s.maybe || s.status == Status::Live)
            .flat_map(|(l, s)| s.loans.iter().map(|i| (*l, *i)))
            .collect()
    }

    /// The part of the program at address `x` runs: it must not change
    /// objects a running thread uses.
    fn touched(&mut self, x: At, span: Span, st: &State) {
        for (t, i) in self.running(st) {
            let l = &self.loans[i].objects;
            let hit = l
                .borrowed
                .iter()
                .find_map(|b| self.sharing.conflict(x, b).map(|c| (b.name.clone(), c)));
            let Some((name, (class, changed))) = hit else {
                continue;
            };
            let by = &self.p.fns[l.by.0 as usize].name;
            let cname = &self.p.classes[class.0 as usize].name;
            let via = if name.is_empty() || name == "this argument" {
                String::new()
            } else {
                format!(", lent through `{}`,", name)
            };
            let msg = if changed {
                format!("this may change a `{}` object{} that the thread in `{}` uses; wait for the thread first, or keep the object in a `shared` variable (section 11.1)", cname, via, self.name(t))
            } else {
                format!("this may use a `{}` object{} that the thread in `{}` may be changing (`{}`); wait for the thread first (section 11.1)", cname, via, self.name(t), by)
            };
            self.error(span, msg);
            return;
        }
    }

    /// Running `fs` here must not set a static a running thread reads, nor
    /// close what it is lent.
    fn runs(&mut self, fs: &[FnId], span: Span, st: &State) {
        for (t, i) in self.running(st) {
            let l = &self.loans[i];
            for &f in fs {
                let what = if f == self.eff.any {
                    "the function called here".to_string()
                } else {
                    format!("`{}`", self.p.fns[f.0 as usize].name)
                };
                let statics = &l.objects.statics;
                if let Some(s) = statics.iter().find(|s| self.eff.writes_static(f, **s)) {
                    let msg = format!("{} may change `{}`, which the thread in `{}` reads; wait for the thread first (section 11.1)", what, static_name(self.p, *s), self.name(t));
                    self.error(span, msg);
                    return;
                }
                let used = l.alone.iter().find_map(|x| match x.root {
                    Root::Static(s) if self.eff.reads_static(f, s) => Some(s),
                    _ => None,
                });
                if let Some(s) = used {
                    let msg = format!("{} may use `{}`, which is lent to the thread in `{}`; wait for the thread first (section 11.1)", what, static_name(self.p, s), self.name(t));
                    self.error(span, msg);
                    return;
                }
                if let Some(x) = l.lent.iter().find(|x| x.replaced_by(self.eff, f)) {
                    let msg = format!("{} may give `{}`, or what it is in, a new resource, which would close the one lent to the thread in `{}`; wait for the thread first (section 9.6)", what, x.name(self.p, self.locals), self.name(t));
                    self.error(span, msg);
                    return;
                }
            }
        }
    }

    /// `e` is a variable, or a field reached from one, that is used here.
    fn used(&mut self, e: &Expr, st: &State) {
        if let Some(x) = path_of(e) {
            self.used_at(&x, e.span, st);
        }
    }

    fn used_at(&mut self, x: &Lent, span: Span, st: &State) {
        let by = self
            .running(st)
            .into_iter()
            .find(|(_, i)| self.loans[*i].alone.iter().any(|y| y.overlaps(x)));
        if let Some((t, _)) = by {
            let (n, t) = (x.name(self.p, self.locals), self.name(t));
            self.clash = true;
            self.error(
                span,
                format!("`{}` is lent to the thread in `{}`, so it cannot be used before that thread is waited for; make it `shared` to use it in both (section 11.1)", n, t),
            );
        }
    }

    /// Local `l` is closed, moved or given a new value.
    fn lent_gone(&mut self, l: LocalId, what: &str, span: Span, st: &State) {
        let root = Root::Local(l);
        let by = self
            .running(st)
            .into_iter()
            .find(|(_, i)| self.loans[*i].lent.iter().any(|x| x.root == root));
        if let Some((t, _)) = by {
            let (n, t) = (self.name(l), self.name(t));
            self.error(
                span,
                format!("`{}` is lent to the thread in `{}`, so it cannot be {} before that thread is waited for (section 11.1)", n, t, what),
            );
        }
    }

    /// `place` is written; `whole` when it gets a new value.
    fn written(&mut self, place: &Place, whole: bool, span: Span, st: &State) {
        let mut root = place;
        while let Place::Field(b, _) | Place::Index { base: b, .. } = root {
            root = b;
        }
        match root {
            Place::Local(l) => {
                if whole && self.p.types.holds_resource(self.ty(*l)) {
                    self.lent_gone(*l, "given a new value", span, st);
                    self.runs(&destructs(self.p, self.ty(*l)), span, st);
                }
            }
            Place::Static(c, i) => {
                let s: StaticRef = (*c, *i);
                let by = self.running(st).into_iter().find(|(_, i)| {
                    let l = &self.loans[*i];
                    l.objects.statics.contains(&s)
                        || l.lent.iter().any(|x| x.root == Root::Static(s))
                });
                if let Some((t, _)) = by {
                    let (n, t) = (static_name(self.p, s), self.name(t));
                    self.error(
                        span,
                        format!("the thread in `{}` uses `{}`, so it cannot be changed before that thread is waited for (section 11.1)", t, n),
                    );
                }
            }
            Place::ObjField { class, field, .. } => {
                let t = self.p.classes[class.0 as usize].fields[*field].ty;
                if !whole || !self.p.types.holds_resource(t) {
                    return;
                }
                let f = (*class, *field);
                let by = self.running(st).into_iter().find_map(|(t, i)| {
                    let l = &self.loans[i].lent;
                    l.iter()
                        .find(|x| x.path.contains(&f))
                        .map(|x| (t, x.name(self.p, self.locals)))
                });
                if let Some((t, n)) = by {
                    let t = self.name(t);
                    self.error(
                        span,
                        format!("`{}` is lent to the thread in `{}`, so this field cannot be given a new resource before that thread is waited for (section 11.1)", n, t),
                    );
                }
                self.runs(&destructs(self.p, t), span, st);
            }
            Place::Deref(_) | Place::Field(..) | Place::Index { .. } => {}
        }
    }

    /// Notes what the thread made by `e` uses.
    fn lends(&mut self, e: &Expr, lent: Vec<Lent>, alone: Vec<Lent>) {
        let Some(objects) = self.sharing.started(e) else {
            return;
        };
        for (span, msg) in &objects.refused {
            self.error(*span, msg.clone());
        }
        let from = at(e);
        let i = match self.loans.iter().position(|l| l.from == from) {
            Some(i) => i,
            None => {
                self.loans.push(Loan {
                    from,
                    lent,
                    alone,
                    objects: objects.clone(),
                });
                self.loans.len() - 1
            }
        };
        self.taken.insert(i);
    }

    // ------------------------------------------------------- thread values

    /// A thread value that a variable, a `return` or an array takes over.
    /// Returns what it uses that the function owns.
    fn owned(&mut self, e: &Expr, st: &mut State) -> Borrow {
        let mut core = e;
        while let ExprKind::Coerce(x) | ExprKind::Narrow(x) = &core.kind {
            core = x;
        }
        match &core.kind {
            ExprKind::Local(l) if self.joins(self.ty(*l)) => {
                if let Some(s) = st.slots.get(l) {
                    self.taken.extend(s.loans.iter().copied());
                }
                self.take(*l, core.span, false, st);
                self.borrows.get(l).copied()
            }
            ExprKind::Spawn(f, args) => {
                let mut b: Borrow = None;
                let mut lent = vec![];
                let mut alone = vec![];
                for a in args {
                    self.expr(a, st);
                    let ls = lent_by(self.p, a);
                    for l in &ls {
                        let Root::Local(l) = l.root else { continue };
                        // A parameter's data belongs to the caller, but a
                        // thread that is returned would outlive what the
                        // caller knows it lends.
                        let d = self.depth.get(&l).copied().unwrap_or(0);
                        if b.is_none_or(|(x, _)| d > x) {
                            b = Some((d, l));
                        }
                    }
                    if only_one(self.p, a.ty) {
                        alone.extend(ls.iter().cloned());
                    }
                    lent.extend(ls);
                }
                if !self.clash {
                    self.touched(at(core), core.span, st);
                }
                if let Some(s) = self.eff.static_writes(*f).first() {
                    let n = static_name(self.p, *s);
                    self.error(
                        core.span,
                        format!("this thread may change `{}`, which other threads can use at the same time; pass it a `shared` variable and use `lock`, or give the result back through `wait` (section 11.1)", n),
                    );
                }
                let used = self.eff.static_reads(*f).into_iter().find(|(c, i)| {
                    only_one(self.p, self.p.classes[c.0 as usize].statics[*i].ty)
                });
                if let Some(s) = used {
                    let n = static_name(self.p, s);
                    self.error(
                        core.span,
                        format!("this thread may use the resource `{}`, which other threads can use at the same time; lend it to the thread as an argument, or make it `shared` (section 11.1)", n),
                    );
                }
                self.lends(core, lent, alone);
                b
            }
            _ => {
                self.expr(core, st);
                self.lends(core, vec![], vec![]);
                None
            }
        }
    }

    /// Notes that local `l` now holds threads that use `b`.
    fn keep(&mut self, l: LocalId, b: Borrow, span: Span) {
        let Some((bd, bl)) = b else {
            return;
        };
        let ld = self.depth.get(&l).copied().unwrap_or(0);
        if ld < bd || l.0 < bl.0 {
            let (n, m) = (self.name(l), self.name(bl));
            self.error(
                span,
                format!("`{}` outlives `{}`, which this thread uses; keep the thread in a variable declared where `{}` is (section 11.3)", n, m, m),
            );
        }
        let e = self.borrows.entry(l).or_insert((bd, bl));
        if bd > e.0 {
            *e = (bd, bl);
        }
    }

    /// Uses up the thread handle in `l`.
    fn take(&mut self, l: LocalId, span: Span, waited: bool, st: &mut State) {
        if !st.reachable {
            return;
        }
        let n = self.name(l);
        if let Some(s) = st.slots.get(&l).cloned() {
            match (s.status, s.maybe) {
                (Status::Done { at, waited }, maybe) => {
                    let how = if waited { "waited for" } else { "handed over" };
                    let msg = if maybe {
                        format!("the thread in `{}` may have been {} on line {} already; a thread is used once (section 11.2)", n, how, self.line(at))
                    } else {
                        format!("the thread in `{}` was {} on line {} already; a thread is used once (section 11.2)", n, how, self.line(at))
                    };
                    self.error(span, msg);
                }
                (Status::Empty, _) => {
                    self.error(span, format!("`{}` holds no thread here (section 11.2)", n));
                }
                (Status::Live, true) => {
                    self.error(
                        span,
                        format!("the thread in `{}` may have been used already; a thread is used once (section 11.2)", n),
                    );
                }
                (Status::Live, false) => {}
            }
        }
        st.slots.insert(
            l,
            Slot {
                status: Status::Done { at: span, waited },
                maybe: false,
                loans: BTreeSet::new(),
            },
        );
    }

    fn expr(&mut self, e: &Expr, st: &mut State) {
        if !std::mem::replace(&mut self.in_path, false) {
            self.used(e, st);
        }
        self.parts(e, st);
        // What `e` does itself comes after its parts.
        if self.clash {
            return;
        }
        self.touched(at(e), e.span, st);
        let mut fs = calls_of(self.p, e);
        fs.extend(self.eff.any_value(self.p, e));
        self.runs(&fs, e.span, st);
    }

    fn parts(&mut self, e: &Expr, st: &mut State) {
        match &e.kind {
            ExprKind::Wait(l) => {
                if let crate::types::Ty::Array(_) = self.p.types.get(self.ty(*l)) {
                    // Waiting on an array waits for every thread in it; the
                    // array may be filled again afterwards.
                    self.take(*l, e.span, true, st);
                } else {
                    self.take(*l, e.span, true, st);
                }
            }
            ExprKind::Local(l) if self.joins(self.ty(*l)) => {
                let n = self.name(*l);
                self.error(
                    e.span,
                    format!("a thread is only waited for, returned, handed to another variable or added to an array of threads, so `{}` cannot be used here (section 11.3)", n),
                );
            }
            ExprKind::Spawn(_, args) => {
                for a in args {
                    self.expr(a, st);
                }
                self.error(
                    e.span,
                    "this starts a thread that nothing waits for; keep it in a variable, add it to an array of threads, or return it (section 11.3)".into(),
                );
            }
            ExprKind::Coll(CollOp::Len | CollOp::IsEmpty, xs)
                if xs.len() == 1 && self.joins(xs[0].ty) => {}
            ExprKind::CollMut {
                place: Place::Local(arr),
                op: CollOp::Push,
                args,
            } if self.joins(self.ty(*arr)) => {
                self.taken.clear();
                for a in args {
                    let b = self.owned(a, st);
                    self.keep(*arr, b, a.span);
                }
                let more = std::mem::take(&mut self.taken);
                if let Some(s) = st.slots.get_mut(arr) {
                    // An array waited for is filled again.
                    if s.maybe || st.reachable {
                        s.status = Status::Live;
                    }
                    s.loans.extend(more);
                }
            }
            ExprKind::CollMut { place, args, .. } if self.place_joins(place) => {
                self.error(
                    e.span,
                    "an array of threads can only have threads added with `push`; wait for it to get their results (section 11.3)".into(),
                );
                for a in args {
                    self.expr(a, st);
                }
            }
            ExprKind::Move(x) => {
                self.expr(x, st);
                let mut inner = &**x;
                while let ExprKind::Coerce(y) | ExprKind::Narrow(y) = &inner.kind {
                    inner = y;
                }
                if let ExprKind::Local(l) = inner.kind {
                    self.lent_gone(l, "moved", e.span, st);
                }
            }
            ExprKind::IncDec { place, .. } | ExprKind::CollMut { place, .. } => {
                let mut kids = vec![];
                children(e, &mut |x| kids.push(x));
                for k in kids {
                    self.expr(k, st);
                }
                self.written(place, false, e.span, st);
            }
            // Only one side of a choice runs.
            ExprKind::Binary {
                op: BinaryOp::And | BinaryOp::Or,
                lhs: a,
                rhs: b,
                ..
            }
            | ExprKind::Coalesce(a, b) => {
                self.expr(a, st);
                let mut s = st.clone();
                self.expr(b, &mut s);
                *st = join(st.clone(), s);
            }
            ExprKind::Ternary(c, a, b) => {
                self.expr(c, st);
                let mut s = st.clone();
                self.expr(a, &mut s);
                self.expr(b, st);
                *st = join(s, st.clone());
            }
            ExprKind::LockTry { timeout, body, .. } => {
                if let Some(t) = timeout {
                    self.expr(t, st);
                }
                let mut b = st.clone();
                self.block(body, &mut b);
                *st = join(st.clone(), b);
            }
            ExprKind::Match(m) => self.match_(m, st),
            ExprKind::Check(c) => self.check(c, st),
            ExprKind::ObjField(x, ..) | ExprKind::Coerce(x) | ExprKind::Narrow(x) => {
                self.in_path = path_of(e).is_some();
                self.expr(x, st);
            }
            _ => {
                let mut kids = vec![];
                children(e, &mut |x| kids.push(x));
                for k in kids {
                    self.expr(k, st);
                }
            }
        }
    }

    fn place_joins(&self, place: &Place) -> bool {
        match place {
            Place::Local(l) => self.joins(self.ty(*l)),
            _ => false,
        }
    }
}

/// Whether only one thread at a time may use a value of type `t`: a
/// resource, whose state may also be outside the program.
fn only_one(p: &Program, t: TyId) -> bool {
    p.types.holds_resource(t) && p.types.handle_of(t).is_none()
}

/// The variable or static `e` reads, or a field reached from one.
fn path_of(e: &Expr) -> Option<Lent> {
    match &e.kind {
        ExprKind::Local(l) => Some(Lent {
            root: Root::Local(*l),
            path: vec![],
        }),
        ExprKind::Static(c, i) => Some(Lent {
            root: Root::Static((*c, *i)),
            path: vec![],
        }),
        ExprKind::ObjField(x, c, i) => {
            let mut l = path_of(x)?;
            l.path.push((*c, *i));
            Some(l)
        }
        ExprKind::Coerce(x) | ExprKind::Narrow(x) => path_of(x),
        _ => None,
    }
}

/// Whether a `Let` initializer gives a thread rather than `undefined`.
fn init_is_value(e: &Expr) -> bool {
    !matches!(e.kind, ExprKind::Undefined)
}

fn children<'e>(e: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    match &e.kind {
        ExprKind::Interp(parts) => {
            for p in parts {
                if let InterpPart::Value(v) = p {
                    f(v);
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
        | ExprKind::ObjField(x, ..) => f(x),
        ExprKind::Binary { lhs, rhs, .. }
        | ExprKind::Concat(lhs, rhs)
        | ExprKind::Coalesce(lhs, rhs) => {
            f(lhs);
            f(rhs);
        }
        ExprKind::Ternary(a, b, c) => {
            f(a);
            f(b);
            f(c);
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
        | ExprKind::Sync(_, xs) => xs.iter().for_each(|x| f(x)),
        ExprKind::CallValue(c, xs) => {
            f(c);
            xs.iter().for_each(|x| f(x));
        }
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
