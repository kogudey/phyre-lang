//! Calling C (section 15.6): `extern c` blocks in programs, the C-only
//! types `cint`, `csize`, `cstring` and `cpointer`, and modules marked
//! `unsafe;`.
//!
//! A C function's parameters and result are numbers, `bool`, `cstring` or
//! `cpointer`. Each pointer parameter says what C does with it:
//! `readonly`, `mutates`, `out` (C writes a value through it) or `keeps`
//! (C holds on to it after the call). The declarations are trusted.
//!
//! Safe code never sees a raw pointer: outside `unsafe` modules no
//! expression may have a C pointer type. It can still call C functions
//! that take and give numbers, and pass a `string` to a `readonly
//! cstring` parameter, which gets a copy that ends in a NUL byte.

use ppl_syntax::ast::{self, Modifier};
use ppl_syntax::span::Span;

use super::expr::{mk, unknown};
use super::{BodyCx, Checker, FnSrc, Global};
use crate::hir::{self, Builtin, ExprKind, FnId, Place};
use crate::types::{IntTy, Ty, TyId, Types};

/// What a C function's parameter is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum CUse {
    /// A number or `bool`, passed by value.
    Value,
    Readonly,
    Mutates,
    Out,
    Keeps,
}

/// A function of an `extern c` block, while it is checked.
pub(crate) struct CImportInfo<'a> {
    pub decl: &'a ast::ExternFn,
    pub uses: Vec<CUse>,
}

impl<'a> Checker<'a> {
    /// The C-only type a name stands for: `cint` and `csize` are C's `int`
    /// and `size_t`, as `int32` and `uint64`.
    pub(crate) fn c_type_id(&mut self, name: &str) -> Option<TyId> {
        Some(match name {
            "cint" => self.types.int(IntTy::I32),
            "csize" => self.types.int(IntTy::U64),
            "cstring" => Types::CSTRING,
            "cpointer" => Types::CPOINTER,
            _ => return None,
        })
    }

    /// Collects an `extern c` block of a program (or one of the standard
    /// library's that names a library or header).
    pub(crate) fn collect_extern_c(&mut self, item: &'a ast::Item, x: &'a ast::ExternBlock) {
        let m = self.mod_of(item.span);
        if let Some(h) = &x.header {
            if h.is_empty() || h.contains(['"', '\n', '<', '>']) {
                self.error(
                    x.span,
                    "a header is a file name, as in `header \"sqlite3.h\"`",
                );
            } else if !self.c_headers.iter().any(|x| &x.0 == h) {
                self.c_headers.push((h.clone(), x.span.file));
            }
        }
        if let Some(l) = &x.library {
            if l.is_empty() || l.starts_with('-') || l.contains(['\n', ' ']) {
                self.error(
                    x.span,
                    "a library is a name, as in `library \"sqlite3\"`, or a path to a `.a` or `.so` file",
                );
            } else if !self.c_libraries.iter().any(|x| &x.0 == l) {
                self.c_libraries.push((l.clone(), x.span.file));
            }
        }
        for f in &x.fns {
            let name = f.decl.name.name.clone();
            if !is_c_name(&name) {
                self.error(
                    f.decl.name.span,
                    format!("`{}` is not a C name: use letters, digits and `_`", name),
                );
            }
            if let Some(Global::Fn(prev)) = self.modules[m].own.get(&name).cloned() {
                if let Some(other) = self.c_imports.get(&(prev.0 as usize)) {
                    let _ = other;
                    self.error(
                        f.decl.name.span,
                        format!("C function `{}` is declared twice in this module", name),
                    );
                    continue;
                }
            }
            let id = self.add_fn(FnSrc::Plain(&f.decl), name.clone());
            self.declare(&f.decl.name, Global::Fn(id));
            self.c_imports.insert(
                id.0 as usize,
                CImportInfo {
                    decl: f,
                    uses: vec![],
                },
            );
            self.c_import_out.insert(
                id.0,
                hir::CImport {
                    name,
                    has_header: x.header.is_some(),
                    by_pointer: vec![],
                },
            );
            if item.public {
                self.modules[m].public.insert(f.decl.name.name.clone());
            }
        }
    }

    /// Checks the signatures of the C functions, once their types are
    /// known: which types they use and what each pointer is for.
    pub(crate) fn check_c_imports(&mut self) {
        let mut ids: Vec<usize> = self.c_imports.keys().copied().collect();
        ids.sort_unstable();
        for i in ids {
            let decl = self.c_imports[&i].decl;
            let f = &decl.decl;
            if !f.type_params.is_empty() {
                self.error(f.name.span, "a C function has no type parameters");
            }
            let ret = self.sigs[i].ret;
            if let Some(t) = &f.ret {
                if self.is_aggregate(ret) {
                    self.error(
                        t.span,
                        "a C function cannot return a record or fixed-size array: have it fill one through an `out` parameter (section 15.6)",
                    );
                } else if !self.c_value_ok(ret) && ret != Types::UNKNOWN && ret != Types::VOID {
                    let s = self.types.show(ret);
                    self.error(
                        t.span,
                        format!("a C function cannot return `{}`: use a number, `bool`, `cstring`, `cpointer` or nothing (section 15.6)", s),
                    );
                }
            }
            let mut uses = vec![];
            for (j, p) in f.params.iter().enumerate() {
                let ty = self.sigs[i].params[j].ty;
                if p.variadic {
                    self.error(
                        p.span,
                        "C functions with a variable number of arguments, like `printf`, are not supported",
                    );
                }
                if let Some(d) = &p.default {
                    self.error(d.span, "a C function's parameter has no default");
                }
                let callback = matches!(self.types.get(ty), Ty::Func(..));
                let aggregate = self.is_aggregate(ty);
                if callback {
                    self.c_fn_type_ok(ty, p.ty.span);
                } else if aggregate {
                    if let Err(why) = self.c_layout(ty) {
                        let s = self.types.show(ty);
                        self.error(
                            p.ty.span,
                            format!("C cannot take `{}`: {} (section 15.6)", s, why),
                        );
                    }
                } else if ty == Types::BYTES {
                    // C reads the data: `readonly bytes`, checked below.
                } else if !self.c_value_ok(ty) && ty != Types::UNKNOWN && !p.variadic {
                    let s = self.types.show(ty);
                    self.error(
                        p.ty.span,
                        format!("a C function cannot take `{}`: use a number, `bool`, `cstring`, `cpointer` or a function type (section 15.6)", s),
                    );
                }
                let pointer = matches!(self.types.get(ty), Ty::CStr | Ty::CPtr);
                let bytes = ty == Types::BYTES;
                let mut found: Vec<(CUse, Span)> = vec![];
                for (m, sp) in &p.modifiers.0 {
                    let u = match m {
                        Modifier::Readonly => CUse::Readonly,
                        Modifier::Mutates => CUse::Mutates,
                        Modifier::Out => CUse::Out,
                        Modifier::Keeps => CUse::Keeps,
                        _ => {
                            self.error(
                                *sp,
                                format!("`{}` cannot mark a C function's parameter; use `readonly`, `mutates`, `out` or `keeps`", m.as_str()),
                            );
                            continue;
                        }
                    };
                    found.push((u, *sp));
                }
                let u = if callback {
                    // A function pointer: C may call it later (`keeps`) or
                    // only during the call; a named function lives as long
                    // as the program, so both are fine.
                    for &(u, sp) in &found {
                        if u != CUse::Keeps {
                            self.error(
                                sp,
                                "a function parameter takes no modifier, or `keeps` when C holds on to the function after the call",
                            );
                        }
                    }
                    CUse::Value
                } else if aggregate {
                    match found.first() {
                        _ if found.len() > 1 => {
                            self.error(
                                found[1].1,
                                "a C parameter takes one of `readonly`, `mutates` and `out`",
                            );
                            found[0].0
                        }
                        Some(&(CUse::Keeps, sp)) => {
                            self.error(
                                sp,
                                "C gets a pointer to this value for the call only, so it cannot keep it: use `readonly`, `mutates` or `out`, or memory of C's own through a `cpointer`",
                            );
                            CUse::Readonly
                        }
                        Some(&(u, _)) => u,
                        None => {
                            self.error(
                                p.span,
                                format!(
                                    "say what C does with `{}`: C gets a pointer to it, so mark it `readonly`, `mutates` or `out` (section 15.6)",
                                    p.name.name
                                ),
                            );
                            CUse::Readonly
                        }
                    }
                } else if bytes {
                    // A pointer to the data, for the call only: PPL's bytes
                    // never change, and their buffer may move afterwards.
                    if found.len() != 1 || found[0].0 != CUse::Readonly {
                        self.error(
                            found.first().map(|f| f.1).unwrap_or(p.span),
                            "C gets a pointer to the data of a `bytes`, which it may only read during the call: mark it `readonly` (and pass the length separately)",
                        );
                    }
                    CUse::Readonly
                } else if found.len() > 1 {
                    self.error(
                        found[1].1,
                        "a C parameter takes one of `readonly`, `mutates`, `out` and `keeps`",
                    );
                    found[0].0
                } else if let Some(&(u, sp)) = found.first() {
                    if !pointer && u != CUse::Out && u != CUse::Mutates {
                        self.error(
                            sp,
                            format!("`{}` is for pointer parameters; a number is passed by value (use `out` when C writes it, `mutates` when C reads and changes it)", p.modifiers.0.iter().find(|x| x.1 == sp).map(|x| x.0.as_str()).unwrap_or("")),
                        );
                        CUse::Value
                    } else {
                        u
                    }
                } else if pointer {
                    self.error(
                        p.span,
                        format!(
                            "say what C does with `{}`: mark it `readonly`, `mutates`, `out` or `keeps` (section 15.6)",
                            p.name.name
                        ),
                    );
                    CUse::Readonly
                } else {
                    CUse::Value
                };
                uses.push(u);
            }
            let by_pointer: Vec<bool> = uses
                .iter()
                .zip(&self.sigs[i].params)
                .map(|(&u, x)| {
                    let pointer =
                        matches!(self.types.get(x.ty), Ty::CStr | Ty::CPtr | Ty::Func(..));
                    u == CUse::Out || (u == CUse::Mutates && !pointer) || self.is_aggregate(x.ty)
                })
                .collect();
            if let Some(out) = self.c_import_out.get_mut(&(i as u32)) {
                out.by_pointer = by_pointer;
            }
            self.c_imports.get_mut(&i).unwrap().uses = uses;
        }
    }

    /// A function type C can call: its parameters and result are numbers,
    /// `bool`, `cstring` or `cpointer` (the result may be `void`).
    fn c_fn_type_ok(&mut self, t: TyId, span: Span) -> bool {
        let Ty::Func(ps, r, _) = self.types.get(t).clone() else {
            return false;
        };
        for p in ps.iter().copied().chain([r]) {
            if p == Types::UNKNOWN || self.c_value_ok(p) || (p == r && p == Types::VOID) {
                continue;
            }
            let s = self.types.show(p);
            self.error(
                span,
                format!("C cannot call a function that takes or gives `{}`: a function passed to C uses numbers, `bool`, `cstring` and `cpointer` (section 15.6)", s),
            );
            return false;
        }
        true
    }

    /// Checks the `export c fn` functions (section 15.6): C names, C types,
    /// and no two with the same name.
    pub(crate) fn check_c_exports(&mut self) {
        let exports = self.c_exports.clone();
        let mut seen: std::collections::HashMap<String, Span> = Default::default();
        // Only `export c fn` itself is checked here; its body is checked
        // like any other function's.
        let imported: std::collections::HashSet<String> =
            self.c_import_out.values().map(|c| c.name.clone()).collect();
        for (id, sp) in exports {
            let i = id.0 as usize;
            let super::FnSrc::Plain(f) = self.fn_ast[i] else {
                continue;
            };
            let name = f.name.name.clone();
            if !is_c_name(&name) {
                self.error(
                    f.name.span,
                    format!("`{}` is not a C name: use letters, digits and `_`", name),
                );
            } else if C_KEYWORDS.contains(&name.as_str()) || name == "main" {
                self.error(
                    f.name.span,
                    format!(
                        "`{}` is a C keyword or `main`, so C cannot call a function by that name",
                        name
                    ),
                );
            } else if reserved_c_name(&name) {
                self.error(
                    f.name.span,
                    format!("`{}` looks like a name pplc gives its own C code (`ppl…`, or letters, digits and `_` as in `f12_`): pick another", name),
                );
            } else if imported.contains(&name) {
                self.error(
                    f.name.span,
                    format!("`{}` is also the name of a C function this program calls: one C name has one function", name),
                );
            }
            if seen.contains_key(&name) {
                self.error(
                    f.name.span,
                    format!(
                        "`{}` is exported to C twice: C has one function for each name",
                        name
                    ),
                );
            } else {
                seen.insert(name.clone(), sp);
            }
            let ret = self.sigs[i].ret;
            if !self.c_value_ok(ret) && ret != Types::VOID && ret != Types::UNKNOWN {
                let s = self.types.show(ret);
                let span = f.ret.as_ref().map(|t| t.span).unwrap_or(f.name.span);
                self.error(
                    span,
                    format!("a function exported to C cannot return `{}`: use a number, `bool`, `cstring`, `cpointer` or nothing, and handle errors inside it (section 15.6)", s),
                );
            }
            for (j, p) in f.params.iter().enumerate() {
                let ty = self.sigs[i].params[j].ty;
                if p.variadic {
                    self.error(
                        p.span,
                        "a function exported to C takes a fixed number of arguments",
                    );
                }
                if let Some(d) = &p.default {
                    self.error(
                        d.span,
                        "C passes every argument, so a function exported to C has no defaults",
                    );
                }
                if let Some((m, msp)) = p.modifiers.0.first() {
                    self.error(
                        *msp,
                        format!("`{}` cannot mark a parameter of a function exported to C: C passes each value by value", m.as_str()),
                    );
                }
                if matches!(self.types.get(ty), Ty::Func(..)) {
                    self.error(
                        p.ty.span,
                        "a function exported to C cannot take a function yet: take a `cpointer` and call back through an `extern c` function",
                    );
                } else if !self.c_value_ok(ty) && ty != Types::UNKNOWN && !p.variadic {
                    let s = self.types.show(ty);
                    self.error(
                        p.ty.span,
                        format!("a function exported to C cannot take `{}`: use a number, `bool`, `cstring` or `cpointer` (section 15.6)", s),
                    );
                }
            }
        }
    }

    /// Whether C can take or give a value of `t` directly.
    fn c_value_ok(&self, t: TyId) -> bool {
        matches!(
            self.types.get(t),
            Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::CStr | Ty::CPtr
        )
    }

    /// A record or fixed-size array: C gets a pointer to it.
    pub(crate) fn is_aggregate(&self, t: TyId) -> bool {
        matches!(self.types.get(t), Ty::Record(_) | Ty::Fixed(..))
    }

    /// Whether a record or fixed-size array is laid out as C lays out the
    /// same struct or array: numbers, `bool`, `cstring` and `cpointer`,
    /// fixed-size arrays of these and records of these, with nothing PPL
    /// keeps on the side (no strings, unions, enums or errors).
    pub(crate) fn c_layout(&self, t: TyId) -> Result<(), String> {
        self.c_layout_in(t, &mut vec![])
    }

    /// `c_layout`, with the records it is already inside: a record that
    /// contains itself is reported by `check_record_cycles`, so the walk
    /// stops there instead of going round for ever.
    fn c_layout_in(&self, t: TyId, inside: &mut Vec<u32>) -> Result<(), String> {
        match self.types.get(t) {
            Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::CStr | Ty::CPtr => Ok(()),
            Ty::Fixed(e, _) => {
                let e = *e;
                if matches!(self.types.get(e), Ty::CStr | Ty::CPtr) {
                    return Err("a fixed-size array cannot hold C pointers".into());
                }
                self.c_layout_in(e, inside)
            }
            Ty::Record(r) => {
                if inside.contains(&r.0) {
                    return Ok(());
                }
                let rec = &self.records[r.0 as usize];
                if rec.is_error {
                    return Err(format!(
                        "`{}` is an error record, which carries more than its fields",
                        rec.name
                    ));
                }
                inside.push(r.0);
                for f in &rec.fields {
                    if let Err(why) = self.c_layout_in(f.ty, inside) {
                        return Err(format!("field `{}` of `{}`: {}", f.name, rec.name, why));
                    }
                }
                inside.pop();
                Ok(())
            }
            _ => Err(format!(
                "`{}` has no C form; C structs and arrays hold numbers, `bool`, `cstring`, `cpointer`, records and fixed-size arrays of these",
                self.types.show(t)
            )),
        }
    }

    /// `r.c_size()`, `r.c_align()` and `r.c_offset("path")` on a record
    /// type laid out like a C struct, in an `unsafe` module. `None` when
    /// the name is none of these.
    pub(crate) fn c_layout_query(
        &mut self,
        cx: &mut BodyCx,
        r: crate::types::RecordId,
        name: &ast::Ident,
        args: &[ast::Arg],
        span: Span,
    ) -> Option<hir::Expr> {
        let b = match name.name.as_str() {
            "c_size" => Builtin::CSizeOf,
            "c_align" => Builtin::CAlignOf,
            "c_offset" => Builtin::COffsetOf,
            _ => return None,
        };
        let bad = mk(ExprKind::Int(0), Types::UNKNOWN, span);
        let rt = self.types.record_ty(r);
        let rname = self.records[r.0 as usize].name.clone();
        if !self.in_unsafe() {
            self.error(
                name.span,
                format!(
                    "`{}` is about C memory: use it in a module marked `unsafe;` (section 15.6)",
                    name.name
                ),
            );
            return Some(bad);
        }
        if let Err(why) = self.c_layout(rt) {
            self.error(
                name.span,
                format!("`{}` has no C layout: {} (section 15.6)", rname, why),
            );
            return Some(bad);
        }
        if cx.in_const {
            self.error(span, "a C size or offset is not a constant expression");
        }
        let want = if matches!(b, Builtin::COffsetOf) {
            1
        } else {
            0
        };
        if args.len() != want {
            let msg = if want == 1 {
                format!(
                    "`{}.c_offset` takes one field path, as in `{}.c_offset(\"x\")`",
                    rname, rname
                )
            } else {
                format!("`{}.{}` takes no arguments", rname, name.name)
            };
            self.error(span, msg);
            return Some(bad);
        }
        let mut xs = vec![mk(ExprKind::Zero, rt, span)];
        if let Some(a) = args.first() {
            let path: Option<String> = match &super::expr::unparen(&a.value).kind {
                ast::ExprKind::Str(parts) => parts
                    .iter()
                    .map(|p| match p {
                        ppl_syntax::token::StrPart::Text(t) => Some(t.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => None,
            };
            let Some(path) = path else {
                self.error(
                    a.value.span,
                    "the field path is a string literal, as in `\"corner.x\"` or `\"tags[2]\"`",
                );
                return Some(bad);
            };
            match self.c_offset_path(rt, &path) {
                Ok(steps) => xs.extend(
                    steps
                        .into_iter()
                        .map(|s| mk(ExprKind::Int(s as i128), Types::INT, a.value.span)),
                ),
                Err(why) => {
                    self.error(a.value.span, why);
                    return Some(bad);
                }
            }
        }
        Some(mk(ExprKind::Builtin(b, xs), Types::INT, span))
    }

    /// The steps of a field path such as `corner.x` or `pts[2].y`: a field
    /// number for each name, and `-1 - k` for each index `[k]`.
    fn c_offset_path(&self, mut t: TyId, path: &str) -> Result<Vec<i64>, String> {
        let mut steps = vec![];
        if path.is_empty() {
            return Err("the field path is empty".into());
        }
        for part in path.split('.') {
            let (name, mut rest) = match part.find('[') {
                Some(i) => (&part[..i], &part[i..]),
                None => (part, ""),
            };
            let Ty::Record(r) = *self.types.get(t) else {
                return Err(format!(
                    "`{}` has no fields, so `.{}` does not apply",
                    self.types.show(t),
                    name
                ));
            };
            let rec = &self.records[r.0 as usize];
            let Some(i) = rec.fields.iter().position(|f| f.name == name) else {
                return Err(format!("record `{}` has no field `{}`", rec.name, name));
            };
            steps.push(i as i64);
            t = rec.fields[i].ty;
            while !rest.is_empty() {
                let close = rest.find(']').filter(|_| rest.starts_with('['));
                let Some(close) = close else {
                    return Err(format!("`{}` is not a field path: write names joined by `.`, with `[n]` for an element", path));
                };
                let Ok(k) = rest[1..close].parse::<u64>() else {
                    return Err(format!(
                        "`{}` is not an index: use a number, as in `[2]`",
                        &rest[..=close]
                    ));
                };
                let Ty::Fixed(e, n) = *self.types.get(t) else {
                    return Err(format!(
                        "`{}` is not a fixed-size array, so `[{}]` does not apply",
                        self.types.show(t),
                        k
                    ));
                };
                if k >= n {
                    return Err(format!(
                        "index {} is out of range for `{}`",
                        k,
                        self.types.show(t)
                    ));
                }
                steps.push(-1 - k as i64);
                t = e;
                rest = &rest[close + 1..];
            }
        }
        Ok(steps)
    }

    /// Whether the module being checked is marked `unsafe;`.
    pub(crate) fn in_unsafe(&self) -> bool {
        self.modules[self.cur_mod].unsafe_mod
    }

    /// A C-only type named at `span`: fine in an `extern c` block or an
    /// `unsafe` module.
    pub(crate) fn c_type_named(&mut self, name: &str, span: Span) {
        let m = self.mod_of(span);
        if !self.c_types_ok && !self.modules[m].unsafe_mod {
            self.error(
                span,
                format!(
                    "`{}` is a C type: use it in an `extern c` block or in a module marked `unsafe;` (section 15.6)",
                    name
                ),
            );
        }
    }

    /// An expression of a C pointer type outside an `unsafe` module.
    pub(crate) fn c_pointer_seen(&mut self, e: &mut hir::Expr) {
        if matches!(self.types.get(e.ty), Ty::CStr | Ty::CPtr) && !self.in_unsafe() {
            let s = self.types.show(e.ty);
            self.error(
                e.span,
                format!(
                    "this is a `{}`, which only a module marked `unsafe;` can use (section 15.6)",
                    s
                ),
            );
            e.ty = Types::UNKNOWN;
        }
    }

    /// A call of a C function.
    pub(crate) fn c_call(
        &mut self,
        cx: &mut BodyCx,
        f: FnId,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        let i = f.0 as usize;
        let name = self.sigs[i].name.clone();
        let params: Vec<TyId> = self.sigs[i].params.iter().map(|p| p.ty).collect();
        let uses = self.c_imports[&i].uses.clone();
        let ret = self.sigs[i].ret;
        if cx.in_const {
            self.error(span, "a function cannot be called in a constant expression");
        }
        let mut ok = true;
        if args.len() != params.len() {
            self.error(
                span,
                format!(
                    "`{}` takes {} argument{}, not {}",
                    name,
                    params.len(),
                    if params.len() == 1 { "" } else { "s" },
                    args.len()
                ),
            );
            ok = false;
        }
        let mut xs = vec![];
        for (j, a) in args.iter().enumerate() {
            if let Some(n) = &a.name {
                self.error(
                    n.span,
                    "a C function takes its arguments in order, without names",
                );
                ok = false;
            }
            if a.moved {
                self.error(a.value.span, "a C function's argument is not moved");
            }
            let (Some(&ty), Some(&u)) = (params.get(j), uses.get(j)) else {
                let _ = self.expr(cx, &a.value, None);
                continue;
            };
            match u {
                _ if self.is_aggregate(ty) => match self.c_aggregate_arg(cx, &a.value, ty, u) {
                    Some(x) => xs.push(x),
                    None => ok = false,
                },
                CUse::Readonly if ty == Types::BYTES => {
                    let v = self.expr(cx, &a.value, Some(ty));
                    let v = self.coerce(v, ty);
                    let sp = v.span;
                    xs.push(mk(
                        ExprKind::Builtin(Builtin::CBytesPtr, vec![v]),
                        Types::CPOINTER,
                        sp,
                    ));
                }
                CUse::Mutates if !matches!(self.types.get(ty), Ty::CStr | Ty::CPtr) => {
                    match self.c_out_arg(cx, &a.value, ty, true) {
                        Some(x) => xs.push(x),
                        None => ok = false,
                    }
                }
                CUse::Out => match self.c_out_arg(cx, &a.value, ty, false) {
                    Some(x) => xs.push(x),
                    None => ok = false,
                },
                CUse::Readonly if ty == Types::CSTRING => {
                    let v = self.expr(cx, &a.value, None);
                    if v.ty == Types::STRING {
                        let sp = v.span;
                        xs.push(mk(
                            ExprKind::Builtin(Builtin::CStrTemp, vec![v]),
                            Types::CSTRING,
                            sp,
                        ));
                    } else {
                        xs.push(self.coerce(v, ty));
                    }
                }
                _ if matches!(self.types.get(ty), Ty::Func(..)) => {
                    match self.c_fn_arg(cx, &a.value, ty) {
                        Some(x) => xs.push(x),
                        None => ok = false,
                    }
                }
                _ => {
                    let v = self.expr(cx, &a.value, Some(ty));
                    xs.push(self.coerce(v, ty));
                }
            }
        }
        if !ok || xs.len() != params.len() {
            return mk(ExprKind::Call(f, vec![]), Types::UNKNOWN, span);
        }
        let _ = unknown;
        mk(ExprKind::Call(f, xs), ret, span)
    }

    /// The argument of a function parameter: a named function, or a closure
    /// that captures nothing, of exactly the parameter's type. C gets a
    /// plain function pointer, which has no room for captured values.
    fn c_fn_arg(&mut self, cx: &mut BodyCx, e: &ast::Expr, ty: TyId) -> Option<hir::Expr> {
        let v = self.expr(cx, e, Some(ty));
        if v.ty == Types::UNKNOWN {
            return None;
        }
        if v.ty != ty {
            let (a, b) = (self.types.show(v.ty), self.types.show(ty));
            self.error(
                e.span,
                format!(
                    "C calls this function as `{}`, but it is `{}`: the types must match exactly",
                    b, a
                ),
            );
            return None;
        }
        match &v.kind {
            ExprKind::FnRef(_) => {}
            ExprKind::Closure { captures, .. } if captures.is_empty() => {}
            ExprKind::Closure { .. } => {
                self.error(
                    e.span,
                    "this function captures variables, and C gets a plain function pointer with no room for them: pass the data through a `cpointer` instead",
                );
                return None;
            }
            _ => {
                self.error(
                    e.span,
                    "pass a named function, or a function literal that captures nothing: C gets a plain function pointer (section 15.6)",
                );
                return None;
            }
        }
        let sp = v.span;
        Some(mk(
            ExprKind::Builtin(Builtin::CFnPtr, vec![v]),
            Types::CPOINTER,
            sp,
        ))
    }

    /// The argument of an `out` parameter: a local variable of exactly the
    /// parameter's type, assigned by the call.
    fn c_out_arg(
        &mut self,
        cx: &mut BodyCx,
        e: &ast::Expr,
        ty: TyId,
        reads: bool,
    ) -> Option<hir::Expr> {
        let word = if reads { "mutates" } else { "out" };
        if !matches!(super::expr::unparen(e).kind, ast::ExprKind::Ident(_)) {
            self.error(
                e.span,
                format!(
                    "C writes this argument (`{}`), so pass a local variable",
                    word
                ),
            );
            let _ = self.expr(cx, e, None);
            return None;
        }
        let (place, pty) = self.place(cx, e, reads)?;
        let Place::Local(l) = place else {
            self.error(
                e.span,
                format!(
                    "C writes this argument (`{}`), so pass a local variable",
                    word
                ),
            );
            return None;
        };
        if pty != ty && pty != Types::UNKNOWN {
            let (a, b) = (self.types.show(pty), self.types.show(ty));
            self.error(
                e.span,
                format!(
                    "C writes a `{}` here (`{}`), but this variable holds `{}`",
                    b, word, a
                ),
            );
            return None;
        }
        cx.flow.assigned.insert(l);
        // C gives it a new value.
        self.forget_local(cx, l);
        cx.used.insert(l);
        let x = mk(ExprKind::Local(l), pty, e.span);
        Some(mk(
            ExprKind::Builtin(Builtin::CAddr, vec![x]),
            Types::CPOINTER,
            e.span,
        ))
    }

    /// The argument of a record or fixed-size array parameter. C gets a
    /// pointer: for `readonly`, to the value (a copy, unless it is a
    /// local); for `mutates` and `out`, to the variable, field or element
    /// itself, which C changes in place.
    fn c_aggregate_arg(
        &mut self,
        cx: &mut BodyCx,
        e: &ast::Expr,
        ty: TyId,
        u: CUse,
    ) -> Option<hir::Expr> {
        let word = if u == CUse::Out { "out" } else { "mutates" };
        if u == CUse::Readonly {
            let v = self.expr(cx, e, Some(ty));
            if v.ty == Types::UNKNOWN {
                return None;
            }
            let v = self.coerce(v, ty);
            let sp = v.span;
            return Some(mk(
                ExprKind::Builtin(Builtin::CValAddr, vec![v]),
                Types::CPOINTER,
                sp,
            ));
        }
        let ast_place = matches!(
            super::expr::unparen(e).kind,
            ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. } | ast::ExprKind::Index { .. }
        );
        if !ast_place {
            self.error(
                e.span,
                format!(
                    "C changes this argument (`{}`), so pass a variable, a field or an element",
                    word
                ),
            );
            let _ = self.expr(cx, e, None);
            return None;
        }
        // `out` may fill a whole local that has no value yet.
        let whole = matches!(super::expr::unparen(e).kind, ast::ExprKind::Ident(_));
        let (place, pty) = self.place(cx, e, !(u == CUse::Out && whole))?;
        if pty != ty && pty != Types::UNKNOWN {
            let (a, b) = (self.types.show(pty), self.types.show(ty));
            self.error(
                e.span,
                format!(
                    "C changes `{}` here (`{}`), but this holds `{}`",
                    b, word, a
                ),
            );
            return None;
        }
        if pty == Types::UNKNOWN {
            return None;
        }
        if super::collections::place_has_unproven(&place) {
            self.error(
                e.span,
                "C gets a pointer to this element, so its index must be checked first, as in `if (i < a.length) { ... }`",
            );
            return None;
        }
        if matches!(place, Place::Deref(_)) {
            self.error(
                e.span,
                "C cannot get a pointer into a `shared` variable; copy the value into a local first",
            );
            return None;
        }
        if let Place::Local(l) = place {
            if u == CUse::Out {
                cx.flow.assigned.insert(l);
            }
            cx.used.insert(l);
        }
        Some(mk(ExprKind::PlaceAddr(place), Types::CPOINTER, e.span))
    }

    /// `string(cs)`: a copy of the C string's text; it panics on a null
    /// pointer.
    pub(crate) fn c_string_convert(&mut self, x: hir::Expr, span: Span) -> hir::Expr {
        mk(
            ExprKind::Builtin(Builtin::CStrToString, vec![x]),
            Types::STRING,
            span,
        )
    }

    /// A method called on a C pointer: `is_null()` on both pointer types,
    /// and on `cpointer` the memory methods `read_T(i)`, `write_T(i, v)`,
    /// `offset(n)`, `read_bytes(n)` and `write_bytes(b)`.
    pub(crate) fn c_method(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        name: &ast::Ident,
        args: &[ast::Arg],
        span: Span,
    ) -> hir::Expr {
        if name.name != "is_null" {
            if o.ty == Types::CPOINTER {
                if let Some(x) = self.c_memory(cx, o, name, args, span) {
                    return x;
                }
                return unknown(span);
            }
            let s = self.types.show(o.ty);
            let extra = if o.ty == Types::CSTRING {
                "; to read or write memory, convert it with `cpointer(…)`"
            } else {
                ""
            };
            self.error(
                name.span,
                format!("`{}` has only the method `is_null()`{}", s, extra),
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return unknown(span);
        }
        if !args.is_empty() {
            self.error(span, "`is_null()` takes no arguments");
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
        }
        mk(
            ExprKind::Builtin(Builtin::CIsNull, vec![o]),
            Types::BOOL,
            span,
        )
    }

    /// The type a `read_…`/`write_…` method names: `read_int32` reads an
    /// `int32`, `read_pointer` a `cpointer`.
    fn c_mem_type(&mut self, word: &str, at: Span) -> Option<TyId> {
        use crate::types::FloatTy;
        // A record laid out like a C struct, read or written whole:
        // `read_point(i)` is C's `((struct point *)p)[i]`. The built-in
        // words come first, so a record named `pointer` cannot hide them.
        let builtin = matches!(
            word,
            "int8"
                | "int16"
                | "int32"
                | "cint"
                | "int64"
                | "int"
                | "uint8"
                | "byte"
                | "uint16"
                | "uint32"
                | "uint64"
                | "csize"
                | "float32"
                | "float"
                | "float64"
                | "bool"
                | "pointer"
        );
        if let (false, Some(Global::Record(r))) = (builtin, self.global(word)) {
            let rt = self.types.record_ty(r);
            if let Err(why) = self.c_layout(rt) {
                self.error(
                    at,
                    format!("`{}` has no C layout, so it cannot be read or written at a pointer: {} (section 15.6)", word, why),
                );
                return Some(Types::UNKNOWN);
            }
            return Some(rt);
        }
        Some(match word {
            "int8" => self.types.int(IntTy::I8),
            "int16" => self.types.int(IntTy::I16),
            "int32" | "cint" => self.types.int(IntTy::I32),
            "int64" | "int" => self.types.int(IntTy::I64),
            "uint8" | "byte" => self.types.int(IntTy::U8),
            "uint16" => self.types.int(IntTy::U16),
            "uint32" => self.types.int(IntTy::U32),
            "uint64" | "csize" => self.types.int(IntTy::U64),
            "float32" => self.types.float(FloatTy::F32),
            "float" | "float64" => self.types.float(FloatTy::F64),
            "bool" => Types::BOOL,
            "pointer" => Types::CPOINTER,
            _ => return None,
        })
    }

    /// The memory methods of `cpointer` (section 15.6, addition). The
    /// index of `read_T`/`write_T` counts items of `T`, as C's `p[i]`;
    /// `offset` counts bytes. A null pointer panics; nothing else can be
    /// checked, which is why these exist only in `unsafe` modules (the
    /// only place a `cpointer` can be).
    fn c_memory(
        &mut self,
        cx: &mut BodyCx,
        o: hir::Expr,
        name: &ast::Ident,
        args: &[ast::Arg],
        span: Span,
    ) -> Option<hir::Expr> {
        let int = Types::INT;
        let n = name.name.as_str();
        // (builtin, parameter types, result type)
        let (b, params, ret): (Builtin, Vec<TyId>, TyId) = if let Some(w) = n.strip_prefix("read_")
        {
            if w == "bytes" {
                (Builtin::CReadBytes, vec![int], Types::BYTES)
            } else {
                match self.c_mem_type(w, name.span) {
                    Some(t) => (Builtin::CRead, vec![int], t),
                    None => {
                        self.c_mem_unknown(name);
                        return None;
                    }
                }
            }
        } else if let Some(w) = n.strip_prefix("write_") {
            if w == "bytes" {
                (Builtin::CWriteBytes, vec![Types::BYTES], Types::VOID)
            } else {
                match self.c_mem_type(w, name.span) {
                    Some(t) => (Builtin::CWrite, vec![int, t], Types::VOID),
                    None => {
                        self.c_mem_unknown(name);
                        return None;
                    }
                }
            }
        } else if n == "offset" {
            (Builtin::COffset, vec![int], Types::CPOINTER)
        } else {
            self.c_mem_unknown(name);
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return None;
        };
        if params.contains(&Types::UNKNOWN) || ret == Types::UNKNOWN {
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return None;
        }
        if args.len() != params.len() {
            self.error(
                span,
                format!(
                    "`{}` takes {} argument{}, not {}",
                    n,
                    params.len(),
                    if params.len() == 1 { "" } else { "s" },
                    args.len()
                ),
            );
            for a in args {
                let _ = self.expr(cx, &a.value, None);
            }
            return None;
        }
        let mut xs = vec![o];
        for (a, &t) in args.iter().zip(&params) {
            if let Some(nm) = &a.name {
                self.error(
                    nm.span,
                    format!("`{}` takes its arguments in order, without names", n),
                );
            }
            let v = self.expr(cx, &a.value, Some(t));
            xs.push(self.coerce(v, t));
        }
        Some(mk(ExprKind::Builtin(b, xs), ret, span))
    }

    fn c_mem_unknown(&mut self, name: &ast::Ident) {
        self.error(
            name.span,
            format!(
                "`cpointer` has no method `{}`: it has `is_null()`, `offset(n)`, `read_bytes(n)`, `write_bytes(b)`, and `read_T(i)` and `write_T(i, v)` for T = int8 … int64, uint8 … uint64, float32, float, bool, pointer or a record laid out like a C struct",
                name.name
            ),
        );
    }

    /// Whether `t` holds a C pointer type inside another type, where it
    /// may not go.
    pub(crate) fn c_nested(&self, t: TyId) -> bool {
        match self.types.get(t) {
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => self.c_anywhere(*e),
            Ty::Map(k, v) => self.c_anywhere(*k) || self.c_anywhere(*v),
            Ty::Union(ms) => ms.iter().any(|&m| self.c_anywhere(m)),
            // A function type may take and give C types (a callback,
            // section 15.6), but not hold them inside other types.
            Ty::Func(ps, r, _) => ps.iter().any(|&p| self.c_nested(p)) || self.c_nested(*r),
            Ty::Handle(_, x) | Ty::TypeOf(x) => self.c_anywhere(*x),
            _ => false,
        }
    }

    fn c_anywhere(&self, t: TyId) -> bool {
        matches!(self.types.get(t), Ty::CStr | Ty::CPtr) || self.c_nested(t)
    }
}

/// C's keywords, which no exported function can be named.
const C_KEYWORDS: &[&str] = &[
    "auto",
    "break",
    "case",
    "char",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "register",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "_Bool",
    "_Complex",
    "_Imaginary",
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_Generic",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
    "asm",
    "typeof",
];

/// Names that pplc's own C code uses: anything starting with `ppl`, and
/// letters then digits then `_`, as in `f12_add` or `r3_point`.
fn reserved_c_name(s: &str) -> bool {
    if s.to_ascii_lowercase().starts_with("ppl") {
        return true;
    }
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    let digits = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    i > digits && digits > 0 && i < b.len() && b[i] == b'_'
}

fn is_c_name(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
