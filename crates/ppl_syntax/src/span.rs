//! Source positions.

use std::fmt;

/// Identifies one source file inside a [`SourceMap`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct FileId(pub u32);

/// A byte range in one source file.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub file: FileId,
    pub lo: u32,
    pub hi: u32,
}

impl Span {
    pub fn new(file: FileId, lo: usize, hi: usize) -> Span {
        Span {
            file,
            lo: lo as u32,
            hi: hi as u32,
        }
    }

    /// The smallest span covering both.
    pub fn to(self, other: Span) -> Span {
        Span {
            file: self.file,
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    pub fn len(self) -> usize {
        (self.hi - self.lo) as usize
    }

    pub fn is_empty(self) -> bool {
        self.hi == self.lo
    }
}

impl fmt::Debug for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.lo, self.hi)
    }
}

/// One loaded source file.
pub struct SourceFile {
    pub name: String,
    pub text: String,
    line_starts: Vec<u32>,
    /// The code that plugins returned for this file's DSL blocks. It is
    /// numbered as if it came after `text` and one newline.
    made: String,
    made_lines: Vec<MadeLine>,
}

/// A line of the code a plugin returned, and the part of the block it came
/// from.
#[derive(Clone, Debug)]
pub struct MadeLine {
    pub lo: u32,
    pub hi: u32,
    pub real_lo: u32,
    pub real_hi: u32,
    /// Whether the line is a copy of the block's text from `real_lo` on.
    pub exact: bool,
    pub plugin: String,
}

impl SourceFile {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> SourceFile {
        let text = text.into();
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i as u32 + 1);
            }
        }
        SourceFile {
            name: name.into(),
            text,
            line_starts,
            made: String::new(),
            made_lines: vec![],
        }
    }

    /// The file's text with the code from plugins after it.
    pub fn with_made(&self) -> String {
        format!("{}\n{}", self.text, self.made)
    }

    /// The line of a plugin's code that `offset` is in.
    fn made_line(&self, offset: u32) -> Option<&MadeLine> {
        if offset as usize <= self.text.len() {
            return None;
        }
        let i = self.made_lines.partition_point(|l| l.lo <= offset);
        self.made_lines.get(i.checked_sub(1)?)
    }

    /// Whether the span is in code from a plugin.
    pub fn is_made(&self, s: Span) -> bool {
        self.made_line(s.lo).is_some()
    }

    /// Where the text at `s` is in the file itself; nothing for code from a
    /// plugin that is not a copy of the block's text.
    pub fn real_exact(&self, s: Span) -> Option<Span> {
        let Some(l) = self.made_line(s.lo) else {
            return Some(s);
        };
        if !l.exact || s.hi > l.hi {
            return None;
        }
        Some(Span {
            file: s.file,
            lo: l.real_lo + (s.lo - l.lo),
            hi: l.real_lo + (s.hi - l.lo),
        })
    }

    /// Where the text at `s` is in the file itself or, for code from a
    /// plugin, the part of the block it came from.
    pub fn real(&self, s: Span) -> Span {
        let Some(l) = self.made_line(s.lo) else {
            return s;
        };
        self.real_exact(s).unwrap_or(Span {
            file: s.file,
            lo: l.real_lo,
            hi: l.real_hi,
        })
    }

    /// For code from a plugin that is not a copy of the block's text, the
    /// plugin's name and the line of code.
    pub fn made_by(&self, s: Span) -> Option<(&str, &str)> {
        let l = self.made_line(s.lo)?;
        if self.real_exact(s).is_some() {
            return None;
        }
        let base = self.text.len() + 1;
        let line = self.made.get(l.lo as usize - base..l.hi as usize - base);
        Some((&l.plugin, line.unwrap_or("").trim()))
    }

    /// 1-based line and column (column counts characters).
    pub fn line_col(&self, offset: u32) -> (usize, usize) {
        let offset = match self.made_line(offset) {
            Some(l) if l.exact => l.real_lo + (offset.min(l.hi) - l.lo),
            Some(l) => l.real_lo,
            None => offset,
        };
        let line = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.line_starts[line] as usize;
        let end = (offset as usize).min(self.text.len());
        let col = self
            .text
            .get(start..end)
            .map(|s| s.chars().count())
            .unwrap_or(end - start);
        (line + 1, col + 1)
    }

    /// The text of a 1-based line, without its newline.
    pub fn line_text(&self, line: usize) -> &str {
        let start = self.line_starts[line - 1] as usize;
        let end = self
            .line_starts
            .get(line)
            .map(|&e| e as usize)
            .unwrap_or(self.text.len());
        self.text[start..end].trim_end_matches(['\n', '\r'])
    }
}

/// Every source file of a compilation.
#[derive(Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> SourceMap {
        SourceMap::default()
    }

    pub fn add(&mut self, name: impl Into<String>, text: impl Into<String>) -> FileId {
        self.files.push(SourceFile::new(name, text));
        FileId(self.files.len() as u32 - 1)
    }

    /// Adds the code that plugins returned for a file's DSL blocks.
    pub(crate) fn add_made(&mut self, id: FileId, made: String, lines: Vec<MadeLine>) {
        let f = &mut self.files[id.0 as usize];
        f.made = made;
        f.made_lines = lines;
    }

    /// Where `s` is in the file itself, see [`SourceFile::real`].
    pub fn real(&self, s: Span) -> Span {
        match self.files.get(s.file.0 as usize) {
            Some(f) => f.real(s),
            None => s,
        }
    }

    /// See [`SourceFile::real_exact`].
    pub fn real_exact(&self, s: Span) -> Option<Span> {
        match self.files.get(s.file.0 as usize) {
            Some(f) => f.real_exact(s),
            None => Some(s),
        }
    }

    pub fn get(&self, id: FileId) -> &SourceFile {
        &self.files[id.0 as usize]
    }

    /// How many files there are; their ids are 0 up to this.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}
