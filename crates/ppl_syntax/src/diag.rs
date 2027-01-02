//! Diagnostics: compile errors and warnings with source positions.

use crate::span::{SourceMap, Span};
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub span: Span,
    /// Extra lines shown under the message, such as "note: …".
    pub notes: Vec<String>,
}

impl Diagnostic {
    pub fn error(span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Error,
            message: message.into(),
            span,
            notes: vec![],
        }
    }

    pub fn warning(span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Warning,
            message: message.into(),
            span,
            notes: vec![],
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Diagnostic {
        self.notes.push(note.into());
        self
    }

    /// Puts a message about code from a plugin at the part of the DSL block
    /// it came from, and shows the code when it is not in the block.
    pub fn to_real(&mut self, sources: &SourceMap) {
        let file = sources.get(self.span.file);
        if let Some((plugin, code)) = file.made_by(self.span) {
            self.notes.push(format!(
                "in the code from the plugin `{}`: `{}`",
                plugin, code
            ));
        }
        self.span = file.real(self.span);
    }

    /// `file:line:col: error: message`, then the source line with a caret.
    pub fn render(&self, sources: &SourceMap) -> String {
        let file = sources.get(self.span.file);
        let (line, col) = file.line_col(self.span.lo);
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{}:{}:{}: {}: {}",
            file.name, line, col, kind, self.message
        );
        let text = file.line_text(line);
        let _ = writeln!(out, "    {}", text);
        let width = {
            let (end_line, end_col) = file.line_col(self.span.hi);
            if end_line == line && end_col > col {
                end_col - col
            } else {
                1
            }
        };
        let pad: String = text
            .chars()
            .take(col - 1)
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let _ = writeln!(out, "    {}{}", pad, "^".repeat(width));
        for n in &self.notes {
            let _ = writeln!(out, "    note: {}", n);
        }
        out
    }

    /// One short line, used by tests: `line:col: message`.
    pub fn short(&self, sources: &SourceMap) -> String {
        let (line, col) = sources.get(self.span.file).line_col(self.span.lo);
        let kind = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        format!("{}:{}: {}: {}", line, col, kind, self.message)
    }
}

pub fn has_errors(diags: &[Diagnostic]) -> bool {
    diags.iter().any(|d| d.severity == Severity::Error)
}
