//! `@embed(path)` (section 13.1): a constant made of one file of the
//! project, read when the program is built. A `bytes` constant takes the
//! file as it is, a `string` one takes it as UTF-8 text, and any other type
//! reads a `.json` file by the typed rules of `json.decode` (section 19.6).

use super::json::plain_text;
use super::Checker;
use crate::hir::{self, ConstValue, ExprKind};
use crate::types::{Ty, TyId, Types};
use ppl_syntax::ast;
use ppl_syntax::span::Span;
use std::path::{Component, Path, PathBuf};

/// The most bytes a file may have without `max:` (section 13.1).
pub const EMBED_LIMIT: i128 = 64 * 1024 * 1024;

/// A JSON value and the line it starts on.
pub(crate) struct Json {
    pub v: J,
    pub line: usize,
}

pub(crate) enum J {
    Null,
    Bool(bool),
    /// The number as it is written.
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    /// Keys in the order the file gives them.
    Obj(Vec<(String, Json)>),
}

/// Reads JSON text; an error says what is wrong and where.
struct Reader<'s> {
    s: &'s [u8],
    i: usize,
    line: usize,
    line_start: usize,
}

impl<'s> Reader<'s> {
    fn err(&self, what: &str) -> String {
        format!(
            "{} at line {}, column {}",
            what,
            self.line,
            self.i - self.line_start + 1
        )
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn ws(&mut self) {
        while let Some(c) = self.peek() {
            match c {
                b' ' | b'\t' | b'\r' => self.i += 1,
                b'\n' => {
                    self.i += 1;
                    self.line += 1;
                    self.line_start = self.i;
                }
                _ => break,
            }
        }
    }

    fn unexpected(&self) -> String {
        match self.peek() {
            None => self.err("the file ends before the value does"),
            Some(c) if c.is_ascii_graphic() => {
                self.err(&format!("`{}` is not expected", c as char))
            }
            Some(_) => self.err("a character is not expected"),
        }
    }

    fn word(&mut self, w: &str, v: J, line: usize) -> Result<Json, String> {
        if self.s[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(Json { v, line })
        } else {
            Err(self.unexpected())
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        self.ws();
        if depth > 512 {
            return Err(self.err("the value is nested more than 512 levels deep"));
        }
        let line = self.line;
        match self.peek() {
            Some(b'{') => {
                self.i += 1;
                let mut out = vec![];
                self.ws();
                if self.peek() == Some(b'}') {
                    self.i += 1;
                    return Ok(Json { v: J::Obj(out), line });
                }
                loop {
                    self.ws();
                    if self.peek() != Some(b'"') {
                        return Err(self.unexpected());
                    }
                    let key = self.string()?;
                    self.ws();
                    if self.peek() != Some(b':') {
                        return Err(self.unexpected());
                    }
                    self.i += 1;
                    let v = self.value(depth + 1)?;
                    out.push((key, v));
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json { v: J::Obj(out), line });
                        }
                        _ => return Err(self.unexpected()),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut out = vec![];
                self.ws();
                if self.peek() == Some(b']') {
                    self.i += 1;
                    return Ok(Json { v: J::Arr(out), line });
                }
                loop {
                    out.push(self.value(depth + 1)?);
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json { v: J::Arr(out), line });
                        }
                        _ => return Err(self.unexpected()),
                    }
                }
            }
            Some(b'"') => {
                let s = self.string()?;
                Ok(Json { v: J::Str(s), line })
            }
            Some(b't') => self.word("true", J::Bool(true), line),
            Some(b'f') => self.word("false", J::Bool(false), line),
            Some(b'n') => self.word("null", J::Null, line),
            Some(c) if c == b'-' || c.is_ascii_digit() => {
                let start = self.i;
                if self.peek() == Some(b'-') {
                    self.i += 1;
                }
                let digits = |r: &mut Reader| {
                    let at = r.i;
                    while r.peek().is_some_and(|c| c.is_ascii_digit()) {
                        r.i += 1;
                    }
                    r.i - at
                };
                let lead = self.peek();
                let n = digits(self);
                let mut ok = n > 0 && !(lead == Some(b'0') && n > 1);
                if ok && self.peek() == Some(b'.') {
                    self.i += 1;
                    ok = digits(self) > 0;
                }
                if ok && matches!(self.peek(), Some(b'e' | b'E')) {
                    self.i += 1;
                    if matches!(self.peek(), Some(b'+' | b'-')) {
                        self.i += 1;
                    }
                    ok = digits(self) > 0;
                }
                if !ok {
                    return Err(self.err("a number is not written as JSON writes numbers"));
                }
                let text = String::from_utf8_lossy(&self.s[start..self.i]).into_owned();
                Ok(Json { v: J::Num(text), line })
            }
            _ => Err(self.unexpected()),
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..4 {
            let d = match self.peek() {
                Some(c) if c.is_ascii_hexdigit() => (c as char).to_digit(16).unwrap(),
                _ => return Err(self.err("`\\u` takes four hex digits")),
            };
            v = v * 16 + d;
            self.i += 1;
        }
        Ok(v)
    }

    /// A string, at its opening quote.
    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out: Vec<u8> = vec![];
        loop {
            let Some(c) = self.peek() else {
                return Err(self.err("the file ends inside a string"));
            };
            match c {
                b'"' => {
                    self.i += 1;
                    // The file was checked to be UTF-8, and escapes add
                    // whole characters.
                    return Ok(String::from_utf8(out).unwrap_or_default());
                }
                b'\\' => {
                    self.i += 1;
                    let e = self.peek();
                    self.i += 1;
                    let ch = match e {
                        Some(b'"') => '"',
                        Some(b'\\') => '\\',
                        Some(b'/') => '/',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'u') => {
                            let mut v = self.hex4()?;
                            if (0xd800..0xdc00).contains(&v) {
                                if self.s[self.i..].starts_with(b"\\u") {
                                    self.i += 2;
                                    let lo = self.hex4()?;
                                    if !(0xdc00..0xe000).contains(&lo) {
                                        return Err(self.err("a `\\u` escape is half of a character"));
                                    }
                                    v = 0x10000 + ((v - 0xd800) << 10) + (lo - 0xdc00);
                                } else {
                                    return Err(self.err("a `\\u` escape is half of a character"));
                                }
                            } else if (0xdc00..0xe000).contains(&v) {
                                return Err(self.err("a `\\u` escape is half of a character"));
                            }
                            char::from_u32(v).unwrap_or('\u{fffd}')
                        }
                        _ => {
                            self.i -= 1;
                            return Err(self.err("a `\\` starts no escape that JSON has"));
                        }
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                c if c < 0x20 => {
                    return Err(self.err("a string holds a control character; JSON writes it as an escape"));
                }
                _ => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }
}

/// Reads a whole JSON document.
pub(crate) fn read_json(text: &[u8]) -> Result<Json, String> {
    let mut r = Reader {
        s: text,
        i: 0,
        line: 1,
        line_start: 0,
    };
    let v = r.value(0)?;
    r.ws();
    if r.i < text.len() {
        return Err(r.err("there is more text after the value"));
    }
    Ok(v)
}

/// The bytes of base64 text in either alphabet, padded or not, as
/// `json.decode` reads `bytes` (section 19.6); `None` when it is not base64.
pub(crate) fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut t = text.as_bytes();
    let padded = t.ends_with(b"=");
    if padded {
        if t.len() % 4 != 0 {
            return None;
        }
        t = t.strip_suffix(b"==").or(t.strip_suffix(b"=")).unwrap_or(t);
    }
    if t.len() % 4 == 1 {
        return None;
    }
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        })
    };
    let mut out = vec![];
    for chunk in t.chunks(4) {
        let mut n = 0u32;
        for (k, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * k);
        }
        let keep = chunk.len() - 1;
        // Bits a canonical text leaves at zero.
        let spare = match keep {
            1 => n & 0xffff,
            2 => n & 0xff,
            _ => 0,
        };
        if spare != 0 {
            return None;
        }
        for k in 0..keep {
            out.push((n >> (16 - 8 * k)) as u8);
        }
    }
    Some(out)
}

/// The words for what a JSON value is.
fn found(v: &J) -> &'static str {
    match v {
        J::Null => "null",
        J::Bool(_) => "a boolean",
        J::Num(_) => "a number",
        J::Str(_) => "a string",
        J::Arr(_) => "an array",
        J::Obj(_) => "an object",
    }
}

/// `p` with `.` and `..` worked out, never above its first part.
fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `embed_max` under `[build]` in the project's `project.ini`, if it has
/// one; the command line checks its form (section 15.5).
fn embed_max(root: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(root.join("project.ini")).ok()?;
    let mut section = "";
    let mut out = None;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix('[') {
            section = rest.strip_suffix(']').unwrap_or(rest).trim();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if section == "build" && k.trim() == "embed_max" {
                let v = v.split(" ;").next().unwrap_or("").trim();
                out = v.parse::<u64>().ok();
            }
        }
    }
    out
}

/// The project directory for a file in `folder`: the nearest folder at or
/// above it with a `project.ini`, otherwise `fallback` (section 13.1).
fn project_dir(folder: &Path, fallback: &Path) -> PathBuf {
    let mut at = Some(folder);
    while let Some(d) = at {
        if d.join("project.ini").is_file() {
            return d.to_path_buf();
        }
        at = d.parent();
    }
    fallback.to_path_buf()
}

/// Reads the project's file that path `p` names for `source`, the file
/// that names it, by the rules of `@embed` (section 13.1), which `src` on
/// a DSL block follows too (section 14.1). `what` names the reader in the
/// errors, and `max_hint` says that `max:` can raise the limit. Gives the
/// bytes and the project directory, or what is wrong.
pub fn read_in_project(
    source: &Path,
    p: &str,
    limit: i128,
    what: &str,
    max_hint: bool,
    fallback: &Path,
) -> Result<(Vec<u8>, PathBuf), String> {
    let folder = absolute(source.parent().unwrap_or(Path::new("")));
    let root = project_dir(&folder, fallback);
    let folder_msg = format!("`{}` names a folder; {} takes one file, and a folder of static files belongs to the web server (section 13.1)", p, what);
    if p.is_empty() || p.ends_with('/') {
        return Err(folder_msg);
    }
    let full = match p.strip_prefix('/') {
        Some(rest) => absolute(&root.join(rest)),
        None => absolute(&folder.join(p)),
    };
    let inside = full.strip_prefix(&root).ok().filter(|r| {
        !r.as_os_str().is_empty() && !r.components().any(|c| c == Component::ParentDir)
    });
    let Some(rel) = inside.map(Path::to_path_buf) else {
        return Err(format!("`{}` is outside the project directory; {} takes only the project's own files (section 13.1)", p, what));
    };
    let missing = format!("{} finds no file `{}` (section 13.1)", what, p);
    let mut at = root.clone();
    for c in rel.components() {
        at.push(c.as_os_str());
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(format!("`{}` goes through a link, which may lead outside the project; {} takes the project's own files (section 13.1)", p, what));
            }
            Ok(_) => {}
            Err(_) => return Err(missing),
        }
    }
    let meta = std::fs::metadata(&full).map_err(|_| missing.clone())?;
    if meta.is_dir() {
        return Err(folder_msg);
    }
    if meta.len() as i128 > limit {
        let hint = if max_hint { "; `max:` raises the limit" } else { "" };
        return Err(format!("`{}` has {} bytes, more than the {} that {} takes{} (section 13.1)", p, meta.len(), limit, what, hint));
    }
    match std::fs::read(&full) {
        Ok(b) => Ok((b, root)),
        Err(_) => Err(format!("{} cannot read `{}` (section 13.1)", what, p)),
    }
}

/// Where the first byte that is not valid UTF-8 is, if one is not.
pub fn bad_utf8(b: &[u8]) -> Option<usize> {
    std::str::from_utf8(b).err().map(|e| e.valid_up_to())
}

pub(crate) fn absolute(p: &Path) -> PathBuf {
    if p.is_absolute() {
        tidy(p)
    } else {
        tidy(&std::env::current_dir().unwrap_or_default().join(p))
    }
}

impl<'a> Checker<'a> {
    /// Only `@embed` takes a value before its named arguments.
    pub(crate) fn positional_arg(&mut self, a: &ast::Annotation, n: &str) {
        if let (Some(v), false) = (&a.value, n == "embed") {
            self.error(v.span, format!("`@{}` takes named arguments, as `name: value`; only `@embed` takes a path first (section 13.1)", n));
        }
    }

    /// The value of a `const` marked `@embed(path)`, of type `ty`.
    pub(crate) fn embed_const(&mut self, a: &ast::Annotation, ty: TyId) -> hir::Expr {
        let span = a.span;
        let bad = hir::Expr {
            kind: ExprKind::Bool(false),
            ty: Types::UNKNOWN,
            span,
        };
        if ty == Types::UNKNOWN {
            return bad;
        }
        let Some(pe) = &a.value else {
            self.error(span, "`@embed` takes the path of the file first: `@embed(\"/assets/app.ico\")` (section 13.1)");
            return bad;
        };
        let Some(p) = plain_text(pe) else {
            self.error(pe.span, "the path of `@embed` is a plain string literal, with no interpolation (section 13.1)");
            return bad;
        };
        let mut limit = EMBED_LIMIT;
        for f in a.args.iter().flatten() {
            if f.name.name != "max" {
                self.error(f.name.span, "`@embed` takes only `max:` after the path (section 13.1)");
                continue;
            }
            let e = self.const_expr(&f.value, Types::INT);
            match self.fold(&e) {
                Some(ConstValue::Int(n)) if n > 0 => limit = n,
                _ if e.ty == Types::UNKNOWN => {}
                _ => self.error(f.value.span, "`max:` is a constant `int` of bytes, more than 0 (section 13.1)"),
            }
        }
        let bytes = match self.embed_read(&p, limit, span) {
            Some(b) => b,
            None => return bad,
        };
        let kind = match self.types.get(ty).clone() {
            Ty::Bytes => ExprKind::Bytes(bytes),
            Ty::String => match String::from_utf8(bytes) {
                Ok(s) => ExprKind::Str(s),
                Err(e) => {
                    self.error(span, format!("`{}` is not UTF-8 text: the byte at offset {} is not valid (section 13.1)", p, e.utf8_error().valid_up_to()));
                    return bad;
                }
            },
            _ => {
                if !p.ends_with(".json") {
                    self.error(span, format!("`@embed` reads a `{}` only from a `.json` file, so no format is guessed; `{}` is not one (section 13.1)", self.types.show(ty), p));
                    return bad;
                }
                if let Err(e) = std::str::from_utf8(&bytes) {
                    self.error(span, format!("`{}` is not UTF-8 text: the byte at offset {} is not valid (section 13.1)", p, e.valid_up_to()));
                    return bad;
                }
                let doc = match read_json(&bytes) {
                    Ok(d) => d,
                    Err(e) => {
                        self.error(span, format!("`{}` is not JSON: {} (section 13.1)", p, e));
                        return bad;
                    }
                };
                return match self.json_const(&doc, ty, "$", span) {
                    Ok(x) => x,
                    Err(e) => {
                        self.error(span, format!("`{}`, {} (section 13.1)", p, e));
                        bad
                    }
                };
            }
        };
        hir::Expr { kind, ty, span }
    }

    /// The bytes of the file `p` names, from the file that holds the
    /// declaration at `span`; `None` after an error.
    fn embed_read(&mut self, p: &str, limit: i128, span: Span) -> Option<Vec<u8>> {
        let src = PathBuf::from(&self.map.get(span.file).name);
        let start = PathBuf::from(&self.map.get(ppl_syntax::span::FileId(0)).name);
        let fallback = absolute(start.parent().unwrap_or(Path::new("")));
        match read_in_project(&src, p, limit, "`@embed`", true, &fallback) {
            Ok((b, root)) => {
                self.embedded.push((p.to_string(), b.len() as u64));
                let total: u64 = self.embedded.iter().map(|e| e.1).sum();
                match embed_max(&root) {
                    Some(m) if total > m && total - (b.len() as u64) <= m => {
                        self.error(span, format!("the files that `@embed` reads come to {} bytes with `{}`, more than `embed_max = {}` in project.ini allows (section 15.5)", total, p, m));
                    }
                    _ => {}
                }
                Some(b)
            }
            Err(e) => {
                self.error(span, e);
                None
            }
        }
    }

    /// The text of the file that a `txt` block with `src` names (section
    /// 14.1); `None` after an error.
    pub(crate) fn txt_src(&mut self, d: &ppl_syntax::token::DslToken, span: Span) -> Option<String> {
        let p = d.text.trim();
        if p.is_empty() || p.chars().any(char::is_whitespace) {
            self.error(span, "a block with `src` holds only the path of a file, with no other text (section 14.1)");
            return None;
        }
        let src = PathBuf::from(&self.map.get(span.file).name);
        let start = PathBuf::from(&self.map.get(ppl_syntax::span::FileId(0)).name);
        let fallback = absolute(start.parent().unwrap_or(Path::new("")));
        match read_in_project(&src, p, EMBED_LIMIT, "`src`", false, &fallback) {
            Ok((b, _)) => match String::from_utf8(b) {
                Ok(s) => Some(s),
                Err(e) => {
                    self.error(span, format!("`{}` is not UTF-8 text: the byte at offset {} is not valid (section 14.1)", p, e.utf8_error().valid_up_to()));
                    None
                }
            },
            Err(e) => {
                self.error(span, e);
                None
            }
        }
    }

    fn lit(&self, kind: ExprKind, ty: TyId, span: Span) -> hir::Expr {
        hir::Expr { kind, ty, span }
    }

    /// A JSON value as a constant of type `ty`; `at` is where it is in the
    /// document, such as `$.tags[2]`.
    fn json_const(&mut self, v: &Json, ty: TyId, at: &str, span: Span) -> Result<hir::Expr, String> {
        let shown = self.types.show(ty);
        let mismatch = |want: &str| -> String {
            format!("line {}: `{}` holds {}, but `{}` takes {}", v.line, at, found(&v.v), shown, want)
        };
        let x = match self.types.get(ty).clone() {
            Ty::Bool => match v.v {
                J::Bool(b) => self.lit(ExprKind::Bool(b), ty, span),
                _ => return Err(mismatch("true or false")),
            },
            Ty::Int(it) => match &v.v {
                J::Num(t) => {
                    // JSON numbers are read as 64-bit `int`s, as
                    // `json.decode` reads them (section 19.6).
                    let n = t
                        .parse::<i64>()
                        .ok()
                        .map(i128::from)
                        .filter(|n| *n >= it.min() && *n <= it.max());
                    match n {
                        Some(n) => self.lit(ExprKind::Int(n), ty, span),
                        None => return Err(format!("line {}: `{}` holds {}, which is not an `{}`", v.line, at, t, shown)),
                    }
                }
                _ => return Err(mismatch("a whole number")),
            },
            Ty::Float(_) => match &v.v {
                J::Num(t) => match t.parse::<f64>() {
                    Ok(f) if f.is_finite() => self.lit(ExprKind::Float(f), ty, span),
                    _ => return Err(format!("line {}: `{}` holds {}, which is not a `{}`", v.line, at, t, shown)),
                },
                _ => return Err(mismatch("a number")),
            },
            Ty::String => match &v.v {
                J::Str(s) => self.lit(ExprKind::Str(s.clone()), ty, span),
                _ => return Err(mismatch("a string")),
            },
            Ty::Bytes => match &v.v {
                J::Str(s) => match unbase64(s) {
                    Some(b) => self.lit(ExprKind::Bytes(b), ty, span),
                    None => return Err(mismatch("base64 text")),
                },
                _ => return Err(mismatch("base64 text")),
            },
            Ty::Array(e) | Ty::Set(e) => {
                let J::Arr(items) = &v.v else {
                    return Err(mismatch("an array"));
                };
                let mut xs = vec![];
                for (i, it) in items.iter().enumerate() {
                    let x = self.json_const(it, e, &format!("{}[{}]", at, i), span)?;
                    xs.push(self.coerce(x, e));
                }
                if matches!(self.types.get(ty), Ty::Set(_)) {
                    self.lit(ExprKind::Set(xs), ty, span)
                } else {
                    self.lit(ExprKind::Array(xs), ty, span)
                }
            }
            Ty::Map(k, val) if k == Types::STRING => {
                let J::Obj(items) = &v.v else {
                    return Err(mismatch("an object"));
                };
                let mut xs = vec![];
                for (key, it) in items {
                    let x = self.json_const(it, val, &format!("{}.{}", at, key), span)?;
                    let x = self.coerce(x, val);
                    xs.push((self.lit(ExprKind::Str(key.clone()), Types::STRING, span), x));
                }
                self.lit(ExprKind::Map(xs), ty, span)
            }
            Ty::Record(r) if !self.is_error_record(r) => {
                let J::Obj(items) = &v.v else {
                    return Err(mismatch("an object"));
                };
                let ri = r.0 as usize;
                let (keys, strict) = self.embed_keys(ri);
                if strict {
                    for (key, it) in items {
                        if !keys.iter().any(|(k, _)| !k.skip && &k.json == key) {
                            return Err(format!("line {}: `{}` has `{}`, which `{}` does not have, and it is marked `@json.strict`", it.line, at, key, shown));
                        }
                    }
                }
                let mut xs = vec![];
                for (k, fi) in keys {
                    let f = &self.records[ri].fields[fi];
                    let (fty, fdefault) = (f.ty, f.default.clone());
                    let given = if k.skip {
                        None
                    } else {
                        items.iter().rev().find(|(n, _)| *n == k.json).map(|(_, it)| it)
                    };
                    let x = match given {
                        Some(it) => {
                            let x = self.json_const(it, fty, &format!("{}.{}", at, k.json), span)?;
                            self.coerce(x, fty)
                        }
                        None => match (fdefault, self.absent_value(fty, span)) {
                            (Some(d), _) => d,
                            (None, Some(x)) => self.coerce(x, fty),
                            (None, None) => {
                                return Err(format!("line {}: `{}` has no `{}`, which `{}` needs", v.line, at, k.json, shown));
                            }
                        },
                    };
                    xs.push(x);
                }
                self.lit(ExprKind::Record(r, xs), ty, span)
            }
            Ty::Enum(e) => {
                let en = &self.enums[e.0 as usize];
                let case = match (&en.backing, &v.v) {
                    (Some(_), J::Num(t)) => {
                        let n = t.parse::<i64>().ok().map(|n| ConstValue::Int(n as i128));
                        en.cases.iter().position(|c| n.is_some() && c.value == n)
                    }
                    (Some(_), J::Str(s)) => en.cases.iter().position(|c| c.value == Some(ConstValue::Str(s.clone()))),
                    (None, J::Str(s)) => en.cases.iter().position(|c| &c.name == s),
                    (Some(b), _) => {
                        let want = if *b == Types::STRING { "a string" } else { "a whole number" };
                        return Err(mismatch(want));
                    }
                    (None, _) => return Err(mismatch("a case name")),
                };
                match case {
                    Some(c) => self.lit(ExprKind::EnumCase(e, c), ty, span),
                    None => {
                        let t = match &v.v {
                            J::Num(t) => t.clone(),
                            J::Str(s) => format!("\"{}\"", s),
                            _ => String::new(),
                        };
                        return Err(format!("line {}: `{}` holds {}, which is no case of `{}`", v.line, at, t, shown));
                    }
                }
            }
            Ty::Union(ms) => {
                let rest: Vec<TyId> = ms
                    .iter()
                    .copied()
                    .filter(|&m| m != Types::NULL && m != Types::UNDEFINED)
                    .collect();
                if matches!(v.v, J::Null) && ms.contains(&Types::NULL) {
                    self.lit(ExprKind::Null, Types::NULL, span)
                } else if rest.len() == 1 {
                    self.json_const(v, rest[0], at, span)?
                } else {
                    return Err(self.cannot_embed(ty));
                }
            }
            _ => return Err(self.cannot_embed(ty)),
        };
        Ok(x)
    }

    /// What a missing key gives a field of type `t` that has no default:
    /// `undefined` or `null` where the type takes it.
    fn absent_value(&self, t: TyId, span: Span) -> Option<hir::Expr> {
        let Ty::Union(ms) = self.types.get(t) else {
            return None;
        };
        if ms.contains(&Types::UNDEFINED) {
            Some(self.lit(ExprKind::Undefined, Types::UNDEFINED, span))
        } else if ms.contains(&Types::NULL) {
            Some(self.lit(ExprKind::Null, Types::NULL, span))
        } else {
            None
        }
    }

    fn cannot_embed(&self, t: TyId) -> String {
        format!("a `{}` has no constant form that JSON can give; `@embed` reads booleans, numbers, strings, `bytes`, enums, records, arrays, sets and maps with `string` keys", self.types.show(t))
    }

    fn is_error_record(&self, r: crate::types::RecordId) -> bool {
        self.records[r.0 as usize].is_error
    }
}
