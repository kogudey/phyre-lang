//! Fields and static properties that must be set before they are read
//! (sections 9.3 and 13.2).
//!
//! An object's memory starts as zeros. Zeros are not an object, a function
//! or a union, and a number or a string read too early would be 0 or ""
//! and change later, also in a `readonly` field. This pass follows the paths of each constructor
//! and reports:
//!
//! - a path, such as an early `return`, that ends without setting a field;
//! - a field read before it is set, by the constructor itself or by a
//!   function it calls that can reach the object.
//!
//! The setup of a class's static properties (`C.static`) is followed in the
//! same way: its initializers and `static` blocks run in source order.
//!
//! A `readonly` field is set once: setting it again on the same path is an
//! error. Changes to what a `static readonly` property holds are found by
//! `frozen`.

use crate::effects::{calls_of, Effects};
use crate::hir::*;
use crate::loans::static_name;
use crate::statics::walk_stmts;
use crate::types::{ClassId, Ty, Types};
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::span::Span;
use std::collections::BTreeSet;

#[derive(Clone)]
struct State {
    /// The fields, or statics, not set yet on some path to here.
    unset: BTreeSet<usize>,
    /// The `readonly` fields that may have been set on some path to here.
    set: BTreeSet<usize>,
    /// The object was stored or passed where other code can find it.
    leaked: bool,
    reachable: bool,
}

impl State {
    fn dead() -> State {
        State {
            unset: BTreeSet::new(),
            set: BTreeSet::new(),
            leaked: false,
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
    State {
        unset: a.unset.union(&b.unset).copied().collect(),
        set: a.set.union(&b.set).copied().collect(),
        leaked: a.leaked || b.leaked,
        reachable: true,
    }
}

struct Loop {
    breaks: State,
    continues: State,
}

struct Pass<'p> {
    p: &'p Program,
    eff: &'p Effects,
    /// Functions that may keep the argument for a parameter, or pass it on
    /// where it cannot be followed.
    leaks: &'p BTreeSet<(FnId, usize)>,
    class: ClassId,
    /// The constructor's `this`; `None` for the setup of statics.
    this: Option<LocalId>,
    loops: Vec<Loop>,
    diags: Vec<Diagnostic>,
    seen: BTreeSet<(u32, u32, u32)>,
}

/// The `static readonly` property that `e` reads or reaches through fields
/// and elements.
pub(crate) fn readonly_root(p: &Program, e: &Expr) -> Option<(ClassId, usize)> {
    match &e.kind {
        ExprKind::Static(c, i) => p.classes[c.0 as usize].statics[*i]
            .readonly
            .then_some((*c, *i)),
        ExprKind::ObjField(x, ..)
        | ExprKind::Field(x, _)
        | ExprKind::Coerce(x)
        | ExprKind::Narrow(x)
        | ExprKind::Index { object: x, .. } => readonly_root(p, x),
        _ => None,
    }
}

/// `known` are the errors found so far: a field they already report as
/// never set is not reported again.
pub(crate) fn check(p: &Program, eff: &Effects, known: &[Diagnostic]) -> Vec<Diagnostic> {
    let known: BTreeSet<(u32, u32, u32)> = known.iter().map(|d| key(d.span)).collect();
    let leaks = leaks(p);
    let mut diags = crate::frozen::check(p);
    for (i, c) in p.classes.iter().enumerate() {
        let class = ClassId(i as u32);
        let ctor = &p.fns[c.ctor.0 as usize];
        if let Some(this) = ctor.params.first() {
            let mut pass = Pass::new(p, eff, &leaks, class, Some(this.local));
            pass.run(&ctor.body.block, &c.fields, &known);
            diags.extend(pass.diags);
        }
        let name = format!("{}.static", c.name);
        if let Some(f) = p.static_inits.iter().find(|f| p.fns[f.0 as usize].name == name) {
            let mut pass = Pass::new(p, eff, &leaks, class, None);
            pass.run(&p.fns[f.0 as usize].body.block, &c.statics, &known);
            diags.extend(pass.diags);
        }
    }
    diags
}

fn key(s: Span) -> (u32, u32, u32) {
    (s.file.0, s.lo, s.hi)
}

/// The parameters each function may keep: stored, returned, captured, or
/// passed to a function that may keep them.
pub(crate) fn leaks(p: &Program) -> BTreeSet<(FnId, usize)> {
    let mut out = BTreeSet::new();
    // `(g, j)` leaks when `(f, k)` does, because `g` passes `j` on as `k`.
    let mut passes: Vec<((FnId, usize), (FnId, usize))> = vec![];
    for (i, f) in p.fns.iter().enumerate() {
        let g = FnId(i as u32);
        for (j, x) in f.params.iter().enumerate() {
            if !matches!(
                p.types.get(x.ty),
                Ty::Class(_) | Ty::Iface(_) | Ty::Union(_)
            ) {
                continue;
            }
            // Every read of the parameter, less those that only look at it
            // or pass it on.
            let mut reads = 0usize;
            let mut fine = 0usize;
            walk_stmts(
                &f.body.block,
                &mut |e| {
                    match &e.kind {
                        ExprKind::Local(l) if *l == x.local => reads += 1,
                        ExprKind::ObjField(o, ..) | ExprKind::Is(o, _) if is_local(o, x.local) => {
                            fine += 1
                        }
                        _ => {}
                    }
                    if let Some((args, first)) = call_args(e) {
                        let fs = calls_of(p, e);
                        for (k, a) in args.iter().enumerate() {
                            if is_local(a, x.local) {
                                fine += 1;
                                passes.extend(fs.iter().map(|h| ((g, j), (*h, k + first))));
                            }
                        }
                    }
                },
                &mut |_, _| {},
            );
            walk_places(&f.body.block, &mut |pl| {
                if let Place::ObjField { obj, .. } = pl {
                    if is_local(obj, x.local) {
                        fine += 1;
                    }
                }
            });
            if reads > fine {
                out.insert((g, j));
            }
        }
    }
    loop {
        let n = out.len();
        for (a, b) in &passes {
            if out.contains(b) {
                out.insert(*a);
            }
        }
        if out.len() == n {
            return out;
        }
    }
}

/// Calls `g` on every place a block writes and on the places they are in.
fn walk_places(b: &Block, g: &mut dyn FnMut(&Place)) {
    walk_stmts(b, &mut |_| {}, &mut |pl, _| {
        let mut pl = pl;
        loop {
            g(pl);
            match pl {
                Place::Field(inner, _) => pl = inner,
                Place::Index { base, .. } => pl = base,
                _ => break,
            }
        }
    });
}

/// The arguments of a call whose functions `calls_of` gives, and the
/// parameter the first one goes to.
pub(crate) fn call_args(e: &Expr) -> Option<(&[Expr], usize)> {
    match &e.kind {
        ExprKind::Call(_, xs) | ExprKind::Spawn(_, xs) => Some((xs, 0)),
        ExprKind::New(_, xs) => Some((xs, 1)),
        ExprKind::Virtual { args, .. } | ExprKind::IfaceCall { args, .. } => Some((args, 0)),
        _ => None,
    }
}

fn strip(e: &Expr) -> &Expr {
    let mut e = e;
    while let ExprKind::Coerce(x) | ExprKind::Narrow(x) = &e.kind {
        e = x;
    }
    e
}

fn is_local(e: &Expr, l: LocalId) -> bool {
    matches!(strip(e).kind, ExprKind::Local(x) if x == l)
}

impl<'p> Pass<'p> {
    fn new(
        p: &'p Program,
        eff: &'p Effects,
        leaks: &'p BTreeSet<(FnId, usize)>,
        class: ClassId,
        this: Option<LocalId>,
    ) -> Pass<'p> {
        Pass {
            p,
            eff,
            leaks,
            class,
            this,
            loops: vec![],
            diags: vec![],
            seen: BTreeSet::new(),
        }
    }

    fn run(&mut self, b: &Block, slots: &[Field], known: &BTreeSet<(u32, u32, u32)>) {
        let mut st = State {
            unset: (0..slots.len())
                .filter(|&i| slots[i].ty != Types::UNKNOWN && !known.contains(&key(slots[i].span)))
                .collect(),
            set: BTreeSet::new(),
            leaked: false,
            reachable: true,
        };
        self.block(b, &mut st);
        if st.reachable {
            for &i in &st.unset {
                let f = &slots[i];
                let msg = if self.this.is_some() {
                    format!("field `{}` has no initializer, so `construct` must assign `this.{}` (section 9.3)", f.name, f.name)
                } else {
                    format!("static property `{}` needs an initializer, or an assignment in a `static {{ }}` block (section 13.2)", f.name)
                };
                self.error(f.span, msg);
            }
        }
    }

    fn error(&mut self, span: Span, msg: String) {
        if self.seen.insert(key(span)) {
            self.diags.push(Diagnostic::error(span, msg));
        }
    }

    fn slot_name(&self, i: usize) -> String {
        if self.this.is_some() {
            let c = &self.p.classes[self.class.0 as usize];
            format!("this.{}", c.fields[i].name)
        } else {
            static_name(self.p, (self.class, i))
        }
    }

    fn section(&self) -> &'static str {
        if self.this.is_some() {
            "9.3"
        } else {
            "13.2"
        }
    }

    fn is_this(&self, e: &Expr) -> bool {
        self.this.is_some_and(|l| is_local(e, l))
    }

    /// Field `i` of `this` gets a value: an error when it is `readonly` and
    /// may have one.
    fn set_again(&mut self, i: usize, span: Span, st: &State) {
        let f = &self.p.classes[self.class.0 as usize].fields[i];
        if f.readonly && st.reachable && st.set.contains(&i) {
            let msg = format!("`this.{}` is `readonly` and may be set already here; a `readonly` field is set once (section 4.6)", f.name);
            self.error(span, msg);
        }
    }

    /// `place` is changed from the value it has, as `+=` and `++` do.
    fn changed(&mut self, place: &Place, span: Span, st: &State) {
        if let Place::ObjField { obj, class, field } = place {
            if *class == self.class && self.is_this(obj) {
                self.set_again(*field, span, st);
            }
        }
    }

    /// A read of field or static `i`, on `this` itself or, for a field,
    /// on an object that may be it.
    fn read(&mut self, i: usize, direct: bool, span: Span, st: &State) {
        if !st.reachable || !st.unset.contains(&i) {
            return;
        }
        if !direct && !st.leaked {
            return;
        }
        let (n, s) = (self.slot_name(i), self.section());
        let msg = if direct {
            format!("`{}` is read here before it is set (section {})", n, s)
        } else {
            format!("this object may be `this`, whose `{}` is not set yet (section {})", n, s)
        };
        self.error(span, msg);
    }

    /// Whether `f` is the constructor of a class this one extends.
    fn parent_ctor(&self, f: FnId) -> bool {
        let mut k = self.p.classes[self.class.0 as usize].parent;
        while let Some(c) = k {
            let c = &self.p.classes[c.0 as usize];
            if c.ctor == f {
                return true;
            }
            k = c.parent;
        }
        false
    }

    /// Running `fs` from here: they may read what is not set yet.
    fn runs(&mut self, fs: &[FnId], reached: bool, span: Span, st: &State) {
        if !st.reachable || !reached {
            return;
        }
        for &f in fs {
            for &i in &st.unset {
                let x = (self.class, i);
                let hit = if self.this.is_some() {
                    self.eff.reads_field(f, x)
                } else {
                    self.eff.reads_static(f, x)
                };
                if !hit {
                    continue;
                }
                let (n, s) = (self.slot_name(i), self.section());
                let msg = if self.this.is_some() && self.parent_ctor(f) {
                    // It always runs first, so "set it first" would not help.
                    let g = self.p.fns[f.0 as usize].name.clone();
                    format!("`{}` runs before `{}` is set, and calls a method that may read it; call that method after `{}`, or read no field of this class in it (section {})", g, n, g, s)
                } else if f == self.eff.any {
                    format!("the function called here may read `{}`, which is not set yet; set it first (section {})", n, s)
                } else {
                    let g = self.p.fns[f.0 as usize].name.clone();
                    format!("`{}` may run here and read `{}`, which is not set yet; set it first (section {})", g, n, s)
                };
                self.error(span, msg);
                return;
            }
        }
    }

    // ------------------------------------------------------- statements

    fn block(&mut self, b: &Block, st: &mut State) {
        for s in &b.stmts {
            self.stmt(s, st);
        }
    }

    fn stmt(&mut self, s: &Stmt, st: &mut State) {
        match &s.kind {
            StmtKind::Let { init, .. } => {
                if let Some(e) = init {
                    self.value(e, st);
                }
            }
            StmtKind::Assign { place, value } => {
                self.place(place, true, s.span, st);
                self.value(value, st);
                match place {
                    Place::ObjField { obj, class, field }
                        if *class == self.class && self.is_this(obj) =>
                    {
                        // `undefined` only says that nothing was set.
                        if !matches!(strip(value).kind, ExprKind::Undefined) {
                            self.set_again(*field, s.span, st);
                            st.set.insert(*field);
                        }
                        st.unset.remove(field);
                    }
                    Place::Static(c, i) if *c == self.class && self.this.is_none() => {
                        st.unset.remove(i);
                    }
                    _ => {}
                }
            }
            StmtKind::AssignOp { place, value, .. } => {
                self.place(place, false, s.span, st);
                self.value(value, st);
                self.changed(place, s.span, st);
            }
            StmtKind::Expr(e) => {
                self.value(e, st);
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
                self.value(cond, st);
                let mut a = st.clone();
                self.block(then, &mut a);
                if let Some(o) = otherwise {
                    self.block(o, st);
                }
                *st = join(a, st.clone());
            }
            StmtKind::Loop {
                cond,
                test_first,
                body,
                step,
            } => self.looped(st, |me, st| {
                let cond = cond.as_ref();
                let mut out = State::dead();
                if *test_first {
                    if let Some(c) = cond {
                        me.value(c, st);
                        out = st.clone();
                    }
                }
                me.block(body, st);
                me.next(st);
                if let Some(x) = step {
                    me.block(x, st);
                }
                if !*test_first {
                    if let Some(c) = cond {
                        me.value(c, st);
                        out = st.clone();
                    }
                }
                out
            }),
            StmtKind::ForRange {
                start, end, body, ..
            } => {
                self.value(start, st);
                self.value(end, st);
                self.foreach(body, st);
            }
            StmtKind::ForString { string: x, body, .. }
            | StmtKind::ForColl { coll: x, body, .. } => {
                self.value(x, st);
                self.foreach(body, st);
            }
            StmtKind::Break(n) | StmtKind::Continue(n) => {
                let n = *n as usize;
                if n > 0 && n <= self.loops.len() {
                    let k = self.loops.len() - n;
                    let l = &mut self.loops[k];
                    let to = if matches!(s.kind, StmtKind::Break(_)) {
                        &mut l.breaks
                    } else {
                        &mut l.continues
                    };
                    let old = std::mem::replace(to, State::dead());
                    *to = join(old, st.clone());
                }
                *st = State::dead();
            }
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.value(e, st);
                }
                if let (true, Some(&i)) = (st.reachable, st.unset.iter().next()) {
                    let (n, sec) = (self.slot_name(i), self.section());
                    self.error(
                        s.span,
                        format!("this `return` ends the setup before `{}` is set (section {})", n, sec),
                    );
                }
                *st = State::dead();
            }
            StmtKind::Close(_) => {}
            StmtKind::Echo(es) => {
                for e in es {
                    self.value(e, st);
                }
            }
            StmtKind::Match(m) => self.match_(m, st),
            StmtKind::Check(c) => self.check(c, st),
            StmtKind::Lock { body, .. } => self.block(body, st),
            StmtKind::Select(arms) => {
                for a in arms {
                    match &a.kind {
                        SelectKind::Receive { guard, chan, .. } => {
                            for x in guard.iter().chain([chan]) {
                                self.value(x, st);
                            }
                        }
                        SelectKind::Send { guard, chan, value } => {
                            for x in guard.iter().chain([chan, value]) {
                                self.value(x, st);
                            }
                        }
                        SelectKind::Timeout(x) => self.value(x, st),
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

    /// Adds the paths that reached the loop's next pass with `continue`.
    fn next(&mut self, st: &mut State) {
        let l = self.loops.last_mut().expect("inside a loop");
        let cont = std::mem::replace(&mut l.continues, State::dead());
        *st = join(std::mem::replace(st, State::dead()), cont);
    }

    fn foreach(&mut self, body: &Block, st: &mut State) {
        self.looped(st, |me, st| {
            let out = st.clone();
            me.block(body, st);
            me.next(st);
            out
        });
    }

    /// Walks a loop twice, since what one pass leaks the next may meet.
    /// `walk` returns the state where the loop ends by itself.
    fn looped(&mut self, st: &mut State, walk: impl Fn(&mut Self, &mut State) -> State) {
        let entry = st.clone();
        let mut cur = entry.clone();
        let mut out = State::dead();
        for _ in 0..2 {
            self.loops.push(Loop {
                breaks: State::dead(),
                continues: State::dead(),
            });
            let mut s = cur.clone();
            let end = walk(self, &mut s);
            let l = self.loops.pop().expect("pushed above");
            out = join(end, l.breaks);
            cur = join(entry.clone(), s);
        }
        *st = out;
    }

    fn match_(&mut self, m: &Match, st: &mut State) {
        self.value(&m.subject, st);
        let mut out = State::dead();
        let mut all = false;
        for a in &m.arms {
            for v in &a.values {
                self.value(v, st);
            }
            all |= a.values.is_empty();
            let mut s = st.clone();
            self.arm(&a.body, &mut s);
            out = join(out, s);
        }
        // Without `default`, the arms cover every case of an enum or bool.
        let covers = matches!(self.p.types.get(m.subject.ty), Ty::Enum(_) | Ty::Bool) && !m.guards;
        if !all && !covers {
            out = join(out, st.clone());
        }
        *st = out;
    }

    fn check(&mut self, c: &Check, st: &mut State) {
        if let Some(i) = &c.init {
            self.value(i, st);
        }
        let mut out = State::dead();
        for a in &c.arms {
            let mut s = st.clone();
            self.arm(&a.body, &mut s);
            out = join(out, s);
        }
        *st = out;
    }

    fn arm(&mut self, a: &ArmBody, st: &mut State) {
        match a {
            ArmBody::Expr(e) => {
                self.value(e, st);
                if e.ty == Types::NEVER {
                    *st = State::dead();
                }
            }
            ArmBody::Block(b) => self.block(b, st),
        }
    }

    // ------------------------------------------------------- expressions

    /// A place that is written; `whole` when it gets a new value, which
    /// reads nothing of it.
    fn place(&mut self, pl: &Place, whole: bool, span: Span, st: &mut State) {
        match pl {
            Place::Local(_) | Place::Deref(_) => {}
            Place::Static(c, i) => {
                if !whole && *c == self.class && self.this.is_none() {
                    self.read(*i, true, span, st);
                }
            }
            Place::Field(inner, _) => self.place(inner, false, span, st),
            Place::Index { base, index, .. } => {
                self.place(base, false, span, st);
                self.value(index, st);
            }
            Place::ObjField { obj, class, field } => {
                let direct = self.is_this(obj);
                if !direct {
                    self.value(obj, st);
                }
                if !whole && *class == self.class && self.this.is_some() {
                    self.read(*field, direct, span, st);
                }
            }
        }
    }

    fn value(&mut self, e: &Expr, st: &mut State) {
        match &e.kind {
            // Any use but those below gives the object away.
            ExprKind::Local(_) => st.leaked |= self.is_this(e),
            ExprKind::ObjField(o, c, i) => {
                let direct = self.is_this(o);
                if !direct {
                    self.value(o, st);
                }
                if *c == self.class && self.this.is_some() {
                    self.read(*i, direct, e.span, st);
                }
            }
            ExprKind::Static(c, i) => {
                if *c == self.class && self.this.is_none() {
                    self.read(*i, true, e.span, st);
                }
            }
            ExprKind::Binary {
                op: ppl_syntax::ast::BinaryOp::And | ppl_syntax::ast::BinaryOp::Or,
                lhs: a,
                rhs: b,
                ..
            }
            | ExprKind::Coalesce(a, b) => {
                self.value(a, st);
                let mut s = st.clone();
                self.value(b, &mut s);
                *st = join(st.clone(), s);
            }
            ExprKind::Ternary(c, a, b) => {
                self.value(c, st);
                let mut s = st.clone();
                self.value(a, &mut s);
                self.value(b, st);
                *st = join(s, st.clone());
            }
            ExprKind::Match(m) => self.match_(m, st),
            ExprKind::Check(c) => self.check(c, st),
            ExprKind::LockTry { timeout, body, .. } => {
                if let Some(t) = timeout {
                    self.value(t, st);
                }
                let mut s = st.clone();
                self.block(body, &mut s);
                *st = join(st.clone(), s);
            }
            ExprKind::CollMut { place, args, .. } => {
                self.place(place, false, e.span, st);
                for a in args {
                    self.value(a, st);
                }
                let mut fs = calls_of(self.p, e);
                fs.extend(self.eff.any_value(self.p, e));
                self.runs(&fs, st.leaked || self.this.is_none(), e.span, st);
            }
            ExprKind::IncDec { place, .. } | ExprKind::PlaceAddr(place) => {
                self.place(place, false, e.span, st);
                self.changed(place, e.span, st);
            }
            _ => {
                let fs = calls_of(self.p, e);
                let mut passed = false;
                let mut kept = false;
                if let Some((args, first)) = call_args(e) {
                    for (k, a) in args.iter().enumerate() {
                        if self.is_this(a) {
                            passed = true;
                            kept |= fs.iter().any(|f| self.leaks.contains(&(*f, k + first)));
                        } else {
                            self.value(a, st);
                        }
                    }
                } else {
                    parts(e, &mut |x| {
                        // `this is c` looks at the object and keeps nothing.
                        if !(matches!(e.kind, ExprKind::Is(..)) && self.is_this(x)) {
                            self.value(x, st);
                        }
                    });
                }
                let reached = passed || st.leaked || self.this.is_none();
                let mut fs = fs;
                fs.extend(self.eff.any_value(self.p, e));
                self.runs(&fs, reached, e.span, st);
                st.leaked |= kept;
            }
        }
    }
}

/// Calls `f` on each expression directly inside `e`, in the order they
/// run, for the kinds that hold no statements, places or branches.
fn parts(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    match &e.kind {
        ExprKind::Interp(ps) => {
            for p in ps {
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
        | ExprKind::Spawn(_, xs)
        | ExprKind::Sync(_, xs) => xs.iter().for_each(f),
        ExprKind::CallValue(c, xs) => {
            f(c);
            xs.iter().for_each(f);
        }
        ExprKind::Map(pairs) => {
            for (k, v) in pairs {
                f(k);
                f(v);
            }
        }
        ExprKind::Index { object, index, .. } => {
            f(object);
            f(index);
        }
        ExprKind::With(x, changes) => {
            f(x);
            changes.iter().for_each(|(_, v)| f(v));
        }
        // Handled where they are met, or with nothing inside.
        ExprKind::CollMut { .. }
        | ExprKind::IncDec { .. }
        | ExprKind::PlaceAddr(_)
        | ExprKind::Match(_)
        | ExprKind::Check(_)
        | ExprKind::LockTry { .. }
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Bytes(_)
        | ExprKind::Duration(_)
        | ExprKind::Null
        | ExprKind::Undefined
        | ExprKind::Local(_)
        | ExprKind::Const(_)
        | ExprKind::EnumCase(..)
        | ExprKind::Static(..)
        | ExprKind::Zero
        | ExprKind::Wait(_)
        | ExprKind::Deref(_)
        | ExprKind::FnRef(_) => {}
    }
}
