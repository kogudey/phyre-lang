//! Objects that two threads may reach at the same time (sections 11.1,
//! 11.4, 12.4 and 12.6).
//!
//! A thread borrows the class objects it is given until it is waited for,
//! and neither side may change them meanwhile. What is inside a `shared`
//! variable may be changed, but only by reaching it through the `lock`.
//! This pass works out, for each function, which of its values may reach
//! the same objects and which classes of objects it may change through
//! each parameter.
//!
//! Values are put in groups: an assignment, a field, an element or a call
//! that may connect two values joins their groups, whatever the order of
//! the statements. A group knows the classes of the objects that may be
//! changed through it. A call joins the groups of its arguments as the
//! called function joins its parameters, so functions are gone through
//! again until nothing changes. Whatever cannot be followed, such as the
//! call of a function value, joins everything it is given.
//!
//! The result is read by `joins`, which knows where each thread runs.

use crate::effects::{calls_of, destructs, Effects, StaticRef};
use crate::hir::*;
use crate::types::{ClassId, Handle, Ty, TyId};
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::span::Span;
use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

type Classes = BTreeSet<ClassId>;

/// Objects an expression or statement reads or changes by itself.
pub(crate) struct Access {
    group: Group,
    reads: Rc<Classes>,
    writes: Classes,
}

/// A group of values in one function, when its body has been gone through.
#[derive(Clone, Copy, PartialEq)]
struct Group {
    id: usize,
    /// Holds a parameter or something static, so it may reach the same
    /// objects as any other such group.
    outside: bool,
}

/// What a running thread may reach that the function can reach as well.
#[derive(Clone)]
pub(crate) struct Borrowed {
    group: Group,
    /// The classes of the objects; the function must not change them.
    classes: Rc<Classes>,
    /// Those the thread may change; the function must not use them.
    pub changed: Classes,
    /// How the source names it.
    pub name: String,
}

/// A thread that starts, or comes back from a call.
#[derive(Clone)]
pub(crate) struct Started {
    /// The function it runs, or the one that gave it.
    pub by: FnId,
    pub borrowed: Vec<Borrowed>,
    /// The statics it may read.
    pub statics: Rc<BTreeSet<StaticRef>>,
    /// Why it must not start.
    pub refused: Vec<(Span, String)>,
}

#[derive(Default)]
pub(crate) struct Sharing {
    /// By expression, statement or block.
    access: HashMap<At, Vec<Access>>,
    started: HashMap<At, Started>,
    pub diags: Vec<Diagnostic>,
}

/// Names a part of the program by its address, which does not change while
/// the passes run, and its type, since a statement can start at the same
/// address as its first expression.
pub(crate) type At = (usize, TypeId);

pub(crate) fn at<T: 'static>(x: &T) -> At {
    (x as *const T as usize, TypeId::of::<T>())
}

impl Sharing {
    pub fn of(p: &Program, eff: &Effects) -> Sharing {
        let mut out = Sharing::default();
        let uses = |b: &Body| {
            b.locals
                .iter()
                .any(|l| matches!(p.types.handle_of(l.ty), Some((Handle::Shared, _))))
        };
        let mut threads = uses(&p.main) || p.fns.iter().any(|f| uses(&f.body));
        for b in p.fns.iter().map(|f| &f.body).chain([&p.main]) {
            crate::statics::walk_stmts(
                &b.block,
                &mut |e| threads |= matches!(e.kind, ExprKind::Spawn(..)),
                &mut |_, _| {},
            );
        }
        if !threads {
            return out;
        }
        let leaks = crate::setup::leaks(p);
        let mut all = All {
            p,
            eff,
            reach: HashMap::new(),
            every: Rc::new((0..p.classes.len()).map(|i| ClassId(i as u32)).collect()),
            sums: p.fns.iter().map(|f| Summary::new(f.params.len())).collect(),
            statics: HashMap::new(),
            any: Classes::new(),
            quiet_ctor: p
                .classes
                .iter()
                .map(|c| c.ctor)
                .filter(|f| !leaks.contains(&(*f, 0)))
                .collect(),
        };
        loop {
            let mut grew = false;
            for (i, f) in p.fns.iter().enumerate() {
                if f.no_body {
                    continue;
                }
                let mut w = Walk::new(&mut all, &f.body, &f.params, Some(FnId(i as u32)));
                w.block(&f.body.block);
                let s = w.summary();
                if s != all.sums[i] {
                    if eff.values.contains(&FnId(i as u32)) {
                        for m in &s.changed {
                            all.any.extend(m.iter().copied());
                        }
                    }
                    all.sums[i] = s;
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        for (i, f) in p.fns.iter().enumerate() {
            if !f.no_body {
                let mut w = Walk::new(&mut all, &f.body, &f.params, Some(FnId(i as u32)));
                w.block(&f.body.block);
                w.finish(&mut out);
            }
        }
        let mut w = Walk::new(&mut all, &p.main, &[], None);
        w.block(&p.main.block);
        w.finish(&mut out);
        out
    }

    pub fn started(&self, e: &Expr) -> Option<&Started> {
        self.started.get(&at(e))
    }

    /// Why what happens at `x` cannot go on while a thread has `b`:
    /// the class of an object both may reach, and whether it is changed
    /// here rather than there.
    pub fn conflict(&self, x: At, b: &Borrowed) -> Option<(ClassId, bool)> {
        for a in self.access.get(&x)? {
            if a.group.id != b.group.id && !(a.group.outside && b.group.outside) {
                continue;
            }
            let mine = a
                .writes
                .iter()
                .find(|c| b.classes.contains(c) || b.changed.contains(c));
            if let Some(c) = mine {
                return Some((*c, true));
            }
            if let Some(c) = b.changed.iter().find(|c| a.reads.contains(c)) {
                return Some((*c, false));
            }
        }
        None
    }
}

/// What a function does with the objects its parameters reach.
#[derive(Clone, PartialEq)]
struct Summary {
    /// The group of each parameter, then of the result, then of what is
    /// static; a group is named by its first member.
    groups: Vec<usize>,
    /// For each of those, the classes changed through its group.
    changed: Vec<Classes>,
}

impl Summary {
    fn new(params: usize) -> Summary {
        Summary {
            groups: (0..params + 2).collect(),
            changed: vec![Classes::new(); params + 2],
        }
    }
}

struct All<'p> {
    p: &'p Program,
    eff: &'p Effects,
    reach: HashMap<TyId, Rc<Classes>>,
    every: Rc<Classes>,
    sums: Vec<Summary>,
    /// The classes each function may reach through static properties.
    statics: HashMap<FnId, Rc<Classes>>,
    /// What the call of a function value may change.
    any: Classes,
    /// Constructors that keep `this` to themselves, so what they set on it
    /// is no change that another thread could see.
    quiet_ctor: BTreeSet<FnId>,
}

impl All<'_> {
    fn statics(&mut self, f: FnId) -> Rc<Classes> {
        if let Some(r) = self.statics.get(&f) {
            return r.clone();
        }
        let mut out = Classes::new();
        for (c, i) in self.eff.static_reads(f) {
            let t = self.p.classes[c.0 as usize].statics[i].ty;
            out.extend(self.reach(t).iter().copied());
        }
        let r = Rc::new(out);
        self.statics.insert(f, r.clone());
        r
    }

    /// The classes of the objects a value of type `t` may reach, with
    /// their subclasses and parents.
    fn reach(&mut self, t: TyId) -> Rc<Classes> {
        if let Some(r) = self.reach.get(&t) {
            return r.clone();
        }
        let p = self.p;
        let mut out = Classes::new();
        let mut seen = BTreeSet::new();
        let mut types = vec![t];
        let mut all = false;
        while let Some(t) = types.pop() {
            if !seen.insert(t) {
                continue;
            }
            let mut classes: Vec<ClassId> = vec![];
            match p.types.get(t) {
                Ty::Class(c) => classes.push(*c),
                Ty::Iface(i) => classes.extend(
                    (0..p.classes.len())
                        .filter(|&k| p.classes[k].itabs.iter().any(|(x, _)| x == i))
                        .map(|k| ClassId(k as u32)),
                ),
                Ty::Func(..) => all = true,
                Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) | Ty::Handle(_, e) => types.push(*e),
                Ty::Map(k, v) => types.extend([*k, *v]),
                Ty::Union(ms) => types.extend(ms.iter().copied()),
                Ty::Record(r) => types.extend(p.records[r.0 as usize].fields.iter().map(|f| f.ty)),
                _ => {}
            }
            while let Some(c) = classes.pop() {
                if !out.insert(c) {
                    continue;
                }
                let cl = &p.classes[c.0 as usize];
                types.extend(cl.fields.iter().map(|f| f.ty));
                classes.extend(cl.parent);
                classes.extend(
                    (0..p.classes.len())
                        .filter(|&k| p.classes[k].parent == Some(c))
                        .map(|k| ClassId(k as u32)),
                );
            }
        }
        let r = if all { self.every.clone() } else { Rc::new(out) };
        self.reach.insert(t, r.clone());
        r
    }
}

/// A thread's argument, before the groups are known.
struct Given {
    node: usize,
    classes: Rc<Classes>,
    changed: Classes,
    name: String,
    span: Span,
    /// Handed over with `move`, or made for the call: the local that held
    /// it, if any.
    given_away: Option<Option<LocalId>>,
    resource: bool,
}

struct Walk<'a, 'p> {
    all: &'a mut All<'p>,
    p: &'p Program,
    body: &'p Body,
    params: &'p [Param],
    fid: Option<FnId>,
    /// The parent of each node; locals come first, then the result, then
    /// what is static, then values made in expressions.
    up: Vec<usize>,
    changed: Vec<Classes>,
    /// The joins made, in order, to find where a group went wrong.
    log: Vec<(usize, usize, Span)>,
    span: Span,
    /// The locals declared inside a `lock` block, and those whose value is
    /// moved into a `shared` variable.
    inside: BTreeSet<LocalId>,
    moved_in: BTreeSet<LocalId>,
    /// The `shared` variables locked here, and whether only for reading.
    locks: Vec<(LocalId, bool)>,
    access: Vec<(At, usize, Rc<Classes>, Classes)>,
    started: Vec<(At, FnId, Vec<Given>)>,
    /// Changes made inside `lock read`.
    read_locked: Vec<(usize, Vec<LocalId>, Span)>,
}

impl<'a, 'p> Walk<'a, 'p> {
    fn new(
        all: &'a mut All<'p>,
        body: &'p Body,
        params: &'p [Param],
        fid: Option<FnId>,
    ) -> Walk<'a, 'p> {
        let n = body.locals.len() + 2;
        Walk {
            p: all.p,
            all,
            body,
            params,
            fid,
            up: (0..n).collect(),
            changed: vec![Classes::new(); n],
            log: vec![],
            span: Span::default(),
            inside: BTreeSet::new(),
            moved_in: BTreeSet::new(),
            locks: vec![],
            access: vec![],
            started: vec![],
            read_locked: vec![],
        }
    }

    fn ret(&self) -> usize {
        self.body.locals.len()
    }

    fn global(&self) -> usize {
        self.body.locals.len() + 1
    }

    fn find(&self, mut n: usize) -> usize {
        while self.up[n] != n {
            n = self.up[n];
        }
        n
    }

    fn join(&mut self, a: usize, b: usize) {
        self.log.push((a, b, self.span));
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        let (to, from) = (a.min(b), a.max(b));
        self.up[from] = to;
        let m = std::mem::take(&mut self.changed[from]);
        self.changed[to].extend(m);
    }

    fn join_to(&mut self, a: usize, b: Option<usize>) {
        if let Some(b) = b {
            self.join(a, b);
        }
    }

    fn fresh(&mut self) -> usize {
        self.up.push(self.up.len());
        self.changed.push(Classes::new());
        self.up.len() - 1
    }

    fn carries(&mut self, t: TyId) -> bool {
        !self.all.reach(t).is_empty()
    }

    fn local(&mut self, l: LocalId) -> Option<usize> {
        let t = self.body.locals[l.0 as usize].ty;
        self.carries(t).then_some(l.0 as usize)
    }

    /// Objects of the classes `writes` change in the group of `n`, at `x`.
    fn change(&mut self, x: At, n: usize, writes: Classes) {
        if writes.is_empty() {
            return;
        }
        let r = self.find(n);
        self.changed[r].extend(writes.iter().copied());
        let locked: Vec<LocalId> = self.locks.iter().filter(|l| l.1).map(|l| l.0).collect();
        if !locked.is_empty() {
            self.read_locked.push((n, locked, self.span));
        }
        self.access.push((x, n, Rc::new(Classes::new()), writes));
    }

    fn summary(&self) -> Summary {
        let ends: Vec<usize> = self
            .params
            .iter()
            .map(|p| p.local.0 as usize)
            .chain([self.ret(), self.global()])
            .map(|n| self.find(n))
            .collect();
        Summary {
            groups: ends
                .iter()
                .map(|r| ends.iter().position(|x| x == r).unwrap_or(0))
                .collect(),
            changed: ends.iter().map(|r| self.changed[*r].clone()).collect(),
        }
    }

    // ------------------------------------------------------- statements

    fn block(&mut self, b: &'p Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
        // The resources declared here close at the end.
        for s in &b.stmts {
            if let StmtKind::Let { local, .. } = &s.kind {
                self.closes(at(b), *local);
            }
        }
    }

    /// The `destruct` blocks that run when `l` is closed, at `x`.
    fn closes(&mut self, x: At, l: LocalId) {
        let t = self.body.locals[l.0 as usize].ty;
        for f in destructs(self.p, t) {
            let n = self.local(l);
            self.apply(x, f, &[n], None);
        }
    }

    fn declare(&mut self, l: LocalId, v: Option<usize>) {
        if !self.locks.is_empty() {
            self.inside.insert(l);
        }
        if let Some(n) = self.local(l) {
            self.join_to(n, v);
        }
    }

    fn moves_into(&mut self, shared: LocalId, e: &Expr) {
        if let ExprKind::Move(x) = &strip(e).kind {
            if let ExprKind::Local(l) = strip(x).kind {
                let t = self.body.locals[shared.0 as usize].ty;
                if matches!(self.p.types.handle_of(t), Some((Handle::Shared, _))) {
                    self.moved_in.insert(l);
                }
            }
        }
    }

    fn stmt(&mut self, s: &'p Stmt) {
        self.span = s.span;
        match &s.kind {
            StmtKind::Let { local, init } => {
                let v = init.as_ref().and_then(|e| self.value(e));
                self.span = s.span;
                if let Some(e) = init {
                    self.moves_into(*local, e);
                }
                self.declare(*local, v);
            }
            StmtKind::Assign { place, value } => {
                let v = self.value(value);
                self.span = s.span;
                if let Place::Deref(l) = place {
                    self.moves_into(*l, value);
                }
                let n = self.written(at(s), place);
                if let (Some(n), Some(v)) = (n, v) {
                    self.join(n, v);
                }
            }
            StmtKind::AssignOp { place, value, .. } => {
                self.value(value);
                self.span = s.span;
                self.written(at(s), place);
            }
            StmtKind::Expr(e) => {
                self.value(e);
            }
            StmtKind::Block(b) => self.block(b),
            StmtKind::If {
                cond,
                then,
                otherwise,
            } => {
                self.value(cond);
                self.block(then);
                if let Some(b) = otherwise {
                    self.block(b);
                }
            }
            StmtKind::Loop {
                cond, body, step, ..
            } => {
                if let Some(c) = cond {
                    self.value(c);
                }
                self.block(body);
                if let Some(b) = step {
                    self.block(b);
                }
            }
            StmtKind::ForRange {
                start, end, body, ..
            } => {
                self.value(start);
                self.value(end);
                self.block(body);
            }
            StmtKind::ForString { string, body, .. } => {
                self.value(string);
                self.block(body);
            }
            StmtKind::ForColl {
                var,
                key,
                coll,
                body,
            } => {
                let v = self.value(coll);
                self.span = s.span;
                self.declare(*var, v);
                if let Some(k) = key {
                    self.declare(*k, v);
                }
                self.block(body);
            }
            StmtKind::Break(_) | StmtKind::Continue(_) => {}
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    let v = self.value(e);
                    self.span = s.span;
                    let r = self.ret();
                    self.join_to(r, v);
                }
            }
            StmtKind::Close(l) => self.closes(at(s), *l),
            StmtKind::Echo(es) => {
                for e in es {
                    self.value(e);
                }
            }
            StmtKind::Match(m) => {
                self.match_(m);
            }
            StmtKind::Check(c) => {
                self.check(c);
            }
            StmtKind::Lock {
                targets,
                read,
                body,
            } => self.locked(targets, *read, body),
            StmtKind::Select(arms) => {
                for a in arms {
                    match &a.kind {
                        SelectKind::Receive { guard, chan, bind } => {
                            if let Some(g) = guard {
                                self.value(g);
                            }
                            let v = self.value(chan);
                            if let Some(l) = bind {
                                self.declare(*l, v);
                            }
                        }
                        SelectKind::Send { guard, chan, value } => {
                            if let Some(g) = guard {
                                self.value(g);
                            }
                            let c = self.value(chan);
                            let v = self.value(value);
                            if let Some(c) = c {
                                self.join_to(c, v);
                            }
                        }
                        SelectKind::Timeout(x) => {
                            self.value(x);
                        }
                        SelectKind::Default => {}
                    }
                    self.block(&a.body);
                }
            }
        }
    }

    fn locked(&mut self, targets: &[LocalId], read: bool, body: &'p Block) {
        let n = self.locks.len();
        self.locks.extend(targets.iter().map(|l| (*l, read)));
        self.block(body);
        self.locks.truncate(n);
    }

    fn match_(&mut self, m: &'p Match) -> Option<usize> {
        self.value(&m.subject);
        let mut out = None;
        for a in &m.arms {
            for v in &a.values {
                self.value(v);
            }
            let v = self.arm(&a.body);
            out = self.both(out, v);
        }
        out
    }

    fn check(&mut self, c: &'p Check) -> Option<usize> {
        if let Some(i) = &c.init {
            let v = self.value(i);
            self.declare(c.local, v);
        }
        let mut out = None;
        for a in &c.arms {
            let v = self.arm(&a.body);
            out = self.both(out, v);
        }
        out
    }

    fn arm(&mut self, a: &'p ArmBody) -> Option<usize> {
        match a {
            ArmBody::Expr(e) => self.value(e),
            ArmBody::Block(b) => {
                self.block(b);
                None
            }
        }
    }

    fn both(&mut self, a: Option<usize>, b: Option<usize>) -> Option<usize> {
        match (a, b) {
            (Some(a), Some(b)) => {
                self.join(a, b);
                Some(a)
            }
            _ => a.or(b),
        }
    }

    // ------------------------------------------------------- places

    /// The group of what `pl` holds.
    fn place(&mut self, pl: &'p Place) -> Option<usize> {
        match pl {
            Place::Local(l) | Place::Deref(l) => self.local(*l),
            Place::Static(..) => Some(self.global()),
            Place::Field(inner, _) => self.place(inner),
            Place::Index { base, index, .. } => {
                let k = self.value(index);
                let b = self.place(base);
                if let (Some(b), Some(k)) = (b, k) {
                    self.join(b, k);
                }
                b
            }
            Place::ObjField { obj, .. } => self.value(obj),
        }
    }

    /// `pl` gets a new value, or part of it does, at `x`: the object it is
    /// in changes.
    fn written(&mut self, x: At, pl: &'p Place) -> Option<usize> {
        let n = self.place(pl);
        let mut root = pl;
        while let Place::Field(b, _) | Place::Index { base: b, .. } = root {
            root = b;
        }
        if let (Place::ObjField { obj, class, .. }, Some(n)) = (root, n) {
            let this = self.params.first().map(|p| p.local);
            let own = self.fid.is_some_and(|f| self.all.quiet_ctor.contains(&f))
                && matches!(strip(obj).kind, ExprKind::Local(l) if Some(l) == this);
            if !own {
                self.change(x, n, [*class].into());
            }
        }
        n
    }

    // ------------------------------------------------------- values

    /// Goes through `e`; gives the group of the objects it may reach, or
    /// `None` when its type holds no object.
    fn value(&mut self, e: &'p Expr) -> Option<usize> {
        self.span = e.span;
        let v = self.inner(e);
        self.span = e.span;
        if self.carries(e.ty) {
            Some(v.unwrap_or_else(|| self.fresh()))
        } else {
            None
        }
    }

    fn many(&mut self, es: impl IntoIterator<Item = &'p Expr>) -> Option<usize> {
        let mut out = None;
        for e in es {
            let v = self.value(e);
            out = self.both(out, v);
        }
        out
    }

    fn inner(&mut self, e: &'p Expr) -> Option<usize> {
        match &e.kind {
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
            | ExprKind::Zero
            | ExprKind::FnRef(_) => None,
            ExprKind::Local(l) | ExprKind::Deref(l) | ExprKind::Wait(l) => self.local(*l),
            ExprKind::Static(..) => Some(self.global()),
            ExprKind::Interp(ps) => self.many(ps.iter().filter_map(|p| match p {
                InterpPart::Value(v) => Some(v),
                InterpPart::Text(_) => None,
            })),
            ExprKind::Unary(_, x)
            | ExprKind::Is(x, _)
            | ExprKind::Field(x, _)
            | ExprKind::Try(x)
            | ExprKind::Fill(x)
            | ExprKind::Move(x)
            | ExprKind::Coerce(x)
            | ExprKind::Narrow(x) => self.value(x),
            ExprKind::ObjField(x, c, _) => {
                let n = self.value(x);
                if let Some(n) = n {
                    let reads = Rc::new([*c].into());
                    self.access.push((at(e), n, reads, Classes::new()));
                }
                n
            }
            ExprKind::Binary { lhs, rhs, .. } | ExprKind::Concat(lhs, rhs) => {
                self.value(lhs);
                self.value(rhs);
                None
            }
            ExprKind::Coalesce(a, b) => self.many([&**a, &**b]),
            ExprKind::Ternary(c, a, b) => {
                self.value(c);
                self.many([&**a, &**b])
            }
            ExprKind::Array(xs)
            | ExprKind::Set(xs)
            | ExprKind::Record(_, xs)
            | ExprKind::Builtin(_, xs)
            | ExprKind::Sync(_, xs)
            | ExprKind::Closure { captures: xs, .. } => self.many(xs),
            ExprKind::Map(ps) => self.many(ps.iter().flat_map(|(k, v)| [k, v])),
            ExprKind::With(x, cs) => {
                let a = self.value(x);
                let b = self.many(cs.iter().map(|(_, v)| v));
                self.both(a, b)
            }
            ExprKind::Index { object, index, .. } => {
                self.value(index);
                self.value(object)
            }
            ExprKind::Match(m) => self.match_(m),
            ExprKind::Check(c) => self.check(c),
            ExprKind::LockTry {
                targets,
                read,
                timeout,
                body,
            } => {
                if let Some(t) = timeout {
                    self.value(t);
                }
                self.locked(targets, *read, body);
                None
            }
            ExprKind::IncDec { place, .. } | ExprKind::PlaceAddr(place) => {
                self.written(at(e), place);
                None
            }
            ExprKind::CollMut { place, args, .. } => {
                let a = self.many(args);
                let n = self.written(at(e), place);
                let n = self.both(n, a);
                self.unknown_call(e, n);
                for f in calls_of(self.p, e) {
                    self.apply(at(e), f, &[n, n], None);
                }
                n
            }
            ExprKind::Coll(_, xs) => {
                let n = self.many(xs);
                self.unknown_call(e, n);
                for f in calls_of(self.p, e) {
                    self.apply(at(e), f, &[n, n], None);
                }
                n
            }
            ExprKind::CallValue(f, xs) => {
                let a = self.value(f);
                let b = self.many(xs);
                let n = self.both(a, b);
                self.unknown_call(e, n);
                Some(self.global())
            }
            ExprKind::New(_, xs) => {
                let n = self.fresh();
                let mut args = vec![Some(n)];
                for x in xs {
                    args.push(self.value(x));
                }
                self.calls(e, &args, None);
                Some(n)
            }
            ExprKind::Call(_, xs)
            | ExprKind::Virtual { args: xs, .. }
            | ExprKind::IfaceCall { args: xs, .. } => {
                let args: Vec<Option<usize>> = xs.iter().map(|x| self.value(x)).collect();
                let ret = self.carries(e.ty).then(|| self.fresh());
                self.calls(e, &args, ret);
                if self.p.types.joins(e.ty) {
                    // A thread that comes back may still use the arguments.
                    if let ExprKind::Call(f, _) = &e.kind {
                        self.starts(at(e), *f, xs, &args, e.span, true);
                    }
                }
                ret
            }
            ExprKind::Spawn(f, xs) => {
                let args: Vec<Option<usize>> = xs.iter().map(|x| self.value(x)).collect();
                let ret = self.carries(e.ty).then(|| self.fresh());
                // What the thread changes is checked against `Started`.
                let n = self.access.len();
                self.apply(at(e), *f, &args, ret);
                self.access.truncate(n);
                // For the threads that run already it is a use of what it
                // is given; what is `shared` has its own lock.
                for (i, (x, a)) in xs.iter().zip(&args).enumerate() {
                    if let (Some(a), None | Some((Handle::Channel, _))) =
                        (a, self.p.types.handle_of(x.ty))
                    {
                        let reads = self.all.reach(x.ty);
                        let changed = &self.all.sums[f.0 as usize].changed[i];
                        let writes = changed.intersection(&reads).copied().collect();
                        self.access.push((at(e), *a, reads, writes));
                    }
                }
                self.starts(at(e), *f, xs, &args, e.span, false);
                ret
            }
        }
    }

    /// `e` calls a function value with what is in the group of `n`.
    fn unknown_call(&mut self, e: &Expr, n: Option<usize>) {
        if self.all.eff.any_value(self.p, e).is_none() {
            return;
        }
        let g = self.global();
        self.join_to(g, n);
        let w = self.all.any.clone();
        self.access.push((at(e), g, self.all.every.clone(), Classes::new()));
        self.change(at(e), g, w);
    }

    fn calls(&mut self, e: &'p Expr, args: &[Option<usize>], ret: Option<usize>) {
        let xs: &[Expr] = match &e.kind {
            ExprKind::Call(_, xs)
            | ExprKind::Virtual { args: xs, .. }
            | ExprKind::IfaceCall { args: xs, .. } => xs,
            _ => &[],
        };
        for (x, a) in xs.iter().zip(args) {
            if let Some(a) = a {
                let reads = self.all.reach(x.ty);
                self.access.push((at(e), *a, reads, Classes::new()));
            }
        }
        for f in calls_of(self.p, e) {
            let reads = self.all.statics(f);
            if !reads.is_empty() {
                let g = self.global();
                self.access.push((at(e), g, reads, Classes::new()));
            }
            self.apply(at(e), f, args, ret);
        }
        self.unknown_call(e, None);
    }

    /// `f` runs at `x`: joins the arguments as it joins its parameters.
    fn apply(&mut self, x: At, f: FnId, args: &[Option<usize>], ret: Option<usize>) {
        let s = self.all.sums[f.0 as usize].clone();
        let n = s.groups.len() - 2;
        let node = |me: &Walk, i: usize| -> Option<usize> {
            if i < n {
                args.get(i).copied().flatten()
            } else if i == n {
                ret
            } else {
                Some(me.global())
            }
        };
        let mut first: BTreeMap<usize, usize> = BTreeMap::new();
        for (i, g) in s.groups.iter().enumerate() {
            let Some(a) = node(self, i) else { continue };
            match first.get(g) {
                Some(b) => self.join(*b, a),
                None => {
                    first.insert(*g, a);
                    self.change(x, a, s.changed[i].clone());
                }
            }
        }
    }

    /// A thread running `f` starts at `x`, or comes back from a call of
    /// `f`, with `args`.
    fn starts(
        &mut self,
        x: At,
        f: FnId,
        exprs: &'p [Expr],
        args: &[Option<usize>],
        span: Span,
        back: bool,
    ) {
        let s = self.all.sums[f.0 as usize].clone();
        let mut given = vec![];
        for (i, (e, n)) in exprs.iter().zip(args).enumerate() {
            let Some(n) = *n else { continue };
            // Reached only inside `lock`, or not an object.
            if let Some((Handle::Shared | Handle::Atomic, _)) = self.p.types.handle_of(e.ty) {
                continue;
            }
            let classes = self.all.reach(e.ty);
            let changed: Classes = if back {
                Classes::new()
            } else {
                s.changed[i].intersection(&classes).copied().collect()
            };
            let core = strip(e);
            let given_away = match &core.kind {
                ExprKind::Move(y) => Some(match strip(y).kind {
                    ExprKind::Local(l) => Some(l),
                    _ => None,
                }),
                ExprKind::New(..)
                | ExprKind::Call(..)
                | ExprKind::Virtual { .. }
                | ExprKind::IfaceCall { .. }
                | ExprKind::Array(_)
                | ExprKind::Map(_)
                | ExprKind::Set(_)
                | ExprKind::Closure { .. } => Some(None),
                _ => None,
            };
            given.push(Given {
                node: n,
                classes,
                changed,
                name: shown(self.p, self.body, core),
                span: e.span,
                given_away,
                resource: self.p.types.holds_resource(e.ty)
                    && self.p.types.handle_of(e.ty).is_none(),
            });
        }
        // What it reaches through static properties.
        let classes = self.all.statics(f);
        let g = self.global();
        let changed = s.changed[s.groups.len() - 1].clone();
        if !classes.is_empty() {
            given.push(Given {
                node: g,
                classes,
                changed: if back { Classes::new() } else { changed },
                name: String::new(),
                span,
                given_away: None,
                resource: false,
            });
        }
        self.started.push((x, f, given));
    }

    // ------------------------------------------------------- the end

    /// Now that the groups are known: what each part of the body reads,
    /// changes and lends to threads, and the errors found.
    fn finish(mut self, out: &mut Sharing) {
        let mut outside: BTreeSet<usize> = [self.find(self.global())].into();
        for p in self.params {
            if self.carries(p.ty) && !self.handle(p.local) {
                outside.insert(self.find(p.local.0 as usize));
            }
        }
        let group = |me: &Walk, n: usize| {
            let id = me.find(n);
            Group {
                id,
                outside: outside.contains(&id),
            }
        };
        self.mixed(out);
        for (n, locked, span) in &self.read_locked {
            let g = self.find(*n);
            if let Some(l) = locked.iter().find(|l| self.find(l.0 as usize) == g) {
                let name = &self.body.locals[l.0 as usize].name;
                out.diags.push(Diagnostic::error(
                    *span,
                    format!("`{}` is locked with `lock read`, and this may change an object in it (section 11.4)", name),
                ));
            }
        }
        for (x, n, reads, writes) in &self.access {
            out.access.entry(*x).or_default().push(Access {
                group: group(&self, *n),
                reads: reads.clone(),
                writes: writes.clone(),
            });
        }
        for (x, f, given) in std::mem::take(&mut self.started) {
            let mut borrowed = vec![];
            let mut refused = vec![];
            for a in given {
                let g = group(&self, a.node);
                if let Some(from) = a.given_away {
                    if !g.outside && !self.kept(g.id, from, &a.changed) {
                        continue;
                    }
                } else if let (Some(c), false) = (a.changed.first(), a.resource) {
                    let (fname, cname) = (
                        &self.p.fns[f.0 as usize].name,
                        &self.p.classes[c.0 as usize].name,
                    );
                    let what = if a.name.is_empty() {
                        "it reaches through a static property".to_string()
                    } else {
                        format!("it is lent through `{}`", a.name)
                    };
                    let who = if fname.starts_with("closure") || fname.contains('@') {
                        "this thread".to_string()
                    } else {
                        format!("the thread running `{}`", fname)
                    };
                    refused.push((
                        a.span,
                        format!("{} may change a `{}` object {}; a thread only borrows such objects and may not change them. Keep the object in a `shared` variable and change it inside `lock` (section 11.1)", who, cname, what),
                    ));
                    continue;
                }
                borrowed.push(Borrowed {
                    group: g,
                    classes: a.classes,
                    changed: a.changed,
                    name: a.name,
                });
            }
            out.started.insert(
                x,
                Started {
                    by: f,
                    borrowed,
                    statics: Rc::new(self.all.eff.static_reads(f)),
                    refused,
                },
            );
        }
    }

    /// Whether `l` is a `shared` value, an atomic or a thread.
    fn handle(&self, l: LocalId) -> bool {
        let t = self.body.locals[l.0 as usize].ty;
        matches!(
            self.p.types.handle_of(t),
            Some((Handle::Shared | Handle::Atomic | Handle::Thread, _))
        ) || self.p.types.joins(t)
    }

    /// Whether something given to a thread for good may still be reached
    /// through a variable of group `g` other than `from`, which held it.
    fn kept(&mut self, g: usize, from: Option<LocalId>, changed: &Classes) -> bool {
        (0..self.body.locals.len()).any(|i| {
            let l = LocalId(i as u32);
            let t = self.body.locals[i].ty;
            Some(l) != from
                && self.find(i) == g
                && !self.handle(l)
                && changed.iter().any(|c| self.all.reach(t).contains(c))
        })
    }

    /// Reports an object that is reached through a `shared` variable and
    /// in another way too, where no `lock` protects it.
    fn mixed(&mut self, out: &mut Sharing) {
        let n = self.body.locals.len();
        let mut shared: Vec<Option<LocalId>> = vec![None; self.up.len()];
        let mut open = vec![false; self.up.len()];
        open[self.ret()] = true;
        open[self.global()] = true;
        for i in 0..n {
            let l = LocalId(i as u32);
            if matches!(
                self.p.types.handle_of(self.body.locals[i].ty),
                Some((Handle::Shared, _))
            ) {
                shared[i] = Some(l);
            } else {
                open[i] =
                    !self.handle(l) && !self.inside.contains(&l) && !self.moved_in.contains(&l);
            }
        }
        if shared.iter().all(|s| s.is_none()) {
            return;
        }
        let mut up: Vec<usize> = (0..self.up.len()).collect();
        fn find(up: &[usize], mut n: usize) -> usize {
            while up[n] != n {
                n = up[n];
            }
            n
        }
        for &(a, b, span) in &self.log {
            let (a, b) = (find(&up, a), find(&up, b));
            if a == b {
                continue;
            }
            let both = match (shared[a], shared[b]) {
                (Some(x), Some(y)) => Some((x, Some(y))),
                (Some(x), None) if open[b] => Some((x, None)),
                (None, Some(x)) if open[a] => Some((x, None)),
                _ => None,
            };
            if let Some((x, y)) = both {
                let name = |l: LocalId| &self.body.locals[l.0 as usize].name;
                let msg = match y {
                    Some(y) => format!("this may make one object reachable through both `{}` and `{}`, which are `shared` with different locks (section 11.4)", name(x), name(y)),
                    None => format!("this may make an object in the `shared` variable `{}` reachable without its `lock`; make the object where it is stored, and keep it in variables declared inside the `lock` block (section 11.4)", name(x)),
                };
                out.diags.push(Diagnostic::error(span, msg));
                // Once for each place is enough.
                continue;
            }
            up[b] = a;
            shared[a] = shared[a].or(shared[b]);
            open[a] |= open[b];
        }
    }
}

fn strip(e: &Expr) -> &Expr {
    let mut e = e;
    while let ExprKind::Coerce(x) | ExprKind::Narrow(x) = &e.kind {
        e = x;
    }
    e
}

/// How the source names a value, where it is a variable or a field.
fn shown(p: &Program, b: &Body, e: &Expr) -> String {
    match &strip(e).kind {
        ExprKind::Local(l) | ExprKind::Deref(l) => b.locals[l.0 as usize].name.clone(),
        ExprKind::Move(x) => shown(p, b, x),
        ExprKind::Static(c, i) => crate::loans::static_name(p, (*c, *i)),
        ExprKind::ObjField(x, c, i) => {
            let f = &p.classes[c.0 as usize].fields[*i].name;
            format!("{}.{}", shown(p, b, x), f)
        }
        _ => "this argument".into(),
    }
}
