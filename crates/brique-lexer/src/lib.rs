//! Lexer. Total: any `&str` produces a token stream ending in `Eof`, plus
//! diagnostics for malformed input. It never panics.

use brique_diagnostics::{Diagnostic, Span};

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // keywords
    Let,
    Var,
    Const,
    Impl,
    Trait,
    Fn,
    Async,
    Await,
    Return,
    If,
    Else,
    While,
    For,
    In,
    Struct,
    Enum,
    Match,
    ColonColon,
    FatArrow,
    Pipe,
    DotDot,
    Import,
    Pub,
    Loop,
    Break,
    Continue,
    True,
    False,
    // literals / names
    Ident(String),
    Int(i64),
    /// An integer literal too large for `Int`; only a `UInt` can hold it.
    LargeInt(u64),
    Char(char),
    Float(f64),
    Str(String),
    /// A string literal with `{...}` holes.
    Interp(Vec<StrPart>),
    // punctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Dot,
    /// `?`: propagate the error of a `Result`.
    Question,
    Colon,
    Semi,
    Comma,
    Arrow,
    Assign,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    EqEq,
    BangEq,
    Bang,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    AmpAmp,
    PipePipe,
    Eof,
}

impl TokenKind {
    /// Human-readable description used in "expected X, found Y" messages.
    /// Equality that ignores where the tokens inside string holes sit.
    pub fn same_as(&self, other: &TokenKind) -> bool {
        match (self, other) {
            (TokenKind::Interp(a), TokenKind::Interp(b)) => {
                a.len() == b.len()
                    && a.iter().zip(b).all(|pair| match pair {
                        (StrPart::Lit(x), StrPart::Lit(y)) => x == y,
                        (StrPart::Code(x), StrPart::Code(y)) => {
                            x.len() == y.len()
                                && x.iter().zip(y).all(|(x, y)| x.kind.same_as(&y.kind))
                        }
                        _ => false,
                    })
            }
            _ => self == other,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            TokenKind::Let => "`let`".into(),
            TokenKind::Var => "`var`".into(),
            TokenKind::Const => "`const`".into(),
            TokenKind::Impl => "`impl`".into(),
            TokenKind::Trait => "`trait`".into(),
            TokenKind::Fn => "`fn`".into(),
            TokenKind::Return => "`return`".into(),
            TokenKind::Arrow => "`->`".into(),
            TokenKind::While => "`while`".into(),
            TokenKind::For => "`for`".into(),
            TokenKind::Struct => "`struct`".into(),
            TokenKind::Enum => "`enum`".into(),
            TokenKind::Match => "`match`".into(),
            TokenKind::ColonColon => "`::`".into(),
            TokenKind::FatArrow => "`=>`".into(),
            TokenKind::Pipe => "`|`".into(),
            TokenKind::In => "`in`".into(),
            TokenKind::DotDot => "`..`".into(),
            TokenKind::Import => "`import`".into(),
            TokenKind::Pub => "`pub`".into(),
            TokenKind::Loop => "`loop`".into(),
            TokenKind::Async => "`async`".into(),
            TokenKind::Await => "`await`".into(),
            TokenKind::Break => "`break`".into(),
            TokenKind::Continue => "`continue`".into(),
            TokenKind::PlusEq => "`+=`".into(),
            TokenKind::MinusEq => "`-=`".into(),
            TokenKind::StarEq => "`*=`".into(),
            TokenKind::SlashEq => "`/=`".into(),
            TokenKind::PercentEq => "`%=`".into(),
            TokenKind::If => "`if`".into(),
            TokenKind::Else => "`else`".into(),
            TokenKind::True => "`true`".into(),
            TokenKind::False => "`false`".into(),
            TokenKind::Ident(n) => format!("identifier `{n}`"),
            TokenKind::Int(n) => format!("integer `{n}`"),
            TokenKind::LargeInt(n) => format!("integer `{n}`"),
            TokenKind::Char(c) => format!("character {c:?}"),
            TokenKind::Float(n) => format!("float `{n:?}`"),
            TokenKind::Str(_) | TokenKind::Interp(_) => "string literal".into(),
            TokenKind::LParen => "`(`".into(),
            TokenKind::RParen => "`)`".into(),
            TokenKind::LBrace => "`{`".into(),
            TokenKind::RBrace => "`}`".into(),
            TokenKind::LBracket => "`[`".into(),
            TokenKind::RBracket => "`]`".into(),
            TokenKind::Dot => "`.`".into(),
            TokenKind::Question => "`?`".into(),
            TokenKind::Colon => "`:`".into(),
            TokenKind::Semi => "`;`".into(),
            TokenKind::Comma => "`,`".into(),
            TokenKind::Assign => "`=`".into(),
            TokenKind::EqEq => "`==`".into(),
            TokenKind::BangEq => "`!=`".into(),
            TokenKind::Bang => "`!`".into(),
            TokenKind::Lt => "`<`".into(),
            TokenKind::Le => "`<=`".into(),
            TokenKind::Gt => "`>`".into(),
            TokenKind::Ge => "`>=`".into(),
            TokenKind::Plus => "`+`".into(),
            TokenKind::Minus => "`-`".into(),
            TokenKind::Star => "`*`".into(),
            TokenKind::Slash => "`/`".into(),
            TokenKind::Percent => "`%`".into(),
            TokenKind::AmpAmp => "`&&`".into(),
            TokenKind::PipePipe => "`||`".into(),
            TokenKind::Eof => "end of file".into(),
        }
    }
}

/// One piece of a string literal that has holes.
#[derive(Debug, Clone, PartialEq)]
pub enum StrPart {
    /// Literal text, escapes already applied.
    Lit(String),
    /// The tokens of one `{...}` hole, followed by `}` and `Eof`.
    Code(Vec<Token>),
}

/// How deeply strings with holes may sit inside one another.
pub const MAX_STRING_NESTING: usize = 16;

enum HoleError {
    Unclosed,
    TooDeep,
}

/// Offset of the `}` closing a hole whose code starts at `from`. A hole cannot
/// span lines; strings inside it are skipped whole.
fn hole_end(src: &str, from: usize, depth: usize) -> Result<usize, HoleError> {
    let bytes = src.as_bytes();
    let mut i = from;
    let mut braces = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => break,
            b'{' => braces += 1,
            b'}' if braces == 0 => return Ok(i),
            b'}' => braces -= 1,
            b'"' => i = string_end(src, i + 1, depth)?,
            // a character: `'}'`, `'"'`, `'\\''`
            b'\'' => {
                let from = i + 1 + usize::from(bytes.get(i + 1) == Some(&b'\\'));
                let next = src.get(from..).and_then(|s| s.chars().next());
                let end = from + next.map_or(0, char::len_utf8);
                if bytes.get(end) == Some(&b'\'') {
                    i = end;
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err(HoleError::Unclosed)
}

/// What surrounds a text on several lines.
const LONG: &str = "\"\"\"";

/// Offset of the `"""` that closes a text whose inside starts at `from`.
fn long_end(src: &str, from: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'"' if src[i..].starts_with(LONG) => return Some(i),
            b'\\' | b'{' if bytes.get(i + 1) == Some(&bytes[i]) => i += 1,
            b'\\' if bytes.get(i + 1) == Some(&b'"') => i += 1,
            // a broken hole is reported later, as plain text
            b'{' => i = hole_end(src, i + 1, 1).unwrap_or(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Offset of the quote closing a string whose text starts at `from`.
fn string_end(src: &str, from: usize, depth: usize) -> Result<usize, HoleError> {
    let bytes = src.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => break,
            b'"' => return Ok(i),
            b'\\' if bytes.get(i + 1) != Some(&b'\n') => i += 1,
            b'{' if bytes.get(i + 1) == Some(&b'{') => i += 1,
            b'{' if depth >= MAX_STRING_NESTING => return Err(HoleError::TooDeep),
            b'{' => i = hole_end(src, i + 1, depth + 1)?,
            _ => {}
        }
        i += 1;
    }
    Err(HoleError::Unclosed)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Tokenize `src`. The returned vector always ends with an `Eof` token.
pub fn lex(src: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    lex_at(src, 0)
}

/// Like [`lex`], but every span is shifted by `base` bytes. Used when several
/// source files share one offset space (modules).
pub fn lex_at(src: &str, base: usize) -> (Vec<Token>, Vec<Diagnostic>) {
    lex_nested(src, base, 0)
}

fn lex_nested(src: &str, base: usize, depth: usize) -> (Vec<Token>, Vec<Diagnostic>) {
    let mut lx = Lexer {
        src,
        base,
        depth,
        no_holes_before: 0,
        pos: 0,
        tokens: Vec::new(),
        diags: Vec::new(),
    };
    lx.run();
    (lx.tokens, lx.diags)
}

struct Lexer<'a> {
    src: &'a str,
    base: usize,
    /// Number of string holes around the text being lexed.
    depth: usize,
    /// After a broken hole, `{` is plain text up to this offset (so a line full
    /// of them is not rescanned once per brace).
    no_holes_before: usize,
    pos: usize,
    tokens: Vec<Token>,
    diags: Vec<Diagnostic>,
}

impl Lexer<'_> {
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek2(&self) -> Option<char> {
        let mut it = self.src[self.pos..].chars();
        it.next();
        it.next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn push(&mut self, kind: TokenKind, start: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::new(self.base + start, self.base + self.pos),
        });
    }

    fn error(&mut self, msg: impl Into<String>, start: usize) -> &mut Diagnostic {
        self.diags.push(Diagnostic::error(
            msg,
            Span::new(self.base + start, self.base + self.pos),
        ));
        self.diags.last_mut().expect("just pushed")
    }

    fn run(&mut self) {
        while let Some(c) = self.peek() {
            let start = self.pos;
            match c {
                c if c.is_whitespace() => {
                    self.bump();
                }
                '/' if self.peek2() == Some('/') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                '/' if self.peek2() == Some('*') => self.block_comment(),
                c if c.is_alphabetic() || c == '_' => self.ident(),
                c if c.is_ascii_digit() => self.number(),
                '"' => self.string(),
                '\'' => self.character(),
                _ => self.punct(c, start),
            }
        }
        let end = self.src.len();
        self.tokens.push(Token {
            kind: TokenKind::Eof,
            span: Span::new(self.base + end, self.base + end),
        });
    }

    fn block_comment(&mut self) {
        let start = self.pos;
        self.bump();
        self.bump();
        loop {
            match self.peek() {
                None => {
                    self.error("unterminated block comment", start);
                    return;
                }
                Some('*') if self.peek2() == Some('/') => {
                    self.bump();
                    self.bump();
                    return;
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
    }

    fn ident(&mut self) {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || c == '_' {
                self.bump();
            } else {
                break;
            }
        }
        let text = &self.src[start..self.pos];
        let kind = match text {
            "let" => TokenKind::Let,
            "var" => TokenKind::Var,
            "const" => TokenKind::Const,
            "impl" => TokenKind::Impl,
            "trait" => TokenKind::Trait,
            "fn" => TokenKind::Fn,
            "return" => TokenKind::Return,
            "while" => TokenKind::While,
            "for" => TokenKind::For,
            "struct" => TokenKind::Struct,
            "import" => TokenKind::Import,
            "pub" => TokenKind::Pub,
            "enum" => TokenKind::Enum,
            "match" => TokenKind::Match,
            "in" => TokenKind::In,
            "loop" => TokenKind::Loop,
            "async" => TokenKind::Async,
            "await" => TokenKind::Await,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            t => TokenKind::Ident(t.to_string()),
        };
        self.push(kind, start);
    }

    /// Digits; with `separated`, one `_` may stand between two of them.
    fn digits(&mut self, separated: bool) {
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        while digit(self.peek()) || separated && self.peek() == Some('_') && digit(self.peek2()) {
            self.bump();
        }
    }

    fn number(&mut self) {
        let start = self.pos;
        // After a `.` (tuple field access: `t.0.1`) only plain integers are
        // lexed, so `0.1` is not mistaken for a float.
        let after_dot = matches!(self.tokens.last(), Some(t) if t.kind == TokenKind::Dot);
        self.digits(!after_dot);
        let mut is_float = false;
        if !after_dot
            && self.peek() == Some('.')
            && matches!(self.peek2(), Some(c) if c.is_ascii_digit())
        {
            self.bump();
            self.digits(true);
            is_float = true;
        }
        // Exponent: `e`/`E`, optional sign, at least one digit.
        if !after_dot && matches!(self.peek(), Some('e' | 'E')) {
            let mut ahead = self.src[self.pos..].chars().skip(1);
            let mut c = ahead.next();
            if matches!(c, Some('+' | '-')) {
                c = ahead.next();
            }
            if matches!(c, Some(d) if d.is_ascii_digit()) {
                self.bump();
                if matches!(self.peek(), Some('+' | '-')) {
                    self.bump();
                }
                self.digits(true);
                is_float = true;
            }
        }
        if matches!(self.peek(), Some(c) if c.is_alphabetic() || c == '_') {
            while matches!(self.peek(), Some(c) if c.is_alphanumeric() || c == '_') {
                self.bump();
            }
            let underscore = self.src[start..self.pos]
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'_');
            let d = self.error("invalid number literal: unexpected suffix", start);
            if underscore {
                d.notes
                    .push("one `_` may separate two digits, as in `1_000_000`".into());
            }
            self.push(TokenKind::Int(0), start);
            return;
        }
        let text = self.src[start..self.pos].replace('_', "");
        if is_float {
            match text.parse::<f64>() {
                Ok(f) if f.is_finite() => self.push(TokenKind::Float(f), start),
                _ => {
                    self.error("float literal is out of range for `Float`", start);
                    self.push(TokenKind::Float(0.0), start);
                }
            }
            return;
        }
        match text.parse::<i64>() {
            Ok(n) => self.push(TokenKind::Int(n), start),
            Err(_) => match text.parse::<u64>() {
                Ok(n) => self.push(TokenKind::LargeInt(n), start),
                Err(_) => {
                    self.error("integer literal is too large", start)
                        .notes
                        .push(format!("the largest integer is the `UInt` {}", u64::MAX));
                    self.push(TokenKind::Int(0), start);
                }
            },
        }
    }

    /// `'a'`, with the escapes of strings and `\\'`, or `\\u{E9}`.
    fn character(&mut self) {
        let start = self.pos;
        self.bump(); // opening quote
        let mut value = None;
        match self.peek() {
            None | Some('\n') => {}
            Some('\'') => {
                self.bump();
                self.error("empty character literal", start);
                self.push(TokenKind::Char('\0'), start);
                return;
            }
            Some('\\') => {
                self.bump();
                let escape = self.peek();
                if !matches!(escape, None | Some('\n')) {
                    self.bump();
                }
                value = match escape {
                    Some('n') => Some('\n'),
                    Some('t') => Some('\t'),
                    Some('r') => Some('\r'),
                    Some('0') => Some('\0'),
                    Some(c @ ('\\' | '\'' | '"')) => Some(c),
                    Some('u') => self.unicode_escape(start),
                    Some(c) if c != '\n' => {
                        self.error(format!("unknown escape sequence `\\{c}`"), start);
                        Some(c)
                    }
                    _ => None,
                };
            }
            Some(c) => {
                self.bump();
                value = Some(c);
            }
        }
        if self.peek() == Some('\'') {
            self.bump();
        } else {
            // up to the closing quote of this line, if there is one
            let line = self.src[self.pos..].split('\n').next().unwrap_or_default();
            let end = line.find('\'').map(|n| self.pos + n + 1);
            if let Some(end) = end {
                self.pos = end;
                self.error("a character literal holds exactly one character", start)
                    .notes
                    .push("write text between double quotes: \"..\"".to_string());
            } else {
                self.error("unterminated character literal", start);
            }
        }
        self.push(TokenKind::Char(value.unwrap_or('\0')), start);
    }

    /// `{E9}` after `\\u`.
    fn unicode_escape(&mut self, start: usize) -> Option<char> {
        let rest = &self.src[self.pos..];
        let code = rest.strip_prefix('{').and_then(|r| r.split_once('}'));
        let found = code.and_then(|(digits, _)| {
            let ok =
                (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
            let c = u32::from_str_radix(digits, 16)
                .ok()
                .and_then(char::from_u32);
            c.filter(|_| ok).map(|c| (c, digits.len() + 2))
        });
        match found {
            Some((c, length)) => {
                self.pos += length;
                Some(c)
            }
            None => {
                self.error("invalid character code: write `\\u{E9}`", start);
                None
            }
        }
    }

    fn string(&mut self) {
        if self.src[self.pos..].starts_with(LONG) {
            return self.long_string();
        }
        let start = self.pos;
        self.bump(); // opening quote
        let mut value = String::new();
        let mut parts = Vec::new();
        loop {
            match self.peek() {
                None | Some('\n') => {
                    self.error("unterminated string literal", start);
                    break;
                }
                Some('"') => {
                    self.bump();
                    break;
                }
                _ => self.text(&mut value, &mut parts),
            }
        }
        self.push_string(value, parts, start);
    }

    fn push_string(&mut self, value: String, mut parts: Vec<StrPart>, start: usize) {
        let kind = if parts.is_empty() {
            TokenKind::Str(value)
        } else {
            if !value.is_empty() {
                parts.push(StrPart::Lit(value));
            }
            TokenKind::Interp(parts)
        };
        self.push(kind, start);
    }

    /// A text on several lines. Both `"""` stand alone at the end and at the
    /// start of a line; the spaces before the second are taken off every line.
    fn long_string(&mut self) {
        let start = self.pos;
        self.pos += LONG.len();
        let Some(close) = long_end(self.src, self.pos) else {
            self.error("unterminated `\"\"\"` text", start);
            self.pos = self.src.len();
            self.push(TokenKind::Str(String::new()), start);
            return;
        };
        let after = close + LONG.len();
        let inside = &self.src[self.pos..close];
        let first = inside.find('\n').filter(|n| inside[..*n].trim().is_empty());
        let last = inside
            .rfind('\n')
            .filter(|n| inside[n + 1..].trim().is_empty());
        let (Some(first), Some(last)) = (first, last) else {
            self.pos = after;
            self.error(
                "the text between `\"\"\"` starts on the next line, and the last `\"\"\"` is alone before its line",
                start,
            );
            self.push(TokenKind::Str(String::new()), start);
            return;
        };
        let indent = &inside[last + 1..];
        let end = self.pos + last;
        self.pos += first + 1;
        let mut value = String::new();
        let mut parts = Vec::new();
        let mut line_start = true;
        while self.pos < end || line_start && self.pos == end {
            if line_start {
                line_start = false;
                let rest = &self.src[self.pos..end];
                let line = rest.split('\n').next().unwrap_or(rest);
                if line.trim().is_empty() {
                    self.pos += line.len();
                } else if line.starts_with(indent) {
                    self.pos += indent.len();
                } else {
                    let at = self.pos;
                    self.pos += line.len() - line.trim_start().len();
                    self.error(
                        "this line has less space before it than the last `\"\"\"`",
                        at,
                    );
                }
                continue;
            }
            match self.peek() {
                Some('\n') => {
                    self.bump();
                    value.push('\n');
                    line_start = true;
                }
                // the same text, whatever the system that saved the file
                Some('\r') if self.peek2() == Some('\n') => {
                    self.bump();
                }
                Some('\\') if matches!(self.peek2(), Some('\n' | '\r')) => {
                    let at = self.pos;
                    self.bump();
                    self.error("a `\\` cannot end a line", at);
                }
                _ => self.text(&mut value, &mut parts),
            }
        }
        self.pos = after;
        self.push_string(value, parts, start);
    }

    /// One character, escape or hole of a text.
    fn text(&mut self, value: &mut String, parts: &mut Vec<StrPart>) {
        match self.peek() {
            None => {}
            Some(c @ ('{' | '}')) if self.peek2() == Some(c) => {
                self.bump();
                self.bump();
                value.push(c);
            }
            Some('{') => self.hole(value, parts),
            Some('}') => {
                let brace = self.pos;
                self.bump();
                self.error(
                    "unmatched `}` in a string (write `}}` for a literal brace)",
                    brace,
                );
            }
            Some('\\') => {
                let esc_start = self.pos;
                self.bump();
                match self.peek() {
                    Some('n') => {
                        self.bump();
                        value.push('\n');
                    }
                    Some('t') => {
                        self.bump();
                        value.push('\t');
                    }
                    Some('r') => {
                        self.bump();
                        value.push('\r');
                    }
                    Some('0') => {
                        self.bump();
                        value.push('\0');
                    }
                    Some('\\') => {
                        self.bump();
                        value.push('\\');
                    }
                    Some('"') => {
                        self.bump();
                        value.push('"');
                    }
                    Some(c) if c != '\n' => {
                        self.bump();
                        self.error(format!("unknown escape sequence `\\{c}`"), esc_start);
                    }
                    _ => {
                        // backslash at the end of a line or file: the caller reports it
                    }
                }
            }
            Some(c) => {
                self.bump();
                value.push(c);
            }
        }
    }

    /// `{code}` inside a string.
    fn hole(&mut self, value: &mut String, parts: &mut Vec<StrPart>) {
        let open = self.pos;
        self.bump(); // `{`
        if open < self.no_holes_before {
            return;
        }
        let end = match hole_end(self.src, self.pos, self.depth + 1) {
            Ok(end) => end,
            Err(why) => {
                self.no_holes_before = self.src[open..]
                    .find('\n')
                    .map_or(self.src.len(), |n| open + n);
                let message = match why {
                    HoleError::Unclosed => {
                        "unterminated `{` in a string (write `{{` for a literal brace)".to_string()
                    }
                    HoleError::TooDeep => {
                        format!("strings are nested too deeply (limit is {MAX_STRING_NESTING})")
                    }
                };
                self.error(message, open);
                return;
            }
        };
        let code = &self.src[self.pos..end];
        if code.trim().is_empty() {
            self.pos = end + 1;
            self.error(
                "empty `{}` in a string (write `{{}}` for literal braces)",
                open,
            );
            return;
        }
        let (mut tokens, diags) = lex_nested(code, self.base + self.pos, self.depth + 1);
        self.diags.extend(diags);
        // Ending on `}` makes the parser's messages name what is really there.
        if let Some(eof) = tokens.pop() {
            let at = eof.span.start;
            tokens.push(Token {
                kind: TokenKind::RBrace,
                span: Span::new(at, at + 1),
            });
            tokens.push(eof);
        }
        if !value.is_empty() {
            parts.push(StrPart::Lit(std::mem::take(value)));
        }
        parts.push(StrPart::Code(tokens));
        self.pos = end + 1;
    }

    fn punct(&mut self, c: char, start: usize) {
        fn lx_peek_is(lx: &Lexer<'_>, c: char) -> bool {
            lx.peek() == Some(c)
        }
        self.bump();
        let two = |lx: &mut Self, next: char, yes: TokenKind, no: Option<TokenKind>| {
            if lx.peek() == Some(next) {
                lx.bump();
                Some(yes)
            } else {
                no
            }
        };
        let kind = match c {
            '(' => Some(TokenKind::LParen),
            ')' => Some(TokenKind::RParen),
            '{' => Some(TokenKind::LBrace),
            '}' => Some(TokenKind::RBrace),
            '[' => Some(TokenKind::LBracket),
            ']' => Some(TokenKind::RBracket),
            '.' => two(self, '.', TokenKind::DotDot, Some(TokenKind::Dot)),
            ':' => two(self, ':', TokenKind::ColonColon, Some(TokenKind::Colon)),
            ';' => Some(TokenKind::Semi),
            '?' => Some(TokenKind::Question),
            ',' => Some(TokenKind::Comma),
            '+' => two(self, '=', TokenKind::PlusEq, Some(TokenKind::Plus)),
            '-' if self.peek() == Some('>') => {
                self.bump();
                Some(TokenKind::Arrow)
            }
            '-' => two(self, '=', TokenKind::MinusEq, Some(TokenKind::Minus)),
            '*' => two(self, '=', TokenKind::StarEq, Some(TokenKind::Star)),
            '/' => two(self, '=', TokenKind::SlashEq, Some(TokenKind::Slash)),
            '%' => two(self, '=', TokenKind::PercentEq, Some(TokenKind::Percent)),
            '=' => {
                if lx_peek_is(self, '>') {
                    self.bump();
                    Some(TokenKind::FatArrow)
                } else {
                    two(self, '=', TokenKind::EqEq, Some(TokenKind::Assign))
                }
            }
            '!' => two(self, '=', TokenKind::BangEq, Some(TokenKind::Bang)),
            '<' => two(self, '=', TokenKind::Le, Some(TokenKind::Lt)),
            '>' => two(self, '=', TokenKind::Ge, Some(TokenKind::Gt)),
            '&' => {
                let k = two(self, '&', TokenKind::AmpAmp, None);
                if k.is_none() {
                    self.error("unexpected character `&`", start)
                        .notes
                        .push("did you mean `&&`?".into());
                }
                k
            }
            '|' => two(self, '|', TokenKind::PipePipe, Some(TokenKind::Pipe)),
            other => {
                self.error(format!("unexpected character `{other}`"), start);
                None
            }
        };
        if let Some(k) = kind {
            self.push(k, start);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        let (t, d) = lex(src);
        assert!(d.is_empty(), "unexpected diagnostics: {d:?}");
        t.into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn texts_on_several_lines() {
        let text = |src: &str| match &kinds(src)[0] {
            TokenKind::Str(s) => s.clone(),
            k => panic!("{k:?}"),
        };
        let q = "\"\"\"";
        assert_eq!(
            text(&format!("{q}\n  a\n    b \"c\"\n\n  d\n  {q}")),
            "a\n  b \"c\"\n\nd"
        );
        assert_eq!(text(&format!("{q}\r\n  a\r\n  b\r\n  {q}")), "a\nb");
        assert_eq!(text(&format!("{q}\n{q}")), "");
        assert_eq!(text(&format!("{q}\n\n{q}")), "");
        assert_eq!(text(&format!("{q}\n\n\n{q}")), "\n");
        let escapes = format!("{q}\n{{{{a}}}}\\n\\\"\"\"b\n{q}");
        assert_eq!(text(&escapes), "{a}\n\"\"\"b");
        let k = kinds(&format!("{q}\n  a {{f(\"}}}}\")}}\n  b\n  {q};"));
        let TokenKind::Interp(parts) = &k[0] else {
            panic!("{k:?}")
        };
        assert_eq!(parts[0], StrPart::Lit("a ".into()));
        assert_eq!(parts[2], StrPart::Lit("\nb".into()));
        assert_eq!(k[1], TokenKind::Semi);
        for (bad, why) in [
            (format!("{q}a\n{q}"), "starts on the next line"),
            (format!("{q}\na{q}"), "alone before its line"),
            (format!("{q}{q}"), "starts on the next line"),
            (format!("{q}\na"), "unterminated"),
            (format!("{q}\n a\n  {q}"), "less space"),
            (format!("{q}\na\\\n{q}"), "cannot end a line"),
            (format!("{q}\n{{a\n{q}"), "unterminated `{`"),
            (format!("{q}\n}}\n{q}"), "unmatched `}`"),
            (format!("{q}\n\\q\n{q}"), "unknown escape"),
        ] {
            let (_, d) = lex(&bad);
            assert!(d.iter().any(|d| d.message.contains(why)), "{bad}: {d:?}");
        }
    }

    #[test]
    fn lexes_the_vertical_slice_header() {
        let k = kinds("let answer: Int = 40 + 2;");
        assert_eq!(
            k,
            vec![
                TokenKind::Let,
                TokenKind::Ident("answer".into()),
                TokenKind::Colon,
                TokenKind::Ident("Int".into()),
                TokenKind::Assign,
                TokenKind::Int(40),
                TokenKind::Plus,
                TokenKind::Int(2),
                TokenKind::Semi,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn operators_prefer_longest_match() {
        let k = kinds("== != <= >= && || = ! < >");
        assert_eq!(
            k,
            vec![
                TokenKind::EqEq,
                TokenKind::BangEq,
                TokenKind::Le,
                TokenKind::Ge,
                TokenKind::AmpAmp,
                TokenKind::PipePipe,
                TokenKind::Assign,
                TokenKind::Bang,
                TokenKind::Lt,
                TokenKind::Gt,
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn string_escapes() {
        let k = kinds(r#""a\n\t\"\\b""#);
        assert_eq!(k[0], TokenKind::Str("a\n\t\"\\b".into()));
    }

    #[test]
    fn comments_are_skipped() {
        let k = kinds("1 // line\n/* block\n comment */ 2");
        assert_eq!(
            k,
            vec![TokenKind::Int(1), TokenKind::Int(2), TokenKind::Eof]
        );
    }

    #[test]
    fn declaration_keywords() {
        let k = kinds("trait impl const");
        assert_eq!(k[0], TokenKind::Trait);
        assert_eq!(k[1], TokenKind::Impl);
        assert_eq!(k[2], TokenKind::Const);
    }

    #[test]
    fn loop_keywords_and_compound_assignment_tokens() {
        let k = kinds("var while loop break continue += -= *= /= %= = == + - * / %");
        assert_eq!(
            k,
            vec![
                TokenKind::Var,
                TokenKind::While,
                TokenKind::Loop,
                TokenKind::Break,
                TokenKind::Continue,
                TokenKind::PlusEq,
                TokenKind::MinusEq,
                TokenKind::StarEq,
                TokenKind::SlashEq,
                TokenKind::PercentEq,
                TokenKind::Assign,
                TokenKind::EqEq,
                TokenKind::Plus,
                TokenKind::Minus,
                TokenKind::Star,
                TokenKind::Slash,
                TokenKind::Percent,
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn function_tokens() {
        let k = kinds("fn f(a: Int) -> Int { return a - -1 -> }");
        assert!(k.contains(&TokenKind::Fn));
        assert!(k.contains(&TokenKind::Return));
        assert_eq!(k.iter().filter(|t| **t == TokenKind::Arrow).count(), 2);
        // `a - -1` must stay two minus signs, not an arrow or `-=`
        assert_eq!(k.iter().filter(|t| **t == TokenKind::Minus).count(), 2);
    }

    #[test]
    fn comments_are_not_confused_with_slash_eq() {
        let k = kinds("a /= 2; // c\nb /* x */ /= 3");
        assert_eq!(
            k.iter().filter(|t| **t == TokenKind::SlashEq).count(),
            2,
            "{k:?}"
        );
    }

    #[test]
    fn unicode_identifiers_and_strings() {
        let k = kinds("let café = \"héllo ✓\";");
        assert_eq!(k[1], TokenKind::Ident("café".into()));
        assert_eq!(k[3], TokenKind::Str("héllo ✓".into()));
    }

    #[test]
    fn spans_are_byte_offsets() {
        let (t, _) = lex("ab  cd");
        assert_eq!(t[0].span, Span::new(0, 2));
        assert_eq!(t[1].span, Span::new(4, 6));
        assert_eq!(t[2].span, Span::new(6, 6));
    }

    #[test]
    fn integer_limits() {
        assert_eq!(kinds("9223372036854775807")[0], TokenKind::Int(i64::MAX));
        // left to the checker: a `UInt` can hold it
        assert_eq!(
            kinds("9223372036854775808")[0],
            TokenKind::LargeInt(1 << 63)
        );
        let (_, d) = lex("18446744073709551616");
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("too large"));
    }

    #[test]
    fn reports_unterminated_string() {
        let (t, d) = lex("\"abc\nlet");
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("unterminated string"));
        // lexing continues on the next line
        assert!(t.iter().any(|t| t.kind == TokenKind::Let));
    }

    #[test]
    fn reports_unterminated_block_comment() {
        let (_, d) = lex("/* never closed");
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("unterminated block comment"));
    }

    #[test]
    fn reports_bad_escape_and_continues() {
        let (t, d) = lex(r#""a\qb""#);
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("unknown escape"));
        assert_eq!(t[0].kind, TokenKind::Str("ab".into()));
    }

    #[test]
    fn reports_unknown_characters() {
        let (_, d) = lex("let x = 1 @ 2; &");
        let msgs: Vec<_> = d.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(msgs.len(), 2);
        assert!(msgs[0].contains('@'));
        assert!(d[1].notes[0].contains("&&"));
    }

    #[test]
    fn float_literals() {
        for (src, want) in [
            ("1.5", 1.5),
            ("0.25", 0.25),
            ("10.0", 10.0),
            ("1e3", 1000.0),
            ("2.5e-2", 0.025),
            ("1E+2", 100.0),
            ("6.25", 6.25),
        ] {
            assert_eq!(kinds(src)[0], TokenKind::Float(want), "{src}");
        }
        // an integer followed by `.` and a non-digit is not a float
        let k = kinds("1.x");
        assert_eq!(k[0], TokenKind::Int(1));
        assert_eq!(k[1], TokenKind::Dot);
    }

    #[test]
    fn brackets_dot_and_tuple_field_chains() {
        let k = kinds("a[0] t.0.1 [1, 2]");
        assert_eq!(
            k,
            vec![
                TokenKind::Ident("a".into()),
                TokenKind::LBracket,
                TokenKind::Int(0),
                TokenKind::RBracket,
                TokenKind::Ident("t".into()),
                TokenKind::Dot,
                TokenKind::Int(0),
                TokenKind::Dot,
                TokenKind::Int(1),
                TokenKind::LBracket,
                TokenKind::Int(1),
                TokenKind::Comma,
                TokenKind::Int(2),
                TokenKind::RBracket,
                TokenKind::Eof
            ]
        );
        // a real float is still a float when no `.` precedes it
        assert_eq!(kinds("0.1")[0], TokenKind::Float(0.1));
    }

    #[test]
    fn float_literal_errors() {
        let (_, d) = lex("1e999");
        assert!(d[0].message.contains("out of range"));
        let (_, d) = lex("12abc");
        assert!(d[0].message.contains("invalid number"));
        let (_, d) = lex("1.5abc");
        assert!(d[0].message.contains("invalid number"));
        let (_, d) = lex("2e");
        assert!(d[0].message.contains("invalid number"));
    }

    #[test]
    fn never_panics_on_prefixes_of_tricky_input() {
        let src = "let s = \"é\\\"\\n\" /* c */ // x\n if a >= 1 && b || !c { 💥 }";
        for end in 0..=src.len() {
            if src.is_char_boundary(end) {
                let (t, _) = lex(&src[..end]);
                assert_eq!(t.last().map(|t| &t.kind), Some(&TokenKind::Eof));
            }
        }
    }

    #[test]
    fn for_in_and_ranges() {
        assert_eq!(
            kinds("for i in 0..10 1..x t.0 1.5"),
            vec![
                TokenKind::For,
                TokenKind::Ident("i".into()),
                TokenKind::In,
                TokenKind::Int(0),
                TokenKind::DotDot,
                TokenKind::Int(10),
                TokenKind::Int(1),
                TokenKind::DotDot,
                TokenKind::Ident("x".into()),
                TokenKind::Ident("t".into()),
                TokenKind::Dot,
                TokenKind::Int(0),
                TokenKind::Float(1.5),
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn enum_match_tokens() {
        assert_eq!(
            kinds("enum match A::B x: y => | ||"),
            vec![
                TokenKind::Enum,
                TokenKind::Match,
                TokenKind::Ident("A".into()),
                TokenKind::ColonColon,
                TokenKind::Ident("B".into()),
                TokenKind::Ident("x".into()),
                TokenKind::Colon,
                TokenKind::Ident("y".into()),
                TokenKind::FatArrow,
                TokenKind::Pipe,
                TokenKind::PipePipe,
                TokenKind::Eof
            ]
        );
        // `=` followed by `=`/`>` stay distinct
        assert_eq!(
            kinds("= == =>"),
            vec![
                TokenKind::Assign,
                TokenKind::EqEq,
                TokenKind::FatArrow,
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn strings_with_holes() {
        let k = kinds(r#""a{x}b""#);
        let TokenKind::Interp(parts) = &k[0] else {
            panic!("{k:?}")
        };
        assert_eq!(parts.len(), 3);
        assert_eq!(kinds(r#""{{}}""#)[0], TokenKind::Str("{}".into()));
        assert!(kinds(r#""{m["}}"]}""#)[0].same_as(&kinds(r#""{ m[ "}}" ] }""#)[0]));
    }

    #[test]
    fn broken_holes_are_reported_quickly() {
        for src in [
            "\"{".repeat(100_000),
            "{a".repeat(100_000) + "\"",
            format!("\"{}", "{a".repeat(100_000)),
            "\"{".repeat(40) + &"}\"".repeat(40),
            "\"}".repeat(1_000),
        ] {
            let (tokens, diags) = lex(&src);
            assert!(!diags.is_empty());
            assert_eq!(tokens.last().map(|t| &t.kind), Some(&TokenKind::Eof));
        }
    }
}
