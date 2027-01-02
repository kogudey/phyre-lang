//! The lexer (section 2 of the specification).

use crate::diag::Diagnostic;
use crate::span::{FileId, Span};
use crate::token::*;

#[derive(Clone, Copy, Default, Debug)]
pub struct LexOptions {
    /// Accept `…` as an elision token, for parsing specification examples.
    pub allow_ellipsis: bool,
}

pub struct Lexed {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
    /// Every `//`, `///` and `/* */` comment, in source order.
    pub comments: Vec<Span>,
}

pub fn lex(file: FileId, src: &str, opts: LexOptions) -> Lexed {
    // Some editors on Windows start a file with a byte order mark.
    let start = if src.starts_with('\u{feff}') { 3 } else { 0 };
    lex_part(file, src, start, opts)
}

/// Lexes `src` from byte `start` on.
pub(crate) fn lex_part(file: FileId, src: &str, start: usize, opts: LexOptions) -> Lexed {
    let mut lx = Lexer {
        file,
        src,
        bytes: src.as_bytes(),
        pos: start,
        opts,
        out: vec![],
        diags: vec![],
        doc: None,
        comments: vec![],
    };
    lx.run();
    Lexed {
        tokens: lx.out,
        diagnostics: lx.diags,
        comments: lx.comments,
    }
}

struct Lexer<'a> {
    file: FileId,
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    opts: LexOptions,
    out: Vec<Token>,
    diags: Vec<Diagnostic>,
    doc: Option<String>,
    comments: Vec<Span>,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> u8 {
        self.peek_at(0)
    }

    fn peek_at(&self, n: usize) -> u8 {
        *self.bytes.get(self.pos + n).unwrap_or(&0)
    }

    fn at_end(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn span(&self, lo: usize) -> Span {
        Span::new(self.file, lo, self.pos)
    }

    fn error(&mut self, lo: usize, hi: usize, msg: impl Into<String>) {
        self.diags
            .push(Diagnostic::error(Span::new(self.file, lo, hi), msg));
    }

    fn push(&mut self, kind: TokenKind, lo: usize) {
        let doc = self.doc.take();
        self.out.push(Token {
            kind,
            span: self.span(lo),
            doc,
        });
    }

    fn run(&mut self) {
        loop {
            self.skip_trivia();
            if self.at_end() {
                let lo = self.pos;
                self.push(TokenKind::Eof, lo);
                return;
            }
            self.token();
        }
    }

    /// Keeps the comment that ends here, for the formatter. A comment can
    /// be passed twice when the lexer looks again, so each is kept once.
    fn note_comment(&mut self, lo: usize) {
        if self.comments.last().is_none_or(|c| (c.lo as usize) < lo) {
            self.comments.push(Span::new(self.file, lo, self.pos));
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            let b = self.peek();
            if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                self.pos += 1;
            } else if b == b'/' && self.peek_at(1) == b'/' {
                let lo = self.pos;
                while !self.at_end() && self.peek() != b'\n' {
                    self.pos += 1;
                }
                self.note_comment(lo);
                let text = &self.src[lo..self.pos];
                if text.starts_with("///") && !text.starts_with("////") {
                    let line = text[3..].strip_prefix(' ').unwrap_or(&text[3..]).trim_end();
                    let doc = self.doc.get_or_insert_with(String::new);
                    if !doc.is_empty() {
                        doc.push('\n');
                    }
                    doc.push_str(line);
                }
            } else if b == b'/' && self.peek_at(1) == b'*' {
                let lo = self.pos;
                self.pos += 2;
                loop {
                    if self.at_end() {
                        self.error(lo, lo + 2, "unterminated block comment");
                        return;
                    }
                    if self.peek() == b'*' && self.peek_at(1) == b'/' {
                        self.pos += 2;
                        self.note_comment(lo);
                        break;
                    }
                    self.pos += 1;
                }
            } else {
                return;
            }
        }
    }

    fn token(&mut self) {
        let lo = self.pos;
        let b = self.peek();
        if b == b'b' && self.peek_at(1) == b'"' {
            self.pos += 2;
            let bytes = self.bytes_lit(lo);
            self.push(TokenKind::Bytes(bytes), lo);
        } else if is_ident_start(b) {
            while is_ident_continue(self.peek()) {
                self.pos += 1;
            }
            let text = &self.src[lo..self.pos];
            let kind = match Kw::from_str(text) {
                Some(k) => TokenKind::Keyword(k),
                None => TokenKind::Ident(text.to_string()),
            };
            self.push(kind, lo);
        } else if b.is_ascii_digit() {
            let kind = self.number();
            self.push(kind, lo);
        } else if b == b'"' {
            self.pos += 1;
            let parts = self.string(lo);
            self.push(TokenKind::Str(parts), lo);
        } else if b == b'\'' {
            self.pos += 1;
            let s = self.raw_string(lo);
            self.push(TokenKind::RawStr(s), lo);
        } else if b == b'<'
            && self.peek_at(1) == b':'
            && (self.peek_at(2).is_ascii_lowercase()
                || matches!(self.peek_at(2), b' ' | b'\t' | b'\n' | b'\r'))
        {
            let kind = self.dsl_block();
            self.push(kind, lo);
        } else if self.src[self.pos..].starts_with('…') {
            self.pos += '…'.len_utf8();
            if self.opts.allow_ellipsis {
                self.push(TokenKind::Elided, lo);
            } else {
                self.error(lo, self.pos, "unexpected character `…`");
            }
        } else {
            for &p in PUNCTS {
                if self.src[self.pos..].starts_with(p.as_str()) {
                    self.pos += p.as_str().len();
                    self.push(TokenKind::Punct(p), lo);
                    return;
                }
            }
            let ch = self.src[self.pos..].chars().next().unwrap();
            self.pos += ch.len_utf8();
            if ch.is_alphabetic() {
                self.error(lo, self.pos, format!("`{}` cannot be used in a name: names use ASCII letters, digits and `_` (section 2.2)", ch));
            } else if ch == '$' {
                self.error(lo, self.pos, "PPL names have no `$` sigil (section 2.2)");
            } else {
                self.error(lo, self.pos, format!("unexpected character `{}`", ch));
            }
        }
    }

    /// Reads digits of a radix, with `_` allowed between digits.
    fn digits(&mut self, radix: u32, out: &mut String) {
        let start = self.pos;
        loop {
            let b = self.peek();
            if b == b'_' {
                let prev_digit =
                    self.pos > start && (self.bytes[self.pos - 1] as char).is_digit(radix);
                let next_digit = (self.peek_at(1) as char).is_digit(radix);
                if !prev_digit || !next_digit {
                    self.error(
                        self.pos,
                        self.pos + 1,
                        "`_` may only stand between two digits",
                    );
                }
                self.pos += 1;
            } else if (b as char).is_digit(radix) {
                out.push(b as char);
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn number(&mut self) -> TokenKind {
        let lo = self.pos;
        let mut radix = 10;
        if self.peek() == b'0' {
            radix = match self.peek_at(1) {
                b'x' => 16,
                b'o' => 8,
                b'b' => 2,
                _ => 10,
            };
        }
        let mut digits = String::new();
        let mut is_float = false;
        if radix != 10 {
            self.pos += 2;
            self.digits(radix, &mut digits);
            if digits.is_empty() {
                self.error(lo, self.pos, "missing digits after the number prefix");
                digits.push('0');
            }
        } else {
            self.digits(10, &mut digits);
            if self.peek() == b'.' && self.peek_at(1).is_ascii_digit() {
                is_float = true;
                digits.push('.');
                self.pos += 1;
                self.digits(10, &mut digits);
            }
            if (self.peek() == b'e' || self.peek() == b'E')
                && (self.peek_at(1).is_ascii_digit()
                    || ((self.peek_at(1) == b'+' || self.peek_at(1) == b'-')
                        && self.peek_at(2).is_ascii_digit()))
            {
                is_float = true;
                digits.push('e');
                self.pos += 1;
                if self.peek() == b'+' || self.peek() == b'-' {
                    digits.push(self.peek() as char);
                    self.pos += 1;
                }
                self.digits(10, &mut digits);
            }
        }
        // Suffix.
        let sfx_lo = self.pos;
        while is_ident_continue(self.peek()) {
            self.pos += 1;
        }
        let suffix = &self.src[sfx_lo..self.pos];
        let int_value = |lx: &mut Lexer| -> u128 {
            match u128::from_str_radix(&digits, radix) {
                Ok(v) => v,
                Err(_) => {
                    lx.error(lo, lx.pos, "integer literal is too large");
                    0
                }
            }
        };
        let int_suffix = match suffix {
            "i8" => Some(IntSuffix::I8),
            "i16" => Some(IntSuffix::I16),
            "i32" => Some(IntSuffix::I32),
            "i64" => Some(IntSuffix::I64),
            "u8" => Some(IntSuffix::U8),
            "u16" => Some(IntSuffix::U16),
            "u32" => Some(IntSuffix::U32),
            "u64" => Some(IntSuffix::U64),
            _ => None,
        };
        let float_suffix = match suffix {
            "f32" => Some(FloatSuffix::F32),
            "f64" => Some(FloatSuffix::F64),
            _ => None,
        };
        let unit = match suffix {
            "ns" => Some(DurationUnit::Ns),
            "us" => Some(DurationUnit::Us),
            "ms" => Some(DurationUnit::Ms),
            "s" => Some(DurationUnit::S),
            "m" => Some(DurationUnit::M),
            "h" => Some(DurationUnit::H),
            _ => None,
        };
        if suffix.is_empty() {
            if is_float {
                TokenKind::Float {
                    text: digits,
                    suffix: None,
                }
            } else {
                TokenKind::Int {
                    value: int_value(self),
                    suffix: None,
                }
            }
        } else if let Some(s) = int_suffix {
            if is_float {
                self.error(
                    sfx_lo,
                    self.pos,
                    format!(
                        "a float literal cannot take the integer suffix `{}`",
                        suffix
                    ),
                );
            }
            TokenKind::Int {
                value: if is_float { 0 } else { int_value(self) },
                suffix: Some(s),
            }
        } else if let Some(s) = float_suffix {
            if radix != 10 {
                self.error(
                    sfx_lo,
                    self.pos,
                    format!("`{}` needs a decimal number", suffix),
                );
            }
            TokenKind::Float {
                text: digits,
                suffix: Some(s),
            }
        } else if let Some(u) = unit {
            if is_float || radix != 10 {
                self.error(
                    lo,
                    self.pos,
                    "a duration literal takes a whole decimal number, as in `1500ms`",
                );
                return TokenKind::Duration { value: 0, unit: u };
            }
            let v = int_value(self);
            TokenKind::Duration { value: v, unit: u }
        } else {
            self.error(
                sfx_lo,
                self.pos,
                format!("unknown number suffix `{}`", suffix),
            );
            if is_float {
                TokenKind::Float {
                    text: digits,
                    suffix: None,
                }
            } else {
                TokenKind::Int {
                    value: int_value(self),
                    suffix: None,
                }
            }
        }
    }

    /// An escape after `\` in a double-quoted string or bytes literal.
    /// Returns the character, or None after reporting an error.
    fn escape(&mut self, allow_hex_byte: bool) -> Option<Esc> {
        let lo = self.pos - 1;
        let b = self.peek();
        self.pos += 1;
        let c = match b {
            b'n' => '\n',
            b't' => '\t',
            b'r' => '\r',
            b'0' => '\0',
            b'\\' => '\\',
            b'"' => '"',
            b'{' => '{',
            b'x' if allow_hex_byte => {
                let h = &self.src.get(self.pos..self.pos + 2).unwrap_or("");
                match u8::from_str_radix(h, 16) {
                    Ok(v) if h.len() == 2 => {
                        self.pos += 2;
                        return Some(Esc::Byte(v));
                    }
                    _ => {
                        self.error(lo, self.pos, "`\\x` needs two hex digits, as in `\\x89`");
                        return None;
                    }
                }
            }
            b'u' => {
                if self.peek() != b'{' {
                    self.error(lo, self.pos, "write a Unicode escape as `\\u{1F600}`");
                    return None;
                }
                self.pos += 1;
                let start = self.pos;
                while self.peek().is_ascii_hexdigit() {
                    self.pos += 1;
                }
                let hex = &self.src[start..self.pos];
                if self.peek() != b'}' || hex.is_empty() || hex.len() > 6 {
                    self.error(lo, self.pos, "write a Unicode escape as `\\u{1F600}`");
                    return None;
                }
                self.pos += 1;
                match u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                    Some(c) => c,
                    None => {
                        self.error(
                            lo,
                            self.pos,
                            format!("`{}` is not a Unicode code point", hex),
                        );
                        return None;
                    }
                }
            }
            // The end of the file, which the caller reports; a NUL byte in
            // the text is an unknown escape like any other.
            0 if self.pos > self.bytes.len() => {
                return None;
            }
            _ => {
                let ch = self.src[self.pos - 1..].chars().next().unwrap();
                self.pos += ch.len_utf8() - 1;
                self.error(lo, self.pos, format!("unknown escape `\\{}`", ch));
                return None;
            }
        };
        Some(Esc::Char(c))
    }

    fn string(&mut self, lo: usize) -> Vec<StrPart> {
        let mut parts = vec![];
        let mut text = String::new();
        loop {
            if self.at_end() || self.peek() == b'\n' {
                self.error(lo, lo + 1, "unterminated string; a string ends on the line it starts (use `\\n`, or a `<:txt` block for text over several lines)");
                break;
            }
            let b = self.peek();
            if b == b'"' {
                self.pos += 1;
                break;
            } else if b == b'\\' {
                self.pos += 1;
                if let Some(Esc::Char(c)) = self.escape(false) {
                    text.push(c);
                }
            } else if b == b'{' {
                if let Some(path) = self.interp() {
                    if !text.is_empty() {
                        parts.push(StrPart::Text(std::mem::take(&mut text)));
                    }
                    parts.push(StrPart::Interp(path));
                }
            } else {
                let ch = self.src[self.pos..].chars().next().unwrap();
                self.pos += ch.len_utf8();
                text.push(ch);
            }
        }
        if !text.is_empty() || parts.is_empty() {
            parts.push(StrPart::Text(text));
        }
        parts
    }

    /// `{name.path}` inside a string (section 3.2).
    fn interp(&mut self) -> Option<Vec<(String, Span)>> {
        let lo = self.pos;
        self.pos += 1; // {
        let mut path = vec![];
        loop {
            let start = self.pos;
            if !is_ident_start(self.peek()) {
                break;
            }
            while is_ident_continue(self.peek()) {
                self.pos += 1;
            }
            path.push((self.src[start..self.pos].to_string(), self.span(start)));
            if self.peek() == b'.' {
                self.pos += 1;
                continue;
            }
            break;
        }
        if path.is_empty() || self.peek() != b'}' || self.bytes[self.pos - 1] == b'.' {
            // Report up to the closing brace, if there is one on this line.
            let mut end = self.pos;
            while end < self.bytes.len()
                && self.bytes[end] != b'}'
                && self.bytes[end] != b'"'
                && self.bytes[end] != b'\n'
            {
                end += 1;
            }
            let inner = &self.src[lo + 1..end];
            let msg = if inner.trim() != inner && !inner.trim().is_empty() {
                "no spaces are allowed inside `{…}` in a string".to_string()
            } else {
                "`{` in a string must start a name or dotted path closed by `}`, such as `{user.name}`; \
                 calls, operators and indexing are not allowed, and `\\{` writes a literal brace"
                    .to_string()
            };
            self.error(lo, (end + 1).min(self.bytes.len()), msg);
            self.pos = if end < self.bytes.len() && self.bytes[end] == b'}' {
                end + 1
            } else {
                end
            };
            return None;
        }
        self.pos += 1; // }
        Some(path)
    }

    fn raw_string(&mut self, lo: usize) -> String {
        let mut s = String::new();
        loop {
            if self.at_end() {
                self.error(lo, lo + 1, "unterminated string");
                break;
            }
            let b = self.peek();
            if b == b'\'' {
                self.pos += 1;
                break;
            }
            if b == b'\\' && (self.peek_at(1) == b'\'' || self.peek_at(1) == b'\\') {
                s.push(self.peek_at(1) as char);
                self.pos += 2;
                continue;
            }
            let ch = self.src[self.pos..].chars().next().unwrap();
            self.pos += ch.len_utf8();
            s.push(ch);
        }
        s
    }

    fn bytes_lit(&mut self, lo: usize) -> Vec<u8> {
        let mut out = vec![];
        loop {
            if self.at_end() || self.peek() == b'\n' {
                self.error(lo, lo + 2, "unterminated bytes literal");
                break;
            }
            let b = self.peek();
            if b == b'"' {
                self.pos += 1;
                break;
            } else if b == b'\\' {
                self.pos += 1;
                match self.escape(true) {
                    Some(Esc::Byte(v)) => out.push(v),
                    Some(Esc::Char(c)) => {
                        let mut buf = [0; 4];
                        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                    }
                    None => {}
                }
            } else {
                out.push(b);
                self.pos += 1;
            }
        }
        out
    }

    /// `<:name:mode text :>` and its other two forms (sections 2.6 and 14.1).
    /// A bare `<:` followed by whitespace is a `txt` block.
    fn dsl_block(&mut self) -> TokenKind {
        let lo = self.pos;
        self.pos += 2;
        let bare = !self.peek().is_ascii_lowercase();
        let word = |lx: &mut Lexer| -> String {
            let s = lx.pos;
            while lx.peek().is_ascii_lowercase() || lx.peek().is_ascii_digit() || lx.peek() == b'_'
            {
                lx.pos += 1;
            }
            lx.src[s..lx.pos].to_string()
        };
        let name = if bare { "txt".to_string() } else { word(self) };
        let mut modes = vec![];
        while self.peek() == b':' && self.peek_at(1).is_ascii_lowercase() {
            self.pos += 1;
            let m = word(self);
            if modes.contains(&m) {
                self.error(
                    lo,
                    self.pos,
                    format!("mode `{}` is written twice on this block", m),
                );
            }
            modes.push(m);
        }
        // One whitespace character separates the header from the text.
        let sep_lo = self.pos;
        match self.peek() {
            b' ' | b'\t' | b'\n' => self.pos += 1,
            b'\r' => {
                self.pos += 1;
                if self.peek() == b'\n' {
                    self.pos += 1;
                }
            }
            b':' if self.peek_at(1) == b'>' => {}
            _ => {
                if is_ident_continue(self.peek()) || self.peek() == b':' {
                    self.error(
                        self.pos,
                        self.pos + 1,
                        "block names and modes use lowercase letters, digits and `_`",
                    );
                } else {
                    self.error(
                        self.pos,
                        self.pos + 1,
                        "expected a space after the block name",
                    );
                }
            }
        }
        let sep = self.src[sep_lo..self.pos].to_string();
        let rest = &self.src[self.pos..];
        let (form, open, close) = if rest.starts_with("{{") {
            (DslForm::Brace, 2, "}}:>")
        } else if rest.starts_with('[') && rest[1..].starts_with(|c: char| c.is_whitespace()) {
            (DslForm::Bracket, 1, "]:>")
        } else {
            (DslForm::Plain, 0, ":>")
        };
        let text_lo = self.pos + open;
        match self.src[text_lo..].find(close) {
            Some(i) => {
                let text_hi = text_lo + i;
                self.pos = text_hi + close.len();
                TokenKind::Dsl(Box::new(DslToken {
                    name,
                    bare,
                    modes,
                    sep,
                    text: self.src[text_lo..text_hi].to_string(),
                    form,
                    text_span: Span::new(self.file, text_lo, text_hi),
                }))
            }
            None => {
                let head = if bare {
                    "<:".to_string()
                } else {
                    format!("<:{}", name)
                };
                self.error(
                    lo,
                    text_lo,
                    format!("this `{}` block has no closing `{}`", head, close),
                );
                self.pos = self.bytes.len();
                TokenKind::Dsl(Box::new(DslToken {
                    name,
                    bare,
                    modes,
                    sep,
                    text: self.src[text_lo.min(self.src.len())..].to_string(),
                    form,
                    text_span: Span::new(self.file, text_lo, self.bytes.len()),
                }))
            }
        }
    }
}

enum Esc {
    Char(char),
    Byte(u8),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        let l = lex(FileId(0), src, LexOptions::default());
        assert!(l.diagnostics.is_empty(), "{:?}", l.diagnostics);
        l.tokens
            .into_iter()
            .map(|t| t.kind)
            .filter(|k| *k != TokenKind::Eof)
            .collect()
    }

    fn errors(src: &str) -> Vec<String> {
        lex(FileId(0), src, LexOptions::default())
            .diagnostics
            .into_iter()
            .map(|d| d.message)
            .collect()
    }

    #[test]
    fn numbers() {
        assert_eq!(
            kinds("1_000_000"),
            vec![TokenKind::Int {
                value: 1_000_000,
                suffix: None
            }]
        );
        assert_eq!(
            kinds("0xFF 0o17 0b1010"),
            vec![
                TokenKind::Int {
                    value: 255,
                    suffix: None
                },
                TokenKind::Int {
                    value: 15,
                    suffix: None
                },
                TokenKind::Int {
                    value: 10,
                    suffix: None
                },
            ]
        );
        assert_eq!(
            kinds("123i8 7u16"),
            vec![
                TokenKind::Int {
                    value: 123,
                    suffix: Some(IntSuffix::I8)
                },
                TokenKind::Int {
                    value: 7,
                    suffix: Some(IntSuffix::U16)
                },
            ]
        );
        assert_eq!(
            kinds("1.5e-3 2e10 1.5f32"),
            vec![
                TokenKind::Float {
                    text: "1.5e-3".into(),
                    suffix: None
                },
                TokenKind::Float {
                    text: "2e10".into(),
                    suffix: None
                },
                TokenKind::Float {
                    text: "1.5".into(),
                    suffix: Some(FloatSuffix::F32)
                },
            ]
        );
        assert_eq!(
            kinds("500ns 5s 2m"),
            vec![
                TokenKind::Duration {
                    value: 500,
                    unit: DurationUnit::Ns
                },
                TokenKind::Duration {
                    value: 5,
                    unit: DurationUnit::S
                },
                TokenKind::Duration {
                    value: 2,
                    unit: DurationUnit::M
                },
            ]
        );
        // `5.abs()` is an integer followed by a member call.
        assert_eq!(kinds("5.x")[1], TokenKind::Punct(Punct::Dot));
        assert!(!errors("12abc").is_empty());
        assert!(!errors("1__0").is_empty());
        assert!(!errors("1.5s").is_empty());
    }

    #[test]
    fn strings() {
        assert_eq!(
            kinds(r#""Hi {user.name}!""#),
            vec![TokenKind::Str(vec![
                StrPart::Text("Hi ".into()),
                StrPart::Interp(vec![
                    ("user".into(), Span::new(FileId(0), 5, 9)),
                    ("name".into(), Span::new(FileId(0), 10, 14))
                ]),
                StrPart::Text("!".into()),
            ])]
        );
        assert_eq!(
            kinds(r#""a\{b\n""#),
            vec![TokenKind::Str(vec![StrPart::Text("a{b\n".into())])]
        );
        assert_eq!(
            kinds(r#""\u{1F600}""#),
            vec![TokenKind::Str(vec![StrPart::Text("😀".into())])]
        );
        assert_eq!(
            kinds(r"'raw {x} \d \' \\'"),
            vec![TokenKind::RawStr(r"raw {x} \d ' \".into())]
        );
        assert_eq!(
            kinds(r#"b"\x89PNG""#),
            vec![TokenKind::Bytes(vec![0x89, b'P', b'N', b'G'])]
        );
        assert!(!errors(r#""{count + 1}""#).is_empty());
        assert!(!errors(r#""{ name }""#).is_empty());
        assert!(!errors(r#""{u.name()}""#).is_empty());
        assert!(!errors(r#""\q""#).is_empty());
    }

    #[test]
    fn dsl_blocks() {
        let k = kinds("<:sql:prep select * from t where a=:a :>");
        let TokenKind::Dsl(d) = &k[0] else { panic!() };
        assert_eq!(d.name, "sql");
        assert_eq!(d.modes, vec!["prep"]);
        assert_eq!(d.text, "select * from t where a=:a ");
        let k = kinds(r"<:regex \d+:>");
        let TokenKind::Dsl(d) = &k[0] else { panic!() };
        assert_eq!(d.text, r"\d+");
        let k = kinds("<:regex [ a:>b ]:>");
        let TokenKind::Dsl(d) = &k[0] else { panic!() };
        assert_eq!((d.form, d.text.as_str()), (DslForm::Bracket, " a:>b "));
        let k = kinds("<:regex [a-z]+:>");
        let TokenKind::Dsl(d) = &k[0] else { panic!() };
        assert_eq!((d.form, d.text.as_str()), (DslForm::Plain, "[a-z]+"));
        let k = kinds("<:x {{ a ]:> b }}:>");
        let TokenKind::Dsl(d) = &k[0] else { panic!() };
        assert_eq!((d.form, d.text.as_str()), (DslForm::Brace, " a ]:> b "));
        let k = kinds("<:txt\nline\n:>");
        let TokenKind::Dsl(d) = &k[0] else { panic!() };
        assert_eq!((d.sep.as_str(), d.text.as_str()), ("\n", "line\n"));
        let k = kinds("<:txt:>");
        let TokenKind::Dsl(d) = &k[0] else { panic!() };
        assert_eq!((d.sep.as_str(), d.text.as_str()), ("", ""));
        assert!(!errors("<:sql select").is_empty());
        // A bare `<:` is a txt block in all three forms.
        for (src, form, text) in [
            ("<: a :>", DslForm::Plain, "a "),
            ("<: [ a :> b ]:>", DslForm::Bracket, " a :> b "),
            ("<:\t{{ a ]:> b }}:>", DslForm::Brace, " a ]:> b "),
            ("<: :>", DslForm::Plain, ""),
        ] {
            let k = kinds(src);
            let TokenKind::Dsl(d) = &k[0] else { panic!() };
            assert!(d.bare && d.name == "txt" && d.modes.is_empty(), "{src}");
            assert_eq!((d.form, d.text.as_str()), (form, text), "{src}");
        }
        assert_eq!(
            errors("<: open"),
            vec!["this `<:` block has no closing `:>`"]
        );
        // `<:` before anything but a name or whitespace is not a block.
        assert!(!matches!(kinds("<::>")[0], TokenKind::Dsl(_)));
    }

    #[test]
    fn txt_values() {
        let txt = |src: &str| {
            let k = kinds(src);
            let TokenKind::Dsl(d) = &k[0] else { panic!() };
            d.txt_value()
        };
        assert_eq!(txt("<:txt\na \"b\" {c}\n:>"), Ok("a \"b\" {c}".into()));
        assert_eq!(
            txt("<:txt\n    a\n      b\n\n    c\n    :>"),
            Ok("a\n  b\n\nc".into())
        );
        assert_eq!(txt("<:txt\n    a\n  \n    :>"), Ok("a\n".into()));
        assert_eq!(txt("<:txt one :>"), Ok("one ".into()));
        assert_eq!(txt("<:txt a\nb :>"), Ok("a\nb ".into()));
        assert_eq!(txt("<:txt \n  a\n  :>"), Ok("a".into()));
        assert_eq!(txt("<:txt\n\na\n:>"), Ok("\na".into()));
        assert_eq!(txt("<:txt [\n  a :> b\n  ]:>"), Ok("a :> b".into()));
        assert_eq!(txt("<:txt {{ x }}:>"), Ok(" x ".into()));
        assert_eq!(txt("<:txt\r\n  a\r\n  :>"), Ok("a".into()));
        assert_eq!(txt("<:txt\n    a\n  b\n    :>"), Err(6));
        assert_eq!(txt("<:\n    a\n      b\n    :>"), Ok("a\n  b".into()));
        assert_eq!(txt("<: one :>"), Ok("one ".into()));
    }

    #[test]
    fn operators_and_comments() {
        let k = kinds("a <=> b ?? c **= d // x\n /* y */ ... => <:");
        let p: Vec<_> = k
            .iter()
            .filter_map(|t| {
                if let TokenKind::Punct(p) = t {
                    Some(*p)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            p,
            vec![
                Punct::Spaceship,
                Punct::QuestionQuestion,
                Punct::StarStarEq,
                Punct::Ellipsis,
                Punct::FatArrow,
                Punct::Lt,
                Punct::Colon
            ]
        );
    }

    #[test]
    fn doc_comments() {
        let l = lex(
            FileId(0),
            "/// Adds.\n/// Two lines.\nfn f",
            LexOptions::default(),
        );
        assert_eq!(l.tokens[0].doc.as_deref(), Some("Adds.\nTwo lines."));
        assert_eq!(l.tokens[1].doc, None);
    }

    #[test]
    fn identifiers() {
        assert!(!errors("$name").is_empty());
        assert!(!errors("çay").is_empty());
        assert_eq!(
            kinds("select fooBar"),
            vec![
                TokenKind::Keyword(Kw::Select),
                TokenKind::Ident("fooBar".into())
            ]
        );
    }
}
