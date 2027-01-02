//! Source spans, diagnostics and terminal rendering.
//!
//! This crate has no dependencies on any other BRIQUE crate. Every stage of the
//! compiler reports problems as [`Diagnostic`] values; the driver decides how to
//! display them.

use std::collections::HashMap;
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
    /// The files that make up `text` (modules share one offset space).
    parts: Vec<Part>,
}

/// One module's source inside a [`SourceFile`].
#[derive(Debug, Clone)]
pub struct Part {
    /// Path shown in diagnostics.
    pub name: String,
    /// Module name (`""` for the entry file, `a::b` for `a/b.bq`).
    pub module: String,
    /// Byte range of this part inside the combined text.
    pub start: usize,
    pub end: usize,
    /// Belongs to a package the program depends on.
    pub external: bool,
    /// Imports that do not name their module directly, by their written path.
    pub imports: HashMap<String, ImportTarget>,
}

/// Where an import of a package leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportTarget {
    pub module: String,
    /// The file that holds it, or should.
    pub path: String,
    /// What to write instead, if it is known.
    pub instead: Option<String>,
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
        let name = name.into();
        let parts = vec![Part {
            name: name.clone(),
            module: String::new(),
            start: 0,
            end: text.len(),
            external: false,
            imports: HashMap::new(),
        }];
        SourceFile {
            name,
            text,
            line_starts,
            parts,
        }
    }

    /// Combine several files (`(display name, module name, text)`; the first is
    /// the entry file) into one offset space. Parts are separated by a newline
    /// so no span can straddle two files.
    /// Adds a file of the entry module after the others.
    pub fn add_part(&mut self, name: &str, text: &str) {
        self.text.push('\n');
        let start = self.text.len();
        self.line_starts.push(start);
        self.text.push_str(text);
        let lines = text.bytes().enumerate().filter(|(_, b)| *b == b'\n');
        self.line_starts.extend(lines.map(|(i, _)| start + i + 1));
        self.parts.push(Part {
            name: name.to_string(),
            module: String::new(),
            start,
            end: self.text.len(),
            external: false,
            imports: HashMap::new(),
        });
    }

    pub fn from_parts(files: Vec<(String, String, String)>) -> Self {
        let mut text = String::new();
        let mut parts = Vec::new();
        for (name, module, body) in files {
            if !text.is_empty() {
                text.push('\n');
            }
            let start = text.len();
            text.push_str(&body);
            parts.push(Part {
                name,
                module,
                start,
                end: text.len(),
                external: false,
                imports: HashMap::new(),
            });
        }
        let mut f = SourceFile::new(parts.first().map_or("", |p| p.name.as_str()), text);
        f.parts = parts;
        f
    }

    /// Say what the imports of part `index` lead to.
    pub fn set_imports(
        &mut self,
        index: usize,
        external: bool,
        imports: HashMap<String, ImportTarget>,
    ) {
        if let Some(p) = self.parts.get_mut(index) {
            p.external = external;
            p.imports = imports;
        }
    }

    /// The files this source consists of, entry file first.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The part containing byte offset `offset` (the last one if past the end).
    fn part_at(&self, offset: usize) -> &Part {
        self.parts
            .iter()
            .rev()
            .find(|p| p.start <= offset)
            .unwrap_or(&self.parts[0])
    }

    /// The index in [`SourceFile::parts`] of the part containing `offset`.
    pub fn part_index(&self, offset: usize) -> usize {
        let after = self.parts.iter().rposition(|p| p.start <= offset);
        after.unwrap_or(0)
    }

    /// Module name of the code at `offset`.
    pub fn module_at(&self, offset: usize) -> &str {
        &self.part_at(offset).module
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

    /// 1-based `(line, column)` within the file containing `offset`; the
    /// column counts Unicode scalar values.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let (line, col) = self.global_line_col(offset);
        (line - self.first_line_of(offset), col)
    }

    /// 0-based global line number on which the file containing `offset` starts.
    fn first_line_of(&self, offset: usize) -> usize {
        let part = self.part_at(self.clamp_to_boundary(offset));
        self.line_index(part.start)
    }

    /// 1-based `(line, column)` in the combined text.
    fn global_line_col(&self, offset: usize) -> (usize, usize) {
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
        let (line, col) = self.global_line_col(start);
        let line_text = self.line_text(line);
        let shown_line = line - self.first_line_of(start);
        let file_name = self.part_at(start).name.clone();
        let gutter = shown_line.to_string().len();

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
            file_name,
            shown_line,
            col,
            w = gutter
        );
        let _ = writeln!(out, "{:>w$} |", "", w = gutter);
        let _ = writeln!(out, "{:>w$} | {}", shown_line, shown, w = gutter);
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

    #[test]
    fn parts_report_their_own_file_and_line() {
        let f = SourceFile::from_parts(vec![
            ("main.bq".into(), String::new(), "a\nb\n".into()),
            ("lib.bq".into(), "lib".into(), "x\ny\nzz".into()),
        ]);
        // "a\nb\n" is 4 bytes, then the separator newline: `lib.bq` starts at 5
        assert_eq!(f.parts()[1].start, 5);
        assert_eq!(f.line_col(0), (1, 1));
        assert_eq!(f.line_col(5), (1, 1));
        assert_eq!(f.line_col(9), (3, 1));
        assert_eq!(f.module_at(9), "lib");
        let r = f.render(&Diagnostic::error("boom", Span::new(9, 11)));
        assert!(r.contains("--> lib.bq:3:1"), "{r}");
        assert!(r.contains("3 | zz"), "{r}");
    }
}
