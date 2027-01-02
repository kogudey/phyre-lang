//! Positions and file names as the language server protocol has them.
//!
//! The compiler counts bytes; an editor counts lines and characters, where
//! a character is a UTF-16 unit unless both sides agree on UTF-8 bytes.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Encoding {
    Utf8,
    Utf16,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "utf-8",
            Encoding::Utf16 => "utf-16",
        }
    }
}

/// Where each line of a text starts.
pub struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a str) -> Lines<'a> {
        let mut starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        Lines { text, starts }
    }

    /// The 0-based line and character of a byte offset.
    pub fn pos(&self, offset: usize, enc: Encoding) -> (u32, u32) {
        let offset = offset.min(self.text.len());
        let line = match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let mut start = self.starts[line];
        let mut end = offset;
        // A span inside a character (it should not happen) is moved back.
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        start = start.min(end);
        let piece = &self.text[start..end];
        let ch = match enc {
            Encoding::Utf8 => piece.len(),
            Encoding::Utf16 => piece.encode_utf16().count(),
        };
        (line as u32, ch as u32)
    }

    /// The byte offset of a 0-based line and character. Past the end of a
    /// line is the end of the line; past the last line is the end.
    pub fn offset(&self, line: u32, ch: u32, enc: Encoding) -> usize {
        let Some(&start) = self.starts.get(line as usize) else {
            return self.text.len();
        };
        let end = self
            .starts
            .get(line as usize + 1)
            .map(|&e| e - 1)
            .unwrap_or(self.text.len());
        let row = &self.text[start..end];
        let row = row.strip_suffix('\r').unwrap_or(row);
        let mut units = 0u32;
        for (i, c) in row.char_indices() {
            if units >= ch {
                return start + i;
            }
            units += match enc {
                Encoding::Utf8 => c.len_utf8() as u32,
                Encoding::Utf16 => c.len_utf16() as u32,
            };
        }
        start + row.len()
    }

    pub fn range(&self, lo: usize, hi: usize, enc: Encoding) -> crate::lsp::json::Json {
        range_json(self.pos(lo, enc), self.pos(hi, enc))
    }
}

pub fn range_json(a: (u32, u32), b: (u32, u32)) -> crate::lsp::json::Json {
    use crate::lsp::json::obj;
    obj! {
        "start" => obj! { "line" => a.0, "character" => a.1 },
        "end" => obj! { "line" => b.0, "character" => b.1 },
    }
}

/// The path of a `file:` URI, or `None` for any other kind.
pub fn uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let mut bytes = vec![];
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(b[i]);
            i += 1;
        }
    }
    let mut s = String::from_utf8(bytes).ok()?;
    // `file:///c:/x` on Windows.
    if s.len() > 2 && s.as_bytes()[2] == b':' && s.starts_with('/') {
        s.remove(0);
    }
    Some(PathBuf::from(s))
}

/// The `file:` URI of a path.
pub fn path_uri(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/');
    }
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else if b == b'\\' {
            out.push('/');
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions() {
        let text = "ab\nçd𝄞e\r\nx";
        let l = Lines::new(text);
        // `e` is after ç (2 bytes), d, and 𝄞 (4 bytes, 2 UTF-16 units).
        let e = text.find('e').unwrap();
        assert_eq!(l.pos(e, Encoding::Utf16), (1, 4));
        assert_eq!(l.pos(e, Encoding::Utf8), (1, 7));
        assert_eq!(l.offset(1, 4, Encoding::Utf16), e);
        assert_eq!(l.offset(1, 7, Encoding::Utf8), e);
        assert_eq!(l.offset(1, 99, Encoding::Utf16), e + 1);
        assert_eq!(l.offset(2, 0, Encoding::Utf16), text.len() - 1);
        assert_eq!(l.offset(9, 0, Encoding::Utf16), text.len());
    }

    #[test]
    fn uris() {
        let p = Path::new("/home/me/my app/ü.ppl");
        let u = path_uri(p);
        assert_eq!(u, "file:///home/me/my%20app/%C3%BC.ppl");
        assert_eq!(uri_path(&u).unwrap(), p);
        assert_eq!(
            uri_path("file:///c%3A/x.ppl").unwrap(),
            Path::new("c:/x.ppl")
        );
        assert!(uri_path("untitled:1").is_none());
    }
}
