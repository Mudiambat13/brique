//! JSON (RFC 8259) and the built-in enum `Json`.
//!
//! A text may come from anywhere: whatever is wrong with it is an `Err`.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::rc::Rc;

use brique_types::JsonFn;

use crate::library::{fault, mismatch, Fault, Stack};
use crate::{EnumVal, Key, RuntimeErrorKind, Value};

/// Lists and objects inside one another. Reading and writing recurse.
const MAX_DEPTH: usize = 200;

/// The variants of `Json`, in the order of [`brique_types::JSON_VARIANTS`].
pub(crate) mod variant {
    pub const NULL: u8 = 0;
    pub const BOOL: u8 = 1;
    pub const INT: u8 = 2;
    pub const FLOAT: u8 = 3;
    pub const TEXT: u8 = 4;
    pub const LIST: u8 = 5;
    pub const OBJECT: u8 = 6;
}

/// A `Json`, which the program defines as `def`.
pub(crate) fn make(def: u32, variant: u8, value: Option<Value>) -> Value {
    Value::Enum(Rc::new(EnumVal {
        def,
        variant,
        fields: value.into_iter().collect(),
    }))
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    /// The definition of `Json` in the program.
    def: u32,
    max_len: usize,
}

impl Reader<'_> {
    fn make(&self, variant: u8, value: Option<Value>) -> Value {
        make(self.def, variant, value)
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    /// The next character, for a message.
    fn found(&self) -> String {
        match self.text[self.at..].chars().next() {
            Some(c) => format!("{c:?}"),
            None => "the end".into(),
        }
    }

    fn word(&mut self, word: &str, value: Value) -> Result<Value, String> {
        if !self.text[self.at..].starts_with(word) {
            return Err(format!("expected a value, found {}", self.found()));
        }
        self.at += word.len();
        Ok(value)
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err(format!("more than {MAX_DEPTH} lists or objects deep"));
        }
        self.space();
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.list(depth),
            Some(b'"') => {
                let t = self.string()?;
                Ok(self.make(variant::TEXT, Some(Value::Str(Rc::from(t)))))
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't') => self.word("true", self.make(variant::BOOL, Some(Value::Bool(true)))),
            Some(b'f') => self.word("false", self.make(variant::BOOL, Some(Value::Bool(false)))),
            _ => self.word("null", self.make(variant::NULL, None)),
        }
    }

    /// After an element: is there another one?
    fn more(&mut self, close: u8) -> Result<bool, String> {
        self.space();
        match self.peek() {
            Some(b',') => {
                self.at += 1;
                Ok(true)
            }
            Some(c) if c == close => {
                self.at += 1;
                Ok(false)
            }
            _ => Err(format!(
                "expected `,` or `{}`, found {}",
                char::from(close),
                self.found()
            )),
        }
    }

    /// After `[` or `{`: is it already closed?
    fn empty(&mut self, close: u8) -> bool {
        self.at += 1;
        self.space();
        let closed = self.peek() == Some(close);
        self.at += usize::from(closed);
        closed
    }

    fn room(&self, len: usize) -> Result<(), String> {
        if len >= self.max_len {
            return Err(format!("more than {} elements", self.max_len));
        }
        Ok(())
    }

    fn list(&mut self, depth: usize) -> Result<Value, String> {
        let mut items = Vec::new();
        if !self.empty(b']') {
            loop {
                self.room(items.len())?;
                items.push(self.value(depth + 1)?);
                if !self.more(b']')? {
                    break;
                }
            }
        }
        Ok(self.make(variant::LIST, Some(Value::List(Rc::new(items)))))
    }

    fn object(&mut self, depth: usize) -> Result<Value, String> {
        let mut fields = BTreeMap::new();
        if !self.empty(b'}') {
            loop {
                self.room(fields.len())?;
                self.space();
                if self.peek() != Some(b'"') {
                    return Err(format!("expected a name in quotes, found {}", self.found()));
                }
                let name = self.string()?;
                self.space();
                if self.peek() != Some(b':') {
                    return Err(format!("expected `:`, found {}", self.found()));
                }
                self.at += 1;
                // the last one wins, as in most languages
                let value = self.value(depth + 1)?;
                fields.insert(Key::Str(Rc::from(name)), value);
                if !self.more(b'}')? {
                    break;
                }
            }
        }
        Ok(self.make(variant::OBJECT, Some(Value::Map(Rc::new(fields)))))
    }

    fn digits(&mut self) -> Result<(), String> {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        if self.at == start {
            return Err(format!("expected a digit, found {}", self.found()));
        }
        Ok(())
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.at;
        self.at += usize::from(self.peek() == Some(b'-'));
        if self.peek() == Some(b'0') {
            self.at += 1;
            if matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("a number cannot start with 0".into());
            }
        } else {
            self.digits()?;
        }
        let mut whole = true;
        if self.peek() == Some(b'.') {
            whole = false;
            self.at += 1;
            self.digits()?;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            whole = false;
            self.at += 1;
            self.at += usize::from(matches!(self.peek(), Some(b'+' | b'-')));
            self.digits()?;
        }
        let text = &self.text[start..self.at];
        if whole {
            if let Ok(n) = text.parse() {
                return Ok(self.make(variant::INT, Some(Value::Int(n))));
            }
        }
        match text.parse::<f64>() {
            Ok(x) if x.is_finite() => Ok(self.make(variant::FLOAT, Some(Value::Float(x)))),
            _ => Err("this number is too large".into()),
        }
    }

    fn hex(&mut self) -> Result<u32, String> {
        let digits = self.text.as_bytes().get(self.at..self.at + 4);
        let digits = digits.filter(|d| d.iter().all(u8::is_ascii_hexdigit));
        let n = digits
            .and_then(|d| std::str::from_utf8(d).ok())
            .and_then(|d| u32::from_str_radix(d, 16).ok())
            .ok_or("`\\u` needs 4 hexadecimal digits")?;
        self.at += 4;
        Ok(n)
    }

    /// After `\u`. Characters above 0xFFFF are written as two of them.
    fn unicode(&mut self) -> Result<char, String> {
        let first = self.hex()?;
        let code = if (0xD800..0xDC00).contains(&first) && self.text[self.at..].starts_with("\\u") {
            self.at += 2;
            let second = self.hex()?;
            if !(0xDC00..0xE000).contains(&second) {
                return Err("half a character after `\\u`".into());
            }
            0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
        } else {
            first
        };
        char::from_u32(code).ok_or_else(|| "half a character after `\\u`".into())
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            // as much as possible at once
            let rest = &self.text[self.at..];
            let plain = rest
                .bytes()
                .position(|b| b == b'"' || b == b'\\' || b < b' ')
                .unwrap_or(rest.len());
            out.push_str(&rest[..plain]);
            self.at += plain;
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    let c = self.peek();
                    out.push(match c {
                        Some(b'"' | b'\\' | b'/') => char::from(c.unwrap_or(b'/')),
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'u') => {
                            self.at += 1;
                            out.push(self.unicode()?);
                            continue;
                        }
                        _ => return Err(format!("unknown escape: `\\` then {}", self.found())),
                    });
                    self.at += 1;
                }
                None => return Err("the closing `\"` of a text is missing".into()),
                Some(_) => {
                    return Err(format!("{} must be escaped in a text", self.found()));
                }
            }
        }
    }
}

fn read(text: &str, def: u32, max_len: usize) -> Result<Value, String> {
    let mut r = Reader {
        text,
        at: 0,
        def,
        max_len,
    };
    let result = r.value(1).and_then(|v| {
        r.space();
        if r.at < text.len() {
            return Err(format!("expected the end, found {}", r.found()));
        }
        Ok(v)
    });
    result.map_err(|why| {
        let before = &text[..r.at];
        let line = before.matches('\n').count() + 1;
        let column = before.chars().rev().take_while(|c| *c != '\n').count() + 1;
        format!("line {line}, column {column}: {why}")
    })
}

pub(crate) fn parts(v: &Value) -> Result<(u8, Option<&Value>), Fault> {
    match v {
        Value::Enum(e) => Ok((e.variant, e.fields.first())),
        _ => Err(mismatch("expected a Json")),
    }
}

struct Writer {
    out: String,
    pretty: bool,
    max_len: usize,
}

impl Writer {
    fn text(&mut self, t: &str) {
        self.out.push('"');
        for c in t.chars() {
            match c {
                '"' => self.out.push_str("\\\""),
                '\\' => self.out.push_str("\\\\"),
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\t' => self.out.push_str("\\t"),
                c if c < ' ' => {
                    let _ = write!(self.out, "\\u{:04x}", u32::from(c));
                }
                c => self.out.push(c),
            }
        }
        self.out.push('"');
    }

    fn line(&mut self, depth: usize) {
        if self.pretty {
            self.out.push('\n');
            for _ in 1..depth {
                self.out.push_str("  ");
            }
        }
    }

    /// `false` when the text is too long.
    fn value(&mut self, v: &Value, depth: usize) -> Result<bool, Fault> {
        if depth > MAX_DEPTH {
            return Err(fault(
                RuntimeErrorKind::Io,
                format!("a `Json` more than {MAX_DEPTH} lists or objects deep cannot be written"),
            ));
        }
        match parts(v)? {
            (variant::BOOL, Some(Value::Bool(b))) => {
                let _ = write!(self.out, "{b}");
            }
            (variant::INT, Some(Value::Int(n))) => {
                let _ = write!(self.out, "{n}");
            }
            (variant::FLOAT, Some(Value::Float(x))) if x.is_finite() => {
                let _ = write!(self.out, "{x:?}");
            }
            // JSON has neither infinity nor "not a number"
            (variant::NULL, _) | (variant::FLOAT, Some(Value::Float(_))) => {
                self.out.push_str("null");
            }
            (variant::TEXT, Some(Value::Str(t))) => self.text(t),
            (variant::LIST, Some(Value::List(items))) => {
                self.out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.out.push(',');
                    }
                    self.line(depth + 1);
                    if !self.value(item, depth + 1)? {
                        return Ok(false);
                    }
                }
                if !items.is_empty() {
                    self.line(depth);
                }
                self.out.push(']');
            }
            (variant::OBJECT, Some(Value::Map(fields))) => {
                self.out.push('{');
                for (i, (name, item)) in fields.iter().enumerate() {
                    let Key::Str(name) = name else {
                        return Err(mismatch("expected a text as a key"));
                    };
                    if i > 0 {
                        self.out.push(',');
                    }
                    self.line(depth + 1);
                    self.text(name);
                    self.out.push_str(if self.pretty { ": " } else { ":" });
                    if !self.value(item, depth + 1)? {
                        return Ok(false);
                    }
                }
                if !fields.is_empty() {
                    self.line(depth);
                }
                self.out.push('}');
            }
            _ => return Err(mismatch("expected a Json")),
        }
        Ok(self.out.len() <= self.max_len)
    }
}

fn kind(variant: u8) -> &'static str {
    match variant {
        variant::NULL => "null",
        variant::BOOL => "a Bool",
        variant::INT => "an Int",
        variant::FLOAT => "a Float",
        variant::TEXT => "a Text",
        variant::LIST => "a List",
        _ => "an Object",
    }
}

/// What is at `path`, as in `list.0.name`; an empty path is `v` itself.
fn find<'v>(v: &'v Value, path: &str) -> Result<Result<&'v Value, String>, Fault> {
    let mut v = v;
    if path.is_empty() {
        return Ok(Ok(v));
    }
    let mut done = 0;
    for part in path.split('.') {
        let here = match path[..done].trim_end_matches('.') {
            "" => "the value".to_string(),
            p => format!("`{p}`"),
        };
        let next = match parts(v)? {
            (variant::OBJECT, Some(Value::Map(m))) => m.get(&Key::Str(Rc::from(part))),
            (variant::LIST, Some(Value::List(items))) => {
                let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
                if !digits {
                    return Ok(Err(format!("{here} is a List: `{part}` is not a number")));
                }
                let item = part.parse().ok().and_then(|i: usize| items.get(i));
                if item.is_none() {
                    let n = items.len();
                    return Ok(Err(format!("{here} has {n} elements: there is no {part}")));
                }
                item
            }
            (k, _) => {
                return Ok(Err(format!("{here} is {}: it has no `{part}`", kind(k))));
            }
        };
        match next {
            Some(n) => v = n,
            None => return Ok(Err(format!("{here} has no `{part}`"))),
        }
        done += part.len() + 1;
    }
    Ok(Ok(v))
}

impl Stack<'_> {
    /// The functions about JSON (`JSON` instruction); `def` is the definition of
    /// `Json` in the program.
    pub fn json_call(&mut self, f: JsonFn, def: u32) -> Result<(), Fault> {
        let wanted = match f {
            JsonFn::SqliteQuery | JsonFn::SqliteRun => return self.sqlite_call(f, def),
            JsonFn::Parse => {
                let text = self.pop_str()?;
                let r = read(&text, def, self.bounds.max_collection_len);
                self.push_result(r.map_err(|e| format!("not correct JSON, {e}")));
                return Ok(());
            }
            JsonFn::Text | JsonFn::Pretty => {
                let v = self.pop()?;
                let mut w = Writer {
                    out: String::new(),
                    pretty: f == JsonFn::Pretty,
                    max_len: self.bounds.max_string_len,
                };
                if !w.value(&v, 1)? {
                    return Err(self.bounds.string_too_long());
                }
                self.stack.push(Value::Str(Rc::from(w.out)));
                return Ok(());
            }
            JsonFn::Get => None,
            JsonFn::Bool => Some(variant::BOOL),
            JsonFn::Int => Some(variant::INT),
            JsonFn::Float => Some(variant::FLOAT),
            JsonFn::String => Some(variant::TEXT),
            JsonFn::List => Some(variant::LIST),
        };
        let path = self.pop_str()?;
        let v = self.pop()?;
        let found = match (find(&v, &path)?, wanted) {
            (Err(why), _) => Err(why),
            (Ok(v), None) => Ok(v.clone()),
            (Ok(v), Some(wanted)) => match parts(v)? {
                (k, Some(value)) if k == wanted => Ok(value.clone()),
                // a service writes `20` as well as `20.5`
                (variant::INT, Some(Value::Int(n))) if wanted == variant::FLOAT => {
                    Ok(Value::Float(*n as f64))
                }
                (k, _) => {
                    let place = if path.is_empty() {
                        "the value".to_string()
                    } else {
                        format!("`{path}`")
                    };
                    Err(format!("{place} is {}, not {}", kind(k), kind(wanted)))
                }
            },
        };
        self.push_result(found);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(v: &Value, pretty: bool) -> String {
        let mut w = Writer {
            out: String::new(),
            pretty,
            max_len: 10_000,
        };
        assert!(w.value(v, 1).unwrap_or_else(|_| panic!("cannot write")));
        w.out
    }

    #[test]
    fn correct_texts() {
        for (text, want) in [
            ("null", "null"),
            (" [ ] ", "[]"),
            ("{}", "{}"),
            ("[1, -2, 0, -0]", "[1,-2,0,0]"),
            (
                "[1.0,2.5e3,1E-2,9223372036854775807]",
                "[1.0,2500.0,0.01,9223372036854775807]",
            ),
            ("9223372036854775808", "9.223372036854776e18"),
            (
                r#"{"b":[true,false],"a":{"b":null},"b":1}"#,
                r#"{"a":{"b":null},"b":1}"#,
            ),
            (
                r#""\u00e9 \ud83d\ude00 \" \\ \/ \b\f\n\r\t é""#,
                "\"é 😀 \\\" \\\\ / \\u0008\\u000c\\n\\r\\t é\"",
            ),
        ] {
            let v = read(text, 2, 100).unwrap_or_else(|e| panic!("{text}: {e}"));
            let out = write(&v, false);
            assert_eq!(out, want);
            // what was written is read again the same
            let again = read(&out, 2, 100).unwrap();
            assert_eq!(write(&again, false), out);
            assert_eq!(write(&read(&write(&v, true), 2, 100).unwrap(), false), out);
        }
    }

    #[test]
    fn incorrect_texts() {
        for text in [
            "",
            " ",
            "nul",
            "nulll",
            "True",
            "'a'",
            "[",
            "[1",
            "[1,",
            "[1,]",
            "[,1]",
            "[1 2]",
            "{",
            "{a:1}",
            "{\"a\"}",
            "{\"a\":}",
            "{\"a\":1,}",
            "{1:2}",
            "01",
            "-",
            "+1",
            "1.",
            ".5",
            "1e",
            "1e+",
            "0x1",
            "NaN",
            "Infinity",
            "1e999",
            "\"",
            "\"a",
            "\"\n\"",
            "\"\t\"",
            "\"\\x\"",
            "\"\\u12\"",
            "\"\\u12g4\"",
            "\"\\ud800\"",
            "\"\\udc00\"",
            "\"\\ud800\\u0041\"",
            "\"\\",
            "1 1",
            "[1]]",
            "// a\n1",
            "\u{feff}1",
            "é",
            "[1,2,3,4,5,6]",
        ] {
            assert!(read(text, 2, 5).is_err(), "{text:?}");
        }
        let e = read("{\n  \"a\": é\n}", 2, 5).unwrap_err();
        assert!(e.starts_with("line 2, column 8: expected a value"), "{e}");
    }

    #[test]
    fn depth() {
        let nested = |n: usize| "[".repeat(n) + &"]".repeat(n);
        let v = read(&nested(MAX_DEPTH), 2, 5).unwrap();
        assert_eq!(write(&v, false), nested(MAX_DEPTH));
        assert!(read(&nested(MAX_DEPTH + 1), 2, 5).is_err());
        assert!(read(&"[".repeat(1_000_000), 2, 5).is_err());
    }
}
