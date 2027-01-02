//! Calls into C libraries (section 15.6).
//!
//! A block with a header includes it, and a call uses the header's own
//! declaration. Pointers go through `void *`, which C turns into any
//! object pointer, so `cpointer` fits `sqlite3 *` and an `out` argument
//! fits `sqlite3 **`. Without a header the compiler declares the function
//! from its PPL types, under a name of its own bound to the C symbol, so
//! the declaration cannot clash with one in a system header.

use std::fmt::Write;

use crate::expr::written_order;
use crate::Gen;
use ppl_sema::hir::*;
use ppl_sema::types::{Ty, TyId};

/// The C type of an exported function's parameter or result: numbers,
/// `bool`, `cstring`, `cpointer` or `void` (checked).
fn export_ct(p: &Program, t: TyId) -> &'static str {
    use ppl_sema::types::{FloatTy, IntTy};
    match p.types.get(t) {
        Ty::Bool => "bool",
        Ty::Int(i) => match i {
            IntTy::I8 => "int8_t",
            IntTy::I16 => "int16_t",
            IntTy::I32 => "int32_t",
            IntTy::I64 => "int64_t",
            IntTy::U8 => "uint8_t",
            IntTy::U16 => "uint16_t",
            IntTy::U32 => "uint32_t",
            IntTy::U64 => "uint64_t",
        },
        Ty::Float(FloatTy::F64) => "double",
        Ty::Float(FloatTy::F32) => "float",
        Ty::CStr => "char *",
        Ty::CPtr => "void *",
        _ => "void",
    }
}

/// A parameter's name in C: its PPL name, or `a<i>` where that name is
/// one of C's keywords or pplc's own.
fn export_param(name: &str, i: usize) -> String {
    const C_WORDS: &[&str] = &[
        "auto", "char", "double", "float", "long", "register", "restrict", "short", "signed",
        "unsigned", "volatile", "int", "void", "bool", "inline", "goto", "sizeof", "typedef",
        "union", "struct", "static", "extern", "const", "default", "case", "switch", "asm",
        "typeof",
    ];
    let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty();
    if plain && !C_WORDS.contains(&name) && !name.starts_with("ppl") && !name.starts_with('_') {
        name.to_string()
    } else {
        format!("a{}", i)
    }
}

/// `RET name(P0 a0, …)` for an exported function.
pub(crate) fn export_proto(p: &Program, f: FnId) -> String {
    let fun = &p.fns[f.0 as usize];
    let ps: Vec<String> = fun
        .params
        .iter()
        .enumerate()
        .map(|(i, x)| format!("{} {}", export_ct(p, x.ty), export_param(&x.name, i)))
        .collect();
    let ps = if ps.is_empty() {
        "void".to_string()
    } else {
        ps.join(", ")
    };
    format!("{} {}({})", export_ct(p, fun.ret), fun.name, ps)
}

impl<'a> Gen<'a> {
    /// The prototypes and definitions of the `export c fn` functions: each
    /// is a C function with its own name that calls the PPL function. In a
    /// library, the first call runs the start file's statements.
    pub(crate) fn c_exports_code(&mut self) -> (String, String) {
        let p = self.p;
        let mut protos = String::new();
        let mut bodies = String::new();
        if p.c_exports.is_empty() {
            return (protos, bodies);
        }
        bodies.push_str("\n/* Exported to C (section 15.6) */\n\n");
        for &f in &p.c_exports {
            let proto = export_proto(p, f);
            // All other names of a library are hidden (`-fvisibility`).
            let seen = if p.lib_mode {
                "__attribute__((visibility(\"default\"))) "
            } else {
                ""
            };
            let _ = writeln!(protos, "{}{};", seen, proto);
            let fun = &p.fns[f.0 as usize];
            let args: Vec<String> = fun
                .params
                .iter()
                .enumerate()
                .map(|(i, x)| export_param(&x.name, i))
                .collect();
            let call = format!("{}({})", self.fn_c_name(f), args.join(", "));
            let init = if p.lib_mode {
                "    ppl_lib_init();\n"
            } else {
                ""
            };
            let body = if self.voidish(fun.ret) {
                format!("{};", call)
            } else {
                format!("return {};", call)
            };
            let _ = write!(bodies, "{} {{\n{}    {}\n}}\n\n", proto, init, body);
        }
        (protos, bodies)
    }

    /// The `#include`s and declarations for the program's C functions.
    pub(crate) fn c_imports_decls(&mut self) -> String {
        let p = self.p;
        if p.c_imports.is_empty() {
            return String::new();
        }
        let mut out = String::from("/* C libraries (section 15.6) */\n\n");
        out.push_str("#define PPL_CSYM2(p, n) #p n\n#define PPL_CSYM1(p, n) PPL_CSYM2(p, n)\n#define PPL_CSYM(n) PPL_CSYM1(__USER_LABEL_PREFIX__, n)\n");
        for (h, _) in &p.c_headers {
            let _ = writeln!(out, "#include \"{}\"", h);
        }
        let mut ids: Vec<u32> = p.c_imports.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let ci = &p.c_imports[&id];
            if ci.has_header {
                continue;
            }
            let f = &p.fns[id as usize];
            let ret = self.ct(f.ret);
            let ps: Vec<String> = f
                .params
                .iter()
                .enumerate()
                .map(|(i, x)| self.c_param_ct(x.ty, ci.by_pointer.get(i).copied().unwrap_or(false)))
                .collect();
            let ps = if ps.is_empty() {
                "void".to_string()
            } else {
                ps.join(", ")
            };
            let _ = writeln!(
                out,
                "extern {} {}({}) __asm__(PPL_CSYM(\"{}\"));",
                ret,
                self.c_import_name(id),
                ps,
                ci.name
            );
        }
        out.push('\n');
        out
    }

    /// The C type of a C function's parameter: a function goes as a plain
    /// pointer.
    fn c_param_ct(&mut self, t: TyId, by_pointer: bool) -> String {
        if by_pointer || matches!(self.p.types.get(t), Ty::Func(..)) {
            "void *".into()
        } else {
            self.ct(t)
        }
    }

    /// A PPL function passed to C (`Builtin::CFnPtr`): a C function with
    /// the plain signature that calls it, written once per function.
    pub(crate) fn c_fn_ptr(&mut self, x: &Expr) -> String {
        let f = match &x.kind {
            ExprKind::FnRef(f) => *f,
            ExprKind::Closure { f, .. } => *f,
            _ => unreachable!("checked: a C callback is a named function or a plain closure"),
        };
        let name = format!("pplcb_{}", f.0);
        if self.done.insert(name.clone()) {
            let fun = &self.p.fns[f.0 as usize];
            let ret = self.ct(fun.ret);
            let tys: Vec<TyId> = fun.params.iter().map(|p| p.ty).collect();
            let mut ps = vec![];
            let mut args = vec![];
            for (i, &t) in tys.iter().enumerate() {
                ps.push(format!("{} a{}", self.ct(t), i));
                args.push(format!("a{}", i));
            }
            let ps = if ps.is_empty() {
                "void".to_string()
            } else {
                ps.join(", ")
            };
            let call = format!("{}({})", self.fn_c_name(f), args.join(", "));
            let body = if self.voidish(fun.ret) {
                format!("{};", call)
            } else {
                format!("return {};", call)
            };
            let _ = write!(
                self.helpers_out,
                "/* Called from C (section 15.6). */\nPPL_UNUSED static {} {}({}) {{\n    {}\n}}\n",
                ret, name, ps, body
            );
        }
        format!("((void *){})", name)
    }

    /// The memory methods of `cpointer`. Reads and writes go through
    /// `memcpy`, so a pointer need not be aligned for the type.
    pub(crate) fn c_memory(&mut self, b: &Builtin, args: &[Expr], ty: TyId, line: i64) -> String {
        let mut vals = vec![];
        let mut setup = String::new();
        for a in args {
            let c = self.expr(a);
            let t = self.tmp();
            let ct = self.ct(a.ty);
            let _ = write!(setup, "{} {} = {}; ", ct, t, c);
            vals.push(t);
        }
        let pp = &vals[0];
        let null = |what: &str| {
            format!(
                "if (!{}) ppl_panic_c({}, \"{} through a null pointer\"); ",
                pp, line, what
            )
        };
        match b {
            Builtin::CRead => {
                let et = self.ct(ty);
                let v = self.tmp();
                format!(
                    "({{ {setup}{chk}{et} {v}; memcpy(&{v}, (char *){pp} + {i} * (int64_t)sizeof({et}), sizeof {v}); {v}; }})",
                    chk = null("read"),
                    i = vals[1]
                )
            }
            Builtin::CWrite => {
                let et = self.ct(args[2].ty);
                format!(
                    "({{ {setup}{chk}memcpy((char *){pp} + {i} * (int64_t)sizeof({et}), &{v}, sizeof {v}); }})",
                    chk = null("write"),
                    i = vals[1],
                    v = vals[2]
                )
            }
            Builtin::COffset => format!("({{ {setup}(void *)((char *){pp} + {}); }})", vals[1]),
            Builtin::CReadBytes => {
                let (out, s) = (self.tmp(), self.tmp());
                format!(
                    "({{ {setup}{chk}if ({n} < 0) ppl_panic_c({line}, \"read_bytes got a negative count\"); char *{out}; ppl_str {s} = ppl_str_new({n}, &{out}); if ({n} > 0) memcpy({out}, {pp}, (size_t){n}); {s}; }})",
                    chk = null("read"),
                    n = vals[1]
                )
            }
            Builtin::CWriteBytes => format!(
                "({{ {setup}{chk}if ({b}.len > 0) memcpy({pp}, {b}.p, (size_t){b}.len); }})",
                chk = null("write"),
                b = vals[1]
            ),
            _ => unreachable!(),
        }
    }

    /// `r.c_size()`, `r.c_align()` and `r.c_offset(path)`: C works them
    /// out for the struct the record becomes.
    pub(crate) fn c_layout_query(&mut self, b: &Builtin, args: &[Expr]) -> String {
        let t = args[0].ty;
        let ct = self.ct(t);
        match b {
            Builtin::CSizeOf => format!("((int64_t)sizeof({}))", ct),
            Builtin::CAlignOf => format!("((int64_t)__alignof__({}))", ct),
            _ => {
                let mut cur = t;
                let mut path = String::new();
                for s in &args[1..] {
                    let ExprKind::Int(k) = s.kind else {
                        unreachable!("a path step is a number")
                    };
                    if k >= 0 {
                        let Ty::Record(r) = *self.p.types.get(cur) else {
                            unreachable!("checked: a field of a record")
                        };
                        if !path.is_empty() {
                            path.push('.');
                        }
                        path.push_str(&self.field_c(r, k as usize));
                        cur = self.p.records[r.0 as usize].fields[k as usize].ty;
                    } else {
                        let _ = write!(path, ".a[{}]", -1 - k);
                        cur = self.elem_ty(cur);
                    }
                }
                format!("((int64_t)__builtin_offsetof({}, {}))", ct, path)
            }
        }
    }

    /// The C name a call uses.
    fn c_import_name(&self, id: u32) -> String {
        let ci = &self.p.c_imports[&id];
        if ci.has_header {
            ci.name.clone()
        } else {
            format!("pplc_c{}_{}", id, ci.name)
        }
    }

    /// A call of a C function. The arguments are borrowed; a string for a
    /// `readonly cstring` parameter is copied with a NUL byte at its end,
    /// and the copy is freed after the call.
    pub(crate) fn c_call(&mut self, f: FnId, args: &[Expr], e: &Expr) -> String {
        let p = self.p;
        let line = self.line(e.span);
        let inner: Vec<&Expr> = args
            .iter()
            .map(|a| match &a.kind {
                ExprKind::Builtin(
                    Builtin::CStrTemp | Builtin::CValAddr | Builtin::CBytesPtr,
                    xs,
                ) => &xs[0],
                _ => a,
            })
            .collect();
        let order = written_order(args, e);
        let own = vec![false; args.len()];
        let (pre, mut v) = self.operands_in(&inner, &order, &own);
        let mut setup = pre;
        let mut frees = String::new();
        for (i, a) in args.iter().enumerate() {
            let pointer = |t: TyId| matches!(p.types.get(t), Ty::CStr | Ty::CPtr);
            if matches!(a.kind, ExprKind::Builtin(Builtin::CStrTemp, _)) {
                let t = self.tmp();
                let _ = write!(setup, "char *{} = ppl_cstr_tmp({}, {}); ", t, v[i], line);
                let _ = write!(frees, "free({}); ", t);
                v[i] = format!("(void *){}", t);
            } else if matches!(a.kind, ExprKind::Builtin(Builtin::CBytesPtr, _)) {
                // The data of the bytes, which stay held for the call.
                v[i] = format!("(void *)({}).p", v[i]);
            } else if let ExprKind::Builtin(Builtin::CValAddr, xs) = &a.kind {
                // A local is passed in place; anything else is copied
                // into a temporary for the call.
                if let ExprKind::Local(l) = xs[0].kind {
                    v[i] = format!("(void *)&{}", self.locals[l.0 as usize].0);
                } else {
                    let t = self.tmp();
                    let c = self.ct(xs[0].ty);
                    let _ = write!(setup, "{} {} = {}; ", c, t, v[i]);
                    v[i] = format!("(void *)&{}", t);
                }
            } else if pointer(a.ty) {
                v[i] = format!("(void *)({})", v[i]);
            }
        }
        let mut call = format!("{}({})", self.c_import_name(f.0), v.join(", "));
        match p.types.get(e.ty) {
            Ty::CStr => call = format!("(char *){}", call),
            Ty::CPtr => call = format!("(void *){}", call),
            _ => {}
        }
        if setup.is_empty() && frees.is_empty() {
            return call;
        }
        if self.voidish(e.ty) {
            return format!("({{ {}{}; {}}})", setup, call, frees);
        }
        let r = self.tmp();
        let rt = self.ct(e.ty);
        format!("({{ {}{} {} = {}; {}{}; }})", setup, rt, r, call, frees, r)
    }
}
