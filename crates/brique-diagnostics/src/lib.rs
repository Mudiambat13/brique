//! Source spans, diagnostics and terminal rendering.
//!
//! This crate has no dependencies on any other BRIQUE crate. Every stage of the
//! compiler reports problems as [`Diagnostic`] values; the driver decides how to
//! display them.

use std::fmt::Write as _;

/// A half-open byte range `[start, end)` into a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }

    /// Smallest span covering both `self` and `other`.
    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// A message attached to a location in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub span: Span,
    pub notes: Vec<String>,
}

impl Diagnostic {
    pub fn error(message: impl Into<String>, span: Span) -> Self {
        Diagnostic {
            severity: Severity::Error,
            message: message.into(),
            span,
            notes: Vec::new(),
        }
    }

    pub fn warning(message: impl Into<String>, span: Span) -> Self {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(message, span)
        }
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }
}

/// Longest source line (in characters) that `render` prints in full.
const MAX_SNIPPET_CHARS: usize = 120;

/// A named source text with a precomputed line table.
#[derive(Debug, Clone)]
pub struct SourceFile {
    name: String,
    text: String,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        SourceFile {
            name: name.into(),
            text,
            line_starts,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn clamp_to_boundary(&self, mut offset: usize) -> usize {
        offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    fn line_index(&self, offset: usize) -> usize {
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        }
    }

    /// 1-based `(line, column)`; the column counts Unicode scalar values.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let offset = self.clamp_to_boundary(offset);
        let line = self.line_index(offset);
        let col = self.text[self.line_starts[line]..offset].chars().count() + 1;
        (line + 1, col)
    }

    /// Text of a 1-based line, without its line terminator.
    pub fn line_text(&self, line: usize) -> &str {
        let start = self.line_starts[line - 1];
        let end = self
            .line_starts
            .get(line)
            .copied()
            .unwrap_or(self.text.len());
        self.text[start..end].trim_end_matches(['\n', '\r'])
    }

    /// Render a diagnostic in a compiler-style multi-line format.
    pub fn render(&self, d: &Diagnostic) -> String {
        let start = self.clamp_to_boundary(d.span.start);
        let end = self.clamp_to_boundary(d.span.end).max(start);
        let (line, col) = self.line_col(start);
        let line_text = self.line_text(line);
        let gutter = line.to_string().len();

        let line_start = self.line_starts[line - 1];
        let in_line_end = (line_start + line_text.len()).min(end).max(start);
        let mut caret_len = self.text[start..in_line_end].chars().count().max(1);

        // Very long lines (minified code, hostile input) are shown as a window
        // around the error so one diagnostic can never print megabytes.
        let chars: Vec<char> = line_text.chars().collect();
        let col0 = col - 1;
        let (from, to) = if chars.len() <= MAX_SNIPPET_CHARS {
            (0, chars.len())
        } else {
            let from = col0.saturating_sub(MAX_SNIPPET_CHARS / 2);
            (from, (from + MAX_SNIPPET_CHARS).min(chars.len()))
        };
        let cut_left = from > 0;
        let cut_right = to < chars.len();
        caret_len = caret_len.min(to.saturating_sub(col0).max(1));

        let mut shown = String::new();
        if cut_left {
            shown.push('…');
        }
        shown.extend(&chars[from..to]);
        if cut_right {
            shown.push('…');
        }
        let mut padding = String::new();
        if cut_left {
            padding.push(' ');
        }
        padding.extend(chars[from..col0.clamp(from, chars.len())].iter().map(|&c| {
            if c == '\t' {
                '\t'
            } else {
                ' '
            }
        }));

        let mut out = String::new();
        let _ = writeln!(out, "{}: {}", d.severity.label(), d.message);
        let _ = writeln!(
            out,
            "{:>w$}--> {}:{}:{}",
            "",
            self.name,
            line,
            col,
            w = gutter
        );
        let _ = writeln!(out, "{:>w$} |", "", w = gutter);
        let _ = writeln!(out, "{:>w$} | {}", line, shown, w = gutter);
        let _ = writeln!(
            out,
            "{:>w$} | {}{}",
            "",
            padding,
            "^".repeat(caret_len),
            w = gutter
        );
        for note in &d.notes {
            let _ = writeln!(out, "{:>w$} = note: {}", "", note, w = gutter);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_col_basics() {
        let f = SourceFile::new("t.bq", "ab\ncde\n\nf");
        assert_eq!(f.line_col(0), (1, 1));
        assert_eq!(f.line_col(1), (1, 2));
        assert_eq!(f.line_col(3), (2, 1));
        assert_eq!(f.line_col(5), (2, 3));
        assert_eq!(f.line_col(7), (3, 1));
        assert_eq!(f.line_col(8), (4, 1));
        assert_eq!(f.line_col(999), (4, 2));
    }

    #[test]
    fn columns_count_chars_not_bytes() {
        let f = SourceFile::new("t.bq", "é = 1");
        // 'é' is two bytes; the '=' is at byte 3 but column 3.
        assert_eq!(f.line_col(3), (1, 3));
    }

    #[test]
    fn offsets_inside_a_char_do_not_panic() {
        let f = SourceFile::new("t.bq", "é");
        assert_eq!(f.line_col(1), (1, 1));
        let d = Diagnostic::error("x", Span::new(1, 1));
        let _ = f.render(&d);
    }

    #[test]
    fn render_points_at_span() {
        let f = SourceFile::new("main.bq", "let x = 1;\nlet y = oops;\n");
        let d = Diagnostic::error("unknown variable `oops`", Span::new(19, 23)).with_note("hint");
        let r = f.render(&d);
        assert!(r.starts_with("error: unknown variable `oops`\n"));
        assert!(r.contains("--> main.bq:2:9"));
        assert!(r.contains("2 | let y = oops;"));
        assert!(r.contains("  |         ^^^^"));
        assert!(r.contains("= note: hint"));
    }

    #[test]
    fn empty_span_still_gets_one_caret() {
        let f = SourceFile::new("m.bq", "let x = 1");
        let d = Diagnostic::error("expected `;`", Span::new(9, 9));
        assert!(f.render(&d).contains('^'));
    }

    #[test]
    fn long_lines_are_windowed_around_the_error() {
        let text = format!("{}BAD{}", "a".repeat(5_000), "b".repeat(5_000));
        let f = SourceFile::new("big.bq", text);
        let d = Diagnostic::error("x", Span::new(5_000, 5_003));
        let r = f.render(&d);
        assert!(r.len() < 600, "rendered {} bytes", r.len());
        assert!(r.contains("BAD"));
        assert!(r.contains("…"));
        // the caret sits under the `B`
        let src_line = r.lines().find(|l| l.contains("BAD")).unwrap();
        let caret_line = r.lines().find(|l| l.contains('^')).unwrap();
        assert_eq!(
            src_line.chars().position(|c| c == 'B'),
            caret_line.chars().position(|c| c == '^')
        );
    }

    #[test]
    fn long_line_error_at_the_very_start_and_end() {
        let text = "x".repeat(10_000);
        let f = SourceFile::new("big.bq", text);
        for at in [0, 9_999, 10_000] {
            let r = f.render(&Diagnostic::error("x", Span::new(at, at + 1)));
            assert!(r.len() < 600, "at {at}: {} bytes", r.len());
            assert!(r.contains('^'));
        }
    }

    #[test]
    fn crlf_lines_are_trimmed() {
        let f = SourceFile::new("m.bq", "a\r\nb\r\n");
        assert_eq!(f.line_text(1), "a");
        assert_eq!(f.line_text(2), "b");
    }
}
