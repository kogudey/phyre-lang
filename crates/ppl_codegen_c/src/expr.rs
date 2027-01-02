//! Expressions.
//!
//! Every expression becomes one C expression. When an expression needs a
//! temporary it uses a statement expression `({ … })`. C leaves the order
//! of operands and arguments open, so when two or more of them could have
//! side effects they are first stored in temporaries, left to right.

use crate::{i64_lit, int_c, int_s, lit, wrap, Gen};
use ppl_sema::hir::*;
use ppl_sema::types::{FloatTy, Ty, TyId, Types};
use ppl_syntax::ast::{BinaryOp, UnaryOp};

/// Reading it twice, or out of order, changes nothing.
fn pure(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Bytes(_)
        | ExprKind::Duration(_)
        | ExprKind::Null
        | ExprKind::Undefined
        | ExprKind::Local(_)
        | ExprKind::Const(_)
        | ExprKind::FnRef(_)
        | ExprKind::EnumCase(..) => true,
        ExprKind::Coerce(x) | ExprKind::Narrow(x) | ExprKind::Field(x, _) | ExprKind::Is(x, _) => {
            pure(x)
        }
        ExprKind::Unary(UnaryOp::Not | UnaryOp::Plus | UnaryOp::BitNot, x) => pure(x),
        ExprKind::Concat(a, b) => pure(a) && pure(b),
        ExprKind::Ternary(a, b, c) => pure(a) && pure(b) && pure(c),
        ExprKind::Interp(parts) => parts.iter().all(|p| match p {
            InterpPart::Text(_) => true,
            InterpPart::Value(v) => pure(v),
        }),
        _ => false,
    }
}

/// The order to run a call's arguments or a record's fields in: as
/// written, then the defaults, which come from elsewhere in the file.
pub(crate) fn written_order(args: &[Expr], call: &Expr) -> Vec<usize> {
    let written = |x: &Expr| x.span.lo >= call.span.lo && x.span.hi <= call.span.hi;
    let mut order: Vec<usize> = (0..args.len()).collect();
    order.sort_by_key(|&i| (!written(&args[i]), args[i].span.lo));
    order
}

fn literal(e: &Expr) -> bool {
    matches!(
        e.kind,
        ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Bytes(_)
            | ExprKind::Duration(_)
            | ExprKind::Null
            | ExprKind::Undefined
            | ExprKind::EnumCase(..)
            | ExprKind::Const(_)
    )
}

impl<'a> Gen<'a> {
    /// The operands in order, each borrowed: when any could have a side
    /// effect, each one is stored in a temporary first, so they run left
    /// to right.
    pub(crate) fn operands(&mut self, es: &[&Expr]) -> (String, Vec<String>) {
        let order: Vec<usize> = (0..es.len()).collect();
        let own = vec![false; es.len()];
        self.operands_in(es, &order, &own)
    }

    /// The operands run in the given order; `own[i]` says whether operand
    /// `i` is wanted as a value the code holds (for an argument or a
    /// field) rather than one it borrows.
    pub(crate) fn operands_in(
        &mut self,
        es: &[&Expr],
        order: &[usize],
        own: &[bool],
    ) -> (String, Vec<String>) {
        // One operand that only computes with numbers, such as
        // the index in `values.get(at + k)`, can fail but cannot change
        // the others, so they need not be held in temporaries.
        let mut impure = es.iter().filter(|e| !pure(e));
        let one_arith = match (impure.next(), impure.next()) {
            (Some(e), None) => self.arith(e),
            _ => false,
        };
        if es.len() < 2 || one_arith || es.iter().all(|e| pure(e)) {
            let out = es
                .iter()
                .enumerate()
                .map(|(i, e)| if own[i] { self.owned(e) } else { self.expr(e) })
                .collect();
            return (String::new(), out);
        }
        let mut out = vec![String::new(); es.len()];
        let mut pre = String::new();
        for &i in order {
            let e = es[i];
            if literal(e) || self.voidish(e.ty) {
                out[i] = if own[i] { self.owned(e) } else { self.expr(e) };
                continue;
            }
            if self.managed(e.ty) {
                // Held in a pool temporary, so a later operand cannot let
                // go of it, and so an early exit lets go of it.
                let c = self.owned(e);
                let (code, var) = self.pool_var(c, e.ty);
                pre.push_str(&format!("{}; ", code));
                out[i] = if own[i] { self.take(&var, e.ty) } else { var };
                continue;
            }
            let c = self.expr(e);
            let t = self.tmp();
            let ct = self.ct(e.ty);
            pre.push_str(&format!("{} {} = {}; ", ct, t, c));
            out[i] = t;
        }
        (pre, out)
    }

    /// Like `operands_in` with every operand held, for code that allocates
    /// before it stores the operands: each one that could leave the
    /// function, as `try` does, has run by then, so leaving loses nothing.
    pub(crate) fn operands_first(
        &mut self,
        es: &[&Expr],
        order: &[usize],
    ) -> (String, Vec<String>) {
        let own = vec![true; es.len()];
        let (mut pre, mut v) = self.operands_in(es, order, &own);
        if let ([e], true) = (es, pre.is_empty()) {
            if !pure(e) && !self.voidish(e.ty) {
                let (c, t) = (self.ct(e.ty), self.tmp());
                pre = format!("{} {} = {}; ", c, t, v[0]);
                v[0] = t;
            }
        }
        (pre, v)
    }

    /// Operands of a call: `own[i]` as for `operands_in`, and
    /// `lend[i]` for an argument the function borrows. A lent argument
    /// that reads a local, or a record field of one, is passed as it is:
    /// the function cannot change the caller's locals. Any other lent
    /// argument (a field of an object, a static, a fresh value) is held
    /// in a pool temporary until the statement ends, so the function
    /// cannot let go of it while it runs.
    pub(crate) fn call_operands(
        &mut self,
        es: &[&Expr],
        order: &[usize],
        own: &[bool],
        lend: &[bool],
    ) -> (String, Vec<String>) {
        let own2: Vec<bool> = (0..es.len())
            .map(|i| own[i] || (lend[i] && self.managed(es[i].ty) && !self.stable(es[i])))
            .collect();
        let (pre, mut v) = self.operands_in(es, order, &own2);
        for i in 0..es.len() {
            if own2[i] && !own[i] {
                v[i] = self.pool(v[i].clone(), es[i].ty);
            }
        }
        (pre, v)
    }

    /// Whether an expression only reads locals and constants and computes
    /// with numbers and bools: it may panic, but changes nothing.
    fn arith(&self, e: &Expr) -> bool {
        match &e.kind {
            _ if pure(e) => true,
            ExprKind::Binary {
                op,
                operand,
                lhs,
                rhs,
            } => {
                !matches!(op, BinaryOp::Coalesce)
                    && matches!(
                        self.p.types.get(*operand),
                        Ty::Int(_) | Ty::Float(_) | Ty::Bool
                    )
                    && self.arith(lhs)
                    && self.arith(rhs)
            }
            ExprKind::Unary(UnaryOp::Neg, x) => {
                matches!(self.p.types.get(x.ty), Ty::Int(_) | Ty::Float(_)) && self.arith(x)
            }
            ExprKind::Coerce(x) | ExprKind::Narrow(x) => self.arith(x),
            _ => false,
        }
    }

    /// Whether an expression reads a value that nothing the call runs can
    /// let go of: a literal, a constant, a local, or a record field or
    /// conversion of one of these.
    pub(crate) fn stable(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Local(_) => !self.p.types.joins(e.ty),
            ExprKind::Const(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Bytes(_)
            | ExprKind::Duration(_)
            | ExprKind::Null
            | ExprKind::Undefined
            | ExprKind::EnumCase(..) => true,
            ExprKind::Field(x, _) => {
                matches!(self.p.types.get(x.ty), Ty::Record(_)) && self.stable(x)
            }
            ExprKind::Coerce(x) | ExprKind::Narrow(x) => self.stable(x),
            _ => false,
        }
    }

    /// An expression as a value the code borrows: a fresh value goes into
    /// the pool, released when the statement ends.
    pub(crate) fn expr(&mut self, e: &Expr) -> String {
        let (c, owned) = self.val(e);
        if owned {
            self.pool(c, e.ty)
        } else {
            c
        }
    }

    /// An expression as a value the code holds: a borrowed value is
    /// retained.
    pub(crate) fn owned(&mut self, e: &Expr) -> String {
        let (c, owned) = self.val(e);
        if owned {
            c
        } else {
            self.rt_val(c, e.ty)
        }
    }

    /// An expression converted to `to`, as a value the code holds.
    pub(crate) fn owned_to(&mut self, e: &Expr, to: TyId) -> String {
        let c = self.owned(e);
        self.conv_o(c, e.ty, to)
    }

    /// An expression converted to `to`, as a value the code borrows.
    pub(crate) fn expr_to(&mut self, e: &Expr, to: TyId) -> String {
        let c = self.expr(e);
        self.conv_b(c, e.ty, to)
    }

    /// The parts of a joined string, each as text, in a C list; the
    /// code to run first comes with it.
    pub(crate) fn text_parts(&mut self, parts: &[&Expr]) -> (String, String) {
        let (pre, list) = self.text_parts_v(parts);
        (pre, list.join(", "))
    }

    /// The text of each part, borrowed, and the code that works them out.
    pub(crate) fn text_parts_v(&mut self, parts: &[&Expr]) -> (String, Vec<String>) {
        // `string(n)` in a joined string is just n's text.
        let parts: Vec<&Expr> = parts.iter().map(|e| self.text_of(e)).collect();
        let parts = &parts[..];
        let (pre, v) = self.operands(parts);
        let list: Vec<String> = v
            .into_iter()
            .zip(parts)
            .map(|(c, e)| self.text_b(c, e.ty))
            .collect();
        (pre, list)
    }

    /// A part of `s += …` that replaces bytes in a text, written straight
    /// into s: a `replace` chain that runs as one pass, or a
    /// call of a function whose whole body returns such a chain over its
    /// one parameter, like `escape(x)`. Gives the text the bytes are
    /// replaced in, the bytes and their replacements.
    pub(crate) fn fused_rep<'e>(&self, e: &'e Expr) -> Option<(&'e Expr, Vec<u8>, Vec<String>)> {
        match &e.kind {
            ExprKind::Builtin(Builtin::Prim(PrimOp::Replace), args) => {
                crate::prim::replace_steps(args)
            }
            ExprKind::Call(f, args) if args.len() == 1 => {
                let fun = &self.p.fns[f.0 as usize];
                if fun.no_body
                    || fun.extern_c.is_some()
                    || fun.params.len() != 1
                    || fun.params[0].ty != args[0].ty
                    || fun.ret != e.ty
                {
                    return None;
                }
                let [stmt] = &fun.body.block.stmts[..] else {
                    return None;
                };
                let StmtKind::Return(Some(r)) = &stmt.kind else {
                    return None;
                };
                let ExprKind::Builtin(Builtin::Prim(PrimOp::Replace), rargs) = &r.kind else {
                    return None;
                };
                let (base, from, to) = crate::prim::replace_steps(rargs)?;
                match base.kind {
                    ExprKind::Local(l) if l == fun.params[0].local => Some((&args[0], from, to)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The value whose text an expression is: `x` for `string(x)` when x
    /// is a number, a bool or a duration, else the expression itself.
    pub(crate) fn text_of<'e>(&self, e: &'e Expr) -> &'e Expr {
        if let ExprKind::Builtin(Builtin::Convert, args) = &e.kind {
            if e.ty == Types::STRING
                && matches!(
                    self.p.types.get(args[0].ty),
                    Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Duration
                )
            {
                return &args[0];
            }
        }
        e
    }

    /// The text of a printable value, borrowed. A number's text is written
    /// into a buffer on the stack of the function, so it makes no string;
    /// such text lasts until the statement ends, like the pool.
    pub(crate) fn text_b(&mut self, code: String, t: TyId) -> String {
        let buf = |g: &mut Self, f: &str, size: &'static str, arg: String| {
            if g.scopes.is_empty() {
                return None;
            }
            g.pool_n += 1;
            let name = format!("_n{}", g.pool_n);
            g.scratch_decls.push((name.clone(), size));
            Some(format!("{f}({arg}, {name})"))
        };
        let fast = match self.p.types.get(t) {
            Ty::String | Ty::Bytes => return code,
            Ty::Bool => return format!("ppl_str_from_bool({})", code),
            Ty::Int(i) if i.signed() => buf(
                self,
                "ppl_i64_buf",
                "PPL_NUM_BUF",
                format!("(int64_t)({code})"),
            ),
            Ty::Int(_) => buf(
                self,
                "ppl_u64_buf",
                "PPL_NUM_BUF",
                format!("(uint64_t)({code})"),
            ),
            Ty::Float(FloatTy::F64) => buf(self, "ppl_f64_buf", "PPL_FLOAT_BUF", code.clone()),
            Ty::Float(FloatTy::F32) => buf(self, "ppl_f32_buf", "PPL_FLOAT_BUF", code.clone()),
            Ty::Duration => buf(self, "ppl_dur_buf", "PPL_DUR_BUF", code.clone()),
            _ => None,
        };
        match fast {
            Some(c) => c,
            None => {
                let s = self.text(code, t);
                self.pool(s, Types::STRING)
            }
        }
    }

    /// An expression, and whether the code holds the value (a fresh value
    /// such as a call's result) or only borrows it from a place.
    pub(crate) fn val(&mut self, e: &Expr) -> (String, bool) {
        let line = self.line(e.span);
        let managed = self.managed(e.ty);
        let fresh = |c: String| (c, managed);
        let lent = |c: String| (c, false);
        match &e.kind {
            ExprKind::Int(v) => lent(self.int_lit(*v, e.ty)),
            ExprKind::Float(f) => lent(self.float_lit(*f, e.ty)),
            ExprKind::Bool(b) => lent(b.to_string()),
            ExprKind::Str(s) => lent(lit(s.as_bytes())),
            ExprKind::Bytes(b) => lent(lit(b)),
            ExprKind::Duration(n) => lent(format!("({})", i64_lit(*n))),
            ExprKind::Null | ExprKind::Undefined => lent("((uint8_t)0)".into()),
            ExprKind::Interp(parts) => fresh(self.interp(parts)),
            ExprKind::Local(l) if !self.peek_threads && self.p.types.joins(e.ty) => {
                (self.take_thread_local(*l), true)
            }
            ExprKind::Local(l) => lent(self.locals[l.0 as usize].0.clone()),
            ExprKind::Const(c) => lent(self.const_name(*c)),
            ExprKind::EnumCase(_, i) => lent(format!("((int32_t){})", i)),
            ExprKind::Unary(op, x) => lent(self.unary(*op, x, line)),
            ExprKind::IncDec { op, place } => lent(self.inc_dec(*op, place, line)),
            ExprKind::PlaceAddr(place) => lent(self.place_addr(place, line)),
            ExprKind::Binary {
                op,
                operand,
                lhs,
                rhs,
            } => {
                // Only `bytes + bytes` makes a new value.
                let c = self.binary(*op, *operand, lhs, rhs, line);
                if *op == BinaryOp::Add && *operand == Types::BYTES {
                    fresh(c)
                } else {
                    lent(c)
                }
            }
            ExprKind::Concat(a, b) => {
                let mut parts = vec![];
                concat_parts(a, &mut parts);
                concat_parts(b, &mut parts);
                if parts.len() == 2 {
                    let parts: Vec<&Expr> = parts.iter().map(|e| self.text_of(e)).collect();
                    let (pre, v) = self.operands(&parts);
                    let x = self.text_b(v[0].clone(), parts[0].ty);
                    let y = self.text_b(v[1].clone(), parts[1].ty);
                    return fresh(wrap(pre, format!("ppl_str_concat({}, {})", x, y)));
                }
                // `a + b + c …` is measured and copied once.
                let (pre, list) = self.text_parts(&parts);
                fresh(wrap(
                    pre,
                    format!("ppl_str_concatn({}, (ppl_str[]){{{}}})", parts.len(), list),
                ))
            }
            ExprKind::Is(x, test) => {
                let c = self.expr(x);
                if matches!(x.kind, ExprKind::Local(_)) {
                    return lent(self.is_cond(&c, x.ty, *test));
                }
                let cond = self.is_cond("@", x.ty, *test);
                if !cond.contains('@') {
                    return lent(format!("((void)({}), {})", c, cond));
                }
                let t = self.tmp();
                let ct = self.ct(x.ty);
                lent(format!(
                    "({{ {} {} = {}; {}; }})",
                    ct,
                    t,
                    c,
                    cond.replace('@', &t)
                ))
            }
            ExprKind::Ternary(c, a, b) => {
                let c = self.cond(c);
                let (ac, ao) = self.val(a);
                let (bc, bo) = self.val(b);
                let (ac, bc, o) = if ao == bo {
                    (ac, bc, ao)
                } else {
                    // Both held, so the result is one or the other.
                    let ac = if ao { ac } else { self.rt_val(ac, a.ty) };
                    let bc = if bo { bc } else { self.rt_val(bc, b.ty) };
                    (ac, bc, true)
                };
                let ac = if o {
                    self.conv_o(ac, a.ty, e.ty)
                } else {
                    self.conv_b(ac, a.ty, e.ty)
                };
                let bc = if o {
                    self.conv_o(bc, b.ty, e.ty)
                } else {
                    self.conv_b(bc, b.ty, e.ty)
                };
                (format!("(({}) ? ({}) : ({}))", c, ac, bc), o && managed)
            }
            ExprKind::Coalesce(a, b) => lent(self.coalesce(a, b, e.ty)),
            ExprKind::Field(x, i) => {
                let c = self.expr(x);
                lent(match self.p.types.get(x.ty) {
                    Ty::Record(r) => format!("({}).{}", c, self.field_c(*r, *i)),
                    Ty::Error => {
                        let f = ["message", "cause", "file", "line", "function"][*i];
                        if f == "cause" {
                            format!("((ppl_plain_error *)({}))->cause", c)
                        } else {
                            format!("({})->{}", c, f)
                        }
                    }
                    other => unreachable!("field of {:?}", other),
                })
            }
            ExprKind::Call(f, args) if self.p.c_imports.contains_key(&f.0) => {
                fresh(self.c_call(*f, args, e))
            }
            ExprKind::Call(f, args) => {
                // Arguments run in the order they are written, so a named
                // argument given first runs first; defaults run last. The
                // function holds its arguments.
                let refs: Vec<&Expr> = args.iter().collect();
                let order = written_order(args, e);
                // A function of the runtime borrows its arguments.
                let rt_fn = self.p.fns[f.0 as usize].extern_c.clone();
                let (target, lend) = self.call_target(*f, args.len());
                let own: Vec<bool> = lend.iter().map(|&l| rt_fn.is_none() && !l).collect();
                let (pre, mut v) = self.call_operands(&refs, &order, &own, &lend);
                for (j, a) in args.iter().enumerate() {
                    v[j] = self.pass(*f, j, std::mem::take(&mut v[j]), a.ty);
                }
                let name = rt_fn.unwrap_or(target);
                fresh(wrap(pre, format!("{}({})", name, v.join(", "))))
            }
            ExprKind::Builtin(b, args) => self.builtin(b, args, e, line),
            ExprKind::Record(r, fields) => {
                let refs: Vec<&Expr> = fields.iter().collect();
                let order = written_order(fields, e);
                let own = vec![true; fields.len()];
                let (pre, v) = self.operands_in(&refs, &order, &own);
                let rt = self.rec_ty(*r);
                let rc = self.ct(rt);
                let rec = &self.p.records[r.0 as usize];
                let code = if rec.is_error {
                    let mut s = format!(
                        "(({rc}){{ .h = {{ {}, sizeof({rc}), {}, {}, {}, {} }}, .cause = {}",
                        rt.0, v[0], v[2], v[3], v[4], v[1]
                    );
                    for (i, x) in v.iter().enumerate().skip(5) {
                        s.push_str(&format!(", .{} = {}", self.field_c(*r, i), x));
                    }
                    s.push_str(" })");
                    s
                } else if v.is_empty() {
                    format!("(({}){{0}})", rc)
                } else {
                    let inits: Vec<String> = v
                        .iter()
                        .enumerate()
                        .map(|(i, x)| format!(".{} = {}", self.field_c(*r, i), x))
                        .collect();
                    format!("(({}){{ {} }})", rc, inits.join(", "))
                };
                fresh(wrap(pre, code))
            }
            ExprKind::With(x, changes) => {
                let Ty::Record(r) = *self.p.types.get(x.ty) else {
                    unreachable!("`with` on a record")
                };
                // The base and the new values run first, each held by the
                // pool; then the copy takes its own hold of each field.
                let rc = self.ct(x.ty);
                let t = self.tmp();
                let mut s = String::from("({ ");
                let base = self.owned(x);
                let (code, bv) = self.pool_var(base, x.ty);
                s.push_str(&format!("{}; ", code));
                let mut vals = vec![];
                for (i, v) in changes {
                    let fty = self.p.records[r.0 as usize].fields[*i].ty;
                    let c = self.owned_to(v, fty);
                    let (code, var) = self.pool_var(c, fty);
                    s.push_str(&format!("{}; ", code));
                    vals.push((*i, var, fty));
                }
                let b = self.rt_val(bv, x.ty);
                s.push_str(&format!("{} {} = {}; ", rc, t, b));
                for (i, var, fty) in vals {
                    let fc = format!("{}.{}", t, self.field_c(r, i));
                    let rl = self.rl_code(&fc, fty);
                    let nv = self.rt_val(var, fty);
                    s.push_str(&format!("{}{} = {}; ", rl, fc, nv));
                }
                s.push_str(&format!("{}; }})", t));
                fresh(s)
            }
            ExprKind::Try(x) => lent(self.try_(x, e.ty)),
            ExprKind::Move(x) => {
                // The value, then the variable it came from is emptied of
                // its resource; anything counted stays with the variable.
                let c = self.expr(x);
                let mut inner = &**x;
                while let ExprKind::Coerce(y) | ExprKind::Narrow(y) = &inner.kind {
                    inner = y;
                }
                lent(match inner.kind {
                    ExprKind::Local(l) => {
                        let (name, lt) = self.locals[l.0 as usize].clone();
                        let t = self.tmp();
                        let tc = self.ct(x.ty);
                        let f = self.forget_code(&name, lt);
                        format!("({{ {} {} = {}; {}{}; }})", tc, t, c, f, t)
                    }
                    _ => c,
                })
            }
            ExprKind::Match(m) => {
                if self.voidish(e.ty) {
                    let code = self.match_code(m, None);
                    lent(format!("({{ {} }})", code))
                } else {
                    let r = self.tmp();
                    let c = self.ct(e.ty);
                    let code = self.match_code(m, Some((&r, e.ty)));
                    fresh(format!("({{ {} {}; {} {}; }})", c, r, code, r))
                }
            }
            ExprKind::Check(ch) => {
                if self.voidish(e.ty) {
                    let code = self.check_code(ch, None);
                    lent(format!("({{ {} }})", code))
                } else {
                    let r = self.tmp();
                    let c = self.ct(e.ty);
                    let code = self.check_code(ch, Some((&r, e.ty)));
                    fresh(format!("({{ {} {}; {} {}; }})", c, r, code, r))
                }
            }
            ExprKind::Coerce(x) | ExprKind::Narrow(x) => {
                let (c, o) = self.val(x);
                if o {
                    (self.conv_o(c, x.ty, e.ty), managed)
                } else {
                    lent(self.conv_b(c, x.ty, e.ty))
                }
            }
            ExprKind::Array(items) => fresh(self.array_lit(items, e.ty)),
            ExprKind::Map(pairs) => {
                let ps: Vec<(&Expr, Option<&Expr>)> =
                    pairs.iter().map(|(k, v)| (k, Some(v))).collect();
                fresh(self.map_lit(&ps, e.ty))
            }
            ExprKind::Set(items) => {
                let ps: Vec<(&Expr, Option<&Expr>)> = items.iter().map(|k| (k, None)).collect();
                fresh(self.map_lit(&ps, e.ty))
            }
            ExprKind::Index {
                object,
                index,
                proven,
            } => {
                let c = self.index_read(object, index, *proven, e.ty, line);
                (c, managed && !*proven)
            }
            ExprKind::Coll(op, args) => {
                // The length of an array of threads only looks at it.
                let peek = std::mem::replace(
                    &mut self.peek_threads,
                    matches!(op, CollOp::Len | CollOp::IsEmpty),
                );
                let c = self.coll(*op, args, e.ty);
                self.peek_threads = peek;
                (c, managed && crate::coll::coll_fresh(*op))
            }
            ExprKind::CollMut { place, op, args } => {
                fresh(self.coll_mut(place, *op, args, e.ty, line))
            }
            ExprKind::Zero => lent(self.zero(e.ty)),
            ExprKind::Fill(x) => fresh(self.fill(x, e.ty)),
            ExprKind::ObjField(x, c, i) => {
                let o = self.expr(x);
                let code = self.obj_field(&o, *c, *i);
                let p = self.p;
                let f = &p.classes[c.0 as usize].fields[*i];
                lent(if f.lent {
                    self.pin(code, f.ty, &f.name, line)
                } else {
                    code
                })
            }
            ExprKind::Static(c, i) => lent(self.static_c(*c, *i)),
            ExprKind::New(c, args) => fresh(self.new_obj(*c, args, e)),
            ExprKind::Virtual { class, slot, args } => {
                fresh(self.dynamic_call(args, e, crate::class::DynTarget::Slot(*class, *slot)))
            }
            ExprKind::IfaceCall {
                iface,
                method,
                args,
            } => fresh(self.dynamic_call(args, e, crate::class::DynTarget::Iface(*iface, *method))),
            ExprKind::FnRef(f) => lent(self.fn_ref(*f, e.ty)),
            ExprKind::Closure { f, captures } => fresh(self.closure(*f, captures, e)),
            ExprKind::CallValue(callee, args) => fresh(self.call_value(callee, args)),
            ExprKind::Spawn(f, args) => (self.spawn(*f, args, e, line), true),
            ExprKind::Wait(l) => fresh(self.wait(*l, e.ty)),
            ExprKind::Deref(l) => lent(self.deref(*l)),
            ExprKind::LockTry {
                targets,
                read,
                timeout,
                body,
            } => lent(self.lock_try(targets, *read, timeout.as_deref(), body, line)),
            ExprKind::Sync(op, xs) => {
                let c = self.sync(*op, xs, e.ty, line);
                (c, managed && *op == SyncOp::Receive)
            }
        }
    }

    fn interp(&mut self, parts: &[InterpPart]) -> String {
        let b = self.tmp();
        let mut s = format!("({{ ppl_buf {} = {{0}}; ", b);
        for part in parts {
            match part {
                InterpPart::Text(t) if t.is_empty() => {}
                InterpPart::Text(t) => {
                    s.push_str(&format!(
                        "ppl_buf_add(&{}, {}, {}); ",
                        b,
                        crate::c_bytes(t.as_bytes()),
                        t.len()
                    ));
                }
                InterpPart::Value(v) => {
                    let v = self.text_of(v);
                    let c = self.expr(v);
                    let t = self.text_b(c, v.ty);
                    s.push_str(&format!("ppl_buf_str(&{}, {}); ", b, t));
                }
            }
        }
        s.push_str(&format!("ppl_buf_done(&{}); }})", b));
        s
    }

    fn unary(&mut self, op: UnaryOp, x: &Expr, line: i64) -> String {
        let c = self.expr(x);
        match op {
            UnaryOp::Neg => match self.p.types.get(x.ty) {
                Ty::Int(i) => format!("ppl_neg_{}({}, {})", int_s(*i), c, line),
                Ty::Duration => format!("ppl_neg_i64({}, {})", c, line),
                _ => format!("(-({}))", c),
            },
            UnaryOp::BitNot => {
                let t = self.ct(x.ty);
                format!("(({})~({}))", t, c)
            }
            UnaryOp::Not => format!("(!({}))", c),
            UnaryOp::Plus => c,
            other => unreachable!("{:?} is an IncDec", other),
        }
    }

    /// A place with no index in it, as a C lvalue.
    pub(crate) fn place(&self, place: &Place) -> String {
        match place {
            Place::Local(l) => self.locals[l.0 as usize].0.clone(),
            Place::Field(inner, i) => {
                let Ty::Record(r) = *self.p.types.get(self.place_ty(inner)) else {
                    unreachable!("field of a record")
                };
                format!("{}.{}", self.place(inner), self.field_c(r, *i))
            }
            Place::Static(c, i) => self.static_c(*c, *i),
            Place::Deref(l) => self.deref(*l),
            Place::Index { .. } | Place::ObjField { .. } => {
                unreachable!("a place with an index or an object is written through `index_place`")
            }
        }
    }

    pub(crate) fn place_ty(&self, place: &Place) -> TyId {
        match place {
            Place::Local(l) => self.locals[l.0 as usize].1,
            Place::Field(inner, i) => {
                let Ty::Record(r) = *self.p.types.get(self.place_ty(inner)) else {
                    unreachable!("field of a record")
                };
                self.p.records[r.0 as usize].fields[*i].ty
            }
            Place::Index { base, .. } => self.elem_ty(self.place_ty(base)),
            Place::ObjField { class, field, .. } => {
                self.p.classes[class.0 as usize].fields[*field].ty
            }
            Place::Static(c, i) => self.p.classes[c.0 as usize].statics[*i].ty,
            Place::Deref(l) => self
                .p
                .types
                .handle_of(self.locals[l.0 as usize].1)
                .map(|(_, x)| x)
                .unwrap_or(Types::UNKNOWN),
        }
    }

    /// A pointer to a place, which a C function changes in place.
    fn place_addr(&mut self, place: &Place, line: i64) -> String {
        if crate::coll::has_index(place) {
            let (pre, ptr) = self.index_place(place, line, None);
            return format!("({{ {}(void *)({}); }})", pre, ptr);
        }
        format!("((void *)&{})", self.place(place))
    }

    fn inc_dec(&mut self, op: UnaryOp, place: &Place, line: i64) -> String {
        let pt = self.place_ty(place);
        if crate::coll::has_index(place) {
            let (mut pre, ptr) = self.index_place(place, line, None);
            let p = self.tmp();
            let c = self.ct(pt);
            pre.push_str(&format!("{} *{} = {}; ", c, p, ptr));
            let code = self.inc_dec_on(op, &format!("(*{})", p), pt, line);
            return format!("({{ {}{}; }})", pre, code);
        }
        let pc = self.place(place);
        self.inc_dec_on(op, &pc, pt, line)
    }

    fn inc_dec_on(&mut self, op: UnaryOp, pc: &str, pt: TyId, line: i64) -> String {
        let Some(i) = self.p.types.int_ty(pt) else {
            unreachable!("++ on an integer")
        };
        let f = if matches!(op, UnaryOp::PreInc | UnaryOp::PostInc) {
            "add"
        } else {
            "sub"
        };
        let s = int_s(i);
        if matches!(op, UnaryOp::PreInc | UnaryOp::PreDec) {
            format!("({pc} = ppl_{f}_{s}({pc}, 1, {line}))")
        } else {
            let t = self.tmp();
            format!(
                "({{ {} {t} = {pc}; {pc} = ppl_{f}_{s}({t}, 1, {line}); {t}; }})",
                int_c(i)
            )
        }
    }

    fn binary(&mut self, op: BinaryOp, operand: TyId, lhs: &Expr, rhs: &Expr, line: i64) -> String {
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let (a, b) = (self.expr(lhs), self.expr(rhs));
            let o = if op == BinaryOp::And { "&&" } else { "||" };
            return format!("(({}) {} ({}))", a, o, b);
        }
        // `n * 5s` is kept as `5s * n`, so the right operand may be the one
        // written first.
        let order = if rhs.span.lo < lhs.span.lo {
            [1, 0]
        } else {
            [0, 1]
        };
        let (pre, v) = self.operands_in(&[lhs, rhs], &order, &[false, false]);
        let code = self.binop(op, operand, &v[0], &v[1], line);
        wrap(pre, code)
    }

    /// `a op b` where `a` has type `t`; for shifts and for scaling a
    /// duration, `b` is an integer.
    pub(crate) fn binop(&mut self, op: BinaryOp, t: TyId, a: &str, b: &str, line: i64) -> String {
        use BinaryOp::*;
        let p = self.p;
        match op {
            Eq => return self.eq(a, b, t),
            Ne => return format!("(!{})", self.eq(a, b, t)),
            Cmp => {
                // Compare two temporaries, so each side runs once.
                let (x, y) = (self.tmp(), self.tmp());
                let c = self.ct(t);
                let lt = self.binop(Lt, t, &x, &y, line);
                let gt = self.binop(Gt, t, &x, &y, line);
                // Written as a choice, so `(a <=> b) < 0` reduces to
                // `a < b` once the C compiler sees both.
                return format!(
                    "({{ {c} {x} = {a}; {c} {y} = {b}; ({lt}) ? INT64_C(-1) : (int64_t)({gt}); }})"
                );
            }
            _ => {}
        }
        let cmp = |o: BinaryOp| match o {
            Lt => Some("<"),
            Le => Some("<="),
            Gt => Some(">"),
            Ge => Some(">="),
            _ => None,
        };
        match p.types.get(t) {
            Ty::Int(i) => {
                let s = int_s(*i);
                match op {
                    Add | Sub | Mul | Div | Rem | Pow => {
                        let n = match op {
                            Add => "add",
                            Sub => "sub",
                            Mul => "mul",
                            Div => "div",
                            Rem => "rem",
                            _ => "pow",
                        };
                        format!("ppl_{}_{}({}, {}, {})", n, s, a, b, line)
                    }
                    Shl | Shr => {
                        let n = if op == Shl { "shl" } else { "shr" };
                        format!("ppl_{}_{}({}, (int64_t)({}), {})", n, s, a, b, line)
                    }
                    BitAnd | BitOr | BitXor => {
                        let o = match op {
                            BitAnd => "&",
                            BitOr => "|",
                            _ => "^",
                        };
                        format!("(({})(({}) {} ({})))", int_c(*i), a, o, b)
                    }
                    o => format!("(({}) {} ({}))", a, cmp(o).expect("a comparison"), b),
                }
            }
            Ty::Float(f) => {
                let single = *f == FloatTy::F32;
                match op {
                    Add => format!("(({}) + ({}))", a, b),
                    Sub => format!("(({}) - ({}))", a, b),
                    Mul => format!("(({}) * ({}))", a, b),
                    Div => format!("(({}) / ({}))", a, b),
                    Rem => format!("{}({}, {})", if single { "fmodf" } else { "fmod" }, a, b),
                    Pow => format!("{}({}, {})", if single { "powf" } else { "pow" }, a, b),
                    o => format!("(({}) {} ({}))", a, cmp(o).expect("a comparison"), b),
                }
            }
            Ty::Duration => match op {
                Add => format!("ppl_add_i64({}, {}, {})", a, b, line),
                Sub => format!("ppl_sub_i64({}, {}, {})", a, b, line),
                Mul => format!("ppl_mul_i64({}, (int64_t)({}), {})", a, b, line),
                Div => format!("ppl_div_i64({}, (int64_t)({}), {})", a, b, line),
                o => format!("(({}) {} ({}))", a, cmp(o).expect("a comparison"), b),
            },
            Ty::String => format!(
                "(ppl_str_cmp({}, {}) {} 0)",
                a,
                b,
                cmp(op).expect("a comparison")
            ),
            Ty::Bytes if op == Add => format!("ppl_str_concat({}, {})", a, b),
            Ty::Enum(e) => {
                // Backed enums order by their values (section 5.5).
                let bt = p.enums[e.0 as usize]
                    .backing
                    .expect("only backed enums are ordered");
                let (x, y) = (
                    format!("e{}_values[{}]", e.0, a),
                    format!("e{}_values[{}]", e.0, b),
                );
                self.binop(op, bt, &x, &y, line)
            }
            other => unreachable!("{:?} on {:?}", op, other),
        }
    }

    fn coalesce(&mut self, a: &Expr, b: &Expr, ty: TyId) -> String {
        let p = self.p;
        let inner = p
            .types
            .members(a.ty)
            .into_iter()
            .find(|&m| m != Types::NULL)
            .expect("`??` on `?T`");
        let ac = self.expr(a);
        let t = self.tmp();
        let uc = self.ct(a.ty);
        let v = self.read_member(t.clone(), inner);
        let v = self.conv_b(v, inner, ty);
        let bc = self.expr_to(b, ty);
        format!(
            "({{ {} {} = {}; {}.tag == {} ? ({}) : ({}); }})",
            uc,
            t,
            ac,
            t,
            Types::NULL.0,
            bc,
            v
        )
    }

    fn try_(&mut self, x: &Expr, res: TyId) -> String {
        let p = self.p;
        let inner = x.ty;
        let c = self.expr(x);
        if !p.types.has_error(inner) {
            return c;
        }
        let t = self.tmp();
        let e = self.tmp();
        let ic = self.ct(inner);
        let (cond, ptr) = if p.types.is_union(inner) {
            (
                format!("ppl_is_error_tag({}.tag)", t),
                format!("{}.u.err", t),
            )
        } else {
            ("1".to_string(), self.conv_b(t.clone(), inner, Types::ERROR))
        };
        let cleanup = self.exit_cleanup();
        let on_err = if self.is_main {
            // Held, so the cleanup cannot let go of it first.
            format!("ppl_err_rt({e}); {cleanup}ppl_top_error({e});")
        } else {
            // The error may belong to a temporary the cleanup lets go of.
            let ret = self.ret;
            format!(
                "ppl_err_rt({}); {}return {};",
                e,
                cleanup,
                self.conv(e.clone(), Types::ERROR, ret)
            )
        };
        let value = if self.voidish(res) {
            "(void)0".to_string()
        } else {
            self.conv_b(t.clone(), inner, res)
        };
        format!("({{ {ic} {t} = {c}; if ({cond}) {{ ppl_err_head *{e} = {ptr}; {on_err} }} {value}; }})")
    }

    fn builtin(&mut self, b: &Builtin, args: &[Expr], e: &Expr, line: i64) -> (String, bool) {
        if let Builtin::Prim(op) = b {
            return self.prim(*op, args, e.ty, line);
        }
        let p = self.p;
        let managed = self.managed(e.ty);
        let fresh = match b {
            Builtin::PlainError
            | Builtin::CStrToString
            | Builtin::CReadBytes
            | Builtin::StrIndex
            | Builtin::Parse
            | Builtin::Wrap
            | Builtin::CauseText
            | Builtin::Concat
            | Builtin::VecMap
            | Builtin::TestTempDir => true,
            Builtin::Convert => {
                e.ty == Types::STRING && !matches!(p.types.get(args[0].ty), Ty::String | Ty::Bytes)
            }
            _ => false,
        };
        let code = match b {
            Builtin::Assert => {
                let c = self.expr(&args[0]);
                let m = match args.get(1) {
                    Some(m) => self.expr(m),
                    None => "PPL_LIT(\"\", 0)".into(),
                };
                format!("({{ if (!({})) ppl_assert_fail({}, {}); }})", c, line, m)
            }
            Builtin::Panic => {
                let m = self.expr(&args[0]);
                format!("ppl_panic_at({}, \"\", {})", line, m)
            }
            Builtin::PlainError => {
                let m = self.expr(&args[0]);
                format!(
                    "ppl_error_new({}, {}, {})",
                    m,
                    line,
                    lit(self.fn_name.as_bytes())
                )
            }
            Builtin::StrLen => {
                let s = self.expr(&args[0]);
                format!("ppl_str_len({})", s)
            }
            Builtin::Identity => {
                let o = self.expr(&args[0]);
                format!("((int64_t)(intptr_t)({}))", o)
            }
            Builtin::CStrTemp => {
                // Only as a C call's argument, which frees it (`c_call`).
                let s = self.expr(&args[0]);
                format!("ppl_cstr_tmp({}, {})", s, line)
            }
            Builtin::CSizeOf | Builtin::CAlignOf | Builtin::COffsetOf => {
                self.c_layout_query(b, args)
            }
            Builtin::CBytesPtr => unreachable!("only as a C call's argument (`c_call`)"),
            Builtin::CValAddr => unreachable!("only as a C call's argument (`c_call`)"),
            Builtin::CAddr => {
                let l = self.expr(&args[0]);
                format!("((void *)&{})", l)
            }
            Builtin::CStrToString => {
                let c = self.expr(&args[0]);
                format!("ppl_cstr_to_str({}, {})", c, line)
            }
            Builtin::CFnPtr => self.c_fn_ptr(&args[0]),
            Builtin::CRead
            | Builtin::CWrite
            | Builtin::COffset
            | Builtin::CReadBytes
            | Builtin::CWriteBytes => self.c_memory(b, args, e.ty, line),
            Builtin::CIsNull => {
                let c = self.expr(&args[0]);
                format!("(({}) == NULL)", c)
            }
            Builtin::StrIndex => {
                let (pre, v) = self.operands(&[&args[0], &args[1]]);
                wrap(
                    pre,
                    format!("ppl_str_index({}, (int64_t)({}), {})", v[0], v[1], line),
                )
            }
            Builtin::Convert => {
                let c = self.expr(&args[0]);
                self.convert(c, args[0].ty, e.ty, line)
            }
            Builtin::Parse => {
                let c = self.expr(&args[0]);
                self.parse(c, e.ty, line)
            }
            Builtin::EnumValue => {
                let Ty::Enum(id) = *p.types.get(args[0].ty) else {
                    unreachable!(".value on an enum")
                };
                let c = self.expr(&args[0]);
                format!("e{}_values[{}]", id.0, c)
            }
            Builtin::EnumFrom(id) => {
                let en = &p.enums[id.0 as usize];
                let bt = en.backing.expect("a backed enum");
                let et = p
                    .types
                    .members(e.ty)
                    .into_iter()
                    .find(|&m| m != Types::NULL)
                    .expect("?enum");
                let bc = self.ct(bt);
                let uc = self.ct(e.ty);
                let v = self.expr(&args[0]);
                let (t, r, i) = (self.tmp(), self.tmp(), self.tmp());
                let test = self.eq(&format!("e{}_values[{}]", id.0, i), &t, bt);
                format!(
                    "({{ {bc} {t} = {v}; {uc} {r}; {r}.tag = {}; for (int32_t {i} = 0; {i} < {}; {i}++) if ({test}) {{ {r}.tag = {}; {r}.u.m{} = {i}; break; }} {r}; }})",
                    Types::NULL.0,
                    en.cases.len(),
                    et.0,
                    et.0
                )
            }
            Builtin::TestEqual(_)
            | Builtin::TestNear
            | Builtin::TestIsError(_)
            | Builtin::TestFail
            | Builtin::TestSkip
            | Builtin::TestTempDir => self.test_builtin(b, args, line),
            Builtin::Prim(_) => unreachable!("handled above"),
            Builtin::Wrap => {
                let refs: Vec<&Expr> = args.iter().collect();
                let (pre, v) = self.operands(&refs);
                let err = &args[0];
                let ptr = if p.types.is_union(err.ty) {
                    let t = self.tmp();
                    let c = self.ct(err.ty);
                    format!("({{ {} {} = {}; {}.u.err; }})", c, t, v[0], t)
                } else {
                    self.conv_b(v[0].clone(), err.ty, Types::ERROR)
                };
                let w = wrap(
                    pre,
                    format!(
                        "ppl_wrap({}, {}, {}, {}, {})",
                        ptr, v[1], v[2], v[3], v[4]
                    ),
                );
                self.conv_o(w, Types::ERROR, e.ty)
            }
            // Read by the `slice` that takes it, which counts it from the end.
            Builtin::FromEnd => self.expr(&args[0]),
            Builtin::VecMap => self.vec_map(args, e.ty, line),
            Builtin::VecReduce => self.vec_reduce(args, e.ty, line),
            Builtin::Concat => {
                let refs: Vec<&Expr> = args.iter().collect();
                let (pre, v) = self.operands(&refs);
                let et = match p.types.get(e.ty) {
                    Ty::Array(t) => *t,
                    _ => Types::UNKNOWN,
                };
                let ec = self.ct(et);
                let sh = self.rt_fn(et);
                let t = self.tmp();
                wrap(
                    pre,
                    format!(
                        "({{ ppl_vec {t}[] = {{ {} }}; ppl_vec_concat(sizeof({ec}), {sh}, {}, {t}); }})",
                        v.join(", "),
                        v.len()
                    ),
                )
            }
            Builtin::CauseText => {
                let refs: Vec<&Expr> = args.iter().collect();
                let (pre, v) = self.operands(&refs);
                let err = &args[0];
                let ptr = if p.types.is_union(err.ty) {
                    let t = self.tmp();
                    let c = self.ct(err.ty);
                    format!("({{ {} {} = {}; {}.u.err; }})", c, t, v[0], t)
                } else {
                    self.conv_b(v[0].clone(), err.ty, Types::ERROR)
                };
                wrap(pre, format!("ppl_cause_text({})", ptr))
            }
        };
        (code, fresh && managed)
    }

    /// `int8(x)`, `float(n)`, `string(x)` and the other conversions
    /// (section 3.11).
    fn convert(&mut self, c: String, from: TyId, to: TyId, line: i64) -> String {
        let p = self.p;
        let tc = self.ct(to);
        match (p.types.get(from), p.types.get(to)) {
            (Ty::CStr | Ty::CPtr, Ty::CStr | Ty::CPtr) => format!("(({})({}))", tc, c),
            // An address as a number and back (section 15.6).
            (Ty::CPtr, Ty::Int(_)) | (Ty::Int(_), Ty::CPtr) => {
                format!("(({})(uintptr_t)({}))", tc, c)
            }
            (_, Ty::String) => self.text(c, from),
            (&Ty::Int(a), &Ty::Int(b)) => {
                // A conversion that loses range overflows, and overflow
                // panics (sections 3.11 and 5.4).
                let mut conds = vec![];
                let t = self.tmp();
                if a.min() < b.min() {
                    conds.push(format!("{} < {}", t, b.min()));
                }
                if a.max() > b.max() {
                    if a.signed() {
                        conds.push(format!("(int64_t){} > INT64_C({})", t, b.max()));
                    } else {
                        conds.push(format!("(uint64_t){} > UINT64_C({})", t, b.max()));
                    }
                }
                if conds.is_empty() {
                    return format!("(({})({}))", tc, c);
                }
                format!(
                    "({{ {} {t} = {c}; if ({}) ppl_panic_c({line}, \"integer overflow in conversion to {}\"); ({tc}){t}; }})",
                    int_c(a),
                    conds.join(" || "),
                    b.name()
                )
            }
            (Ty::Float(_), Ty::Int(b)) => {
                format!("ppl_f2i_{}((double)({}), {})", int_s(*b), c, line)
            }
            _ => format!("(({})({}))", tc, c),
        }
    }

    /// `int("12")` and the other parses from text, giving `T|error`.
    fn parse(&mut self, c: String, rt: TyId, line: i64) -> String {
        let p = self.p;
        let to = p
            .types
            .members(rt)
            .into_iter()
            .find(|&m| !p.types.is_error_member(m))
            .expect("T|error");
        let uc = self.ct(rt);
        let tc = self.ct(to);
        let (s, r, v, e) = (self.tmp(), self.tmp(), self.tmp(), self.tmp());
        let func = lit(self.fn_name.as_bytes());
        let (decl, test, name) = match p.types.get(to) {
            &Ty::Int(i) => {
                let lo = if i.min() == i64::MIN as i128 {
                    "INT64_MIN".to_string()
                } else {
                    format!("INT64_C({})", i.min())
                };
                (
                    format!("uint64_t {v};"),
                    format!(
                        "ppl_parse_i({s}, {lo}, UINT64_C({}), {}, &{v})",
                        i.max(),
                        i.signed()
                    ),
                    i.name(),
                )
            }
            // Read as the type it has, so a `float32` is rounded once.
            Ty::Float(FloatTy::F32) => (
                format!("float {v};"),
                format!("ppl_parse_f32({s}, &{v})"),
                "float32",
            ),
            Ty::Float(_) => (
                format!("double {v};"),
                format!("ppl_parse_f({s}, &{v})"),
                "float",
            ),
            other => unreachable!("parse to {:?}", other),
        };
        format!(
            "({{ ppl_str {s} = {c}; {uc} {r}; {decl} if ({test}) {{ {r}.tag = {}; {r}.u.m{} = ({tc}){v}; }} else {{ ppl_err_head *{e} = ppl_parse_error({s}, \"{name}\", {line}, {func}); {r}.tag = {e}->type; {r}.u.err = {e}; }} {r}; }})",
            to.0, to.0
        )
    }
}

/// The operands of a chain of `+` that joins strings, left to right.
pub(crate) fn concat_parts<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    if let ExprKind::Concat(a, b) = &e.kind {
        concat_parts(a, out);
        concat_parts(b, out);
    } else {
        out.push(e);
    }
}
