//! Arithmetic on arrays of numbers (Numeric work, B3 and B4): one loop
//! for a whole expression, the data marked `restrict`, since two PPL
//! arrays never overlap.

use crate::{int_s, wrap, Gen};
use ppl_sema::hir::*;
use ppl_sema::types::{Ty, TyId};
use ppl_syntax::ast::BinaryOp;

impl<'a> Gen<'a> {
    fn vec_elem(&self, t: TyId) -> Option<TyId> {
        match *self.p.types.get(t) {
            Ty::Array(e) => Some(e),
            _ => None,
        }
    }

    /// `VecMap`: a new array whose elements the postfix work in `args[0]`
    /// gives, reading the other arguments.
    pub(crate) fn vec_map(&mut self, args: &[Expr], ty: TyId, line: i64) -> String {
        let ExprKind::Str(prog) = &args[0].kind else {
            unreachable!("the work of a VecMap")
        };
        let leaves: Vec<&Expr> = args[1..].iter().collect();
        let (pre, v) = self.operands(&leaves);
        let r = self.vec_elem(ty).expect("an array type");
        let rc = self.ct(r);
        let n = self.tmp();
        let mut s = String::from("({ ");
        let mut reads = vec![];
        let mut ptrs = String::new();
        let mut have_n = false;
        for (k, x) in leaves.iter().enumerate() {
            match self.vec_elem(x.ty) {
                Some(e) => {
                    let (a, d) = (self.tmp(), self.tmp());
                    let ec = self.ct(e);
                    s.push_str(&format!("ppl_vec {a} = {}; ", v[k]));
                    if have_n {
                        s.push_str(&format!(
                            "if (ppl_vec_len({a}) != {n}) ppl_vec_lens_fail({n}, ppl_vec_len({a}), {line}); "
                        ));
                    } else {
                        s.push_str(&format!("int64_t {n} = ppl_vec_len({a}); "));
                        have_n = true;
                    }
                    ptrs.push_str(&format!(
                        "const {ec} *restrict {d} = (const {ec} *)ppl_vdata({a}); "
                    ));
                    reads.push((d, e != r, true));
                }
                None => {
                    let (c, t) = (self.ct(x.ty), self.tmp());
                    s.push_str(&format!("{c} {t} = {}; ", v[k]));
                    reads.push((t, x.ty != r, false));
                }
            }
        }
        let (res, out, i) = (self.tmp(), self.tmp(), self.tmp());
        s.push_str(&ptrs);
        s.push_str(&format!(
            "ppl_vec {res} = ppl_vec_new(sizeof({rc}), {n}); {rc} *restrict {out} = ({rc} *)ppl_vdata({res}); "
        ));
        let mut stack: Vec<String> = vec![];
        for tok in prog.split(' ') {
            if let Ok(k) = tok.parse::<usize>() {
                let (name, cast, arr) = &reads[k];
                let at = if *arr {
                    format!("{name}[{i}]")
                } else {
                    name.clone()
                };
                stack.push(if *cast { format!("(({rc}){at})") } else { at });
                continue;
            }
            if tok == "neg" {
                let x = stack.pop().expect("an operand");
                stack.push(match self.p.types.get(r) {
                    Ty::Int(it) => format!("ppl_neg_{}({}, {})", int_s(*it), x, line),
                    _ => format!("(-({}))", x),
                });
                continue;
            }
            let op = match tok {
                "+" => BinaryOp::Add,
                "-" => BinaryOp::Sub,
                "*" => BinaryOp::Mul,
                "/" => BinaryOp::Div,
                "%" => BinaryOp::Rem,
                _ => BinaryOp::Pow,
            };
            let b = stack.pop().expect("an operand");
            let a = stack.pop().expect("an operand");
            let c = self.binop(op, r, &a, &b, line);
            stack.push(c);
        }
        let x = stack.pop().expect("a result");
        s.push_str(&format!(
            "for (int64_t {i} = 0; {i} < {n}; {i}++) {out}[{i}] = {x}; {res}; }})"
        ));
        wrap(pre, s)
    }

    /// `VecReduce`: `sum`, `product`, `min`, `max` or `dot` of an array.
    pub(crate) fn vec_reduce(&mut self, args: &[Expr], ty: TyId, line: i64) -> String {
        let ExprKind::Str(m) = &args[0].kind else {
            unreachable!("the method of a VecReduce")
        };
        let m = m.clone();
        let arrays: Vec<&Expr> = args[1..].iter().collect();
        let (pre, v) = self.operands(&arrays);
        let rc = self.ct(ty);
        let (n, acc, i) = (self.tmp(), self.tmp(), self.tmp());
        let mut s = String::from("({ ");
        let mut ds = vec![];
        for (k, x) in arrays.iter().enumerate() {
            let e = self.vec_elem(x.ty).expect("an array");
            let ec = self.ct(e);
            let (a, d) = (self.tmp(), self.tmp());
            s.push_str(&format!("ppl_vec {a} = {}; ", v[k]));
            if k == 0 {
                s.push_str(&format!("int64_t {n} = ppl_vec_len({a}); "));
            } else {
                s.push_str(&format!(
                    "if (ppl_vec_len({a}) != {n}) ppl_vec_lens_fail({n}, ppl_vec_len({a}), {line}); "
                ));
            }
            s.push_str(&format!(
                "const {ec} *restrict {d} = (const {ec} *)ppl_vdata({a}); "
            ));
            ds.push(if e != ty {
                format!("(({rc}){d}[{i}])")
            } else {
                format!("{d}[{i}]")
            });
        }
        let body = match m.as_str() {
            "sum" | "product" => {
                let (op, start) = if m == "sum" {
                    (BinaryOp::Add, "0")
                } else {
                    (BinaryOp::Mul, "1")
                };
                let c = self.binop(op, ty, &acc, &ds[0], line);
                format!(
                    "{rc} {acc} = ({rc}){start}; for (int64_t {i} = 0; {i} < {n}; {i}++) {acc} = {c}; "
                )
            }
            "dot" => {
                let p = self.binop(BinaryOp::Mul, ty, &ds[0], &ds[1], line);
                let c = self.binop(BinaryOp::Add, ty, &acc, &p, line);
                format!(
                    "{rc} {acc} = ({rc})0; for (int64_t {i} = 0; {i} < {n}; {i}++) {acc} = {c}; "
                )
            }
            _ => {
                let cmp = if m == "min" { "<" } else { ">" };
                let d0 = ds[0].replace(&format!("[{i}]"), "[0]");
                format!(
                    "if ({n} == 0) ppl_vec_empty_fail(\"{m}\", {line}); {rc} {acc} = {d0}; for (int64_t {i} = 1; {i} < {n}; {i}++) if ({} {cmp} {acc}) {acc} = {}; ",
                    ds[0], ds[0]
                )
            }
        };
        s.push_str(&body);
        s.push_str(&format!("{acc}; }})"));
        wrap(pre, s)
    }
}
