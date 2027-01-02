//! `pplc ast <file>`: the syntax tree and every lexer and parser error in
//! one plain form, so the parser of pplc written in PPL (`selfhost/`) can
//! be checked against this one byte for byte. `--count` parses only and
//! prints the number of top-level items, for timing the two parsers.
//!
//! Each node is one line, `tag lo-hi` and then any plain values, with its
//! children on the lines after it, indented two more spaces. A missing
//! optional child is the line `-`; a list is the line `name N` with its
//! items under it.

use crate::tokens::{dsl, quote, str_parts};
use ppl_syntax::ast::*;
use ppl_syntax::parser::parse_file;
use ppl_syntax::span::{FileId, Span};
use ppl_syntax::token::FloatSuffix;
use std::fmt::Write;
use std::process::ExitCode;

struct W {
    out: String,
    ind: usize,
}

impl W {
    fn line(&mut self, s: &str) {
        for _ in 0..self.ind {
            self.out.push(' ');
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    /// A node with a span; `extra` starts with a space when not empty.
    fn node(&mut self, tag: &str, sp: Span, extra: &str, f: impl FnOnce(&mut W)) {
        let s = format!("{} {}-{}{}", tag, sp.lo, sp.hi, extra);
        self.bare(&s, f);
    }

    fn bare(&mut self, head: &str, f: impl FnOnce(&mut W)) {
        self.line(head);
        self.ind += 2;
        f(self);
        self.ind -= 2;
    }

    fn leaf(&mut self, tag: &str, sp: Span, extra: &str) {
        self.line(&format!("{} {}-{}{}", tag, sp.lo, sp.hi, extra));
    }

    fn opt<T>(&mut self, v: &Option<T>, f: impl FnOnce(&mut W, &T)) {
        match v {
            Some(x) => f(self, x),
            None => self.line("-"),
        }
    }

    fn list<T>(&mut self, name: &str, items: &[T], mut f: impl FnMut(&mut W, &T)) {
        self.line(&format!("{} {}", name, items.len()));
        self.ind += 2;
        for x in items {
            f(self, x);
        }
        self.ind -= 2;
    }

    fn ident(&mut self, i: &Ident) {
        self.leaf("id", i.span, &format!(" {}", i.name));
    }

    fn qual(&mut self, q: &QualName) {
        self.node("qual", q.span, "", |w| {
            for p in &q.parts {
                w.ident(p);
            }
        });
    }

    fn file(&mut self, f: &File) {
        self.bare("file", |w| {
            w.opt(&f.namespace, |w, q| w.qual(q));
            w.opt(&f.unsafe_mod, |w, sp| w.leaf("unsafe", *sp, ""));
            w.list("imports", &f.imports, |w, i| w.import(i));
            w.list("items", &f.items, |w, i| w.item(i));
        });
    }

    fn import(&mut self, i: &Import) {
        self.node("import", i.span, "", |w| {
            w.qual(&i.path);
            w.opt(&i.names, |w, ns| {
                w.list("names", ns, |w, n| {
                    w.bare("name", |w| {
                        w.ident(&n.name);
                        w.opt(&n.alias, |w, a| w.ident(a));
                    })
                })
            });
            w.opt(&i.alias, |w, a| w.ident(a));
        });
    }

    fn annotation(&mut self, a: &Annotation) {
        self.node("annot", a.span, "", |w| {
            w.qual(&a.name);
            if let Some(v) = &a.value {
                w.expr(v);
            }
            w.opt(&a.args, |w, args| {
                w.list("args", args, |w, f| w.field_init(f))
            });
            w.list("names", &a.names, |w, n| w.ident(n));
        });
    }

    fn doc(&mut self, d: &Option<String>) {
        self.opt(d, |w, d| {
            let mut s = "doc ".to_string();
            quote(&mut s, d);
            w.line(&s);
        });
    }

    fn item(&mut self, i: &Item) {
        let extra = if i.public { " pub" } else { "" };
        self.node("item", i.span, extra, |w| {
            w.doc(&i.doc);
            w.list("annots", &i.annotations, |w, a| w.annotation(a));
            w.opt(&i.export_c, |w, sp| w.leaf("exportc", *sp, ""));
            match &i.kind {
                ItemKind::Const(c) => w.const_decl(c, c.span),
                ItemKind::Fn(f) => w.fn_decl(f),
                ItemKind::Record(r) => {
                    let k = match r.kind {
                        RecordKind::Plain => " plain",
                        RecordKind::Error => " error",
                        RecordKind::Attribute => " attribute",
                    };
                    w.node("record", r.span, k, |w| {
                        w.ident(&r.name);
                        w.tparams(&r.type_params);
                        w.list("members", &r.members, |w, m| w.member(m));
                    })
                }
                ItemKind::Class(c) => {
                    let mut k = match c.kind {
                        ClassKind::Class => " class".to_string(),
                        ClassKind::Resource => " resource".to_string(),
                    };
                    if c.is_abstract {
                        k.push_str(" abstract");
                    }
                    if c.is_final {
                        k.push_str(" final");
                    }
                    w.node("class", c.span, &k, |w| {
                        w.ident(&c.name);
                        w.tparams(&c.type_params);
                        w.opt(&c.extends, |w, t| w.ty(t));
                        w.list("implements", &c.implements, |w, t| w.ty(t));
                        w.list("members", &c.members, |w, m| w.member(m));
                    })
                }
                ItemKind::Interface(d) => w.node("interface", d.span, "", |w| {
                    w.ident(&d.name);
                    w.tparams(&d.type_params);
                    w.list("methods", &d.methods, |w, m| w.member(m));
                }),
                ItemKind::FnInterface(d) => w.node("fninterface", d.span, "", |w| {
                    w.ident(&d.name);
                    w.tparams(&d.type_params);
                    w.list("params", &d.params, |w, p| w.param(p));
                    w.opt(&d.ret, |w, t| w.ty(t));
                }),
                ItemKind::Enum(e) => w.node("enum", e.span, "", |w| {
                    w.ident(&e.name);
                    w.opt(&e.backing, |w, t| w.ty(t));
                    w.list("cases", &e.cases, |w, c| {
                        w.bare("case", |w| {
                            w.ident(&c.name);
                            w.opt(&c.value, |w, v| w.expr(v));
                        })
                    });
                }),
                ItemKind::TypeAlias(a) => w.node("alias", a.span, "", |w| {
                    w.ident(&a.name);
                    w.ty(&a.ty);
                }),
                ItemKind::Extern(x) => w.node("extern", x.span, "", |w| {
                    for (name, v) in [("library", &x.library), ("header", &x.header)] {
                        w.opt(v, |w, s| {
                            let mut l = format!("{} ", name);
                            quote(&mut l, s);
                            w.line(&l);
                        });
                    }
                    w.list("fns", &x.fns, |w, f| {
                        let extra = if f.noresource { " noresource" } else { "" };
                        w.node("externfn", f.span, extra, |w| w.fn_decl(&f.decl));
                    });
                }),
                ItemKind::Extend(x) => w.node("extend", x.span, "", |w| {
                    w.tparams(&x.type_params);
                    w.ty(&x.target);
                    w.list("methods", &x.methods, |w, m| w.member(m));
                }),
                ItemKind::Test(t) => {
                    let mut l = "test ".to_string();
                    quote(&mut l, &t.name);
                    w.bare(&l, |w| w.block(&t.body));
                }
                ItemKind::Static(m) => w.bare("static", |w| w.member(m)),
                ItemKind::Stmt(s) => w.stmt(s),
            }
        });
    }

    fn mods(&mut self, m: &Modifiers) {
        let mut l = "mods".to_string();
        for (x, sp) in &m.0 {
            let _ = write!(l, " {}@{}-{}", x.as_str(), sp.lo, sp.hi);
        }
        self.line(&l);
    }

    fn tparams(&mut self, tps: &[TypeParam]) {
        self.list("tparams", tps, |w, t| {
            w.bare("tparam", |w| {
                w.ident(&t.name);
                w.opt(&t.bound, |w, b| w.ty(b));
            })
        });
    }

    fn param(&mut self, p: &Param) {
        let extra = if p.variadic { " variadic" } else { "" };
        self.node("param", p.span, extra, |w| {
            w.mods(&p.modifiers);
            w.ty(&p.ty);
            w.ident(&p.name);
            w.opt(&p.default, |w, e| w.expr(e));
        });
    }

    fn fn_decl(&mut self, f: &FnDecl) {
        self.node("fn", f.span, "", |w| {
            w.ident(&f.name);
            w.tparams(&f.type_params);
            w.list("params", &f.params, |w, p| w.param(p));
            w.opt(&f.ret, |w, t| w.ty(t));
            w.opt(&f.body, |w, b| w.block(b));
        });
    }

    fn const_decl(&mut self, c: &ConstDecl, sp: Span) {
        self.node("const", sp, "", |w| {
            w.ty(&c.ty);
            w.ident(&c.name);
            w.opt(&c.value, |w, v| w.expr(v));
        });
    }

    fn member(&mut self, m: &Member) {
        self.node("member", m.span, "", |w| {
            w.doc(&m.doc);
            w.list("annots", &m.annotations, |w, a| w.annotation(a));
            w.mods(&m.modifiers);
            match &m.kind {
                MemberKind::Field { ty, name, init } => w.bare("field", |w| {
                    w.ty(ty);
                    w.ident(name);
                    w.opt(init, |w, e| w.expr(e));
                }),
                MemberKind::Construct { params, body } => w.bare("construct", |w| {
                    w.list("params", params, |w, p| w.param(p));
                    w.block(body);
                }),
                MemberKind::Method(f) => w.fn_decl(f),
                MemberKind::Init(b) => w.bare("init", |w| w.block(b)),
                MemberKind::StaticBlock(b) => w.bare("staticblock", |w| w.block(b)),
                MemberKind::Destruct(b) => w.bare("destruct", |w| w.block(b)),
                MemberKind::Const(c) => w.const_decl(c, c.span),
                MemberKind::Use(d) => {
                    let mut l = "use ".to_string();
                    dsl(&mut l, d);
                    w.line(&l);
                }
            }
        });
    }

    fn ty(&mut self, t: &Type) {
        let sp = t.span;
        match &t.kind {
            TypeKind::Named { name, args } => self.node("named", sp, "", |w| {
                w.qual(name);
                w.list("args", args, |w, a| w.ty(a));
            }),
            TypeKind::Fixed { elem, len } => {
                let extra = match len {
                    ArrayLen::Int(n) => format!(" {}", n),
                    ArrayLen::Const(_) => " const".to_string(),
                };
                self.node("fixed", sp, &extra, |w| {
                    w.ty(elem);
                    if let ArrayLen::Const(q) = len {
                        w.qual(q);
                    }
                })
            }
            TypeKind::Union(ms) => self.node("union", sp, "", |w| {
                for m in ms {
                    w.ty(m);
                }
            }),
            TypeKind::Prefixed(p, inner) => {
                self.node("prefix", sp, &format!(" {}", p.as_str()), |w| w.ty(inner))
            }
            TypeKind::Fn { params, ret } => self.node("fnty", sp, "", |w| {
                w.list("params", params, |w, p| w.ty(p));
                w.ty(ret);
            }),
            TypeKind::Null => self.leaf("tnull", sp, ""),
            TypeKind::Undefined => self.leaf("tundefined", sp, ""),
            TypeKind::Error => self.leaf("terror", sp, ""),
            TypeKind::Void => self.leaf("tvoid", sp, ""),
            TypeKind::Elided => self.leaf("telided", sp, ""),
            TypeKind::Paren(inner) => self.node("tparen", sp, "", |w| w.ty(inner)),
        }
    }

    fn block(&mut self, b: &Block) {
        self.node("block", b.span, "", |w| {
            for s in &b.stmts {
                w.stmt(s);
            }
        });
    }

    fn stmt(&mut self, s: &Stmt) {
        let sp = s.span;
        match &s.kind {
            StmtKind::Var(v) => {
                let extra = if v.shared { " shared" } else { "" };
                self.node("var", sp, extra, |w| {
                    w.opt(&v.ty, |w, t| w.ty(t));
                    w.ident(&v.name);
                    w.opt(&v.init, |w, e| w.expr(e));
                });
            }
            StmtKind::Const(c) => self.const_decl(c, sp),
            StmtKind::Block(b) => self.block(b),
            StmtKind::If {
                branches,
                else_block,
            } => self.node("if", sp, "", |w| {
                for (c, b) in branches {
                    w.bare("branch", |w| {
                        w.expr(c);
                        w.block(b);
                    });
                }
                w.opt(else_block, |w, b| w.block(b));
            }),
            StmtKind::While { cond, body } => self.node("while", sp, "", |w| {
                w.expr(cond);
                w.block(body);
            }),
            StmtKind::DoWhile { body, cond } => self.node("do", sp, "", |w| {
                w.block(body);
                w.expr(cond);
            }),
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => self.node("for", sp, "", |w| {
                w.opt(init, |w, s| w.stmt(s));
                w.opt(cond, |w, e| w.expr(e));
                w.opt(step, |w, s| w.stmt(s));
                w.block(body);
            }),
            StmtKind::Foreach {
                iter,
                key,
                value,
                body,
            } => self.node("foreach", sp, "", |w| {
                w.expr(iter);
                w.opt(key, |w, k| w.ident(k));
                w.ident(value);
                w.block(body);
            }),
            StmtKind::Return(e) => self.node("return", sp, "", |w| w.opt(e, |w, e| w.expr(e))),
            StmtKind::Break(n) | StmtKind::Continue(n) => {
                let tag = if matches!(s.kind, StmtKind::Break(_)) {
                    "break"
                } else {
                    "continue"
                };
                let extra = match n {
                    Some(n) => format!(" {}", n),
                    None => " -".to_string(),
                };
                self.leaf(tag, sp, &extra);
            }
            StmtKind::Echo(vs) => self.node("echo", sp, "", |w| {
                for v in vs {
                    w.expr(v);
                }
            }),
            StmtKind::Discard(e) => self.node("discard", sp, "", |w| w.expr(e)),
            StmtKind::Wait(vs) => self.node("wait", sp, "", |w| {
                for v in vs {
                    w.expr(v);
                }
            }),
            StmtKind::Close(id) => self.node("close", sp, "", |w| w.ident(id)),
            StmtKind::Assign { place, op, value }
            | StmtKind::DiscardAssign { place, op, value } => {
                let tag = if matches!(s.kind, StmtKind::Assign { .. }) {
                    "assign"
                } else {
                    "discardassign"
                };
                self.node(tag, sp, &format!(" {}", op.as_str()), |w| {
                    w.expr(place);
                    w.expr(value);
                })
            }
            StmtKind::Expr(e) => self.node("sexpr", sp, "", |w| w.expr(e)),
            StmtKind::Lock(h, b) => self.node("lock", sp, "", |w| {
                w.lock_head(h);
                w.block(b);
            }),
            StmtKind::Select(arms) => self.node("select", sp, "", |w| {
                for a in arms {
                    w.node("selarm", a.span, "", |w| {
                        match &a.kind {
                            SelectArmKind::Op { guard, bind, op } => w.bare("op", |w| {
                                w.opt(guard, |w, g| w.expr(g));
                                w.opt(bind, |w, (t, id)| {
                                    w.bare("bind", |w| {
                                        w.opt(t, |w, t| w.ty(t));
                                        w.ident(id);
                                    })
                                });
                                w.expr(op);
                            }),
                            SelectArmKind::Timeout(e) => w.bare("timeout", |w| w.expr(e)),
                            SelectArmKind::Default => w.line("default"),
                        }
                        w.stmt(&a.body);
                    });
                }
            }),
            StmtKind::Elided => self.leaf("elided", sp, ""),
        }
    }

    fn lock_head(&mut self, h: &LockHead) {
        let mut extra = String::new();
        for (on, s) in [
            (h.attempt, " try"),
            (h.read, " read"),
            (h.parenthesized, " paren"),
        ] {
            if on {
                extra.push_str(s);
            }
        }
        self.node("lockhead", h.span, &extra, |w| {
            w.opt(&h.timeout, |w, e| w.expr(e));
            w.list("targets", &h.targets, |w, e| w.expr(e));
        });
    }

    fn args(&mut self, args: &[Arg]) {
        self.list("args", args, |w, a| {
            let extra = if a.moved {
                " move"
            } else if a.spread {
                " spread"
            } else {
                ""
            };
            w.node("arg", a.span, extra, |w| {
                w.opt(&a.name, |w, n| w.ident(n));
                w.expr(&a.value);
            });
        });
    }

    fn field_init(&mut self, f: &FieldInit) {
        self.bare("finit", |w| {
            w.ident(&f.name);
            w.expr(&f.value);
        });
    }

    fn captures(&mut self, cs: &[Capture]) {
        self.list("captures", cs, |w, c| {
            let head = if c.moved { "capture move" } else { "capture" };
            w.bare(head, |w| w.ident(&c.name));
        });
    }

    fn expr(&mut self, e: &Expr) {
        let sp = e.span;
        match &e.kind {
            ExprKind::Int { value, suffix } => {
                let s = suffix.map(|s| s.as_str()).unwrap_or("-");
                self.leaf("int", sp, &format!(" {} {}", value, s));
            }
            ExprKind::Float { text, suffix } => {
                let s = match suffix {
                    Some(FloatSuffix::F32) => "f32",
                    Some(FloatSuffix::F64) => "f64",
                    None => "-",
                };
                self.leaf("float", sp, &format!(" {} {}", text, s));
            }
            ExprKind::Duration { value, unit } => {
                self.leaf("dur", sp, &format!(" {} {}", value, unit.as_str()))
            }
            ExprKind::Bool(b) => self.leaf("bool", sp, &format!(" {}", b)),
            ExprKind::Null => self.leaf("null", sp, ""),
            ExprKind::Undefined => self.leaf("undefined", sp, ""),
            ExprKind::Str(parts) => {
                let mut s = String::new();
                str_parts(&mut s, parts);
                self.leaf("str", sp, &s);
            }
            ExprKind::RawStr(t) => {
                let mut s = " ".to_string();
                quote(&mut s, t);
                self.leaf("raw", sp, &s);
            }
            ExprKind::Bytes(b) => {
                let mut s = " ".to_string();
                if b.is_empty() {
                    s.push('-');
                }
                for x in b {
                    let _ = write!(s, "{:02x}", x);
                }
                self.leaf("bytes", sp, &s);
            }
            ExprKind::Ident(n) => self.leaf("ident", sp, &format!(" {}", n)),
            ExprKind::This => self.leaf("this", sp, ""),
            ExprKind::Parent => self.leaf("parent", sp, ""),
            ExprKind::Array(items) => self.node("array", sp, "", |w| {
                for x in items {
                    w.expr(x);
                }
            }),
            ExprKind::Map(pairs) => self.node("map", sp, "", |w| {
                for (k, v) in pairs {
                    w.bare("pair", |w| {
                        w.expr(k);
                        w.expr(v);
                    });
                }
            }),
            ExprKind::Unary { op, expr } => {
                let o = match op {
                    UnaryOp::Not => "not",
                    UnaryOp::BitNot => "bitnot",
                    UnaryOp::Neg => "neg",
                    UnaryOp::Plus => "plus",
                    UnaryOp::PreInc => "preinc",
                    UnaryOp::PreDec => "predec",
                    UnaryOp::PostInc => "postinc",
                    UnaryOp::PostDec => "postdec",
                };
                self.node("unary", sp, &format!(" {}", o), |w| w.expr(expr))
            }
            ExprKind::Binary { op, lhs, rhs } => {
                self.node("binary", sp, &format!(" {}", op.as_str()), |w| {
                    w.expr(lhs);
                    w.expr(rhs);
                })
            }
            ExprKind::Is { expr, ty } => self.node("is", sp, "", |w| {
                w.expr(expr);
                w.ty(ty);
            }),
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => self.node("ternary", sp, "", |w| {
                w.expr(cond);
                w.expr(then);
                w.expr(otherwise);
            }),
            ExprKind::Member { object, name } => self.node("member", sp, "", |w| {
                w.expr(object);
                w.ident(name);
            }),
            ExprKind::Generic { base, type_args } => self.node("generic", sp, "", |w| {
                w.expr(base);
                w.list("targs", type_args, |w, t| w.ty(t));
            }),
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => self.node("call", sp, "", |w| {
                w.expr(callee);
                w.list("targs", type_args, |w, t| w.ty(t));
                w.args(args);
            }),
            ExprKind::Index { object, index } => self.node("index", sp, "", |w| {
                w.expr(object);
                w.expr(index);
            }),
            ExprKind::OptChain { object, rest } => self.node("optchain", sp, "", |w| {
                w.expr(object);
                w.expr(rest);
            }),
            ExprKind::ChainHole => self.leaf("hole", sp, ""),
            ExprKind::Slice { object, start, end } => self.node("slice", sp, "", |w| {
                w.expr(object);
                for b in [start, end] {
                    w.opt(b, |w, b| {
                        let tag = if b.from_end { "fromend" } else { "bound" };
                        w.node(tag, b.expr.span, "", |w| w.expr(&b.expr));
                    });
                }
            }),
            ExprKind::With { object, fields } => self.node("with", sp, "", |w| {
                w.expr(object);
                w.list("fields", fields, |w, f| w.field_init(f));
            }),
            ExprKind::New {
                class,
                type_args,
                args,
            } => self.node("new", sp, "", |w| {
                w.expr(class);
                w.list("targs", type_args, |w, t| w.ty(t));
                w.args(args);
            }),
            ExprKind::Try(x, tail) => self.node("try", sp, "", |w| {
                w.expr(x);
                match tail.as_deref() {
                    Some(TryTail::Wrap(t)) => w.node("wrap", t.span, "", |w| w.expr(t)),
                    Some(TryTail::As(r)) => w.node("as", r.span, "", |w| w.expr(r)),
                    None => {}
                }
            }),
            ExprKind::Move(x) => self.node("move", sp, "", |w| w.expr(x)),
            ExprKind::Wait(x) => self.node("waitx", sp, "", |w| w.expr(x)),
            ExprKind::Spawn(x) => self.node("spawn", sp, "", |w| w.expr(x)),
            ExprKind::SpawnBlock { body, captures } => self.node("spawnblock", sp, "", |w| {
                w.block(body);
                w.captures(captures);
            }),
            ExprKind::Closure(c) => self.node("closure", sp, "", |w| {
                w.list("params", &c.params, |w, p| w.param(p));
                w.opt(&c.ret, |w, t| w.ty(t));
                match &c.body {
                    ClosureBody::Expr(e) => w.expr(e),
                    ClosureBody::Block(b) => w.block(b),
                }
                w.captures(&c.captures);
            }),
            ExprKind::Match { subject, arms } => self.node("match", sp, "", |w| {
                w.expr(subject);
                w.arms(arms);
            }),
            ExprKind::Check {
                binding,
                subject,
                arms,
            } => self.node("check", sp, "", |w| {
                w.opt(binding, |w, b| w.ident(b));
                w.expr(subject);
                w.arms(arms);
            }),
            ExprKind::Lock(h, b) => self.node("lockx", sp, "", |w| {
                w.lock_head(h);
                w.block(b);
            }),
            ExprKind::Dsl(d) => {
                let mut s = " ".to_string();
                dsl(&mut s, d);
                self.leaf("dsl", sp, &s);
            }
            ExprKind::Paren(x) => self.node("paren", sp, "", |w| w.expr(x)),
            ExprKind::Elided => self.leaf("elided", sp, ""),
            ExprKind::Error => self.leaf("error", sp, ""),
        }
    }

    fn arms(&mut self, arms: &[Arm]) {
        self.list("arms", arms, |w, a| {
            w.node("arm", a.span, "", |w| {
                match &a.labels {
                    ArmLabels::Default => w.line("default"),
                    ArmLabels::Types(ts) => w.bare("types", |w| {
                        for t in ts {
                            w.ty(t);
                        }
                    }),
                    ArmLabels::Values(vs) => w.bare("values", |w| {
                        for v in vs {
                            w.expr(v);
                        }
                    }),
                }
                match &a.body {
                    ArmBody::Expr(e) => w.expr(e),
                    ArmBody::Stmt(s) => w.stmt(s),
                }
            });
        });
    }
}

pub fn main(rest: &[String]) -> ExitCode {
    let (count, path) = match rest {
        [p] => (false, p),
        [flag, p] if flag == "--count" => (true, p),
        _ => return crate::usage(),
    };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("pplc: cannot read {}: {}", path, e);
            return ExitCode::from(1);
        }
    };
    let parsed = parse_file(FileId(0), &text, crate::lex_options());
    if count {
        println!("{} items", parsed.file.items.len());
    } else {
        let mut w = W {
            out: String::new(),
            ind: 0,
        };
        w.file(&parsed.file);
        for d in &parsed.diagnostics {
            let mut l = format!("error {} {} ", d.span.lo, d.span.hi);
            quote(&mut l, &d.message);
            w.line(&l);
        }
        print!("{}", w.out);
    }
    if parsed.diagnostics.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
