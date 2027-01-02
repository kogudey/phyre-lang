//! The methods of `string`, `bytes` and the number types (sections 19.1
//! and 19.3). String methods call the runtime's `ppl_s_…` functions, which
//! borrow their arguments; number methods are written out for their type.

use crate::{int_c, wrap, Gen};
use ppl_sema::hir::{Builtin, Expr, ExprKind, PrimOp};
use ppl_sema::types::{FloatTy, Ty, TyId, Types};
use ppl_syntax::ast::BinaryOp;

impl<'a> Gen<'a> {
    /// The code for `x.op(…)`, and whether it gives a value the code
    /// holds (a new string or array).
    pub(crate) fn prim(
        &mut self,
        op: PrimOp,
        args: &[Expr],
        ty: TyId,
        line: i64,
    ) -> (String, bool) {
        if op == PrimOp::Replace {
            if let Some(code) = self.replace_chain(args) {
                return (code, self.managed(ty));
            }
        }
        let p = self.p;
        let ot = args[0].ty;
        let refs: Vec<&Expr> = args.iter().collect();
        let (pre, v) = self.operands(&refs);
        let text = matches!(p.types.get(ot), Ty::String);
        let fresh = self.managed(ty);
        use PrimOp::*;
        let code = match op {
            ByteLen => format!("({}).len", v[0]),
            FromUtf8 => {
                let (s, r, e) = (self.tmp(), self.tmp(), self.tmp());
                let uc = self.ct(ty);
                let func = crate::lit(self.fn_name.as_bytes());
                let msg = crate::lit(b"the bytes are not valid UTF-8");
                format!(
                    "({{ ppl_str {s} = {}; {uc} {r}; if (ppl_utf8_valid({s}.p, {s}.len)) {{ {r}.tag = {}; {r}.u.m{} = ppl_str_rt({s}); }} else {{ ppl_err_head *{e} = ppl_error_new({msg}, {line}, {func}); {r}.tag = {e}->type; {r}.u.err = {e}; }} {r}; }})",
                    v[0],
                    Types::STRING.0,
                    Types::STRING.0
                )
            }
            FromCodePoint => {
                let (c, r, e) = (self.tmp(), self.tmp(), self.tmp());
                let uc = self.ct(ty);
                let func = crate::lit(self.fn_name.as_bytes());
                let msg = crate::lit(b"the number is not a Unicode code point");
                format!(
                    "({{ int64_t {c} = {}; {uc} {r}; if (ppl_cp_valid({c})) {{ {r}.tag = {}; {r}.u.m{} = ppl_str_from_cp({c}); }} else {{ ppl_err_head *{e} = ppl_error_new({msg}, {line}, {func}); {r}.tag = {e}->type; {r}.u.err = {e}; }} {r}; }})",
                    v[0],
                    Types::STRING.0,
                    Types::STRING.0
                )
            }
            BytesOf => format!("ppl_bytes_of({})", v[0]),
            ByteAt => format!(
                "ppl_b_at({}, {}, {line})",
                v[0],
                self.idx64(v[1].clone(), args[1].ty)
            ),
            ByteGet => {
                let (s, i) = (self.tmp(), self.tmp());
                let byte = format!("(uint8_t){s}.p[{i}]");
                let ut = p
                    .types
                    .members(ty)
                    .into_iter()
                    .find(|&m| m != Types::NULL)
                    .expect("?byte");
                let got = self.conv(byte, ut, ty);
                let none = self.null_of(ty);
                format!(
                    "({{ ppl_str {s} = {}; int64_t {i} = {}; {i} >= 0 && {i} < {s}.len ? {got} : {none}; }})",
                    v[0],
                    self.idx64(v[1].clone(), args[1].ty)
                )
            }
            StrGet => {
                let c = self.tmp();
                let got = self.conv(c.clone(), Types::STRING, ty);
                let none = self.null_of(ty);
                format!(
                    "({{ ppl_str {c}; ppl_str_get({}, {}, &{c}) ? {got} : {none}; }})",
                    v[0],
                    self.idx64(v[1].clone(), args[1].ty)
                )
            }
            IsEmpty => format!("(({}).len == 0)", v[0]),
            Contains => format!("ppl_s_contains({}, {})", v[0], v[1]),
            StartsWith => format!("ppl_s_starts({}, {})", v[0], v[1]),
            EndsWith => format!("ppl_s_ends({}, {})", v[0], v[1]),
            Find | FindLast => {
                let call = if op == Find {
                    format!(
                        "ppl_s_find({}, {}, {}, {})",
                        v[0],
                        v[1],
                        self.idx64(v[2].clone(), args[2].ty),
                        text
                    )
                } else {
                    format!("ppl_s_find_last({}, {}, {})", v[0], v[1], text)
                };
                let j = self.tmp();
                let got = self.conv(j.clone(), Types::INT, ty);
                let none = self.null_of(ty);
                format!("({{ int64_t {j} = {call}; {j} >= 0 ? {got} : {none}; }})")
            }
            Slice => {
                let mut start = self.idx64(v[1].clone(), args[1].ty);
                let ends = crate::coll::from_end(&args[1]) || crate::coll::from_end(&args[2]);
                let (s, n) = (self.tmp(), self.tmp());
                if crate::coll::from_end(&args[1]) {
                    start = format!("(({n}) - ({start}))");
                }
                let et = args[2].ty;
                let end = if p.types.is_union(et) {
                    let t = self.tmp();
                    let c = self.ct(et);
                    format!(
                        "({{ {c} {t} = {}; {t}.tag != {} ? {t}.u.m{} : INT64_MAX; }})",
                        v[2],
                        Types::NULL.0,
                        Types::INT.0
                    )
                } else if et == Types::NULL {
                    "INT64_MAX".to_string()
                } else if crate::coll::from_end(&args[2]) {
                    format!("(({n}) - ({}))", v[2])
                } else {
                    self.idx64(v[2].clone(), et)
                };
                if ends {
                    // The length, read once, for the bounds counted from the end.
                    let len = if text { format!("ppl_str_len({s})") } else { format!("{s}.len") };
                    format!("({{ ppl_str {s} = {}; int64_t {n} = {len}; ppl_s_slice({s}, {start}, {end}, {text}); }})", v[0])
                } else {
                    format!("ppl_s_slice({}, {}, {}, {})", v[0], start, end, text)
                }
            }
            Replace => format!("ppl_s_replace({}, {}, {}, {})", v[0], v[1], v[2], line),
            Split => format!("ppl_s_split({}, {}, {})", v[0], v[1], line),
            Repeat => format!("ppl_s_repeat({}, {}, {})", v[0], v[1], line),
            Lower => format!("ppl_s_lower({})", v[0]),
            Upper => format!("ppl_s_upper({})", v[0]),
            IsLetter => format!("ppl_s_is_letter({})", v[0]),
            Trim => format!("ppl_s_trim({}, 3)", v[0]),
            TrimStart => format!("ppl_s_trim({}, 1)", v[0]),
            TrimEnd => format!("ppl_s_trim({}, 2)", v[0]),
            PadStart | PadEnd => format!(
                "ppl_s_pad({}, {}, {}, {}, {})",
                v[0],
                v[1],
                v[2],
                op == PadStart,
                line
            ),
            Lines => format!("ppl_s_lines({})", v[0]),
            Chars => format!("ppl_s_chars({})", v[0]),
            ToBytes => format!("ppl_str_rt({})", v[0]),
            Abs | Min | Max | Clamp | Pow => self.num_op(op, ot, &v, line),
            ToBase => {
                let Ty::Int(i) = *p.types.get(ot) else {
                    unreachable!("to_base on an integer")
                };
                if i.signed() {
                    let t = self.tmp();
                    format!(
                        "({{ int64_t {t} = {}; ppl_n_to_base({t} < 0 ? (uint64_t)0 - (uint64_t){t} : (uint64_t){t}, {t} < 0, {}, {line}); }})",
                        v[0], v[1]
                    )
                } else {
                    format!(
                        "ppl_n_to_base((uint64_t)({}), false, {}, {line})",
                        v[0], v[1]
                    )
                }
            }
            Round | Floor | Ceil | Trunc => {
                let f = match op {
                    Round => format!("ppl_n_round((double)({}), {})", v[0], v[1]),
                    Floor => format!("floor((double)({}))", v[0]),
                    Ceil => format!("ceil((double)({}))", v[0]),
                    _ => format!("trunc((double)({}))", v[0]),
                };
                let tc = self.ct(ot);
                format!("(({tc}){f})")
            }
            IsNan => format!("isnan({})", v[0]),
            IsFinite => format!("isfinite({})", v[0]),
            DurNanos => format!("((int64_t)({}))", v[0]),
            DurMillis => format!("((int64_t)({}) / 1000000)", v[0]),
            DurSeconds => format!("((double)({}) / 1e9)", v[0]),
            DurText => format!("ppl_str_from_duration({})", v[0]),
        };
        (wrap(pre, code), fresh)
    }

    /// `abs`, `min`, `max`, `clamp` and `pow` on a number of type `t`.
    fn num_op(&mut self, op: PrimOp, t: TyId, v: &[String], line: i64) -> String {
        let p = self.p;
        let tc = self.ct(t);
        let (a, b, c) = (self.tmp(), self.tmp(), self.tmp());
        let float = match p.types.get(t) {
            Ty::Float(f) => Some(*f),
            _ => None,
        };
        let fsuffix = if float == Some(FloatTy::F32) { "f" } else { "" };
        match op {
            PrimOp::Abs if t == Types::DURATION => {
                format!("({{ int64_t {a} = {}; {a} < 0 ? ppl_neg_i64({a}, {line}) : {a}; }})", v[0])
            }
            PrimOp::Abs => match float {
                Some(_) => format!("fabs{}({})", fsuffix, v[0]),
                None => {
                    let Ty::Int(i) = *p.types.get(t) else {
                        unreachable!()
                    };
                    if !i.signed() {
                        return v[0].clone();
                    }
                    let neg = self.binop(BinaryOp::Sub, t, &format!("(({})0)", int_c(i)), &a, line);
                    format!("({{ {tc} {a} = {}; {a} < 0 ? {neg} : {a}; }})", v[0])
                }
            },
            PrimOp::Min | PrimOp::Max => {
                if float.is_some() {
                    let f = if op == PrimOp::Min { "fmin" } else { "fmax" };
                    format!("{f}{fsuffix}({}, {})", v[0], v[1])
                } else {
                    let rel = if op == PrimOp::Min { "<" } else { ">" };
                    format!(
                        "({{ {tc} {a} = {}; {tc} {b} = {}; {a} {rel} {b} ? {a} : {b}; }})",
                        v[0], v[1]
                    )
                }
            }
            PrimOp::Clamp => format!(
                "({{ {tc} {a} = {}; {tc} {b} = {}; {tc} {c} = {}; if ({b} > {c}) ppl_panic_c({line}, \"clamp: the low end is above the high end\"); {a} < {b} ? {b} : {a} > {c} ? {c} : {a}; }})",
                v[0], v[1], v[2]
            ),
            PrimOp::Pow => {
                let e = self.tmp();
                let rb = self.binop(BinaryOp::Mul, t, &c, &a, line);
                let bb = self.binop(BinaryOp::Mul, t, &a, &a, line);
                format!(
                    "({{ {tc} {a} = {}; int64_t {e} = {}; if ({e} < 0) ppl_panic_c({line}, \"pow: the exponent is negative\"); {tc} {c} = 1; while ({e} > 0) {{ if ({e} & 1) {c} = {rb}; {e} >>= 1; if ({e} > 0) {a} = {bb}; }} {c}; }})",
                    v[0],
                    self.idx64(v[1].clone(), Types::INT)
                )
            }
            _ => unreachable!(),
        }
    }

    /// `s.replace(a, x).replace(b, y) …` where every `a`, `b` … is one
    /// literal byte and every `x`, `y` … a literal: one pass over `s`.
    /// It is fused only when no later byte to replace appears
    /// in an earlier replacement, so that one pass gives what the chain
    /// gives; otherwise each call runs on its own.
    fn replace_chain(&mut self, args: &[Expr]) -> Option<String> {
        let (base, from, to) = replace_steps(args)?;
        let (pre, v) = self.operands(&[base]);
        Some(wrap(
            pre,
            format!(
                "ppl_s_replace_set({}, {}, {}, (ppl_str[]){{{}}})",
                v[0],
                crate::c_bytes(&from),
                from.len(),
                to.join(", ")
            ),
        ))
    }
}

/// The base, the bytes to replace and their replacements (as C literals) of
/// a chain of `replace` calls that can run as one pass: every byte to
/// replace is one literal byte, every replacement a literal, and no later
/// byte appears in an earlier replacement. Each byte is given
/// once: a byte replaced twice is gone after the first replace, so the
/// later one does nothing.
pub(crate) fn replace_steps(args: &[Expr]) -> Option<(&Expr, Vec<u8>, Vec<String>)> {
    fn text(e: &Expr) -> Option<&[u8]> {
        match &e.kind {
            ExprKind::Str(s) => Some(s.as_bytes()),
            ExprKind::Bytes(b) => Some(b),
            _ => None,
        }
    }
    // Outermost call first.
    let mut steps: Vec<(u8, &[u8])> = vec![];
    let mut cur = args;
    let base = loop {
        let (from, to) = (text(&cur[1])?, text(&cur[2])?);
        if from.len() != 1 {
            return None;
        }
        steps.push((from[0], to));
        match &cur[0].kind {
            ExprKind::Builtin(Builtin::Prim(PrimOp::Replace), inner)
                if text(&inner[1]).is_some_and(|f| f.len() == 1) && text(&inner[2]).is_some() =>
            {
                cur = inner
            }
            _ => break &cur[0],
        }
    };
    if steps.len() < 2 {
        return None;
    }
    steps.reverse();
    for (i, (_, to)) in steps.iter().enumerate() {
        if steps[i + 1..].iter().any(|(b, _)| to.contains(b)) {
            return None;
        }
    }
    let mut seen = vec![];
    steps.retain(|(b, _)| {
        let new = !seen.contains(b);
        seen.push(*b);
        new
    });
    let from = steps.iter().map(|s| s.0).collect();
    let to = steps.iter().map(|s| crate::lit(s.1)).collect();
    Some((base, from, to))
}
