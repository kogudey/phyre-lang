//! Prints a syntax tree back as PPL source.
//!
//! With `explicit_parens`, every compound expression is wrapped in
//! parentheses, which shows how the parser grouped it; tests use that form.
//! Without it, the output reads like ordinary code and parses back to the
//! same tree, since every grouping the author wrote is kept as a `Paren` node.

use crate::ast::*;
use crate::token::{DslForm, DslToken, FloatSuffix, StrPart};

pub struct PrintOptions {
    pub explicit_parens: bool,
}

pub fn print_file(f: &File, opts: PrintOptions) -> String {
    let mut p = Printer {
        out: String::new(),
        indent: 0,
        opts,
        f: None,
        branch_end: usize::MAX,
        chain: vec![],
    };
    p.file(f);
    p.out
}

pub fn print_expr(e: &Expr, opts: PrintOptions) -> String {
    let mut p = Printer {
        out: String::new(),
        indent: 0,
        opts,
        f: None,
        branch_end: usize::MAX,
        chain: vec![],
    };
    p.expr(e);
    p.out
}

pub fn print_type(t: &Type) -> String {
    let mut p = Printer {
        out: String::new(),
        indent: 0,
        opts: PrintOptions {
            explicit_parens: false,
        },
        f: None,
        branch_end: usize::MAX,
        chain: vec![],
    };
    p.ty(t);
    p.out
}

/// Prints a file in the one `pplc fmt` style, keeping its comments and the
/// single blank lines between statements and members. `src` is the text the
/// file was parsed from and `comments` its comments in source order, as
/// [`crate::parse_file`] gives them.
pub fn format_file(f: &File, src: &str, comments: &[crate::span::Span]) -> String {
    let mut p = Printer {
        out: String::new(),
        indent: 0,
        opts: PrintOptions {
            explicit_parens: false,
        },
        f: Some(Fmt {
            src: src.to_string(),
            comments: comments.iter().map(|c| (c.lo, c.hi)).collect(),
            next: 0,
            last: 0,
            fresh: true,
            marks: vec![],
        }),
        branch_end: usize::MAX,
        chain: vec![],
    };
    p.fmt_file(f);
    let marks = std::mem::take(&mut p.f.as_mut().unwrap().marks);
    align_comments(&p.out, &marks)
}

/// Lines in a row that end in comments get their comments lined up, as
/// `gofmt` does. `marks` are the places of the space before each comment.
fn align_comments(out: &str, marks: &[usize]) -> String {
    // (line, column, offset)
    let mut at: Vec<(usize, usize, usize)> = vec![];
    let mut line = 0;
    let mut line_start = 0;
    let mut pos = 0;
    for &m in marks {
        for (i, c) in out[pos..m].char_indices() {
            if c == '\n' {
                line += 1;
                line_start = pos + i + 1;
            }
        }
        pos = m;
        at.push((line, out[line_start..m].chars().count(), m));
    }
    let mut pad = vec![0usize; at.len()];
    let mut i = 0;
    while i < at.len() {
        let mut j = i + 1;
        while j < at.len() && at[j].0 == at[j - 1].0 + 1 {
            j += 1;
        }
        let width = at[i..j].iter().map(|a| a.1).max().unwrap_or(0);
        for k in i..j {
            pad[k] = width - at[k].1;
        }
        i = j;
    }
    let mut s = String::with_capacity(out.len());
    let mut pos = 0;
    for (k, a) in at.iter().enumerate() {
        s.push_str(&out[pos..a.2]);
        s.extend(std::iter::repeat_n(' ', pad[k]));
        pos = a.2;
    }
    s.push_str(&out[pos..]);
    s
}

struct Printer {
    out: String,
    indent: usize,
    opts: PrintOptions,
    /// Set when formatting source: then comments and layout are kept.
    f: Option<Fmt>,
    /// The length of `out` just after an `if` that gives a value.
    branch_end: usize,
    /// The objects of the `?.` chains being printed, innermost last.
    chain: Vec<Expr>,
}

struct Fmt {
    src: String,
    comments: Vec<(u32, u32)>,
    /// The first comment not printed yet.
    next: usize,
    /// The source position just after the last thing printed.
    last: u32,
    /// Just after an opening brace, where no blank line goes.
    fresh: bool,
    /// Where comments at line ends start, to line them up.
    marks: Vec<usize>,
}

/// One comment's text, with spaces at line ends dropped.
pub fn comment_text(src: &str, lo: u32, hi: u32) -> String {
    src[lo as usize..hi as usize]
        .lines()
        .map(|l| l.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            '\0' => o.push_str("\\0"),
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '{' => o.push_str("\\{"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{{{:X}}}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

impl Printer {
    // ------------------------------------------------------------ formatting

    fn next_comment(&self) -> Option<(u32, u32)> {
        self.f
            .as_ref()
            .and_then(|f| f.comments.get(f.next).copied())
    }

    fn next_before(&self, pos: u32) -> Option<(u32, u32)> {
        self.next_comment().filter(|c| c.0 < pos)
    }

    /// Prints the next comment, without moving to a new line.
    fn take_comment(&mut self) -> (u32, u32) {
        let f = self.f.as_mut().unwrap();
        let c = f.comments[f.next];
        f.next += 1;
        f.last = f.last.max(c.1);
        let t = comment_text(&f.src, c.0, c.1);
        self.w(&t);
        c
    }

    fn is_line_comment(&self, c: (u32, u32)) -> bool {
        self.f.as_ref().unwrap().src[c.0 as usize..].starts_with("//")
    }

    fn src_between(&self, a: u32, b: u32) -> &str {
        let f = self.f.as_ref().unwrap();
        if a >= b {
            return "";
        }
        &f.src[a as usize..b as usize]
    }

    /// Whether the source has a blank line between the two positions.
    fn blank_between(&self, a: u32, b: u32) -> bool {
        self.src_between(a, b).matches('\n').count() >= 2
    }

    /// Where the next element starting at `lo` begins, counting its comments.
    fn first_of(&self, lo: u32) -> u32 {
        self.next_before(lo).map_or(lo, |c| c.0)
    }

    /// Before a statement or member starting at `lo`: one blank line when
    /// the source had one, but none just after an opening brace.
    fn gap(&mut self, lo: u32) {
        if self.f.is_none() {
            return;
        }
        let first = self.first_of(lo);
        let last = self.f.as_ref().unwrap().last;
        let fresh = std::mem::replace(&mut self.f.as_mut().unwrap().fresh, false);
        if !fresh && self.blank_between(last, first) {
            self.out.push('\n');
        }
    }

    /// After `{`: no blank line before the first element.
    fn open_body(&mut self) {
        if let Some(f) = &mut self.f {
            f.fresh = true;
        }
    }

    /// The comments before `lo`, each on its own line. Called at the start
    /// of a line.
    fn lead(&mut self, lo: u32) {
        while self.next_before(lo).is_some() {
            let c = self.take_comment();
            let target = self.first_of(lo);
            if self.blank_between(c.1, target) {
                self.out.push('\n');
            }
            self.nl();
        }
    }

    /// After an element ending at `hi`: comments left inside it, then the
    /// comments on the same line, up to `limit`, go at the end of the line.
    ///
    /// Returns where the first comment that needed a line of its own begins.
    fn trail(&mut self, hi: u32, limit: u32) -> Option<usize> {
        self.f.as_ref()?;
        let mut line_open = false;
        let mut own_line = None;
        while let Some(c) = self.next_comment() {
            let inside = c.0 < hi;
            let from = hi.max(self.f.as_ref().unwrap().last);
            let same_line = c.0 < limit && !self.src_between(from, c.0).contains('\n');
            if !inside && !same_line {
                break;
            }
            if line_open {
                own_line.get_or_insert(self.out.len());
                self.nl();
            } else {
                let at = self.out.len();
                self.f.as_mut().unwrap().marks.push(at);
                self.w(" ");
            }
            self.take_comment();
            line_open = self.is_line_comment(c);
        }
        let f = self.f.as_mut().unwrap();
        f.last = f.last.max(hi);
        own_line
    }

    /// The comments left before a closing brace at `hi`.
    fn close_comments(&mut self, hi: u32, blank_lines: bool) {
        while let Some(c) = self.next_before(hi) {
            if blank_lines {
                self.gap(c.0);
            }
            self.nl();
            self.take_comment();
        }
        if let Some(f) = &mut self.f {
            f.fresh = false;
            f.last = f.last.max(hi);
        }
    }

    /// Just after a `{` that follows `from` in the source: a comment on the
    /// line of the `{` stays on it.
    fn open_trail(&mut self, from: u32, first_lo: u32) {
        let Some(f) = &self.f else {
            return;
        };
        let src = f.src.as_bytes();
        let mut i = from as usize;
        while i < src.len() && src[i] != b'{' {
            if src[i] == b'/' && src.get(i + 1) == Some(&b'/') {
                while i < src.len() && src[i] != b'\n' {
                    i += 1;
                }
            } else if src[i] == b'/' && src.get(i + 1) == Some(&b'*') {
                i += 2;
                while i + 1 < src.len() && !(src[i] == b'*' && src[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            } else {
                i += 1;
            }
        }
        if i < src.len() && (i as u32) < first_lo {
            self.trail(i as u32 + 1, first_lo);
        }
    }

    /// Whether comments wait before `hi`, so an empty body is not `{}`.
    fn has_comments_before(&self, hi: u32) -> bool {
        self.next_before(hi).is_some()
    }

    /// The position of the closing bracket after a list's last element
    /// ending at `hi`, past spaces, comments and a trailing comma.
    fn close_pos(&self, hi: u32) -> u32 {
        let src = self.f.as_ref().unwrap().src.as_bytes();
        let mut i = hi as usize;
        let mut comma = false;
        while i < src.len() {
            match src[i] {
                b' ' | b'\t' | b'\r' | b'\n' => i += 1,
                b',' if !comma => {
                    comma = true;
                    i += 1;
                }
                b'/' if src.get(i + 1) == Some(&b'/') => {
                    while i < src.len() && src[i] != b'\n' {
                        i += 1;
                    }
                }
                b'/' if src.get(i + 1) == Some(&b'*') => {
                    i += 2;
                    while i + 1 < src.len() && !(src[i] == b'*' && src[i + 1] == b'/') {
                        i += 1;
                    }
                    i += 2;
                }
                _ => break,
            }
        }
        i.min(src.len()) as u32
    }

    /// A list keeps one element per line when its first element began a
    /// line in the source, or a `//` comment sits inside it.
    fn multi_line(&self, first_lo: u32, last_hi: u32) -> bool {
        let Some(f) = &self.f else {
            return false;
        };
        let src = f.src.as_bytes();
        let mut i = first_lo as usize;
        while i > 0 && matches!(src[i - 1], b' ' | b'\t' | b'\r') {
            i -= 1;
        }
        if i > 0 && src[i - 1] == b'\n' {
            return true;
        }
        let end = self.close_pos(last_hi);
        f.comments[f.next..]
            .iter()
            .take_while(|c| c.0 < end)
            .any(|c| c.0 >= first_lo && self.is_line_comment(*c) && !self.in_block(first_lo, c.0))
    }

    /// Whether `at` is inside a `{ … }` block that starts after `from`, such
    /// as a function literal's body in an argument: a line comment there
    /// breaks the block's lines, not the list around it. Strings and other
    /// comments are skipped.
    fn in_block(&self, from: u32, at: u32) -> bool {
        let f = self.f.as_ref().unwrap();
        let src = f.src.as_bytes();
        let mut depth = 0i32;
        let mut i = from as usize;
        let at = at as usize;
        while i < at && i < src.len() {
            if let Some(c) = f.comments.iter().find(|c| c.0 as usize == i) {
                i = c.1 as usize;
                continue;
            }
            match src[i] {
                b'"' | b'\'' => {
                    let q = src[i];
                    i += 1;
                    while i < at && i < src.len() && src[i] != q {
                        if src[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                }
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        depth > 0
    }

    /// `open a, b close`, or one element per line with trailing commas.
    fn list<T>(
        &mut self,
        open: &str,
        close: &str,
        items: &[T],
        span: impl Fn(&T) -> (u32, u32),
        mut f: impl FnMut(&mut Self, &T),
    ) {
        let multi = match (items.first(), items.last()) {
            (Some(a), Some(b)) => self.multi_line(span(a).0, span(b).1),
            _ => false,
        };
        self.w(open);
        if !multi {
            self.sep(items, ", ", f);
            self.w(close);
            return;
        }
        let end = self.close_pos(span(items.last().unwrap()).1);
        self.indent += 1;
        for x in items {
            let (lo, hi) = span(x);
            self.nl();
            self.lead(lo);
            f(self, x);
            self.w(",");
            self.trail(hi, end);
        }
        self.close_comments(end, false);
        self.indent -= 1;
        self.nl();
        self.w(close);
    }

    fn item_lo(item: &Item) -> u32 {
        item.annotations
            .first()
            .map_or(item.span.lo, |a| a.span.lo.min(item.span.lo))
    }

    fn fmt_file(&mut self, f: &File) {
        // (start, end, is a declaration, what to print)
        enum Top<'a> {
            Ns,
            Unsafe,
            Import(&'a Import),
            Item(&'a Item),
        }
        let mut tops: Vec<(u32, u32, Top)> = vec![];
        if let Some(ns) = &f.namespace {
            tops.push((ns.span.lo, ns.span.hi, Top::Ns));
        }
        if let Some(sp) = f.unsafe_mod {
            tops.push((sp.lo, sp.hi + 1, Top::Unsafe));
        }
        for i in &f.imports {
            tops.push((i.span.lo, i.span.hi, Top::Import(i)));
        }
        for i in &f.items {
            tops.push((Self::item_lo(i), i.span.hi, Top::Item(i)));
        }
        let is_stmt = |t: &Top| matches!(t, Top::Item(i) if matches!(i.kind, ItemKind::Stmt(_)));
        // Where comments after the last element began their own lines.
        let mut own_line: Option<usize> = None;
        for (n, (lo, hi, t)) in tops.iter().enumerate() {
            if n > 0 {
                self.out.push('\n');
                // A blank line before each declaration, as `print_file` puts
                // it, and wherever the source had one. A forced one goes
                // before comments on lines of their own, as it would when
                // they are formatted again.
                // Constants and module variables on lines next to each
                // other stay together.
                let short = |t: &Top| matches!(t, Top::Item(i) if one_line(i));
                let force = matches!(t, Top::Item(_))
                    && !(is_stmt(t) && is_stmt(&tops[n - 1].2))
                    && !(short(t) && short(&tops[n - 1].2));
                let first = self.first_of(*lo);
                let last = self.f.as_ref().unwrap().last;
                let blank = self.blank_between(last, first);
                match own_line {
                    Some(at) if force => {
                        self.out.insert(at, '\n');
                        for m in &mut self.f.as_mut().unwrap().marks {
                            if *m >= at {
                                *m += 1;
                            }
                        }
                        if blank {
                            self.out.push('\n');
                        }
                    }
                    _ if force || blank => self.out.push('\n'),
                    _ => {}
                }
            }
            self.lead(*lo);
            match t {
                Top::Ns => {
                    self.w("namespace ");
                    self.w(&f.namespace.as_ref().unwrap().to_string());
                    self.semi();
                }
                Top::Unsafe => self.w("unsafe;"),
                Top::Import(i) => self.import(i),
                Top::Item(i) => self.item(i),
            }
            own_line = self.trail(*hi, u32::MAX);
        }
        // Comments after the last declaration.
        while let Some(c) = self.next_comment() {
            if !self.out.is_empty() {
                self.out.push('\n');
                let last = self.f.as_ref().unwrap().last;
                if self.blank_between(last, c.0) {
                    self.out.push('\n');
                }
            }
            self.take_comment();
        }
        if !self.out.is_empty() {
            self.out.push('\n');
        }
    }

    fn import(&mut self, i: &Import) {
        self.w("import ");
        self.w(&i.path.to_string());
        if let Some(names) = &i.names {
            self.w(".{");
            self.sep(names, ", ", |p, n| {
                p.w(&n.name.name);
                if let Some(a) = &n.alias {
                    p.w(" as ");
                    p.w(&a.name);
                }
            });
            self.w("}");
        }
        if let Some(a) = &i.alias {
            self.w(" as ");
            self.w(&a.name);
        }
        self.semi();
    }

    // ------------------------------------------------------------ output

    fn w(&mut self, s: &str) {
        self.out.push_str(s);
    }

    /// The `;` that ends a statement; an `if` that gives a value needs none.
    fn semi(&mut self) {
        if self.branch_end != self.out.len() {
            self.out.push(';');
        }
    }

    fn nl(&mut self) {
        self.out.push('\n');
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
    }

    fn sep<T>(&mut self, items: &[T], sep: &str, mut f: impl FnMut(&mut Self, &T)) {
        for (i, x) in items.iter().enumerate() {
            if i > 0 {
                self.w(sep);
            }
            f(self, x);
        }
    }

    // ------------------------------------------------------------ files

    fn file(&mut self, f: &File) {
        if let Some(ns) = &f.namespace {
            self.w(&format!("namespace {};\n", ns.to_string()));
        }
        if f.unsafe_mod.is_some() {
            self.w("unsafe;\n");
        }
        for i in &f.imports {
            self.import(i);
            self.w("\n");
        }
        for (i, item) in f.items.iter().enumerate() {
            if i > 0 || f.namespace.is_some() || f.unsafe_mod.is_some() || !f.imports.is_empty() {
                // Blank line between declarations; statements stay together.
                if !matches!(item.kind, ItemKind::Stmt(_))
                    || (i > 0 && !matches!(f.items[i - 1].kind, ItemKind::Stmt(_)))
                {
                    self.out.push('\n');
                }
            }
            self.item(item);
            self.out.push('\n');
        }
    }

    fn doc(&mut self, doc: &Option<String>) {
        if self.f.is_some() {
            // Doc comments are printed with the other comments.
            return;
        }
        if let Some(d) = doc {
            for line in d.lines() {
                self.w("/// ");
                self.w(line);
                self.nl();
            }
        }
    }

    fn annotations(&mut self, anns: &[Annotation]) {
        for a in anns {
            self.w("@");
            self.w(&a.name.to_string());
            if let Some(args) = &a.args {
                self.w("(");
                if let Some(v) = &a.value {
                    self.expr(v);
                    if !args.is_empty() {
                        self.w(", ");
                    }
                }
                self.field_inits(args);
                self.w(")");
            } else if !a.names.is_empty() {
                let names: Vec<&str> = a.names.iter().map(|n| n.name.as_str()).collect();
                self.w(&format!("({})", names.join(", ")));
            }
            self.nl();
        }
    }

    fn item(&mut self, item: &Item) {
        self.doc(&item.doc);
        self.annotations(&item.annotations);
        if item.public {
            self.w("public ");
        }
        if item.export_c.is_some() {
            self.w("export c ");
        }
        match &item.kind {
            ItemKind::Const(c) => self.const_decl(c),
            ItemKind::Fn(f) => self.fn_decl(f),
            ItemKind::Record(r) => {
                match r.kind {
                    RecordKind::Plain => {}
                    RecordKind::Error => self.w("error "),
                    RecordKind::Attribute => self.w("attribute "),
                }
                self.w("record ");
                self.w(&r.name.name);
                self.type_params(&r.type_params);
                self.members(&r.members, r.name.span.hi, item.span.hi);
            }
            ItemKind::Class(c) => {
                if c.is_abstract {
                    self.w("abstract ");
                }
                if c.is_final {
                    self.w("final ");
                }
                self.w(match c.kind {
                    ClassKind::Class => "class ",
                    ClassKind::Resource => "resource ",
                });
                self.w(&c.name.name);
                self.type_params(&c.type_params);
                if let Some(e) = &c.extends {
                    self.w(" extends ");
                    self.ty(e);
                }
                if !c.implements.is_empty() {
                    self.w(" implements ");
                    self.sep(&c.implements, ", ", |p, t| p.ty(t));
                }
                self.members(&c.members, c.name.span.hi, item.span.hi);
            }
            ItemKind::Interface(i) => {
                self.w("interface ");
                self.w(&i.name.name);
                self.type_params(&i.type_params);
                self.members(&i.methods, i.name.span.hi, item.span.hi);
            }
            ItemKind::FnInterface(i) => {
                self.w("interface ");
                self.w(&i.name.name);
                self.type_params(&i.type_params);
                self.params(&i.params);
                if let Some(r) = &i.ret {
                    self.w(": ");
                    self.ty(r);
                }
                self.semi();
            }
            ItemKind::Enum(e) => {
                self.w("enum ");
                self.w(&e.name.name);
                if let Some(b) = &e.backing {
                    self.w(": ");
                    self.ty(b);
                }
                self.w(" {");
                let first = e.cases.first().map_or(item.span.hi, |c| c.name.span.lo);
                self.indent += 1;
                self.open_trail(e.name.span.hi, first);
                self.open_body();
                for c in &e.cases {
                    let hi = c.value.as_ref().map_or(c.name.span.hi, |v| v.span.hi);
                    self.gap(c.name.span.lo);
                    self.nl();
                    self.lead(c.name.span.lo);
                    self.w(&c.name.name);
                    if let Some(v) = &c.value {
                        self.w(" = ");
                        self.expr(v);
                    }
                    self.semi();
                    self.trail(hi, item.span.hi);
                }
                self.close_comments(item.span.hi, true);
                self.indent -= 1;
                self.nl();
                self.w("}");
            }
            ItemKind::TypeAlias(t) => {
                self.w("type ");
                self.w(&t.name.name);
                self.w(" = ");
                self.ty(&t.ty);
                self.semi();
            }
            ItemKind::Extern(x) => {
                self.w("extern c");
                if let Some(l) = &x.library {
                    self.w(" library ");
                    self.w(&quote(l));
                }
                if let Some(h) = &x.header {
                    self.w(" header ");
                    self.w(&quote(h));
                }
                self.w(" {");
                self.indent += 1;
                self.open_body();
                for f in &x.fns {
                    self.gap(f.span.lo);
                    self.nl();
                    self.lead(f.span.lo);
                    if f.noresource {
                        self.w("noresource ");
                    }
                    self.w("fn ");
                    self.w(&f.decl.name.name);
                    self.params(&f.decl.params);
                    if let Some(r) = &f.decl.ret {
                        self.w(": ");
                        self.ty(r);
                    }
                    self.semi();
                    self.trail(f.span.hi, item.span.hi);
                }
                self.close_comments(item.span.hi, true);
                self.indent -= 1;
                self.nl();
                self.w("}");
            }
            ItemKind::Extend(x) => {
                self.w("extend");
                self.type_params(&x.type_params);
                self.w(" ");
                self.ty(&x.target);
                self.members(&x.methods, x.target.span.hi, item.span.hi);
            }
            ItemKind::Test(t) => {
                self.w("test ");
                self.w(&quote(&t.name));
                self.w(" ");
                self.block(&t.body);
            }
            ItemKind::Static(m) => {
                self.modifiers(&m.modifiers);
                if let MemberKind::Field { ty, name, init } = &m.kind {
                    self.ty(ty);
                    self.w(" ");
                    self.w(&name.name);
                    if let Some(i) = init {
                        self.w(" = ");
                        self.expr(i);
                    }
                    self.semi();
                }
            }
            ItemKind::Stmt(s) => self.stmt(s),
        }
    }

    fn type_params(&mut self, tps: &[TypeParam]) {
        if tps.is_empty() {
            return;
        }
        self.w("<");
        self.sep(tps, ", ", |p, tp| {
            p.w(&tp.name.name);
            if let Some(b) = &tp.bound {
                p.w(" is ");
                p.ty(b);
            }
        });
        self.w(">");
    }

    fn modifiers(&mut self, m: &Modifiers) {
        for (x, _) in &m.0 {
            self.w(x.as_str());
            self.w(" ");
        }
    }

    fn params(&mut self, ps: &[Param]) {
        self.list(
            "(",
            ")",
            ps,
            |x| (x.span.lo, x.span.hi),
            |p, x| {
                p.modifiers(&x.modifiers);
                p.ty(&x.ty);
                p.w(" ");
                if x.variadic {
                    p.w("...");
                }
                p.w(&x.name.name);
                if let Some(d) = &x.default {
                    p.w(" = ");
                    p.expr(d);
                }
            },
        );
    }

    fn fn_decl(&mut self, f: &FnDecl) {
        self.w("fn ");
        self.w(&f.name.name);
        self.type_params(&f.type_params);
        self.params(&f.params);
        if let Some(r) = &f.ret {
            self.w(": ");
            self.ty(r);
        }
        match &f.body {
            Some(b) => {
                self.w(" ");
                self.block(b);
            }
            None => self.semi(),
        }
    }

    fn const_decl(&mut self, c: &ConstDecl) {
        self.w("const ");
        self.ty(&c.ty);
        self.w(" ");
        self.w(&c.name.name);
        if let Some(v) = &c.value {
            self.w(" = ");
            self.expr(v);
        }
        self.semi();
    }

    fn members(&mut self, ms: &[Member], from: u32, hi: u32) {
        if ms.is_empty() && !self.has_comments_before(hi) {
            self.w(" {}");
            return;
        }
        self.w(" {");
        let first = ms.first().map_or(hi, |m| {
            m.annotations
                .first()
                .map_or(m.span.lo, |a| a.span.lo.min(m.span.lo))
        });
        self.indent += 1;
        self.open_trail(from, first);
        self.open_body();
        for m in ms {
            let lo = m
                .annotations
                .first()
                .map_or(m.span.lo, |a| a.span.lo.min(m.span.lo));
            self.gap(lo);
            self.nl();
            self.lead(lo);
            self.doc(&m.doc);
            self.annotations(&m.annotations);
            self.modifiers(&m.modifiers);
            match &m.kind {
                MemberKind::Field { ty, name, init } => {
                    self.ty(ty);
                    self.w(" ");
                    self.w(&name.name);
                    if let Some(i) = init {
                        self.w(" = ");
                        self.expr(i);
                    }
                    self.semi();
                }
                MemberKind::Construct { params, body } => {
                    self.w("construct");
                    self.params(params);
                    self.w(" ");
                    self.block(body);
                }
                MemberKind::Method(f) => self.fn_decl(f),
                MemberKind::Init(b) => {
                    self.w("init ");
                    self.block(b);
                }
                MemberKind::StaticBlock(b) => {
                    self.w("static ");
                    self.block(b);
                }
                MemberKind::Destruct(b) => {
                    self.w("destruct ");
                    self.block(b);
                }
                MemberKind::Const(c) => self.const_decl(c),
                MemberKind::Use(d) => {
                    self.w("use ");
                    self.dsl(d);
                    self.semi();
                }
            }
            self.trail(m.span.hi, hi);
        }
        self.close_comments(hi, true);
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    // ------------------------------------------------------------ types

    fn ty(&mut self, t: &Type) {
        match &t.kind {
            TypeKind::Named { name, args } => {
                self.w(&name.to_string());
                if !args.is_empty() {
                    self.w("<");
                    self.sep(args, ", ", |p, a| p.ty(a));
                    self.w(">");
                }
            }
            TypeKind::Fixed { elem, len } => {
                self.ty(elem);
                self.w("[");
                match len {
                    ArrayLen::Int(n) => self.w(&n.to_string()),
                    ArrayLen::Const(q) => self.w(&q.to_string()),
                }
                self.w("]");
            }
            TypeKind::Union(ms) => self.sep(ms, "|", |p, m| p.ty(m)),
            TypeKind::Prefixed(pre, inner) => {
                self.w(pre.as_str());
                self.ty(inner);
            }
            TypeKind::Fn { params, ret } => {
                self.w("fn(");
                self.sep(params, ", ", |p, a| p.ty(a));
                self.w("): ");
                self.ty(ret);
            }
            TypeKind::Null => self.w("null"),
            TypeKind::Undefined => self.w("undefined"),
            TypeKind::Error => self.w("error"),
            TypeKind::Void => self.w("void"),
            TypeKind::Paren(inner) => {
                self.w("(");
                self.ty(inner);
                self.w(")");
            }
            TypeKind::Elided => self.w("…"),
        }
    }

    // ------------------------------------------------------------ statements

    fn block(&mut self, b: &Block) {
        if b.stmts.is_empty() && !self.has_comments_before(b.span.hi) {
            self.w("{}");
            return;
        }
        self.w("{");
        // A comment on the line of `{` stays there.
        if self
            .f
            .as_ref()
            .is_some_and(|f| f.src.as_bytes().get(b.span.lo as usize) == Some(&b'{'))
        {
            let first = b.stmts.first().map_or(b.span.hi, |s| s.span.lo);
            self.indent += 1;
            self.trail(b.span.lo + 1, first);
            self.indent -= 1;
        }
        self.indent += 1;
        self.open_body();
        for s in &b.stmts {
            self.gap(s.span.lo);
            self.nl();
            self.lead(s.span.lo);
            self.stmt(s);
            self.trail(s.span.hi, b.span.hi);
        }
        self.close_comments(b.span.hi, true);
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    fn var_decl(&mut self, v: &VarDecl) {
        if v.shared {
            self.w("shared ");
        }
        match &v.ty {
            Some(t) => self.ty(t),
            None => self.w("auto"),
        }
        self.w(" ");
        self.w(&v.name.name);
        if let Some(i) = &v.init {
            self.w(" = ");
            self.expr(i);
        }
        self.semi();
    }

    /// A statement used inside a `for` header, without its `;`.
    fn header_stmt(&mut self, s: &Stmt) {
        let start = self.out.len();
        self.stmt(s);
        if self.out.ends_with(';') && self.out.len() > start {
            self.out.pop();
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Var(v) => self.var_decl(v),
            StmtKind::Const(c) => self.const_decl(c),
            StmtKind::Block(b) => self.block(b),
            StmtKind::If {
                branches,
                else_block,
            } => {
                for (i, (c, b)) in branches.iter().enumerate() {
                    self.w(if i == 0 { "if (" } else { " elseif (" });
                    self.expr(c);
                    self.w(") ");
                    self.block(b);
                }
                if let Some(e) = else_block {
                    self.w(" else ");
                    self.block(e);
                }
            }
            StmtKind::While { cond, body } => {
                self.w("while (");
                self.expr(cond);
                self.w(") ");
                self.block(body);
            }
            StmtKind::DoWhile { body, cond } => {
                self.w("do ");
                self.block(body);
                self.w(" while (");
                self.expr(cond);
                self.w(");");
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                self.w("for (");
                if let Some(i) = init {
                    self.header_stmt(i);
                }
                self.w("; ");
                if let Some(c) = cond {
                    self.expr(c);
                }
                self.w("; ");
                if let Some(st) = step {
                    self.header_stmt(st);
                }
                self.w(") ");
                self.block(body);
            }
            StmtKind::Foreach {
                iter,
                key,
                value,
                body,
            } => {
                self.w("foreach (");
                self.expr(iter);
                self.w(" as ");
                if let Some(k) = key {
                    self.w(&k.name);
                    self.w(" => ");
                }
                self.w(&value.name);
                self.w(") ");
                self.block(body);
            }
            StmtKind::Return(v) => {
                self.w("return");
                if let Some(v) = v {
                    self.w(" ");
                    self.expr(v);
                }
                self.semi();
            }
            StmtKind::Break(n) | StmtKind::Continue(n) => {
                self.w(if matches!(s.kind, StmtKind::Break(_)) {
                    "break"
                } else {
                    "continue"
                });
                if let Some(n) = n {
                    self.w(&format!(" {}", n));
                }
                self.semi();
            }
            StmtKind::Echo(vs) => {
                self.w("echo ");
                self.sep(vs, ", ", |p, e| p.expr(e));
                self.semi();
            }
            StmtKind::Discard(e) => {
                self.w("discard ");
                self.expr(e);
                self.semi();
            }
            StmtKind::Wait(vs) => {
                self.w("wait ");
                self.sep(vs, ", ", |p, e| p.expr(e));
                self.semi();
            }
            StmtKind::Close(n) => {
                self.w("close ");
                self.w(&n.name);
                self.semi();
            }
            StmtKind::Assign { place, op, value }
            | StmtKind::DiscardAssign { place, op, value } => {
                if matches!(s.kind, StmtKind::DiscardAssign { .. }) {
                    self.w("discard ");
                }
                self.expr(place);
                self.w(" ");
                self.w(op.as_str());
                self.w(" ");
                self.expr(value);
                self.semi();
            }
            StmtKind::Expr(e) => {
                self.expr(e);
                if !matches!(e.kind, ExprKind::Match { .. } | ExprKind::Check { .. })
                    || !Self::is_stmt_form(e)
                {
                    self.semi();
                }
            }
            StmtKind::Lock(h, b) => {
                self.lock_head(h);
                self.w(" ");
                self.block(b);
            }
            StmtKind::Select(arms) => {
                self.w("select {");
                let first = arms.first().map_or(s.span.hi, |a| a.span.lo);
                self.indent += 1;
                self.open_trail(s.span.lo, first);
                self.open_body();
                for a in arms {
                    self.gap(a.span.lo);
                    self.nl();
                    self.lead(a.span.lo);
                    match &a.kind {
                        SelectArmKind::Default => self.w("default"),
                        SelectArmKind::Timeout(e) => {
                            self.w("timeout ");
                            self.expr(e);
                        }
                        SelectArmKind::Op { guard, bind, op } => {
                            if let Some(g) = guard {
                                self.w("if (");
                                self.expr(g);
                                self.w(") ");
                            }
                            if let Some((t, n)) = bind {
                                match t {
                                    Some(t) => self.ty(t),
                                    None => self.w("auto"),
                                }
                                self.w(" ");
                                self.w(&n.name);
                                self.w(" = ");
                            }
                            self.expr(op);
                        }
                    }
                    self.w(": ");
                    self.stmt(&a.body);
                    self.trail(a.span.hi, s.span.hi);
                }
                self.close_comments(s.span.hi, true);
                self.indent -= 1;
                self.nl();
                self.w("}");
            }
            StmtKind::Elided => self.w("…"),
        }
    }

    fn is_stmt_form(e: &Expr) -> bool {
        let arms = match &e.kind {
            ExprKind::Match { arms, .. } | ExprKind::Check { arms, .. } => arms,
            _ => return false,
        };
        arms.first()
            .map(|a| matches!(a.body, ArmBody::Stmt(_)))
            .unwrap_or(true)
    }

    fn lock_head(&mut self, h: &LockHead) {
        self.w("lock ");
        if h.attempt {
            if let Some(t) = &h.timeout {
                self.w("wait ");
                self.expr(t);
                self.w(" ");
            } else {
                self.w("nowait ");
            }
        }
        if h.read {
            self.w("read ");
        }
        if h.parenthesized {
            self.w("(");
            self.sep(&h.targets, ", ", |p, e| p.expr(e));
            self.w(")");
        } else {
            self.expr(&h.targets[0]);
        }
    }

    // ------------------------------------------------------------ expressions

    fn field_inits(&mut self, fs: &[FieldInit]) {
        self.sep(fs, ", ", |p, f| {
            p.w(&f.name.name);
            p.w(": ");
            p.expr(&f.value);
        });
    }

    fn args(&mut self, args: &[Arg]) {
        self.list(
            "(",
            ")",
            args,
            |a| (a.span.lo, a.span.hi),
            |p, a| {
                if let Some(n) = &a.name {
                    p.w(&n.name);
                    p.w(": ");
                }
                if a.moved {
                    p.w("move ");
                }
                if a.spread {
                    p.w("...");
                }
                p.expr(&a.value);
            },
        );
    }

    fn captures(&mut self, cs: &[Capture]) {
        self.w(" using (");
        self.sep(cs, ", ", |p, c| {
            if c.moved {
                p.w("move ");
            }
            p.w(&c.name.name);
        });
        self.w(")");
    }

    /// A `txt` block whose closing `:>` stands on its own line is written
    /// with its lines and the `:>` one level in from the code around it.
    /// The block's value stays the same, since that indentation is removed
    /// again (section 14.6). Gives false for any other block, which is
    /// written as it is.
    fn txt_block(&mut self, d: &DslToken) -> bool {
        if d.name != "txt" || !d.modes.is_empty() {
            return false;
        }
        let Some(nl) = d.text.rfind('\n') else {
            return false;
        };
        if !d.text[nl + 1..].chars().all(|c| c == ' ' || c == '\t') {
            return false;
        }
        let Ok(value) = d.txt_value() else {
            return false;
        };
        let pad = "    ".repeat(self.indent + 1);
        self.w(&d.head());
        let close = match d.form {
            DslForm::Plain => ":>",
            DslForm::Bracket => {
                self.w(" [");
                "]:>"
            }
            DslForm::Brace => {
                self.w(" {{");
                "}}:>"
            }
        };
        for line in value.split('\n') {
            self.out.push('\n');
            if !line.trim_end_matches('\r').is_empty() {
                self.out.push_str(&pad);
            }
            self.out.push_str(line);
        }
        self.out.push('\n');
        self.out.push_str(&pad);
        self.w(close);
        true
    }

    fn dsl(&mut self, d: &DslToken) {
        if self.txt_block(d) {
            return;
        }
        self.w(&d.head());
        for m in &d.modes {
            self.w(":");
            self.w(m);
        }
        self.w(&d.sep);
        match d.form {
            DslForm::Plain => {
                self.w(&d.text);
                self.w(":>");
            }
            DslForm::Bracket => {
                self.w("[");
                self.w(&d.text);
                self.w("]:>");
            }
            DslForm::Brace => {
                self.w("{{");
                self.w(&d.text);
                self.w("}}:>");
            }
        }
    }

    fn open(&mut self) {
        if self.opts.explicit_parens {
            self.w("(");
        }
    }

    fn close(&mut self) {
        if self.opts.explicit_parens {
            self.w(")");
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let Some(f) = &self.f {
            // Literals keep their spelling: `0xFF` stays `0xFF`.
            if matches!(
                e.kind,
                ExprKind::Int { .. }
                    | ExprKind::Float { .. }
                    | ExprKind::Duration { .. }
                    | ExprKind::Str(_)
                    | ExprKind::RawStr(_)
                    | ExprKind::Bytes(_)
            ) {
                let t = f.src[e.span.lo as usize..e.span.hi as usize].to_string();
                self.w(&t);
                return;
            }
        }
        match &e.kind {
            ExprKind::Int { value, suffix } => {
                self.w(&value.to_string());
                if let Some(s) = suffix {
                    self.w(s.as_str());
                }
            }
            ExprKind::Float { text, suffix } => {
                self.w(text);
                match suffix {
                    Some(FloatSuffix::F32) => self.w("f32"),
                    Some(FloatSuffix::F64) => self.w("f64"),
                    None => {}
                }
            }
            ExprKind::Duration { value, unit } => {
                self.w(&value.to_string());
                self.w(unit.as_str());
            }
            ExprKind::Bool(b) => self.w(if *b { "true" } else { "false" }),
            ExprKind::Null => self.w("null"),
            ExprKind::Undefined => self.w("undefined"),
            ExprKind::Str(parts) => {
                self.w("\"");
                for p in parts {
                    match p {
                        StrPart::Text(t) => {
                            let q = quote(t);
                            self.w(&q[1..q.len() - 1]);
                        }
                        StrPart::Interp(path) => {
                            self.w("{");
                            let names: Vec<&str> = path.iter().map(|(n, _)| n.as_str()).collect();
                            self.w(&names.join("."));
                            self.w("}");
                        }
                    }
                }
                self.w("\"");
            }
            ExprKind::RawStr(s) => {
                self.w("'");
                self.w(&s.replace('\\', "\\\\").replace('\'', "\\'"));
                self.w("'");
            }
            ExprKind::Bytes(b) => {
                self.w("b\"");
                for &x in b {
                    if x.is_ascii_graphic() && x != b'"' && x != b'\\' && x != b'{' || x == b' ' {
                        self.out.push(x as char);
                    } else {
                        self.w(&format!("\\x{:02X}", x));
                    }
                }
                self.w("\"");
            }
            ExprKind::Ident(n) => self.w(n),
            ExprKind::This => self.w("this"),
            ExprKind::Parent => self.w("parent"),
            ExprKind::Array(items) => {
                self.list(
                    "[",
                    "]",
                    items,
                    |x| (x.span.lo, x.span.hi),
                    |p, x| p.expr(x),
                );
            }
            ExprKind::Map(pairs) => {
                let span = |(k, v): &(Expr, Expr)| (k.span.lo, v.span.hi);
                self.list("[", "]", pairs, span, |p, (k, v)| {
                    p.expr(k);
                    p.w(" => ");
                    p.expr(v);
                });
            }
            ExprKind::Unary { op, expr } => {
                self.open();
                match op {
                    UnaryOp::PostInc => {
                        self.expr(expr);
                        self.w("++");
                    }
                    UnaryOp::PostDec => {
                        self.expr(expr);
                        self.w("--");
                    }
                    _ => {
                        self.w(match op {
                            UnaryOp::Not => "!",
                            UnaryOp::BitNot => "~",
                            UnaryOp::Neg => "-",
                            UnaryOp::Plus => "+",
                            UnaryOp::PreInc => "++",
                            UnaryOp::PreDec => "--",
                            _ => unreachable!(),
                        });
                        // Keep `- -x` from printing as `--x`.
                        if matches!(
                            &expr.kind,
                            ExprKind::Unary {
                                op: UnaryOp::Neg
                                    | UnaryOp::Plus
                                    | UnaryOp::PreInc
                                    | UnaryOp::PreDec,
                                ..
                            }
                        ) && !self.opts.explicit_parens
                        {
                            self.w(" ");
                        }
                        self.expr(expr);
                    }
                }
                self.close();
            }
            ExprKind::Binary { op, lhs, rhs } => {
                self.open();
                self.expr(lhs);
                self.w(" ");
                self.w(op.as_str());
                self.w(" ");
                self.expr(rhs);
                self.close();
            }
            ExprKind::Is { expr, ty } => {
                self.open();
                self.expr(expr);
                self.w(" is ");
                self.ty(ty);
                self.close();
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.open();
                self.expr(cond);
                self.w(" ? ");
                self.expr(then);
                self.w(" : ");
                self.expr(otherwise);
                self.close();
            }
            ExprKind::Member { object, name } => {
                if matches!(object.kind, ExprKind::ChainHole) {
                    if let Some(o) = self.chain.pop() {
                        self.expr(&o);
                        self.chain.push(o);
                    }
                    self.w("?.");
                } else {
                    self.expr(object);
                    self.w(".");
                }
                self.w(&name.name);
            }
            ExprKind::OptChain { object, rest } => {
                self.chain.push((**object).clone());
                self.expr(rest);
                self.chain.pop();
            }
            ExprKind::ChainHole => {}
            ExprKind::Slice { object, start, end } => {
                self.expr(object);
                self.w("[");
                if let Some(b) = start {
                    if b.from_end {
                        self.w("^");
                    }
                    self.expr(&b.expr);
                }
                self.w("..");
                if let Some(b) = end {
                    if b.from_end {
                        self.w("^");
                    }
                    self.expr(&b.expr);
                }
                self.w("]");
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                self.expr(callee);
                if !type_args.is_empty() {
                    self.w("<");
                    self.sep(type_args, ", ", |p, t| p.ty(t));
                    self.w(">");
                }
                self.args(args);
            }
            ExprKind::Generic { base, type_args } => {
                self.expr(base);
                self.w("<");
                self.sep(type_args, ", ", |p, t| p.ty(t));
                self.w(">");
            }
            ExprKind::Index { object, index } => {
                self.expr(object);
                self.w("[");
                self.expr(index);
                self.w("]");
            }
            ExprKind::With { object, fields } => {
                self.open();
                self.expr(object);
                self.w(" with { ");
                self.field_inits(fields);
                self.w(" }");
                self.close();
            }
            ExprKind::New {
                class,
                type_args,
                args,
            } => {
                self.open();
                self.w("new ");
                self.expr(class);
                if !type_args.is_empty() {
                    self.w("<");
                    self.sep(type_args, ", ", |p, t| p.ty(t));
                    self.w(">");
                }
                self.args(args);
                self.close();
            }
            ExprKind::Try(x, tail) => {
                self.open();
                self.w("try ");
                self.expr(x);
                match tail.as_deref() {
                    Some(TryTail::Wrap(t)) => {
                        self.w(" wrap ");
                        self.expr(t);
                    }
                    Some(TryTail::As(r)) => {
                        self.w(" as ");
                        self.expr(r);
                    }
                    None => {}
                }
                self.close();
            }
            ExprKind::Move(x) => {
                self.open();
                self.w("move ");
                self.expr(x);
                self.close();
            }
            ExprKind::Wait(x) => {
                self.open();
                self.w("wait ");
                self.expr(x);
                self.close();
            }
            ExprKind::Spawn(x) => {
                self.open();
                self.w("spawn ");
                self.expr(x);
                self.close();
            }
            ExprKind::SpawnBlock { body, captures } => {
                self.w("spawn ");
                self.block(body);
                if !captures.is_empty() {
                    self.captures(captures);
                }
            }
            ExprKind::Closure(c) => {
                self.w("fn");
                self.params(&c.params);
                if let Some(r) = &c.ret {
                    self.w(": ");
                    self.ty(r);
                }
                match &c.body {
                    ClosureBody::Expr(x) => {
                        self.w(" => ");
                        self.expr(x);
                    }
                    ClosureBody::Block(b) => {
                        self.w(" ");
                        self.block(b);
                        if !c.captures.is_empty() {
                            self.captures(&c.captures);
                        }
                    }
                }
            }
            ExprKind::Match { subject, arms } => {
                if matches!(subject.kind, ExprKind::Bool(true)) {
                    self.w("if");
                } else {
                    self.w("if (");
                    self.expr(subject);
                    self.w(" ==)");
                }
                self.arms(arms, subject.span.hi, e.span.hi);
            }
            ExprKind::Check {
                binding,
                subject,
                arms,
            } => {
                self.w("if (");
                if let Some(b) = binding {
                    self.w(&b.name);
                    self.w(" = ");
                }
                self.expr(subject);
                self.w(" is)");
                self.arms(arms, subject.span.hi, e.span.hi);
            }
            ExprKind::Lock(h, b) => {
                self.lock_head(h);
                self.w(" ");
                self.block(b);
            }
            ExprKind::Dsl(d) => self.dsl(d),
            ExprKind::Paren(x) => {
                self.w("(");
                self.expr(x);
                self.w(")");
            }
            ExprKind::Elided => self.w("…"),
            ExprKind::Error => self.w("<error>"),
        }
    }

    fn arms(&mut self, arms: &[Arm], from: u32, hi: u32) {
        self.w(" {");
        let first = arms.first().map_or(hi, |a| a.span.lo);
        self.indent += 1;
        self.open_trail(from, first);
        self.open_body();
        for a in arms {
            self.gap(a.span.lo);
            self.nl();
            self.lead(a.span.lo);
            match &a.labels {
                ArmLabels::Default => self.w("default"),
                ArmLabels::Types(ts) => self.sep(ts, ", ", |p, t| p.ty(t)),
                ArmLabels::Values(vs) => self.sep(vs, ", ", |p, v| p.expr(v)),
            }
            self.w(": ");
            match &a.body {
                ArmBody::Expr(x) => {
                    self.expr(x);
                    self.semi();
                }
                ArmBody::Stmt(s) => self.stmt(s),
            }
            self.trail(a.span.hi, hi);
        }
        self.close_comments(hi, true);
        self.indent -= 1;
        self.nl();
        self.w("}");
        if arms.iter().any(|a| matches!(a.body, ArmBody::Expr(_))) {
            self.branch_end = self.out.len();
        }
    }
}

/// A constant or module variable, which may sit on the line after another
/// one with no blank line between.
fn one_line(item: &Item) -> bool {
    matches!(item.kind, ItemKind::Const(_) | ItemKind::Static(_))
        && item.annotations.is_empty()
        && item.doc.is_none()
}
