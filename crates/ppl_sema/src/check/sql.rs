//! `std.sql`: the code that reads a query's rows as records of the
//! program's own (section 19.9).
//!
//! `std.sql` calls `__sql_in(names, values, target)`, where `values`
//! holds every row's values one row after another, `names.length` to a
//! row. For each record type that reaches it, the checker
//! writes one PPL function,
//! `__sql_in<T>(array<string> names, array<value> values): !array<T>`,
//! parses it as part of the `std.sql` module and checks it like any other
//! function, the way `std.json` does (see [`super::json`]). The function
//! finds each field's column once, then reads every row.

use super::json::{lit, Gen};
use super::{BodyCx, Checker, FnSrc, Global, ParamSig};
use crate::hir::{self, FnId};
use crate::types::{IntTy, Ty, TyId, Types};
use ppl_syntax::ast;
use ppl_syntax::span::Span;
use std::collections::HashMap;

/// The kinds of value a row's field may hold.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Float,
    Str,
    Bytes,
    Bool,
}

impl<'a> Checker<'a> {
    fn sql_mod(&self) -> Option<usize> {
        self.modules.iter().position(|m| m.name == "std.sql")
    }

    /// `__sql_in(names, values, target)`, in `std.sql` only.
    pub(crate) fn sql_intrinsic(
        &mut self,
        cx: &mut BodyCx,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let bad = |s: &mut Self, msg: &str| {
            s.error(span, msg.to_string());
            super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span)
        };
        if args.len() != 3 {
            return bad(self, "`__sql_in` takes 3 arguments");
        }
        let value_ty = self.types.union(&[
            Types::INT,
            Types::FLOAT,
            Types::STRING,
            Types::BYTES,
            Types::BOOL,
            Types::NULL,
        ]);
        let names_ty = self.types.array(Types::STRING);
        let rows_ty = self.types.array(value_ty);
        let names = self.expr(cx, &args[0].value, Some(names_ty));
        let names = self.coerce(names, names_ty);
        let rows = self.expr(cx, &args[1].value, Some(rows_ty));
        let rows = self.coerce(rows, rows_ty);
        let target = self.expr(cx, &args[2].value, None);
        let t = match self.types.get(target.ty) {
            Ty::TypeOf(t) => *t,
            Ty::Unknown => Types::UNKNOWN,
            _ => {
                let s = self.types.show(target.ty);
                self.error(
                    args[2].span,
                    format!("expected a type, such as `product`, found `{}`", s),
                );
                Types::UNKNOWN
            }
        };
        if t == Types::UNKNOWN {
            return super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span);
        }
        let arr = self.types.array(t);
        let ret = self.types.union(&[arr, Types::ERROR]);
        match self.sql_conv(t, names_ty, rows_ty, span) {
            Some(f) => super::expr::mk(hir::ExprKind::Call(f, vec![names, rows]), ret, span),
            None => super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span),
        }
    }

    /// The kind of a field's type, and whether it may be null.
    fn sql_field_kind(&self, t: TyId) -> Option<(Kind, bool)> {
        let one = |ty: &Ty| match ty {
            Ty::Int(IntTy::I64) => Some(Kind::Int),
            Ty::Float(crate::types::FloatTy::F64) => Some(Kind::Float),
            Ty::String => Some(Kind::Str),
            Ty::Bytes => Some(Kind::Bytes),
            Ty::Bool => Some(Kind::Bool),
            _ => None,
        };
        match self.types.get(t) {
            Ty::Union(ms) => {
                if ms.len() != 2 || !ms.contains(&Types::NULL) {
                    return None;
                }
                let other = ms.iter().copied().find(|&m| m != Types::NULL)?;
                Some((one(self.types.get(other))?, true))
            }
            ty => Some((one(ty)?, false)),
        }
    }

    /// The body of the generated function for record type `t`.
    fn sql_in_body(&mut self, t: TyId, g: &mut Gen) -> Result<String, String> {
        let Ty::Record(r) = self.types.get(t).clone() else {
            return Err(
                "rows are read as records; declare a `record` with one field for each column"
                    .into(),
            );
        };
        let rec = &self.records[r.0 as usize];
        if rec.is_error {
            return Err("it is an error record".into());
        }
        let rn = rec.name.clone();
        let fields: Vec<(String, TyId, bool)> = rec
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.ty, f.default.is_some()))
            .collect();
        let me = g.ty(t);
        let mut head = String::new();
        let mut each = String::new();
        let mut made = vec![];
        for (i, (name, fty, has_default)) in fields.iter().enumerate() {
            let Some((kind, nullable)) = self.sql_field_kind(*fty) else {
                let s = self.types.show(*fty);
                return Err(format!(
                    "its field `{}` is `{}`; a field read from a row is `int`, `float`, `string`, `bytes` or `bool`, or one of these with `null`",
                    name, s
                ));
            };
            let want = self.types.show(*fty);
            head += &format!("    int k{} = column_index(names, {});\n", i, lit(name));
            if !has_default {
                head += &format!(
                    "    if (k{} < 0) {{\n        return missing_column({}, {}, names);\n    }}\n",
                    i,
                    lit(name),
                    lit(&rn)
                );
            }
            let fname = g.ty(*fty);
            let init = if *has_default {
                format!("__fdefault_{}_{}", r.0, i)
            } else if nullable {
                "null".to_string()
            } else {
                match kind {
                    Kind::Int => "0",
                    Kind::Float => "0.0",
                    Kind::Str => "\"\"",
                    Kind::Bytes => "\"\".bytes()",
                    Kind::Bool => "false",
                }
                .to_string()
            };
            let x = format!("x{}", i);
            let f = format!("f{}", i);
            let ind = if *has_default {
                "            "
            } else {
                "        "
            };
            let mut arms: Vec<(String, String)> = vec![];
            if nullable {
                arms.push((format!("{} is null", x), "null".into()));
            }
            let test = match kind {
                Kind::Int => "int",
                Kind::Float => "float",
                Kind::Str => "string",
                Kind::Bytes => "bytes",
                Kind::Bool => "bool",
            };
            arms.push((format!("{} is {}", x, test), x.clone()));
            match kind {
                Kind::Float => arms.push((format!("{} is int", x), format!("float({})", x))),
                Kind::Bytes => arms.push((format!("{} is string", x), format!("{}.bytes()", x))),
                Kind::Bool => arms.push((format!("{} is int", x), format!("{} != 0", x))),
                _ => {}
            }
            let mut code = String::new();
            for (k, (cond, val)) in arms.iter().enumerate() {
                code += &format!(
                    "{}({}) {{\n{}    {} = {};\n{}}}",
                    if k == 0 {
                        format!("{}if ", ind)
                    } else {
                        " elseif ".to_string()
                    },
                    cond,
                    ind,
                    f,
                    val,
                    ind
                );
            }
            code += &format!(
                " else {{\n{}    return wrong_value({}, {}, {}, {});\n{}}}\n",
                ind,
                lit(name),
                lit(&rn),
                lit(&want),
                x,
                ind
            );
            each += &format!("        {} {} = {};\n", fname, f, init);
            if *has_default {
                each += &format!(
                    "        if (k{} >= 0) {{\n            value {} = values.get(at + k{});\n{}        }}\n",
                    i, x, i, code
                );
            } else {
                each += &format!("        value {} = values.get(at + k{});\n{}", x, i, code);
            }
            made.push(format!("{}: {}", name, f));
        }
        Ok(format!(
            "{}    array<{}> out = [];\n    int width = names.length;\n    if (width == 0) {{\n        return out;\n    }}\n    for (int at = 0; at + width <= values.length; at += width) {{\n{}        out.push({}({}));\n    }}\n    return out;\n",
            head,
            me,
            each,
            me,
            made.join(", ")
        ))
    }

    /// The generated function for `t`, written and checked on first use.
    fn sql_conv(&mut self, t: TyId, names_ty: TyId, rows_ty: TyId, span: Span) -> Option<FnId> {
        if let Some(&f) = self.sql_cache.get(&t) {
            return Some(f);
        }
        // Report problems where the program used `std.sql`, not inside it.
        let site = self
            .inst_sites
            .iter()
            .copied()
            .find(|s| !self.modules[self.mod_of(*s)].name.starts_with("std."))
            .unwrap_or(span);
        let shown = self.types.show(t);
        let mut g = Gen {
            names: HashMap::new(),
        };
        let body = match self.sql_in_body(t, &mut g) {
            Ok(b) => b,
            Err(msg) => {
                self.error(
                    site,
                    format!("`{}` cannot be read from SQL rows: {}", shown, msg),
                );
                return None;
            }
        };
        let me = g.ty(t);
        let src = format!(
            "fn __sql_in_fn(array<string> names, array<value> values): !array<{}> {{\n{}}}\n",
            me, body
        );
        let m = self.sql_mod()?;
        let file = *self.file_mod.iter().find(|(_, &v)| v == m)?.0;
        let parsed = ppl_syntax::parse_file(file, &src, Default::default());
        if let Some(d) = parsed.diagnostics.first() {
            let msg = d.message.clone();
            self.error(
                site,
                format!(
                    "internal error in the SQL code for `{}`: {}\n{}",
                    shown, msg, src
                ),
            );
            return None;
        }
        let parsed: &'a ast::File = Box::leak(Box::new(parsed.file));
        let decl = match &parsed.items[0].kind {
            ast::ItemKind::Fn(f) => f,
            _ => return None,
        };
        for (n, &ty) in &g.names {
            if let Ty::Record(r) = self.types.get(ty) {
                self.json_globals.insert(n.clone(), Global::Record(*r));
            }
        }
        let name = format!("__sql_in<{}>", shown);
        let id = self.add_fn(FnSrc::Done, name.clone());
        let i = id.0 as usize;
        let p = |n: &str, ty| ParamSig {
            name: n.into(),
            ty,
            default: None,
            moved: false,
        };
        self.sigs[i].params = vec![p("names", names_ty), p("values", rows_ty)];
        let arr = self.types.array(t);
        self.sigs[i].ret = self.types.union(&[arr, Types::ERROR]);
        let ret = self.sigs[i].ret;
        self.bodies[i] = Some(hir::Function {
            name: name.clone(),
            params: vec![],
            ret,
            body: hir::Body {
                locals: vec![],
                block: hir::Block::default(),
            },
            span: decl.span,
            no_body: false,
            extern_c: None,
        });
        self.sql_cache.insert(t, id);
        let saved_diags = std::mem::take(&mut self.diags);
        let saved_scope = std::mem::replace(&mut self.type_scope, g.names.clone());
        let saved_mod = self.cur_mod;
        self.cur_mod = m;
        let f = self.check_fn_decl(decl, None, i);
        self.cur_mod = saved_mod;
        self.type_scope = saved_scope;
        let new = std::mem::replace(&mut self.diags, saved_diags);
        for d in new {
            if d.severity == ppl_syntax::diag::Severity::Error {
                self.error(
                    site,
                    format!(
                        "internal error in the SQL code for `{}`: {}\n{}",
                        shown, d.message, src
                    ),
                );
            }
        }
        self.bodies[i] = Some(f);
        Some(id)
    }
}
