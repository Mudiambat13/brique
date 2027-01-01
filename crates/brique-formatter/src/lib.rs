//! `brique fmt`: a token-based formatter.
//!
//! It never rewrites tokens: every token is copied from the source text, and
//! only the whitespace between tokens (spacing, indentation, blank lines) and
//! the placement of comments are normalized. Line breaks the author chose are
//! kept (at most one blank line in a row). Before returning, `format` lexes its
//! own output and checks that the token sequence and every comment are
//! unchanged; if not, it returns an error instead of text, so formatting can
//! never change what a program means.
//!
//! Style: 4-space indentation per line that has open `{`, `(` or `[`;
//! one space around binary operators, `=`, `->`, `=>` and `|`; none around
//! `..` and `::`; `{ a }` inside braces on one line; `List<Int>` without
//! spaces; no trailing whitespace; one final newline.

use brique_diagnostics::Diagnostic;
use brique_lexer::{lex, Token, TokenKind};

const INDENT: &str = "    ";

/// Why formatting did not produce text.
#[derive(Debug)]
pub enum FormatError {
    /// The source does not lex; formatting needs valid tokens.
    Syntax(Vec<Diagnostic>),
    /// The formatter's own check failed (a bug); the file is left alone.
    Internal(String),
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FormatError::Syntax(d) => write!(f, "{} lexical error(s)", d.len()),
            FormatError::Internal(m) => write!(f, "internal formatter error: {m}"),
        }
    }
}

enum Piece<'a> {
    Newlines(usize),
    Line(&'a str),
    Block(&'a str),
}

/// Split the text between two tokens into newlines and comments.
fn pieces(gap: &str) -> Vec<Piece<'_>> {
    let mut v = Vec::new();
    let b = gap.as_bytes();
    let mut i = 0;
    let mut nl = 0;
    while i < b.len() {
        if b[i] == b'\n' {
            nl += 1;
            i += 1;
        } else if b[i].is_ascii_whitespace() {
            i += 1;
        } else {
            if nl > 0 {
                v.push(Piece::Newlines(nl));
                nl = 0;
            }
            let start = i;
            if gap[i..].starts_with("//") {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                v.push(Piece::Line(gap[start..i].trim_end()));
            } else {
                // `/* ... */` (the lexer guarantees it is terminated)
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
                v.push(Piece::Block(&gap[start..i]));
            }
        }
    }
    if nl > 0 {
        v.push(Piece::Newlines(nl));
    }
    v
}

fn all_comments(src: &str, tokens: &[Token]) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev = 0;
    for t in tokens {
        for p in pieces(&src[prev..t.span.start]) {
            match p {
                Piece::Line(c) | Piece::Block(c) => out.push(c.to_string()),
                Piece::Newlines(_) => {}
            }
        }
        prev = t.span.end;
    }
    out
}

fn is_word_like(k: &TokenKind) -> bool {
    !matches!(
        k,
        TokenKind::LParen
            | TokenKind::RParen
            | TokenKind::LBrace
            | TokenKind::RBrace
            | TokenKind::LBracket
            | TokenKind::RBracket
            | TokenKind::Dot
            | TokenKind::Colon
            | TokenKind::ColonColon
            | TokenKind::Semi
            | TokenKind::Comma
            | TokenKind::DotDot
            | TokenKind::Question
    )
}

fn is_binary_op(k: &TokenKind) -> bool {
    matches!(
        k,
        TokenKind::Assign
            | TokenKind::PlusEq
            | TokenKind::MinusEq
            | TokenKind::StarEq
            | TokenKind::SlashEq
            | TokenKind::PercentEq
            | TokenKind::EqEq
            | TokenKind::BangEq
            | TokenKind::Le
            | TokenKind::Ge
            | TokenKind::Plus
            | TokenKind::Star
            | TokenKind::Slash
            | TokenKind::Percent
            | TokenKind::AmpAmp
            | TokenKind::PipePipe
            | TokenKind::Arrow
            | TokenKind::FatArrow
            | TokenKind::Pipe
    )
}

fn is_keyword(k: &TokenKind) -> bool {
    matches!(
        k,
        TokenKind::Let
            | TokenKind::Var
            | TokenKind::Const
            | TokenKind::Impl
            | TokenKind::Trait
            | TokenKind::Fn
            | TokenKind::Async
            | TokenKind::Await
            | TokenKind::Return
            | TokenKind::If
            | TokenKind::Else
            | TokenKind::While
            | TokenKind::For
            | TokenKind::In
            | TokenKind::Struct
            | TokenKind::Enum
            | TokenKind::Match
            | TokenKind::Import
            | TokenKind::Pub
            | TokenKind::Loop
            | TokenKind::Break
            | TokenKind::Continue
    )
}

/// Does a token end a value (so that a following `-` is binary)?
fn ends_value(k: &TokenKind, generic_close: bool) -> bool {
    generic_close
        || matches!(
            k,
            TokenKind::Ident(_)
                | TokenKind::Int(_)
                | TokenKind::LargeInt(_)
                | TokenKind::Char(_)
                | TokenKind::Float(_)
                | TokenKind::Str(_)
                | TokenKind::Interp(_)
                | TokenKind::True
                | TokenKind::False
                | TokenKind::RParen
                | TokenKind::RBracket
                | TokenKind::Question
        )
}

/// Is the `<` at `open` followed by a list of types, its `>`, and something
/// that may follow a type? A comparison never has that shape: in
/// `f(a < b, c > d)` a value follows the `>`.
fn closes_type_arguments(tokens: &[Token], open: usize) -> bool {
    use TokenKind as T;
    let mut depth = 0usize;
    for (j, t) in tokens.iter().enumerate().skip(open) {
        match t.kind {
            T::Lt => depth += 1,
            T::Gt => {
                depth -= 1;
                if depth == 0 {
                    return tokens.get(j + 1).is_none_or(|next| {
                        matches!(
                            next.kind,
                            T::RParen
                                | T::Comma
                                | T::LBrace
                                | T::RBrace
                                | T::Assign
                                | T::Semi
                                | T::Gt
                                | T::Eof
                        )
                    });
                }
            }
            T::Ident(_) | T::ColonColon | T::Comma | T::LParen | T::RParen | T::Fn | T::Arrow => {}
            _ => return false,
        }
    }
    false
}

/// What the previous token on the line was, for spacing decisions.
struct Prev {
    kind: TokenKind,
    generic_open: bool,
    generic_close: bool,
    unary: bool,
    /// An integer that could start a float (it does not follow a `.`).
    bare_int: bool,
    /// The `.` following such an integer: `1.0` is one token, not three.
    dot_after_int: bool,
}

struct Cur<'a> {
    kind: &'a TokenKind,
    generic_open: bool,
    generic_close: bool,
}

fn need_space(p: &Prev, c: &Cur) -> bool {
    use TokenKind as T;
    if p.unary || p.generic_open || c.generic_open || c.generic_close {
        return false;
    }
    match (&p.kind, c.kind) {
        (T::LParen | T::LBracket, _) => return false,
        // `..` as the "other fields" of a struct pattern is spaced, unlike the
        // `..` of a range.
        (T::Comma | T::LBrace, T::DotDot) | (T::DotDot, T::RBrace) => return true,
        (_, T::RParen | T::RBracket | T::Comma | T::Semi | T::Question) => return false,
        (T::Dot | T::ColonColon | T::DotDot, _) => return false,
        (_, T::Dot | T::ColonColon | T::DotDot | T::Colon) => return false,
        (T::Colon, _) => return true,
        (T::LBrace, T::RBrace) => return false,
        (T::LBrace, _) | (_, T::RBrace) | (_, T::LBrace) => return true,
        (_, T::LParen) => {
            let call =
                matches!(p.kind, T::Ident(_) | T::RParen | T::RBracket | T::Fn) || p.generic_close;
            return !call;
        }
        (_, T::LBracket) => {
            // an `Int` before `[` is a tuple field: `pair.1[0]`
            let index = matches!(
                p.kind,
                T::Ident(_) | T::Int(_) | T::RParen | T::RBracket | T::Question
            ) || p.generic_close;
            return !index;
        }
        _ => {}
    }
    if is_binary_op(&p.kind) || is_binary_op(c.kind) {
        return true;
    }
    // `<`, `>`, `-` that are not generics or unary: binary, spaced
    if matches!(p.kind, T::Lt | T::Gt | T::Minus) || matches!(c.kind, T::Lt | T::Gt | T::Minus) {
        return true;
    }
    if matches!(p.kind, T::Comma) {
        return true;
    }
    // two word-like tokens, or a keyword next to a value
    let _ = (is_word_like(&p.kind), is_keyword(&p.kind));
    true
}

/// Would writing the token `b` right after `a` make the lexer read something
/// else, as `: :` would become `::` and `! =` would become `!=`?
fn would_glue(a: &str, first: &TokenKind, b: &str, second: &TokenKind) -> bool {
    let (tokens, diags) = lex(&format!("{a}{b}"));
    !diags.is_empty()
        || !matches!(
            tokens.as_slice(),
            [x, y, _eof] if x.kind.same_as(first) && y.kind.same_as(second)
        )
}

struct Out {
    text: String,
    /// Line number (0-based) of each currently open bracket.
    open_lines: Vec<usize>,
    line: usize,
    at_line_start: bool,
}

impl Out {
    /// Indentation of a new line: the number of distinct earlier lines that
    /// still have an open bracket, ignoring `exclude` (the line whose bracket a
    /// leading closer on this line just closed).
    fn indent_level(&self, exclude: Option<usize>) -> usize {
        self.open_lines
            .iter()
            .filter(|l| **l < self.line && Some(**l) != exclude)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    fn trim_trailing(&mut self) {
        while self.text.ends_with(' ') {
            self.text.pop();
        }
    }

    fn newline(&mut self, blank: bool) {
        self.trim_trailing();
        if self.text.is_empty() {
            return;
        }
        self.text.push('\n');
        self.line += 1;
        if blank && !self.text.ends_with("{\n") && !self.text.ends_with("\n\n") {
            self.text.push('\n');
            self.line += 1;
        }
        self.at_line_start = true;
    }

    /// A text on several lines. What counts is how far its lines are from the
    /// last one, so they all move with the code around them.
    fn long_text(&mut self, text: &str) {
        let line = self.text.rfind('\n').map_or(0, |i| i + 1);
        let line = &self.text[line..];
        let indent = line[..line.len() - line.trim_start().len()].to_string();
        let last = text.rfind('\n').map_or("", |i| &text[i + 1..]);
        let old = last.len() - last.trim_start().len();
        for (i, l) in text.split('\n').enumerate() {
            if i > 0 {
                self.text.push('\n');
                self.line += 1;
                if !l.trim().is_empty() {
                    self.text.push_str(&indent);
                }
            }
            self.text.push_str(match i {
                0 => l.trim_end(),
                _ if l.trim().is_empty() => "",
                _ => l.get(old..).unwrap_or(l),
            });
        }
    }

    fn begin_line(&mut self, exclude: Option<usize>) {
        if self.at_line_start {
            for _ in 0..self.indent_level(exclude) {
                self.text.push_str(INDENT);
            }
            self.at_line_start = false;
        }
    }
}

/// Format `source`. Returns the formatted text.
pub fn format(source: &str) -> Result<String, FormatError> {
    let src = source.replace("\r\n", "\n");
    let (tokens, diags) = lex(&src);
    if !diags.is_empty() {
        return Err(FormatError::Syntax(diags));
    }
    let mut out = Out {
        text: String::new(),
        open_lines: Vec::new(),
        line: 0,
        at_line_start: true,
    };
    let mut prev: Option<Prev> = None;
    let mut prev_end = 0;
    let mut prev_text = "";
    let mut generic_depth = 0usize;
    // Inside the parameters of a closure: `|a, b|`.
    let mut closure_params = false;
    // Block comment just written on this line: next token gets a space.
    let mut after_inline_comment = false;

    for (idx, tok) in tokens.iter().enumerate() {
        let is_eof = tok.kind == TokenKind::Eof;
        let gap = &src[prev_end..tok.span.start];
        let ps = pieces(gap);
        let mut breaks_before_token = 0;
        for (i, p) in ps.iter().enumerate() {
            match p {
                Piece::Newlines(n) => {
                    if i + 1 == ps.len() {
                        breaks_before_token = *n;
                    } else {
                        out.newline(*n >= 2);
                    }
                }
                Piece::Line(c) | Piece::Block(c) => {
                    let is_line = matches!(p, Piece::Line(_));
                    if out.at_line_start {
                        out.begin_line(None);
                    } else if !out.text.is_empty() {
                        out.text.push(' ');
                    }
                    out.text.push_str(c);
                    if is_line {
                        // the gap always has a newline after a line comment
                        out.at_line_start = false;
                    } else {
                        after_inline_comment = true;
                    }
                    if is_line && i + 1 == ps.len() {
                        breaks_before_token = 1;
                    }
                }
            }
        }
        if breaks_before_token > 0 {
            let closes = matches!(tok.kind, TokenKind::RBrace);
            out.newline(breaks_before_token >= 2 && !closes);
            after_inline_comment = false;
        }
        if is_eof {
            break;
        }

        // classify this token
        let kind = &tok.kind;
        let mut generic_open = false;
        let mut generic_close = false;
        if let (TokenKind::Lt, Some(p)) = (kind, &prev) {
            let opens = match &p.kind {
                TokenKind::Impl => true,
                // a built-in container, the parameters of a declaration, or
                // the arguments of a generic type
                TokenKind::Ident(n) => {
                    matches!(
                        n.as_str(),
                        "List" | "Map" | "Set" | "Task" | "Result" | "Option"
                    ) || (idx >= 2
                        && matches!(
                            tokens[idx - 2].kind,
                            TokenKind::Fn | TokenKind::Struct | TokenKind::Enum
                        ))
                        || closes_type_arguments(&tokens, idx)
                }
                _ => false,
            };
            if opens {
                generic_open = true;
                generic_depth += 1;
            }
        } else if matches!(kind, TokenKind::Gt) && generic_depth > 0 {
            generic_close = true;
            generic_depth -= 1;
        }
        let mut pipe_opens = false;
        let mut pipe_closes = false;
        if *kind == TokenKind::Pipe {
            if closure_params {
                pipe_closes = true;
                closure_params = false;
            } else if prev
                .as_ref()
                .is_none_or(|p| !ends_value(&p.kind, p.generic_close))
            {
                pipe_opens = true;
                closure_params = true;
            }
        }
        let unary = match kind {
            TokenKind::Pipe => pipe_opens,
            TokenKind::Bang => true,
            TokenKind::Minus => prev
                .as_ref()
                .is_none_or(|p| !ends_value(&p.kind, p.generic_close)),
            _ => false,
        };

        // closing bracket: pop before computing the indentation
        let closed = if matches!(
            kind,
            TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket
        ) {
            out.open_lines.pop()
        } else {
            None
        };
        let was_line_start = out.at_line_start;
        out.begin_line(closed);
        let text = &src[tok.span.start..tok.span.end];
        if !was_line_start {
            let space = match &prev {
                None => false,
                Some(p) => {
                    after_inline_comment
                        || need_space(
                            p,
                            &Cur {
                                kind,
                                generic_open,
                                generic_close: generic_close || pipe_closes,
                            },
                        )
                        || would_glue(prev_text, &p.kind, text, kind)
                        || (p.dot_after_int && matches!(kind, TokenKind::Int(_)))
                }
            };
            if space {
                out.text.push(' ');
            }
        }
        after_inline_comment = false;
        if text.contains('\n') {
            out.long_text(text);
        } else {
            out.text.push_str(text);
        }
        prev_text = text;
        if matches!(
            kind,
            TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket
        ) {
            out.open_lines.push(out.line);
        }
        let bare_int = matches!(kind, TokenKind::Int(_))
            && !prev.as_ref().is_some_and(|p| p.kind == TokenKind::Dot);
        let dot_after_int = *kind == TokenKind::Dot && prev.as_ref().is_some_and(|p| p.bare_int);
        prev = Some(Prev {
            kind: kind.clone(),
            generic_open,
            generic_close,
            unary,
            bare_int,
            dot_after_int,
        });
        prev_end = tok.span.end;
    }
    out.trim_trailing();
    let mut text = out.text.trim_end_matches('\n').to_string();
    if !text.is_empty() {
        text.push('\n');
    }
    verify(&src, &tokens, &text)?;
    Ok(text)
}

fn verify(src: &str, before: &[Token], formatted: &str) -> Result<(), FormatError> {
    let (after, diags) = lex(formatted);
    if !diags.is_empty() {
        return Err(FormatError::Internal(
            "formatted text does not lex".to_string(),
        ));
    }
    let same = before.len() == after.len()
        && before
            .iter()
            .zip(&after)
            .all(|(a, b)| a.kind.same_as(&b.kind));
    if !same {
        return Err(FormatError::Internal("tokens changed".to_string()));
    }
    if all_comments(src, before) != all_comments(formatted, &after) {
        return Err(FormatError::Internal("comments changed".to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(s: &str) -> String {
        format(s).unwrap()
    }

    #[test]
    fn texts_on_several_lines_move_with_the_code() {
        let src = "fn f() {\nlet a = \"\"\"\n  x\n\n    \"y\" {1+1}  \n  \"\"\";\nprint(a);\n}\n";
        let want = "fn f() {\n    let a = \"\"\"\n    x\n\n      \"y\" {1+1}  \n    \"\"\";\n    print(a);\n}\n";
        assert_eq!(f(src), want);
        assert_eq!(f(want), want);
        let call = "g(\n    \"\"\"\n    a\n    \"\"\",\n    [1, 2]\n);\n";
        assert_eq!(f(call), call);
    }

    #[test]
    fn rest_patterns_and_tuple_field_indexing() {
        let src = "match p { Point { x: 0, .. } => 1, Point { .. } => 2 }\n\
                   print(mixed.4[0]);\nfor i in 0..n {}\n";
        assert_eq!(format(src).unwrap(), src);
    }

    #[test]
    fn task_type_brackets_stay_tight() {
        let src = "let t: List<Task<Int>> = [];\nfn f(a: Task<List<Task<Unit>>>) {}\n";
        assert_eq!(format(src).unwrap(), src);
    }

    #[test]
    fn closures_and_function_types() {
        let src = "let f: fn(Int, List<fn() -> Int>) -> Bool = |a, b: Int| -a < b;\n\
                   let g = || f(1)(2)[0](3);\nlet h = |x: Int| -> Int { return x; };\n\
                   let i = |a: Int| |b: Int| a || b;\n";
        assert_eq!(format(src).unwrap(), src);
        assert_eq!(f("map( xs,| x |-x );\n"), "map(xs, |x| -x);\n");
        assert_eq!(
            f("let f:fn( Int )->Int=| |3;\n"),
            "let f: fn(Int) -> Int = | | 3;\n"
        );
    }

    #[test]
    fn question_mark_binds_to_the_value_before_it() {
        let src = "fn f() -> Result<Int, String> {\n    let n = g()? - 1;\n    return Ok(pair()?.0 + rows()?[0]);\n}\n";
        assert_eq!(format(src).unwrap(), src);
        assert_eq!(f("let n = g() ? -1;\n"), "let n = g()? - 1;\n");
    }

    #[test]
    fn spacing_and_indentation() {
        let src = "fn  add(a:Int,b :Int)->Int{\nreturn a+b*2 ;\n}\nlet x=-1;let y = ! true;\nprint( add(1,2) );\n";
        let want = "fn add(a: Int, b: Int) -> Int {\n    return a + b * 2;\n}\nlet x = -1;\nlet y = !true;\nprint(add(1, 2));\n";
        // `let x=-1;let y` stay on one line: line breaks are the author's.
        assert_eq!(
            f(src),
            want.replace("let x = -1;\nlet y", "let x = -1; let y")
        );
    }

    #[test]
    fn generics_ranges_and_paths() {
        assert_eq!(
            f("let xs:List<List<Int>> =[1,2];for i in 0 .. 10 {print(m::f(i));}\n"),
            "let xs: List<List<Int>> = [1, 2]; for i in 0..10 { print(m::f(i)); }\n"
        );
        assert_eq!(
            f("let a=1<2;let b = 3 > 2;\n"),
            "let a = 1 < 2; let b = 3 > 2;\n"
        );
    }

    #[test]
    fn type_parameters_stay_tight() {
        assert_eq!(
            f("fn big < T : Shape+Named , U > (x:T,y:List<U>)->Option<T>{return Some(x);}\n"),
            "fn big<T: Shape + Named, U>(x: T, y: List<U>) -> Option<T> { return Some(x); }\n"
        );
    }

    #[test]
    fn generic_types_stay_tight() {
        assert_eq!(
            f("struct Pair < A,B >{first:A,second:B}\nimpl < A,B > Pair < A,B >{fn get(self)->m::Pair < A,B >{return self;}}\n"),
            "struct Pair<A, B> { first: A, second: B }\nimpl<A, B> Pair<A, B> { fn get(self) -> m::Pair<A, B> { return self; } }\n"
        );
        // comparisons keep their spaces
        assert_eq!(f("f(a<b,c>d);\n"), "f(a < b, c > d);\n");
    }

    #[test]
    fn comments_are_kept() {
        let src = "// head\n\n\n\nlet x = 1;   // trailing\n/* block */\nfn f() {\n// inner\nreturn;\n}\n// end\n";
        let want = "// head\n\nlet x = 1; // trailing\n/* block */\nfn f() {\n    // inner\n    return;\n}\n// end\n";
        assert_eq!(f(src), want);
    }

    #[test]
    fn multiline_calls_indent_once() {
        let src = "print(foo(\n1,\n2\n));\n";
        assert_eq!(f(src), "print(foo(\n    1,\n    2\n));\n");
    }

    #[test]
    fn blank_lines_collapse_and_trim() {
        assert_eq!(
            f("fn f() {\n\n\nlet a = 1;\n\n\nlet b = 2;\n\n}\n"),
            "fn f() {\n    let a = 1;\n\n    let b = 2;\n}\n"
        );
        assert_eq!(f("\n\nlet a = 1;\n\n\n"), "let a = 1;\n");
        assert_eq!(f(""), "");
        assert_eq!(
            f("let a = 1;\r\nlet b = 2;\r\n"),
            "let a = 1;\nlet b = 2;\n"
        );
    }

    #[test]
    fn is_idempotent_and_rejects_bad_lexing() {
        let src = "fn  f( x :Int )->Int{if x<1{return -x;}else{return x*2;}}\n";
        let once = f(src);
        assert_eq!(f(&once), once);
        assert!(matches!(
            format("let s = \"oops;\n"),
            Err(FormatError::Syntax(_))
        ));
    }

    #[test]
    fn tokens_are_never_glued_together() {
        // not valid programs, but formatting must not change their tokens
        for src in [
            ": :",
            "a ! = b",
            "x - > y",
            ". .",
            "1 . . 2",
            "a / / b\n",
            "1 . 0",
            "p.1.0",
        ] {
            let out = format(src).unwrap();
            assert_eq!(format(&out).unwrap(), out, "{src:?} -> {out:?}");
        }
        assert_eq!(f(": :"), ": :\n");
    }

    #[test]
    fn interpolated_strings_are_kept_as_written() {
        let src = "let s = \"a { x +  1 } {{b}} {\"c{d}\"}\";\nlet t=-1;\n";
        let out = f(src);
        assert!(out.contains("\"a { x +  1 } {{b}} {\"c{d}\"}\""), "{out}");
    }
}
