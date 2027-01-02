//! `std.json`: the code that turns each type into a `json.value` and back
//! (section 19.6).
//!
//! `std.json` calls `__json_out(x, st, at)` and `__json_in(v, target)`.
//! For each type that reaches them, the checker writes a small PPL
//! function, `__json_out<T>` or `__json_in<T>`, parses it as part of the
//! `std.json` module and checks it like any other function. Each function
//! handles one level: a field or item of another type calls `__json_out`
//! or `__json_in` again, so nested and recursive types need nothing more.
//! The generated code names the program's types as `__tN`, which the
//! checker resolves without the module having to import them.

use super::{BodyCx, Checker, FnSrc, Global, ParamSig};
use crate::hir::{self, FnId};
use crate::types::{FloatTy, IntTy, Ty, TyId, Types};
use ppl_syntax::ast;
use ppl_syntax::span::Span;
use std::collections::HashMap;

/// The source of one generated function, and the types it names.
pub(crate) struct Gen {
    pub(crate) names: HashMap<String, TyId>,
}

impl Gen {
    pub(crate) fn ty(&mut self, t: TyId) -> String {
        let n = format!("__t{}", t.0);
        self.names.insert(n.clone(), t);
        n
    }
}

/// A single-quoted PPL string: no interpolation, only `\'` and `\\`.
pub(crate) fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// `user_name` in another `@json.case` style.
pub(crate) fn restyle(name: &str, style: &str) -> String {
    let words: Vec<&str> = name.split('_').filter(|w| !w.is_empty()).collect();
    let cap = |w: &str| {
        let mut c = w.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    };
    match style {
        "camel" => words
            .iter()
            .enumerate()
            .map(|(i, w)| if i == 0 { w.to_string() } else { cap(w) })
            .collect(),
        "pascal" => words.iter().map(|w| cap(w)).collect(),
        "kebab" => words.join("-"),
        _ => name.to_string(),
    }
}

pub(crate) const CASE_STYLES: [&str; 4] = ["camel", "pascal", "snake", "kebab"];

pub(crate) fn ann<'b>(anns: &'b [ast::Annotation], name: &str) -> Option<&'b ast::Annotation> {
    anns.iter().find(|a| a.name.to_string() == name)
}

/// The one argument of an annotation, as `name: value`.
fn ann_arg<'b>(a: &'b ast::Annotation, name: &str) -> Option<&'b ast::Expr> {
    match &a.args {
        Some(args) if args.len() == 1 && args[0].name.name == name => Some(&args[0].value),
        _ => None,
    }
}

/// The text of a plain string literal.
pub(crate) fn plain_text(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ast::ExprKind::Str(parts) => {
            let mut s = String::new();
            for p in parts {
                match p {
                    ppl_syntax::token::StrPart::Text(t) => s.push_str(t),
                    _ => return None,
                }
            }
            Some(s)
        }
        _ => None,
    }
}

/// The case name at the end of `json.case_style.camel`.
pub(crate) fn last_name(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ast::ExprKind::Member { name, .. } => Some(name.name.clone()),
        ast::ExprKind::Ident(n) => n.rsplit('.').next().map(|s| s.to_string()),
        _ => None,
    }
}

/// How one field or parameter appears in JSON.
pub(crate) struct Key {
    /// The PPL name.
    pub(crate) name: String,
    /// The JSON key.
    pub(crate) json: String,
    pub(crate) skip: bool,
}

impl<'a> Checker<'a> {
    /// Checks a `@json.…` annotation where one is allowed.
    pub(crate) fn check_json_ann(&mut self, a: &ast::Annotation, on_member: bool) {
        let n = a.name.to_string();
        let ok = match n.as_str() {
            "json.name" if on_member => ann_arg(a, "value").and_then(plain_text).is_some(),
            "json.skip" if on_member => a.args.as_ref().map_or(true, |x| x.is_empty()),
            "json.case" if !on_member => ann_arg(a, "style")
                .and_then(last_name)
                .is_some_and(|s| CASE_STYLES.contains(&s.as_str())),
            "json.strict" if !on_member => a.args.as_ref().map_or(true, |x| x.is_empty()),
            "json.name" | "json.skip" => {
                self.error(
                    a.span,
                    format!("`@{}` goes on a field of a record or class", n),
                );
                return;
            }
            "json.case" | "json.strict" => {
                self.error(a.span, format!("`@{}` goes on a record or class", n));
                return;
            }
            _ => {
                self.error(
                    a.span,
                    format!(
                        "unknown annotation `@{}`; `std.json` has `@json.name`, `@json.case`, `@json.skip` and `@json.strict`",
                        n
                    ),
                );
                return;
            }
        };
        if !ok {
            let want = match n.as_str() {
                "json.name" => "`@json.name(value: \"key\")` with a plain string",
                "json.case" => "`@json.case(style: json.case_style.camel)`, with `camel`, `pascal`, `snake` or `kebab`",
                "json.skip" => "`@json.skip` with no arguments",
                _ => "`@json.strict` with no arguments",
            };
            self.error(a.span, format!("write {}", want));
        }
    }

    /// The JSON key of each field or parameter: `@json.name` on its field,
    /// otherwise its name in the `@json.case` style of the type.
    fn json_key(&self, item: &[ast::Annotation], members: &[ast::Member], name: &str) -> Key {
        let style = ann(item, "json.case")
            .and_then(|a| ann_arg(a, "style"))
            .and_then(last_name)
            .unwrap_or_else(|| "snake".into());
        let mut key = Key {
            name: name.to_string(),
            json: restyle(name, &style),
            skip: false,
        };
        for m in members {
            if let ast::MemberKind::Field { name: n, .. } = &m.kind {
                if n.name == name {
                    if let Some(t) = ann(&m.annotations, "json.name")
                        .and_then(|a| ann_arg(a, "value"))
                        .and_then(plain_text)
                    {
                        key.json = t;
                    }
                    key.skip = ann(&m.annotations, "json.skip").is_some();
                }
            }
        }
        key
    }

    fn item_anns(&self, name_span: Span) -> &'a [ast::Annotation] {
        self.json_ann.get(&name_span).copied().unwrap_or(&[])
    }

    fn json_mod(&self) -> Option<usize> {
        self.modules.iter().position(|m| m.name == "std.json")
    }

    fn json_class(&self, name: &str) -> Option<crate::types::ClassId> {
        let m = self.json_mod()?;
        match self.modules[m].own.get(name) {
            Some(Global::Class(c)) => Some(*c),
            _ => None,
        }
    }

    /// `__json_out(x, st, at)` and `__json_in(v, target)` or
    /// `__json_in<T>(v)`, in the standard library only.
    pub(crate) fn json_intrinsic(
        &mut self,
        cx: &mut BodyCx,
        name: &str,
        type_args: &[ast::Type],
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let out = name == "__json_out";
        let value_ty = match self.json_class("value") {
            Some(c) => self.types.class_ty(c),
            None => Types::UNKNOWN,
        };
        if out {
            let enc_ty = match self.json_class("encoder") {
                Some(c) => self.types.class_ty(c),
                None => Types::UNKNOWN,
            };
            if args.len() != 3 {
                self.error(span, "`__json_out` takes 3 arguments");
                return super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span);
            }
            let x = self.expr(cx, &args[0].value, None);
            let st = self.expr(cx, &args[1].value, Some(enc_ty));
            let at = self.expr(cx, &args[2].value, Some(Types::STRING));
            let st = self.coerce(st, enc_ty);
            let at = self.coerce(at, Types::STRING);
            let ret = self.types.union(&[value_ty, Types::ERROR]);
            match self.json_conv(x.ty, true, span) {
                Some(f) => super::expr::mk(hir::ExprKind::Call(f, vec![x, st, at]), ret, span),
                None => super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span),
            }
        } else {
            let (t, v) = if let Some(ta) = type_args.first() {
                if args.len() != 1 {
                    self.error(span, "`__json_in<T>` takes 1 argument");
                    return super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                let t = self.resolve_ty(ta);
                (t, &args[0])
            } else {
                if args.len() != 2 {
                    self.error(span, "`__json_in` takes 2 arguments");
                    return super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span);
                }
                let target = self.expr(cx, &args[1].value, None);
                let t = match self.types.get(target.ty) {
                    Ty::TypeOf(t) => *t,
                    Ty::Unknown => Types::UNKNOWN,
                    _ => {
                        let s = self.types.show(target.ty);
                        self.error(
                            args[1].span,
                            format!("expected a type, such as `user`, found `{}`", s),
                        );
                        Types::UNKNOWN
                    }
                };
                (t, &args[0])
            };
            let x = self.expr(cx, &v.value, Some(value_ty));
            let x = self.coerce(x, value_ty);
            if t == Types::UNKNOWN {
                return super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span);
            }
            let ret = self.types.union(&[t, Types::ERROR]);
            match self.json_conv(t, false, span) {
                Some(f) => super::expr::mk(hir::ExprKind::Call(f, vec![x]), ret, span),
                None => super::expr::mk(hir::ExprKind::Bool(false), Types::UNKNOWN, span),
            }
        }
    }

    /// `__fdefault_R_I` and `__pdefault_F_I`: the default of field `I` of
    /// record `R`, or of parameter `I` of function `F`.
    pub(crate) fn json_default(&mut self, name: &str, span: Span) -> Option<hir::Expr> {
        let (kind, rest) = name.split_at(11);
        let (a, b) = rest.split_once('_')?;
        let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
        let e = match kind {
            "__fdefault_" => self.records.get(a)?.fields.get(b)?.default.clone()?,
            "__pdefault_" => self.sigs.get(a)?.params.get(b)?.default.clone()?,
            _ => return None,
        };
        Some(hir::Expr { span, ..e })
    }

    /// The generated function for `t`, written and checked on first use.
    fn json_conv(&mut self, t: TyId, out: bool, span: Span) -> Option<FnId> {
        if let Some(&f) = self.json_cache.get(&(t, out)) {
            return Some(f);
        }
        if t == Types::UNKNOWN {
            return None;
        }
        // Report problems where the program used `std.json`, not inside it.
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
        let body = if out {
            self.json_out_body(t, &mut g)
        } else {
            self.json_in_body(t, &mut g)
        };
        let body = match body {
            Ok(b) => b,
            Err(msg) => {
                let what = if out { "written as" } else { "read from" };
                self.error(
                    site,
                    format!("`{}` cannot be {} JSON: {}", shown, what, msg),
                );
                return None;
            }
        };
        let me = g.ty(t);
        let src = if out {
            format!(
                "fn __json_out_fn({} x, encoder st, string at): !value {{\n{}}}\n",
                me, body
            )
        } else {
            format!("fn __json_in_fn(value v): !{} {{\n{}}}\n", me, body)
        };
        let m = self.json_mod()?;
        let file = *self.file_mod.iter().find(|(_, &v)| v == m)?.0;
        let parsed = ppl_syntax::parse_file(file, &src, Default::default());
        if let Some(d) = parsed.diagnostics.first() {
            let msg = d.message.clone();
            self.error(
                site,
                format!(
                    "internal error in the JSON code for `{}`: {}\n{}",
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
            let gl = match self.types.get(ty) {
                Ty::Record(r) => Some(Global::Record(*r)),
                Ty::Enum(e) => Some(Global::Enum(*e)),
                Ty::Class(c) => Some(Global::Class(*c)),
                _ => None,
            };
            if let Some(gl) = gl {
                self.json_globals.insert(n.clone(), gl);
            }
        }
        let value_ty = self.types.class_ty(self.json_class("value")?);
        let name = format!(
            "{}<{}>",
            if out { "__json_out" } else { "__json_in" },
            shown
        );
        let id = self.add_fn(FnSrc::Done, name.clone());
        let i = id.0 as usize;
        if out {
            let enc = self.types.class_ty(self.json_class("encoder")?);
            let p = |n: &str, ty| ParamSig {
                name: n.into(),
                ty,
                default: None,
                moved: false,
            };
            self.sigs[i].params = vec![p("x", t), p("st", enc), p("at", Types::STRING)];
            self.sigs[i].ret = self.types.union(&[value_ty, Types::ERROR]);
        } else {
            self.sigs[i].params = vec![ParamSig {
                name: "v".into(),
                ty: value_ty,
                default: None,
                moved: false,
            }];
            self.sigs[i].ret = self.types.union(&[t, Types::ERROR]);
        }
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
        self.json_cache.insert((t, out), id);
        let saved_diags = std::mem::take(&mut self.diags);
        let saved_scope = std::mem::replace(&mut self.type_scope, g.names.clone());
        let saved_mod = self.cur_mod;
        self.cur_mod = m;
        let f = self.check_fn_decl(decl, None, i);
        self.cur_mod = saved_mod;
        self.type_scope = saved_scope;
        let new = std::mem::replace(&mut self.diags, saved_diags);
        for d in new {
            if d.span == site {
                // A field or item type that cannot be converted: already
                // said where the program used `std.json`.
                let mut d = d;
                d.notes.push(format!("it is part of `{}`", shown));
                self.diags.push(d);
            } else if d.severity == ppl_syntax::diag::Severity::Error {
                self.error(
                    site,
                    format!(
                        "internal error in the JSON code for `{}`: {}\n{}",
                        shown, d.message, src
                    ),
                );
            }
        }
        self.bodies[i] = Some(f);
        Some(id)
    }

    fn is_time_record(&self, t: TyId) -> Option<&'static str> {
        let Ty::Record(r) = self.types.get(t) else {
            return None;
        };
        let rec = &self.records[r.0 as usize];
        if self.modules[self.mod_of(rec.span)].name != "std.time" {
            return None;
        }
        match rec.name.as_str() {
            "instant" => Some("instant_of"),
            "datetime" => Some("datetime_of"),
            "date" => Some("date_of"),
            "clock_time" => Some("clock_of"),
            _ => None,
        }
    }

    /// The keys of a record's fields, and whether it is marked
    /// `@json.strict`, for `@embed` (section 13.1).
    pub(crate) fn embed_keys(&self, r: usize) -> (Vec<(Key, usize)>, bool) {
        let strict = match r.checked_sub(self.record_base) {
            Some(k) if k < self.record_ast.len() => {
                ann(self.item_anns(self.record_ast[k].name.span), "json.strict").is_some()
            }
            _ => false,
        };
        (self.record_keys(r), strict)
    }

    /// The keys of a record's fields.
    fn record_keys(&self, r: usize) -> Vec<(Key, usize)> {
        let rec = &self.records[r];
        let (anns, members): (&[ast::Annotation], &[ast::Member]) =
            match r.checked_sub(self.record_base) {
                Some(k) if k < self.record_ast.len() => {
                    let a = self.record_ast[k];
                    (self.item_anns(a.name.span), &a.members)
                }
                _ => (&[], &[]),
            };
        rec.fields
            .iter()
            .enumerate()
            .map(|(i, f)| (self.json_key(anns, members, &f.name), i))
            .collect()
    }

    /// The public instance fields of a class, parents' first:
    /// `(key, type, readonly)`.
    fn class_keys(&self, c: crate::types::ClassId) -> Vec<(Key, TyId, bool)> {
        let mut chain = vec![c];
        while let Some(p) = self.classes[chain.last().unwrap().0 as usize].parent {
            chain.push(p);
        }
        chain.reverse();
        let info = &self.class_info[c.0 as usize];
        let anns = self.item_anns(info.ast.name.span);
        let mut out = vec![];
        for k in chain {
            let kast = self.class_info[k.0 as usize].ast;
            for f in &self.classes[k.0 as usize].fields {
                let Some(fi) = info.fields.get(&f.name) else {
                    continue;
                };
                if fi.vis != super::classes::Vis::Public || fi.class != k {
                    continue;
                }
                let mut key = self.json_key(anns, &kast.members, &f.name);
                // A field of a parent keeps the parent's own key style.
                if k != c {
                    let pa = self.item_anns(kast.name.span);
                    key = self.json_key(pa, &kast.members, &f.name);
                }
                out.push((key, f.ty, f.readonly));
            }
        }
        out
    }

    fn json_out_body(&mut self, t: TyId, g: &mut Gen) -> Result<String, String> {
        let ty = self.types.get(t).clone();
        let b = match ty {
            Ty::Bool => "    return of_bool(x);\n".to_string(),
            Ty::Int(_) => "    return of_number(\"\" + x);\n".to_string(),
            Ty::Float(_) => "    return try of_float(float(x), at);\n".to_string(),
            Ty::String => "    return of_string(x);\n".to_string(),
            Ty::Bytes => "    return of_bytes(x);\n".to_string(),
            Ty::Duration => "    return of_string(x.to_string());\n".to_string(),
            Ty::Null => "    return null_value();\n".to_string(),
            Ty::Undefined => "    return missing_value();\n".to_string(),
            Ty::Union(members) => {
                let mut s = String::new();
                for m in members {
                    if self.is_error_ty(m) {
                        return Err("an error has no JSON form; handle it with `try` or `is` before encoding".into());
                    }
                    let n = g.ty(m);
                    s += &format!(
                        "    if (x is {}) {{\n        return try __json_out(x, st, at);\n    }}\n",
                        n
                    );
                }
                s += "    return null_value();\n";
                s
            }
            Ty::Array(_) | Ty::Set(_) | Ty::Fixed(..) => "    if (!st.enter()) {\n        return depth_error();\n    }\n    value o = new_array();\n    int i = 0;\n    foreach (x as item) {\n        value e = try __json_out(item, st, at + \"[\" + i + \"]\");\n        o.add(e);\n        i += 1;\n    }\n    st.leave();\n    return o;\n".to_string(),
            Ty::Map(k, _) => {
                if k != Types::STRING {
                    let ks = self.types.show(k);
                    return Err(format!(
                        "a JSON object's keys are strings, so only `map<string, V>` can be written, not one with `{}` keys",
                        ks
                    ));
                }
                "    if (!st.enter()) {\n        return depth_error();\n    }\n    value o = new_object();\n    foreach (x as key => item) {\n        value e = try __json_out(item, st, key_path(at, key));\n        o.put(key, e);\n    }\n    st.leave();\n    return o;\n".to_string()
            }
            Ty::Enum(e) => {
                let en = &self.enums[e.0 as usize];
                if en.backing.is_some() {
                    "    return try __json_out(x.value, st, at);\n".to_string()
                } else {
                    let n = g.ty(t);
                    let mut s = String::new();
                    for c in &en.cases {
                        s += &format!(
                            "    if (x == {}.{}) {{\n        return of_string({});\n    }}\n",
                            n,
                            c.name,
                            lit(&c.name)
                        );
                    }
                    s += "    return null_value();\n";
                    s
                }
            }
            Ty::Record(r) => {
                if self.is_time_record(t).is_some() {
                    return Ok("    return of_string(x.to_string());\n".into());
                }
                if self.records[r.0 as usize].is_error {
                    return Err("an error record has no JSON form".into());
                }
                let mut s = "    if (!st.enter()) {\n        return depth_error();\n    }\n    value o = new_object();\n".to_string();
                for (k, i) in self.record_keys(r.0 as usize) {
                    if k.skip {
                        continue;
                    }
                    s += &format!(
                        "    value f{} = try __json_out(x.{}, st, key_path(at, {}));\n    o.put({}, f{});\n",
                        i,
                        k.name,
                        lit(&k.json),
                        lit(&k.json),
                        i
                    );
                }
                s + "    st.leave();\n    return o;\n"
            }
            Ty::Class(c) => {
                if Some(c) == self.json_class("value") {
                    return Ok("    return x;\n".into());
                }
                let mut s = "    int id = __identity(x);\n    if (st.open.contains(id)) {\n        return loop_error(at);\n    }\n    st.open.push(id);\n    if (!st.enter()) {\n        return depth_error();\n    }\n    value o = new_object();\n".to_string();
                for (i, (k, _, _)) in self.class_keys(c).into_iter().enumerate() {
                    // A resource the object only refers to is not part of it.
                    let lent = self.class_info[c.0 as usize]
                        .fields
                        .get(&k.name)
                        .is_some_and(|f| self.classes[f.class.0 as usize].fields[f.index].lent);
                    if k.skip || lent {
                        continue;
                    }
                    s += &format!(
                        "    value f{} = try __json_out(x.{}, st, key_path(at, {}));\n    o.put({}, f{});\n",
                        i,
                        k.name,
                        lit(&k.json),
                        lit(&k.json),
                        i
                    );
                }
                s + "    st.open.pop();\n    st.leave();\n    return o;\n"
            }
            Ty::Error => return Err("an error has no JSON form; handle it with `try` or `is` before encoding".into()),
            Ty::Iface(_) => return Err("an interface value may be any class that implements it, so encode the class itself".into()),
            Ty::Func(..) => return Err("a function has no JSON form".into()),
            _ => return Err("this kind of value has no JSON form".into()),
        };
        Ok(b)
    }

    fn is_error_ty(&self, t: TyId) -> bool {
        match self.types.get(t) {
            Ty::Error => true,
            Ty::Record(r) => self.records[r.0 as usize].is_error,
            _ => false,
        }
    }

    /// Which kind of JSON value a type reads from, to pick the member of a
    /// union: `None` when it can read more than one kind.
    fn json_kind(&self, t: TyId) -> Option<&'static str> {
        Some(match self.types.get(t) {
            Ty::Bool => "bool",
            Ty::Int(_) | Ty::Float(_) => "number",
            Ty::String | Ty::Bytes | Ty::Duration => "string",
            Ty::Enum(e) => match self.enums[e.0 as usize].backing {
                Some(b) if b == Types::STRING => "string",
                Some(_) => "number",
                None => "string",
            },
            Ty::Array(_) | Ty::Set(_) | Ty::Fixed(..) => "array",
            Ty::Map(..) => "object",
            Ty::Record(_) if self.is_time_record(t).is_some() => "string",
            Ty::Record(_) => "object",
            Ty::Class(c) if Some(*c) == self.json_class("value") => return None,
            Ty::Class(_) => "object",
            _ => return None,
        })
    }

    fn json_in_body(&mut self, t: TyId, g: &mut Gen) -> Result<String, String> {
        let ty = self.types.get(t).clone();
        let b = match ty {
            Ty::Bool => "    return v.as_bool();\n".to_string(),
            Ty::Int(IntTy::I64) => "    return v.as_int();\n".to_string(),
            Ty::Int(it) => {
                let hi = it.max().min(i64::MAX as i128);
                format!(
                    "    int n = try int_in(v, {}, {}, {});\n    return {}(n);\n",
                    it.min(),
                    hi,
                    lit(&format!("`{}`", it.name())),
                    it.name()
                )
            }
            Ty::Float(FloatTy::F64) => "    return v.as_float();\n".to_string(),
            Ty::Float(_) => "    float f = try v.as_float();\n    return float32(f);\n".to_string(),
            Ty::String => "    return v.as_string();\n".to_string(),
            Ty::Bytes => "    return bytes_of(v);\n".to_string(),
            Ty::Duration => "    return duration_of(v);\n".to_string(),
            Ty::Null => "    if (v.kind() == kind.null || v.kind() == kind.missing) {\n        return null;\n    }\n    return v.mismatch(\"null\");\n".to_string(),
            Ty::Undefined => "    if (v.kind() == kind.missing) {\n        return undefined;\n    }\n    return v.mismatch(\"nothing\");\n".to_string(),
            Ty::Union(members) => {
                let has_null = members.contains(&Types::NULL);
                let has_undef = members.contains(&Types::UNDEFINED);
                let rest: Vec<TyId> = members
                    .iter()
                    .copied()
                    .filter(|&m| m != Types::NULL && m != Types::UNDEFINED)
                    .collect();
                if rest.iter().any(|&m| self.is_error_ty(m)) {
                    return Err("an error has no JSON form".into());
                }
                let mut s = String::new();
                if has_undef {
                    s += "    if (v.kind() == kind.missing) {\n        return undefined;\n    }\n";
                }
                if has_null {
                    s += "    if (v.kind() == kind.null || v.kind() == kind.missing) {\n        return null;\n    }\n";
                }
                if rest.len() == 1 {
                    let n = g.ty(rest[0]);
                    s += &format!("    return __json_in<{}>(v);\n", n);
                } else {
                    let mut seen: Vec<&str> = vec![];
                    let mut want: Vec<&str> = vec![];
                    for &m in &rest {
                        let k = self.json_kind(m);
                        match k {
                            Some(k) if !seen.contains(&k) => seen.push(k),
                            _ => {
                                let ms: Vec<String> =
                                    rest.iter().map(|&m| self.types.show(m)).collect();
                                return Err(format!(
                                    "more than one of `{}` reads the same kind of JSON value, so there is no telling which one a value is; decode a `json.value` and choose yourself",
                                    ms.join("|")
                                ));
                            }
                        }
                        let n = g.ty(m);
                        let k = k.unwrap();
                        want.push(match k {
                            "bool" => "true or false",
                            "number" => "a number",
                            "string" => "a string",
                            "array" => "an array",
                            _ => "an object",
                        });
                        s += &format!(
                            "    if (v.kind() == kind.{}) {{\n        return __json_in<{}>(v);\n    }}\n",
                            k, n
                        );
                    }
                    s += &format!("    return v.mismatch({});\n", lit(&want.join(" or ")));
                }
                s
            }
            Ty::Array(e) | Ty::Set(e) => {
                let me = g.ty(t);
                let en = g.ty(e);
                let (init, add) = if matches!(ty, Ty::Set(_)) {
                    ("set()", "out.add(item)")
                } else {
                    ("[]", "out.push(item)")
                };
                format!(
                    "    if (v.kind() != kind.array) {{\n        return v.mismatch(\"an array\");\n    }}\n    {} out = {};\n    foreach (v.items() as each) {{\n        {} item = try __json_in<{}>(each);\n        {};\n    }}\n    return out;\n",
                    me, init, en, en, add
                )
            }
            Ty::Fixed(..) => {
                return Err("reading a fixed-size array is not supported by this compiler yet; decode an `array<T>`".into())
            }
            Ty::Map(k, val) => {
                if k != Types::STRING {
                    let ks = self.types.show(k);
                    return Err(format!(
                        "a JSON object's keys are strings, so only `map<string, V>` can be read, not one with `{}` keys",
                        ks
                    ));
                }
                let me = g.ty(t);
                let vn = g.ty(val);
                format!(
                    "    if (v.kind() != kind.object) {{\n        return v.mismatch(\"an object\");\n    }}\n    {} out = [];\n    foreach (v.keys() as key) {{\n        {} item = try __json_in<{}>(v.get(key));\n        out[key] = item;\n    }}\n    return out;\n",
                    me, vn, vn
                )
            }
            Ty::Enum(e) => {
                let me = g.ty(t);
                let en = &self.enums[e.0 as usize];
                let shown = lit(&en.name);
                if let Some(bt) = en.backing {
                    let bn = g.ty(bt);
                    format!(
                        "    {} raw = try __json_in<{}>(v);\n    ?{} c = {}.from(raw);\n    if (c is {}) {{\n        return c;\n    }}\n    return enum_mismatch(v, {});\n",
                        bn, bn, me, me, me, shown
                    )
                } else {
                    let mut s = "    string s = try v.as_string();\n".to_string();
                    for c in &en.cases {
                        s += &format!(
                            "    if (s == {}) {{\n        return {}.{};\n    }}\n",
                            lit(&c.name),
                            me,
                            c.name
                        );
                    }
                    s + &format!("    return enum_mismatch(v, {});\n", shown)
                }
            }
            Ty::Record(r) => {
                if let Some(f) = self.is_time_record(t) {
                    return Ok(format!("    return {}(v);\n", f));
                }
                if self.records[r.0 as usize].is_error {
                    return Err("an error record has no JSON form".into());
                }
                let me = g.ty(t);
                let rn = self.records[r.0 as usize].name.clone();
                let keys = self.record_keys(r.0 as usize);
                let strict = match (r.0 as usize).checked_sub(self.record_base) {
                    Some(k) if k < self.record_ast.len() => {
                        ann(self.item_anns(self.record_ast[k].name.span), "json.strict").is_some()
                    }
                    _ => false,
                };
                let mut s = "    if (v.kind() != kind.object) {\n        return v.mismatch(\"an object\");\n    }\n".to_string();
                if strict {
                    let names: Vec<String> =
                        keys.iter().filter(|(k, _)| !k.skip).map(|(k, _)| lit(&k.json)).collect();
                    s += &format!("    try v.only_keys([{}]);\n", names.join(", "));
                }
                let mut fields = vec![];
                for (k, i) in &keys {
                    let f = &self.records[r.0 as usize].fields[*i];
                    let fty = f.ty;
                    let has_default = f.default.is_some();
                    let fname = g.ty(fty);
                    let dflt = format!("__fdefault_{}_{}", r.0, i);
                    if k.skip {
                        if !has_default {
                            return Err(format!(
                                "field `{}` of `{}` has `@json.skip` and no default, so `decode` has no value for it",
                                k.name, rn
                            ));
                        }
                        s += &format!("    {} f{} = {};\n", fname, i, dflt);
                    } else if has_default {
                        s += &format!(
                            "    {} f{} = {};\n    value v{} = v.get({});\n    if (v{}.exists()) {{\n        f{} = try __json_in<{}>(v{});\n    }}\n",
                            fname, i, dflt, i, lit(&k.json), i, i, fname, i
                        );
                    } else {
                        s += &format!(
                            "    {} f{} = try __json_in<{}>(v.get({}));\n",
                            fname, i, fname, lit(&k.json)
                        );
                    }
                    fields.push(format!("{}: f{}", k.name, i));
                }
                s + &format!("    return {}({});\n", me, fields.join(", "))
            }
            Ty::Class(c) => {
                if Some(c) == self.json_class("value") {
                    return Ok("    return v;\n".into());
                }
                let cl = &self.classes[c.0 as usize];
                let cn = cl.name.clone();
                if cl.is_abstract {
                    return Err(format!(
                        "class `{}` is abstract, so `decode` cannot create it; decode one of its subclasses",
                        cn
                    ));
                }
                if cl.resource {
                    return Err(format!(
                        "`{}` is a resource, which `decode` does not create",
                        cn
                    ));
                }
                let me = g.ty(t);
                let ctor = cl.ctor;
                let info = &self.class_info[c.0 as usize];
                let anns = self.item_anns(info.ast.name.span);
                let strict = ann(anns, "json.strict").is_some();
                let members = &info.ast.members;
                let mut s = "    if (v.kind() != kind.object) {\n        return v.mismatch(\"an object\");\n    }\n".to_string();
                let params: Vec<(String, TyId, bool)> = self.sigs[ctor.0 as usize]
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), p.ty, p.default.is_some()))
                    .collect();
                if self.variadic.contains(&(ctor.0 as usize)) {
                    return Err(format!(
                        "the constructor of `{}` takes a variable number of arguments, which `decode` cannot match to keys",
                        cn
                    ));
                }
                if params.is_empty() {
                    // No constructor parameters: create it, then set its
                    // public fields that can be changed.
                    let keys = self.class_keys(c);
                    if strict {
                        let names: Vec<String> = keys
                            .iter()
                            .filter(|(k, _, ro)| !k.skip && !ro)
                            .map(|(k, _, _)| lit(&k.json))
                            .collect();
                        s += &format!("    try v.only_keys([{}]);\n", names.join(", "));
                    }
                    s += &format!("    {} out = new {}();\n", me, me);
                    for (i, (k, fty, ro)) in keys.into_iter().enumerate() {
                        if k.skip || ro {
                            continue;
                        }
                        let fname = g.ty(fty);
                        s += &format!(
                            "    value v{} = v.get({});\n    if (v{}.exists()) {{\n        {} f{} = try __json_in<{}>(v{});\n        out.{} = f{};\n    }}\n",
                            i, lit(&k.json), i, fname, i, fname, i, k.name, i
                        );
                    }
                    return Ok(s + "    return out;\n");
                }
                let mut keys = vec![];
                for (pname, _, _) in &params {
                    keys.push(self.json_key(anns, members, pname));
                }
                if strict {
                    let names: Vec<String> =
                        keys.iter().filter(|k| !k.skip).map(|k| lit(&k.json)).collect();
                    s += &format!("    try v.only_keys([{}]);\n", names.join(", "));
                }
                let mut argv = vec![];
                for (j, ((pname, pty, has_default), k)) in params.iter().zip(&keys).enumerate() {
                    let pn = g.ty(*pty);
                    let dflt = format!("__pdefault_{}_{}", ctor.0, j);
                    if k.skip {
                        if !has_default {
                            return Err(format!(
                                "parameter `{}` of the constructor of `{}` has `@json.skip` and no default, so `decode` has no value for it",
                                pname, cn
                            ));
                        }
                        s += &format!("    {} p{} = {};\n", pn, j, dflt);
                    } else if *has_default {
                        s += &format!(
                            "    {} p{} = {};\n    value v{} = v.get({});\n    if (v{}.exists()) {{\n        p{} = try __json_in<{}>(v{});\n    }}\n",
                            pn, j, dflt, j, lit(&k.json), j, j, pn, j
                        );
                    } else {
                        s += &format!(
                            "    {} p{} = try __json_in<{}>(v.get({}));\n",
                            pn, j, pn, lit(&k.json)
                        );
                    }
                    argv.push(format!("{}: p{}", pname, j));
                }
                s + &format!("    return new {}({});\n", me, argv.join(", "))
            }
            Ty::Error => return Err("an error has no JSON form".into()),
            Ty::Iface(_) => return Err("an interface does not say which class to create; decode the class itself".into()),
            Ty::Func(..) => return Err("a function has no JSON form".into()),
            _ => return Err("this kind of value has no JSON form".into()),
        };
        Ok(b)
    }
}
