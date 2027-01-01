//! Values as an editor shows them.

use std::io::{Error, Write};

use brique_values::{write_value, Defs, Key, Value};

/// Bytes shown of a value on its line; its parts can be opened.
const MAX_TEXT: usize = 400;

struct Limited(Vec<u8>);

impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.len() > MAX_TEXT {
            return Err(Error::other("long enough"));
        }
        // one text can be very long
        let n = bytes.len().min(MAX_TEXT + 1);
        self.0.extend_from_slice(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Like `print`, but a `String` has its quotes, and the end of a long value is
/// left out.
pub(crate) fn text(v: &Value, defs: &Defs) -> String {
    let mut out = Limited(Vec::new());
    let whole = write_value(&mut out, defs, v, true, 0).is_ok();
    let mut bytes = out.0;
    if whole && bytes.len() <= MAX_TEXT {
        return String::from_utf8_lossy(&bytes).into_owned();
    }
    bytes.truncate(MAX_TEXT);
    let valid = match std::str::from_utf8(&bytes) {
        Ok(t) => t,
        Err(e) => std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or(""),
    };
    format!("{valid}…")
}

/// A value seen through a trait is the value itself.
fn itself<'v>(v: &'v Value, defs: &Defs) -> &'v Value {
    match v {
        Value::Enum(e) if enum_name(e.def, defs).starts_with("dyn ") => {
            e.fields.first().unwrap_or(v)
        }
        _ => v,
    }
}

fn enum_name(def: u32, defs: &Defs) -> &str {
    defs.enums.get(def as usize).map_or("?", |d| &d.name)
}

pub(crate) fn type_name(v: &Value, defs: &Defs) -> String {
    match itself(v, defs) {
        Value::Unit => "Unit",
        Value::Task(_) => "Task",
        Value::Int(_) => "Int",
        Value::UInt(_) => "UInt",
        Value::Float(_) => "Float",
        Value::Float32(_) => "Float32",
        Value::Char(_) => "Char",
        Value::Bool(_) => "Bool",
        Value::Str(_) => "String",
        Value::List(l) => return format!("List, {} elements", l.len()),
        Value::Map(m) => return format!("Map, {} elements", m.len()),
        Value::Set(s) => return format!("Set, {} elements", s.len()),
        Value::Tuple(_) => "tuple",
        Value::Struct(s) => defs.structs.get(s.def as usize).map_or("?", |d| &d.name),
        Value::Enum(e) => enum_name(e.def, defs),
        Value::Closure(_) => "fn",
        Value::Socket(s) => s.kind().name(),
    }
    .to_string()
}

/// How many parts a value has.
pub(crate) fn size(v: &Value, defs: &Defs) -> usize {
    match itself(v, defs) {
        Value::List(l) => l.len(),
        Value::Tuple(t) => t.len(),
        Value::Map(m) => m.len(),
        Value::Set(s) => s.len(),
        Value::Struct(s) => s.fields.len(),
        // `Ok()` holds a `Unit`, which says nothing
        Value::Enum(e) if matches!(e.fields.as_slice(), [Value::Unit]) => 0,
        Value::Enum(e) => e.fields.len(),
        _ => 0,
    }
}

pub(crate) struct Part {
    pub name: String,
    pub value: Value,
    /// What is written after the value to have this part.
    pub access: String,
}

fn key_text(k: &Key, defs: &Defs) -> String {
    text(&k.to_value(), defs)
}

pub(crate) fn parts(v: &Value, defs: &Defs, start: usize, count: usize) -> Vec<Part> {
    let v = itself(v, defs);
    let part = |name: String, value: &Value, access: String| Part {
        name,
        value: value.clone(),
        access,
    };
    let numbered = |values: &[Value], access: fn(usize) -> String| -> Vec<Part> {
        let some = values.iter().enumerate().skip(start).take(count);
        some.map(|(i, v)| part(i.to_string(), v, access(i)))
            .collect()
    };
    match v {
        Value::List(l) => numbered(l, |i| format!("[{i}]")),
        Value::Tuple(t) => numbered(t, |i| format!(".{i}")),
        Value::Enum(e) => numbered(&e.fields, |i| format!(".{i}")),
        Value::Map(m) => {
            let some = m.iter().skip(start).take(count);
            some.map(|(k, v)| {
                let k = key_text(k, defs);
                part(k.clone(), v, format!("[{k}]"))
            })
            .collect()
        }
        Value::Set(s) => {
            let some = s.iter().enumerate().skip(start).take(count);
            some.map(|(i, k)| part(i.to_string(), &k.to_value(), format!(".{i}")))
                .collect()
        }
        Value::Struct(s) => {
            let names = defs.structs.get(s.def as usize).map(|d| &d.fields);
            let names = names.into_iter().flatten();
            let some = names.zip(&s.fields).skip(start).take(count);
            some.map(|(n, v)| part(n.clone(), v, format!(".{n}")))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// The value of a variable or of something in it: `a`, `a.name`, `a[0]`,
/// `a["key"].1`.
pub(crate) fn find(
    written: &str,
    defs: &Defs,
    variable: impl Fn(&str) -> Option<Value>,
) -> Result<Value, String> {
    const ONLY: &str =
        "only a variable and what it contains can be shown, as in `a.name` or `a[0]`";
    let name_end = |t: &str| {
        t.find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(t.len())
    };
    let (name, mut rest) = written.split_at(name_end(written));
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(ONLY.into());
    }
    let mut value = variable(name).ok_or(format!("there is no variable `{name}` here"))?;
    while !rest.is_empty() {
        let before = &written[..written.len() - rest.len()];
        let wanted;
        if let Some(t) = rest.strip_prefix('.') {
            let end = name_end(t);
            wanted = format!(".{}", &t[..end]);
            rest = &t[end..];
        } else if rest.starts_with('[') {
            let end = closing(rest).ok_or(ONLY)?;
            wanted = format!("[{}]", rest[1..end].trim());
            rest = &rest[end + 1..];
        } else {
            return Err(ONLY.into());
        }
        // a position is found without looking at the others
        let digits = wanted.trim_matches(['[', ']', '.']);
        let at = digits.parse::<usize>().ok();
        let at = at.filter(|_| !matches!(value, Value::Map(_)));
        let some = match at {
            Some(i) => parts(&value, defs, i, 1),
            None => parts(&value, defs, 0, usize::MAX),
        };
        let found = some.into_iter().find(|p| p.access == wanted);
        value = found
            .ok_or_else(|| format!("`{before}` has no `{wanted}`"))?
            .value;
    }
    Ok(value)
}

/// Where the `[` that starts `t` is closed.
fn closing(t: &str) -> Option<usize> {
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in t.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ']' if !quoted => return Some(i),
            _ => {}
        }
    }
    None
}
