//! The methods of `string`, `bytes` and the number types (sections 19.1
//! and 19.3), and `int.parse(…)` with the other parses from text.

use super::expr::mk;
use super::{primitive, BodyCx, Checker, Prim};
use crate::hir::{self, Builtin, ExprKind, PrimOp};
use crate::types::{IntTy, Ty, TyId, Types};
use ppl_syntax::ast;
use ppl_syntax::span::Span;

fn unknown(span: Span) -> hir::Expr {
    mk(ExprKind::Bool(false), Types::UNKNOWN, span)
}

/// A parameter's default value.
#[derive(Clone)]
enum Default {
    None,
    Int(i128),
    Str(&'static str),
    Null,
}

struct Param {
    name: &'static str,
    ty: TyId,
    default: Default,
}

fn req(name: &'static str, ty: TyId) -> Param {
    Param {
        name,
        ty,
        default: Default::None,
    }
}

fn opt(name: &'static str, ty: TyId, default: Default) -> Param {
    Param { name, ty, default }
}

impl<'a> Checker<'a> {
    /// `int.parse(s)`, `float.parse(s)` and the sized forms: the text as a
    /// number, or an error when it is not one (section 19.1).
    pub(crate) fn parse_call(
        &mut self,
        cx: &mut BodyCx,
        ty_name: &str,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let to = match primitive(ty_name) {
            Some(Prim::Int(i)) => self.types.int(i),
            Some(Prim::Float(f)) => self.types.float(f),
            _ => return unknown(span),
        };
        let name = format!("{}.parse", ty_name);
        let xs = self.builtin_args(cx, &name, args, &[Types::STRING], 1, span);
        if xs.len() != 1 || xs[0].ty == Types::UNKNOWN {
            return unknown(span);
        }
        let rt = self.types.union(&[to, Types::ERROR]);
        mk(ExprKind::Builtin(Builtin::Parse, xs), rt, span)
    }

    /// `string.from_utf8(b)`: the bytes as text, or an error when they are
    /// not valid UTF-8 (section 3.2).
    pub(crate) fn from_utf8_call(
        &mut self,
        cx: &mut BodyCx,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let xs = self.builtin_args(cx, "string.from_utf8", args, &[Types::BYTES], 1, span);
        if xs.len() != 1 || xs[0].ty == Types::UNKNOWN {
            return unknown(span);
        }
        let rt = self.types.union(&[Types::STRING, Types::ERROR]);
        mk(
            ExprKind::Builtin(Builtin::Prim(PrimOp::FromUtf8), xs),
            rt,
            span,
        )
    }

    /// `string.from_code_point(n)`: the one-character string of a Unicode
    /// code point, or an error when `n` is not one (section 19.1).
    pub(crate) fn from_code_point_call(
        &mut self,
        cx: &mut BodyCx,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let xs = self.builtin_args(cx, "string.from_code_point", args, &[Types::INT], 1, span);
        if xs.len() != 1 || xs[0].ty == Types::UNKNOWN {
            return unknown(span);
        }
        let rt = self.types.union(&[Types::STRING, Types::ERROR]);
        mk(
            ExprKind::Builtin(Builtin::Prim(PrimOp::FromCodePoint), xs),
            rt,
            span,
        )
    }

    /// `bytes.of(a)`: a `bytes` value holding the bytes of an
    /// `array<byte>` (section 19.1).
    pub(crate) fn bytes_of_call(
        &mut self,
        cx: &mut BodyCx,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let byte = self.types.int(IntTy::U8);
        let arr = self.types.array(byte);
        let xs = self.builtin_args(cx, "bytes.of", args, &[arr], 1, span);
        if xs.len() != 1 || xs[0].ty == Types::UNKNOWN {
            return unknown(span);
        }
        mk(
            ExprKind::Builtin(Builtin::Prim(PrimOp::BytesOf), xs),
            Types::BYTES,
            span,
        )
    }

    /// `s.find("x")`, `n.abs()` and the other methods of the built-in
    /// value types.
    pub(crate) fn prim_method(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        name: &ast::Ident,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let m = name.name.as_str();
        let t = o.ty;
        let ty = self.types.get(t).clone();
        let opt_int = self.types.union(&[Types::INT, Types::NULL]);
        let (op, params, rt): (PrimOp, Vec<Param>, TyId) = match (&ty, m) {
            (Ty::String | Ty::Bytes, _) => {
                let text = matches!(ty, Ty::String);
                let arr = self.types.array(t);
                let r = match m {
                    "is_empty" => Some((PrimOp::IsEmpty, vec![], Types::BOOL)),
                    "contains" => Some((PrimOp::Contains, vec![req("x", t)], Types::BOOL)),
                    "starts_with" => Some((PrimOp::StartsWith, vec![req("x", t)], Types::BOOL)),
                    "ends_with" => Some((PrimOp::EndsWith, vec![req("x", t)], Types::BOOL)),
                    "find" => Some((
                        PrimOp::Find,
                        vec![req("x", t), opt("from", Types::INT, Default::Int(0))],
                        opt_int,
                    )),
                    "find_last" => Some((PrimOp::FindLast, vec![req("x", t)], opt_int)),
                    "slice" => Some((
                        PrimOp::Slice,
                        vec![req("start", Types::INT), opt("end", opt_int, Default::Null)],
                        t,
                    )),
                    "replace" => Some((PrimOp::Replace, vec![req("x", t), req("y", t)], t)),
                    "split" => Some((PrimOp::Split, vec![req("x", t)], arr)),
                    "repeat" => Some((PrimOp::Repeat, vec![req("n", Types::INT)], t)),
                    "get" if text => {
                        let os = self.types.union(&[Types::STRING, Types::NULL]);
                        Some((PrimOp::StrGet, vec![req("i", Types::INT)], os))
                    }
                    "get" => {
                        let byte = self.types.int(crate::types::IntTy::U8);
                        let ob = self.types.union(&[byte, Types::NULL]);
                        Some((PrimOp::ByteGet, vec![req("i", Types::INT)], ob))
                    }
                    _ => None,
                };
                let r = r.or_else(|| {
                    if !text {
                        return None;
                    }
                    let pad = || {
                        vec![
                            req("length", Types::INT),
                            opt("with", Types::STRING, Default::Str(" ")),
                        ]
                    };
                    Some(match m {
                        "lower" => (PrimOp::Lower, vec![], t),
                        "upper" => (PrimOp::Upper, vec![], t),
                        "is_letter" => (PrimOp::IsLetter, vec![], Types::BOOL),
                        "trim" => (PrimOp::Trim, vec![], t),
                        "trim_start" => (PrimOp::TrimStart, vec![], t),
                        "trim_end" => (PrimOp::TrimEnd, vec![], t),
                        "pad_start" => (PrimOp::PadStart, pad(), t),
                        "pad_end" => (PrimOp::PadEnd, pad(), t),
                        "lines" => (PrimOp::Lines, vec![], arr),
                        "chars" => (PrimOp::Chars, vec![], arr),
                        "bytes" => (PrimOp::ToBytes, vec![], Types::BYTES),
                        _ => return None,
                    })
                });
                match r {
                    Some(r) => r,
                    None => {
                        let hint = if !text
                            && matches!(
                                m,
                                "lower"
                                    | "upper"
                                    | "is_letter"
                                    | "trim"
                                    | "trim_start"
                                    | "trim_end"
                                    | "pad_start"
                                    | "pad_end"
                                    | "lines"
                                    | "chars"
                            ) {
                            "; it is a `string` method, and `bytes` are not text (section 19.1)"
                        } else {
                            ""
                        };
                        let s = self.types.show(t);
                        self.error(name.span, format!("`{}` has no method `{}`{}", s, m, hint));
                        for a in args {
                            let _ = self.expr(cx, &a.value, None);
                        }
                        return unknown(span);
                    }
                }
            }
            (Ty::Int(_) | Ty::Float(_), _) => {
                let int = matches!(ty, Ty::Int(_));
                let r = match m {
                    "abs" => Some((PrimOp::Abs, vec![], t)),
                    "min" => Some((PrimOp::Min, vec![req("x", t)], t)),
                    "max" => Some((PrimOp::Max, vec![req("x", t)], t)),
                    "clamp" => Some((PrimOp::Clamp, vec![req("lo", t), req("hi", t)], t)),
                    "pow" if int => Some((PrimOp::Pow, vec![req("exp", Types::INT)], t)),
                    "to_base" if int => {
                        Some((PrimOp::ToBase, vec![req("base", Types::INT)], Types::STRING))
                    }
                    "round" if !int => Some((
                        PrimOp::Round,
                        vec![opt("digits", Types::INT, Default::Int(0))],
                        t,
                    )),
                    "floor" if !int => Some((PrimOp::Floor, vec![], t)),
                    "ceil" if !int => Some((PrimOp::Ceil, vec![], t)),
                    "trunc" if !int => Some((PrimOp::Trunc, vec![], t)),
                    "is_nan" if !int => Some((PrimOp::IsNan, vec![], Types::BOOL)),
                    "is_finite" if !int => Some((PrimOp::IsFinite, vec![], Types::BOOL)),
                    _ => None,
                };
                match r {
                    Some(r) => r,
                    None => {
                        let s = self.types.show(t);
                        let hint = match (int, m) {
                            (
                                true,
                                "round" | "floor" | "ceil" | "trunc" | "is_nan" | "is_finite",
                            ) => "; it is a float method",
                            (false, "pow") => "; for floats, use `math.pow` from `std.math`",
                            (false, "to_base") => "; it is an integer method",
                            _ => "",
                        };
                        self.error(name.span, format!("`{}` has no method `{}`{}", s, m, hint));
                        for a in args {
                            let _ = self.expr(cx, &a.value, None);
                        }
                        return unknown(span);
                    }
                }
            }
            (Ty::Duration, _) => match m {
                "to_nanos" => (PrimOp::DurNanos, vec![], Types::INT),
                "to_millis" => (PrimOp::DurMillis, vec![], Types::INT),
                "to_seconds" => (PrimOp::DurSeconds, vec![], Types::FLOAT),
                "to_string" => (PrimOp::DurText, vec![], Types::STRING),
                "abs" => (PrimOp::Abs, vec![], t),
                "min" => (PrimOp::Min, vec![req("x", t)], t),
                "max" => (PrimOp::Max, vec![req("x", t)], t),
                _ => {
                    self.error(
                        name.span,
                        format!("`duration` has no method `{}` (section 19.5)", m),
                    );
                    for a in args {
                        let _ = self.expr(cx, &a.value, None);
                    }
                    return unknown(span);
                }
            },
            _ => unreachable!("prim_method on {:?}", ty),
        };
        let what = format!("{}.{}", self.types.show(t), m);
        let Some(xs) = self.prim_args(cx, &what, &params, args, span) else {
            return unknown(span);
        };
        let mut all = vec![o];
        all.extend(xs);
        mk(ExprKind::Builtin(Builtin::Prim(op), all), rt, span)
    }

    /// Matches a method's arguments to its parameters: positional first,
    /// then named, then the defaults for the rest.
    fn prim_args(
        &mut self,
        cx: &mut BodyCx,
        what: &str,
        params: &[Param],
        args: &[ast::Arg],
        span: Span,
    ) -> Option<Vec<hir::Expr>> {
        let mut given: Vec<Option<hir::Expr>> = vec![None; params.len()];
        let mut ok = true;
        let mut next = 0;
        let mut seen_named = false;
        for a in args {
            let idx = match &a.name {
                None => {
                    if seen_named {
                        self.error(
                            a.value.span,
                            "positional arguments must come before named ones",
                        );
                        ok = false;
                        continue;
                    }
                    if next >= params.len() {
                        let n = params.len();
                        self.error(
                            a.value.span,
                            format!(
                                "`{}` takes {} argument{}",
                                what,
                                if n == 0 {
                                    "no".to_string()
                                } else {
                                    format!("at most {}", n)
                                },
                                if n == 1 { "" } else { "s" }
                            ),
                        );
                        let _ = self.expr(cx, &a.value, None);
                        ok = false;
                        continue;
                    }
                    next += 1;
                    next - 1
                }
                Some(n) => {
                    seen_named = true;
                    match params.iter().position(|p| p.name == n.name) {
                        Some(i) if given[i].is_none() && i >= next => i,
                        Some(_) => {
                            self.error(n.span, format!("`{}` is given twice", n.name));
                            let _ = self.expr(cx, &a.value, None);
                            ok = false;
                            continue;
                        }
                        None => {
                            let names: Vec<&str> = params.iter().map(|p| p.name).collect();
                            self.error(
                                n.span,
                                format!(
                                    "`{}` has no parameter `{}`; its parameters are {}",
                                    what,
                                    n.name,
                                    if names.is_empty() {
                                        "none".to_string()
                                    } else {
                                        names.join(", ")
                                    }
                                ),
                            );
                            let _ = self.expr(cx, &a.value, None);
                            ok = false;
                            continue;
                        }
                    }
                }
            };
            let ty = params[idx].ty;
            let v = self.expr(cx, &a.value, Some(ty));
            if v.ty == Types::UNKNOWN {
                ok = false;
            }
            given[idx] = Some(self.coerce(v, ty));
        }
        let mut out = vec![];
        for (p, g) in params.iter().zip(given) {
            let x = match g {
                Some(x) => x,
                None => {
                    let d = match p.default {
                        Default::None => {
                            self.error(span, format!("`{}` needs the argument `{}`", what, p.name));
                            ok = false;
                            continue;
                        }
                        Default::Int(n) => mk(ExprKind::Int(n), Types::INT, span),
                        Default::Str(s) => mk(ExprKind::Str(s.to_string()), Types::STRING, span),
                        Default::Null => mk(ExprKind::Null, Types::NULL, span),
                    };
                    self.coerce(d, p.ty)
                }
            };
            out.push(x);
        }
        ok.then_some(out)
    }
}
