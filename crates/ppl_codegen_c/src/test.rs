//! `pplc test` (section 19.8): the `std.test` checks, descriptions of
//! values for their messages, and the `main` that runs the tests.

use super::*;

impl<'a> Gen<'a> {
    /// The C code of a `std.test` check.
    pub(crate) fn test_builtin(&mut self, b: &Builtin, args: &[Expr], line: i64) -> String {
        let p = self.p;
        match b {
            Builtin::TestEqual(negate) => {
                let t = args[0].ty;
                let c = self.ct(t);
                let (x, y) = (self.expr(&args[0]), self.expr(&args[1]));
                let (ta, tb, m) = (self.tmp(), self.tmp(), self.tmp());
                let same = self.eq(&ta, &tb, t);
                let da = self.desc(&m, &ta, t);
                let db = self.desc(&m, &tb, t);
                if !*negate && matches!(p.types.get(t), Ty::Class(_) | Ty::Iface(_)) {
                    let msg = lit(format!(
                        "test.equal: these are two different objects of type {}",
                        p.types.show(t)
                    )
                    .as_bytes());
                    return format!(
                        "({{ {c} {ta} = {x}; {c} {tb} = {y}; if (!({same})) ppl_test_fail({line}, {msg}); }})"
                    );
                }
                if *negate {
                    format!(
                        "({{ {c} {ta} = {x}; {c} {tb} = {y}; if ({same}) {{ ppl_buf {m} = {{0}}; ppl_desc_cstr(&{m}, \"test.not_equal: both values are \"); {da} ppl_test_fail_buf({line}, &{m}); }} }})"
                    )
                } else {
                    format!(
                        "({{ {c} {ta} = {x}; {c} {tb} = {y}; if (!({same})) {{ ppl_buf {m} = {{0}}; ppl_desc_cstr(&{m}, \"test.equal: the values differ\\n    actual:   \"); {da} ppl_desc_cstr(&{m}, \"\\n    expected: \"); {db} ppl_test_fail_buf({line}, &{m}); }} }})"
                    )
                }
            }
            Builtin::TestNear => {
                let a = self.expr(&args[0]);
                let e = self.expr(&args[1]);
                let w = self.expr(&args[2]);
                let (ta, te, tw, m) = (self.tmp(), self.tmp(), self.tmp(), self.tmp());
                format!(
                    "({{ double {ta} = {a}; double {te} = {e}; double {tw} = {w}; if (!(fabs({ta} - {te}) <= {tw})) {{ ppl_buf {m} = {{0}}; ppl_desc_cstr(&{m}, \"test.near: \"); ppl_buf_str(&{m}, ppl_str_from_f64({ta})); ppl_desc_cstr(&{m}, \" is not within \"); ppl_buf_str(&{m}, ppl_str_from_f64({tw})); ppl_desc_cstr(&{m}, \" of \"); ppl_buf_str(&{m}, ppl_str_from_f64({te})); ppl_test_fail_buf({line}, &{m}); }} }})"
                )
            }
            Builtin::TestIsError(kind) => {
                let t = args[0].ty;
                let c = self.ct(t);
                let v = self.expr(&args[0]);
                let (tv, m) = (self.tmp(), self.tmp());
                let cond = self.is_cond(&tv, t, *kind);
                let d = self.desc(&m, &tv, t);
                let want = lit(p.types.show(*kind).as_bytes());
                format!(
                    "({{ {c} {tv} = {v}; if (!{cond}) {{ ppl_buf {m} = {{0}}; ppl_desc_cstr(&{m}, \"test.is_error: expected an error of type \"); ppl_buf_str(&{m}, {want}); ppl_desc_cstr(&{m}, \", found \"); {d} ppl_test_fail_buf({line}, &{m}); }} }})"
                )
            }
            Builtin::TestFail => {
                let m = self.expr(&args[0]);
                format!("ppl_test_fail({}, {})", line, m)
            }
            Builtin::TestSkip => {
                let m = self.expr(&args[0]);
                format!("ppl_test_skip({}, {})", line, m)
            }
            Builtin::TestTempDir => format!("ppl_test_temp_dir({})", line),
            _ => unreachable!("not a test check"),
        }
    }

    /// C statements that add a description of `code`, of type `t`, to the
    /// `ppl_buf` named `buf`. `code` is read once.
    pub(crate) fn desc(&mut self, buf: &str, code: &str, t: TyId) -> String {
        let p = self.p;
        match p.types.get(t) {
            Ty::String => format!("ppl_desc_q(&{}, {}, false);", buf, code),
            Ty::Bytes => format!("ppl_desc_q(&{}, {}, true);", buf, code),
            Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::Duration => {
                let s = self.text(code.to_string(), t);
                format!("ppl_buf_str_own(&{}, {});", buf, s)
            }
            Ty::Null => format!("(void)({}); ppl_desc_cstr(&{}, \"null\");", code, buf),
            Ty::Undefined => format!("(void)({}); ppl_desc_cstr(&{}, \"undefined\");", code, buf),
            Ty::Void | Ty::Never | Ty::Unknown => format!("ppl_desc_cstr(&{}, \"void\");", buf),
            Ty::Error => {
                let f = self.desc_err_fn();
                format!("{}(&{}, {});", f, buf, code)
            }
            Ty::Func(..) => format!("(void)({}); ppl_desc_cstr(&{}, \"<function>\");", code, buf),
            Ty::Class(_) | Ty::Iface(_) => {
                let n = c_bytes(format!("<{}>", p.types.show(t)).as_bytes());
                format!("(void)({}); ppl_desc_cstr(&{}, {});", code, buf, n)
            }
            _ => {
                let f = self.desc_fn(t);
                format!("{}(&{}, {});", f, buf, code)
            }
        }
    }

    /// `void ppl_desc_N(ppl_buf *b, T v)` for records, enums, unions and
    /// collections.
    fn desc_fn(&mut self, t: TyId) -> String {
        let name = format!("ppl_desc_{}", t.0);
        if !self.done.insert(name.clone()) {
            return name;
        }
        let p = self.p;
        let c = self.ct(t);
        let mut b = String::new();
        let _ = writeln!(b, "PPL_UNUSED static void {}(ppl_buf *b, {} v) {{", name, c);
        let add = |b: &mut String, s: &str| {
            let _ = writeln!(b, "    ppl_desc_cstr(b, {});", c_bytes(s.as_bytes()));
        };
        match p.types.get(t) {
            Ty::Record(r) => {
                let rec = &p.records[r.0 as usize];
                add(&mut b, &format!("{}(", rec.name));
                let mut first = true;
                for (i, f) in rec.fields.iter().enumerate() {
                    // An error record shows its message and its own fields,
                    // not the cause and place the compiler fills in.
                    if rec.is_error && (1..5).contains(&i) {
                        continue;
                    }
                    let sep = if first { "" } else { ", " };
                    first = false;
                    add(&mut b, &format!("{}{}: ", sep, f.name));
                    let fc = self.field_c(*r, i);
                    let d = self.desc("*b", &format!("v.{}", fc), f.ty);
                    let _ = writeln!(b, "    {}", d.replace("&*b", "b"));
                }
                add(&mut b, ")");
            }
            Ty::Enum(id) => {
                let en = &p.enums[id.0 as usize];
                b.push_str("    switch (v) {\n");
                for (i, case) in en.cases.iter().enumerate() {
                    let _ = writeln!(
                        b,
                        "    case {}: ppl_desc_cstr(b, {}); break;",
                        i,
                        c_bytes(format!("{}.{}", en.name, case.name).as_bytes())
                    );
                }
                b.push_str("    default: ppl_desc_cstr(b, \"?\"); break;\n    }\n");
            }
            Ty::Union(ms) => {
                if ms.iter().any(|&m| p.types.is_error_member(m)) {
                    let f = self.desc_err_fn();
                    let _ = writeln!(
                        b,
                        "    if (ppl_is_error_tag(v.tag)) {{ {}(b, v.u.err); return; }}",
                        f
                    );
                }
                b.push_str("    switch (v.tag) {\n");
                for &m in ms.iter() {
                    if p.types.is_error_member(m) {
                        continue;
                    }
                    let d = if self.is_unit(m) {
                        let s = match p.types.get(m) {
                            Ty::Null => "null",
                            Ty::Undefined => "undefined",
                            _ => "void",
                        };
                        format!("ppl_desc_cstr(b, \"{}\");", s)
                    } else {
                        self.desc("*b", &format!("v.u.m{}", m.0), m)
                            .replace("&*b", "b")
                    };
                    let _ = writeln!(b, "    case {}: {} break;", m.0, d);
                }
                b.push_str("    default: break;\n    }\n");
            }
            Ty::Array(e) | Ty::Fixed(e, _) => {
                let e = *e;
                let ec = self.ct(e);
                let (data, n) = self.seq_view("v", t);
                let d = self
                    .desc("*b", &format!("((const {} *){})[i]", ec, data), e)
                    .replace("&*b", "b");
                let _ = writeln!(
                    b,
                    "    ppl_desc_cstr(b, \"[\");\n    for (int64_t i = 0, n = {}; i < n; i++) {{\n        if (i) ppl_desc_cstr(b, \", \");\n        {}\n    }}\n    ppl_desc_cstr(b, \"]\");",
                    n, d
                );
            }
            Ty::Map(k, v) => {
                let (k, v) = (*k, *v);
                let mt = self.map_desc(t);
                let entry = format!("ppl_me_{}", t.0);
                let dk = self.desc("*b", "en->k", k).replace("&*b", "b");
                let dv = self.desc("*b", "en->v", v).replace("&*b", "b");
                let _ = writeln!(
                    b,
                    "    if (!ppl_map_len(v)) {{ ppl_desc_cstr(b, \"[]\"); return; }}\n    ppl_desc_cstr(b, \"[\");\n    bool first = true;\n    for (int64_t j = 0; j < v.h->used; j++) {{\n        const {entry} *en = (const {entry} *)(ppl_mdata(v) + j * {mt}.es);\n        if (!en->e.alive) continue;\n        if (!first) ppl_desc_cstr(b, \", \");\n        first = false;\n        {dk}\n        ppl_desc_cstr(b, \" => \");\n        {dv}\n    }}\n    ppl_desc_cstr(b, \"]\");"
                );
            }
            Ty::Set(k) => {
                let k = *k;
                let mt = self.map_desc(t);
                let entry = format!("ppl_me_{}", t.0);
                let dk = self.desc("*b", "en->k", k).replace("&*b", "b");
                let _ = writeln!(
                    b,
                    "    ppl_desc_cstr(b, \"set(\");\n    bool first = true;\n    for (int64_t j = 0; v.h && j < v.h->used; j++) {{\n        const {entry} *en = (const {entry} *)(ppl_mdata(v) + j * {mt}.es);\n        if (!en->e.alive) continue;\n        if (!first) ppl_desc_cstr(b, \", \");\n        first = false;\n        {dk}\n    }}\n    ppl_desc_cstr(b, \")\");"
                );
            }
            other => unreachable!("no description function for {:?}", other),
        }
        b.push_str("}\n\n");
        self.helpers_out.push_str(&b);
        name
    }

    /// `void ppl_desc_err(ppl_buf *b, const ppl_err_head *e)`: an error
    /// value, shown as its record when it is one.
    fn desc_err_fn(&mut self) -> String {
        let name = "ppl_desc_err".to_string();
        if !self.done.insert(name.clone()) {
            return name;
        }
        let p = self.p;
        let mut recs: Vec<TyId> = self
            .record_ty
            .iter()
            .filter(|(r, _)| p.records[r.0 as usize].is_error)
            .map(|(_, t)| *t)
            .collect();
        recs.sort_by_key(|t| t.0);
        let mut cases = String::new();
        for t in recs {
            let rc = self.ct(t);
            let f = self.desc_fn(t);
            let _ = writeln!(
                cases,
                "    case {}: {}(b, *(const {} *)e); return;",
                t.0, f, rc
            );
        }
        let _ = writeln!(
            self.helpers_out,
            "PPL_UNUSED static void {}(ppl_buf *b, const ppl_err_head *e) {{\n    switch (e->type) {{\n{}    default: ppl_desc_plain_error(b, e); return;\n    }}\n}}\n",
            name, cases
        );
        name
    }

    /// The `main` of a test build: runs the tests whose numbers follow
    /// `--run <report>`, writing each result to the report.
    pub(crate) fn test_main(&mut self) -> String {
        let p = self.p;
        let mut wrappers = String::new();
        for (i, t) in p.tests.iter().enumerate() {
            let f = &p.fns[t.func.0 as usize];
            let rc = self.ct(f.ret);
            let fc = self.fn_c_name(t.func);
            let _ = writeln!(
                wrappers,
                "static ppl_err_head *ppl_tw_{i}(void) {{\n    {rc} r = {fc}();\n    return ppl_is_error_tag(r.tag) ? r.u.err : NULL;\n}}\n"
            );
        }
        self.start_body(&p.main, "main", Types::INT, true);
        let mut out = wrappers;
        out.push_str(&self.globals_end_fn());
        out.push_str("int main(int argc, char **argv) {\n");
        self.emit(&mut out, "ppl_stack_start();");
        self.emit(&mut out, "ppl_files = ppl_file_table;");
        self.emit(
            &mut out,
            &format!("ppl_plain_error_type = {};", Types::ERROR.0),
        );
        self.emit(
            &mut out,
            "if (argc < 3 || strcmp(argv[1], \"--run\") != 0) {",
        );
        self.emit(
            &mut out,
            "    fprintf(stderr, \"this program runs tests; start it with pplc test\\n\");",
        );
        self.emit(&mut out, "    return 2;");
        self.emit(&mut out, "}");
        self.emit(&mut out, "ppl_test_report = fopen(argv[2], \"a\");");
        self.emit(&mut out, "ppl_argc = 1;");
        self.emit(&mut out, "ppl_argv = argv;");
        self.emit(&mut out, "if (!ppl_test_report) return 2;");
        self.emit(&mut out, "ppl_test_id = -1;");
        let pool_at = out.len();
        self.scopes.push(vec![]);
        self.consts_init(&mut out);
        self.scopes.pop();
        let table: Vec<String> = (0..p.tests.len())
            .map(|i| format!("ppl_tw_{}", i))
            .collect();
        if table.is_empty() {
            self.emit(&mut out, "ppl_err_head *(*const *tests)(void) = NULL;");
        } else {
            self.emit(
                &mut out,
                &format!(
                    "static ppl_err_head *(*const tests[])(void) = {{ {} }};",
                    table.join(", ")
                ),
            );
        }
        let n = p.tests.len();
        self.emit(&mut out, "for (int i = 3; i < argc; i++) {");
        self.emit(&mut out, "    int64_t id = strtoll(argv[i], NULL, 10);");
        self.emit(
            &mut out,
            &format!("    if (id < 0 || id >= {}) continue;", n),
        );
        self.emit(&mut out, "    ppl_test_id = id;");
        self.emit(
            &mut out,
            "    fflush(stdout); printf(\"\\036PPLTEST %\" PRId64 \"\\n\", id); fflush(stdout);",
        );
        self.emit(
            &mut out,
            "    ppl_test_rec(\"start\", (ppl_str){\"\", 0}, 0, \"\", (ppl_str){\"\", 0});",
        );
        self.emit(&mut out, "    ppl_err_head *e = tests[id]();");
        self.emit(&mut out, "    fflush(stdout);");
        self.emit(&mut out, "    ppl_test_cleanup();");
        self.emit(&mut out, "    if (e) ppl_test_rec(\"fail\", e->file, e->line, \"error passed up by try: \", e->message);");
        self.emit(
            &mut out,
            "    else ppl_test_rec(\"pass\", (ppl_str){\"\", 0}, 0, \"\", (ppl_str){\"\", 0});",
        );
        self.emit(&mut out, "}");
        self.emit(&mut out, "ppl_test_id = -1;");
        let c = self.statics_cleanup();
        if !c.is_empty() {
            self.emit(&mut out, c.trim_end());
        }
        self.emit(&mut out, "fclose(ppl_test_report);");
        self.emit(&mut out, "ppl_test_report = NULL;");
        self.emit(&mut out, "ppl_globals_end();");
        self.emit(&mut out, "return 0;");
        out.push_str("}\n");
        let pool = self.pool_decl_text();
        out.insert_str(pool_at, &pool);
        out
    }
}
