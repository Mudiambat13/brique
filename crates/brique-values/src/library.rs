//! The built-in functions. Like the VM's instructions, they take their
//! arguments from a stack, the last one on top, and leave their result there.

use std::io::Write;
use std::rc::Rc;

use brique_types::{IoFn, ListFn, MathFn, Num, NumError, NumFn, Permission, StrFn};

use crate::wait::Waits;
use crate::{
    system, write_value, BoundedText, Defs, EnumVal, Key, RuntimeErrorKind, Value,
    MAX_UNWRAP_MESSAGE,
};

/// Why a function failed; the caller adds where.
pub use crate::database::set_sqlite;
pub use crate::image::set_resize;
pub use crate::net::set_encryption;
pub use crate::system::{set_arguments, set_input, with_journal, Journal};

pub type Fault = (RuntimeErrorKind, String);

/// The limits these functions respect.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    /// Bytes in a string.
    pub max_string_len: usize,
    /// Elements in a list, map or set.
    pub max_collection_len: usize,
    /// Whether files may be read and written.
    pub allow_fs: bool,
    /// Whether environment variables may be read.
    pub allow_env: bool,
    /// Whether other programs may be run.
    pub allow_run: bool,
    /// Whether the network may be used.
    pub allow_net: bool,
}

impl Bounds {
    pub fn string_too_long(&self) -> Fault {
        fault(
            RuntimeErrorKind::StringTooLong,
            format!("string exceeds the limit of {} bytes", self.max_string_len),
        )
    }

    pub fn too_large(&self) -> Fault {
        fault(
            RuntimeErrorKind::CollectionTooLarge,
            format!(
                "list exceeds the limit of {} elements",
                self.max_collection_len
            ),
        )
    }
}

pub(crate) fn fault(kind: RuntimeErrorKind, message: impl Into<String>) -> Fault {
    (kind, message.into())
}

/// `Ok(value)` or `Err(message)`; enum 0 is `Result`.
pub fn result(r: Result<Value, String>) -> Value {
    let (variant, value) = match r {
        Ok(v) => (0, v),
        Err(message) => (1, Value::Str(Rc::from(message))),
    };
    Value::Enum(Rc::new(EnumVal {
        def: 0,
        variant,
        fields: vec![value],
    }))
}

pub(crate) fn flush<W: Write + ?Sized>(out: &mut W) -> Result<(), Fault> {
    out.flush()
        .map_err(|e| fault(RuntimeErrorKind::Io, format!("write failed: {e}")))
}

pub fn mismatch(message: &str) -> Fault {
    fault(RuntimeErrorKind::TypeMismatch, message)
}

pub fn out_of_bounds(index: i64, len: usize) -> Fault {
    fault(
        RuntimeErrorKind::IndexOutOfBounds,
        format!("index {index} is out of range for a list of length {len}"),
    )
}

/// The text `print` writes for `v`, unless it is too long for a string.
pub fn show(v: &Value, defs: &Defs, bounds: &Bounds) -> Result<Value, Fault> {
    let mut text = Vec::new();
    // one byte over the limit tells "too long" from "exactly full"
    let room = bounds.max_string_len.saturating_add(1);
    // the only possible error is the bound, checked just below
    let _ = write_value(&mut BoundedText(&mut text, room), defs, v, false, 0);
    if text.len() > bounds.max_string_len {
        return Err(bounds.string_too_long());
    }
    // `write_value` only emits whole `&str` pieces
    Ok(Value::Str(Rc::from(&*String::from_utf8_lossy(&text))))
}

pub fn concat(a: &str, b: &str, bounds: &Bounds) -> Result<Value, Fault> {
    if a.len().saturating_add(b.len()) > bounds.max_string_len {
        return Err(bounds.string_too_long());
    }
    Ok(Value::Str(Rc::from([a, b].concat())))
}

/// The value in an `Ok` or a `Some`.
pub fn unwrap(v: &Value, defs: &Defs) -> Result<Value, Fault> {
    let Value::Enum(e) = v else {
        return Err(mismatch("expected a Result operand"));
    };
    let Some(v) = e.fields.first() else {
        // only `None` has a variant without a value
        let none = e.variant != 0
            && defs
                .enums
                .get(e.def as usize)
                .is_some_and(|d| d.name == "Option");
        return Err(if none {
            fault(RuntimeErrorKind::Unwrap, "called `unwrap` on `None`")
        } else {
            mismatch("expected a Result operand")
        });
    };
    if e.variant == 0 {
        return Ok(v.clone());
    }
    let mut text = Vec::new();
    // writing to a `Vec` cannot fail
    let mut bounded = BoundedText(&mut text, MAX_UNWRAP_MESSAGE);
    let _ = write_value(&mut bounded, defs, v, false, 0);
    let mut text = String::from_utf8_lossy(&text).into_owned();
    if text.len() >= MAX_UNWRAP_MESSAGE {
        text.push_str("...");
    }
    Err(fault(
        RuntimeErrorKind::Unwrap,
        format!("called `unwrap` on an `Err`: {text}"),
    ))
}

/// `map[key]`.
pub fn map_get(map: &Value, key: &Key) -> Result<Value, Fault> {
    let Value::Map(m) = map else {
        return Err(mismatch("expected a Map operand"));
    };
    m.get(key).cloned().ok_or_else(|| {
        let shown = match key {
            Key::Bool(b) => b.to_string(),
            Key::Int(n) => n.to_string(),
            Key::UInt(n) => n.to_string(),
            Key::Char(c) => format!("{c:?}"),
            Key::Str(s) => format!("{:?}", &**s),
        };
        fault(
            RuntimeErrorKind::KeyNotFound,
            format!("key {shown} is not in the map"),
        )
    })
}

/// `contains(c, key)` on a map or a set.
pub fn has(c: &Value, key: &Key) -> Result<bool, Fault> {
    match c {
        Value::Map(m) => Ok(m.contains_key(key)),
        Value::Set(m) => Ok(m.contains(key)),
        _ => Err(mismatch("expected a Map or Set operand")),
    }
}

/// `keys(c)`: in ascending order.
pub fn keys(c: &Value) -> Result<Value, Fault> {
    let keys: Vec<Value> = match c {
        Value::Map(m) => m.keys().map(Key::to_value).collect(),
        Value::Set(m) => m.iter().map(Key::to_value).collect(),
        _ => return Err(mismatch("expected a Map or Set operand")),
    };
    Ok(Value::List(Rc::new(keys)))
}

/// `values(m)`: in ascending order of the keys.
pub fn values(m: &Value) -> Result<Value, Fault> {
    let Value::Map(m) = m else {
        return Err(mismatch("expected a Map operand"));
    };
    Ok(Value::List(Rc::new(m.values().cloned().collect())))
}

/// `len(c)` of a list, a map or a set.
pub fn len(c: &Value) -> Result<i64, Fault> {
    Ok(match c {
        Value::List(l) => l.len(),
        Value::Map(m) => m.len(),
        Value::Set(m) => m.len(),
        _ => return Err(mismatch("expected a List, Map or Set operand")),
    } as i64)
}

/// `m[key] = value`.
pub fn map_set(m: &mut Value, key: Key, value: Value, bounds: &Bounds) -> Result<(), Fault> {
    let Value::Map(m) = m else {
        return Err(mismatch("expected a Map"));
    };
    if m.len() >= bounds.max_collection_len && !m.contains_key(&key) {
        return Err(bounds.too_large());
    }
    Rc::make_mut(m).insert(key, value);
    Ok(())
}

pub fn set_add(s: &mut Value, key: Key, bounds: &Bounds) -> Result<(), Fault> {
    let Value::Set(s) = s else {
        return Err(mismatch("expected a Set"));
    };
    if s.len() >= bounds.max_collection_len && !s.contains(&key) {
        return Err(bounds.too_large());
    }
    Rc::make_mut(s).insert(key);
    Ok(())
}

/// Remove a key from a map or a set; an absent one is ignored.
pub fn remove(c: &mut Value, key: &Key) -> Result<(), Fault> {
    match c {
        Value::Map(m) => {
            Rc::make_mut(m).remove(key);
        }
        Value::Set(m) => {
            Rc::make_mut(m).remove(key);
        }
        _ => return Err(mismatch("expected a Map or Set")),
    }
    Ok(())
}

pub fn list_push(list: &mut Value, value: Value, bounds: &Bounds) -> Result<(), Fault> {
    let Value::List(list) = list else {
        return Err(mismatch("expected a List"));
    };
    if list.len() >= bounds.max_collection_len {
        return Err(bounds.too_large());
    }
    Rc::make_mut(list).push(value);
    Ok(())
}

pub fn list_set(list: &mut Value, index: i64, value: Value) -> Result<(), Fault> {
    let Value::List(list) = list else {
        return Err(mismatch("expected a List"));
    };
    let len = list.len();
    let Some(i) = usize::try_from(index).ok().filter(|&i| i < len) else {
        return Err(out_of_bounds(index, len));
    };
    Rc::make_mut(list)[i] = value;
    Ok(())
}

/// The element `index` of a list.
pub fn list_get(list: &Value, index: i64) -> Result<&Value, Fault> {
    let Value::List(list) = list else {
        return Err(mismatch("expected a List operand"));
    };
    usize::try_from(index)
        .ok()
        .and_then(|i| list.get(i))
        .ok_or_else(|| out_of_bounds(index, list.len()))
}

/// Member `k` of a tuple, struct or enum value.
pub fn field(v: &Value, k: u8) -> Result<&Value, Fault> {
    let k = usize::from(k);
    match v {
        Value::Tuple(t) => t.get(k),
        Value::Closure(c) => c.captures.get(k),
        Value::Struct(s) => s.fields.get(k),
        Value::Enum(e) => e.fields.get(k),
        _ => return Err(mismatch("expected a Tuple or struct operand")),
    }
    .ok_or_else(|| mismatch("field index out of range"))
}

pub fn set_field(s: &mut Value, k: u8, value: Value) -> Result<(), Fault> {
    let Value::Struct(s) = s else {
        return Err(mismatch("expected a struct"));
    };
    let field = Rc::make_mut(s)
        .fields
        .get_mut(usize::from(k))
        .ok_or_else(|| mismatch("field index out of range"))?;
    *field = value;
    Ok(())
}

/// The functions that come in families, on a stack of arguments.
pub struct Stack<'a> {
    pub stack: &'a mut Vec<Value>,
    pub bounds: Bounds,
}

/// The order of two values of one sortable type.
fn order(a: &Value, b: &Value) -> std::cmp::Ordering {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x.cmp(y),
        (Value::Float(x), Value::Float(y)) => x.total_cmp(y),
        (Value::UInt(x), Value::UInt(y)) => x.cmp(y),
        (Value::Float32(x), Value::Float32(y)) => x.total_cmp(y),
        (Value::Char(x), Value::Char(y)) => x.cmp(y),
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ => std::cmp::Ordering::Equal,
    }
}

fn sortable(v: &[Value]) -> Result<(), Fault> {
    let Some(first) = v.first() else {
        return Ok(());
    };
    let d = std::mem::discriminant(first);
    let known = matches!(
        first,
        Value::Int(_)
            | Value::UInt(_)
            | Value::Float(_)
            | Value::Float32(_)
            | Value::Char(_)
            | Value::Str(_)
            | Value::Bool(_)
    );
    if !known || v.iter().any(|x| std::mem::discriminant(x) != d) {
        return Err(mismatch("expected a list of one sortable type"));
    }
    Ok(())
}

impl Stack<'_> {
    pub(crate) fn pop(&mut self) -> Result<Value, Fault> {
        self.stack
            .pop()
            .ok_or_else(|| mismatch("operand stack underflow"))
    }

    pub(crate) fn pop_int(&mut self) -> Result<i64, Fault> {
        match self.pop()? {
            Value::Int(n) => Ok(n),
            _ => Err(mismatch("expected an Int operand")),
        }
    }

    fn pop_float(&mut self) -> Result<f64, Fault> {
        match self.pop()? {
            Value::Float(f) => Ok(f),
            _ => Err(mismatch("expected a Float operand")),
        }
    }

    fn pop_bool(&mut self) -> Result<bool, Fault> {
        match self.pop()? {
            Value::Bool(b) => Ok(b),
            _ => Err(mismatch("expected a Bool operand")),
        }
    }

    pub(crate) fn pop_str(&mut self) -> Result<Rc<str>, Fault> {
        match self.pop()? {
            Value::Str(s) => Ok(s),
            _ => Err(mismatch("expected a String operand")),
        }
    }

    /// Push a string result, enforcing the string length limit.
    fn push_string(&mut self, s: String) -> Result<(), Fault> {
        if s.len() > self.bounds.max_string_len {
            return Err(self.bounds.string_too_long());
        }
        self.stack.push(Value::Str(Rc::from(s)));
        Ok(())
    }

    pub(crate) fn pop_list_owned(&mut self) -> Result<Vec<Value>, Fault> {
        match self.pop()? {
            Value::List(rc) => Ok(Rc::try_unwrap(rc).unwrap_or_else(|rc| (*rc).clone())),
            _ => Err(mismatch("expected a List operand")),
        }
    }

    pub(crate) fn push_result(&mut self, r: Result<Value, String>) {
        self.stack.push(result(r));
    }

    /// Starts a function for which the program waits with `await`, for the task
    /// number `task`. What it gives comes from `waits` later, unless it is
    /// returned at once.
    pub fn io_start<W: Write + ?Sized>(
        &mut self,
        f: IoFn,
        out: &mut W,
        task: usize,
        waits: &mut Waits,
    ) -> Result<Option<Value>, Fault> {
        if !f.can_wait() {
            return Err(mismatch("this function does not wait"));
        }
        // a session gives again what it gave: it must be written down in order
        if system::journaling() {
            self.io_call(f, out)?;
            return self.pop().map(Some);
        }
        self.allowed(f)?;
        flush(out)?;
        if f == IoFn::Sleep {
            let n = self.pop_int()?;
            waits.sleep(task, system::milliseconds_long(n));
        } else {
            let job = self.system_job(f)?;
            waits.start(task, job);
        }
        Ok(None)
    }

    /// The input/output functions (`IO` instruction).
    pub fn io_call<W: Write + ?Sized>(&mut self, f: IoFn, out: &mut W) -> Result<(), Fault> {
        if !system::journaled(f) {
            return self.io(f, out);
        }
        if let Some(v) = system::replay() {
            for _ in 0..f.arity() {
                self.pop()?;
            }
            self.stack.push(v);
            return Ok(());
        }
        self.io(f, out)?;
        if let Some(v) = self.stack.last() {
            system::record(v);
        }
        Ok(())
    }

    /// Did whoever runs the program agree?
    fn allowed(&self, f: IoFn) -> Result<(), Fault> {
        let refused = match f.permission() {
            Some(Permission::Files) if !self.bounds.allow_fs => {
                Some(("file access is", "--allow-fs"))
            }
            Some(Permission::Env) if !self.bounds.allow_env => {
                Some(("environment variables are", "--allow-env"))
            }
            Some(Permission::Run) if !self.bounds.allow_run => {
                Some(("running programs is", "--allow-run"))
            }
            Some(Permission::Net) if !self.bounds.allow_net => {
                Some(("the network is", "--allow-net"))
            }
            _ => None,
        };
        if let Some((what, option)) = refused {
            return Err(fault(
                RuntimeErrorKind::Io,
                format!(
                    "`{}` refused: {what} disabled (`brique run`, `test` and `build` allow it with {option})",
                    f.name()
                ),
            ));
        }
        Ok(())
    }

    fn io<W: Write + ?Sized>(&mut self, f: IoFn, out: &mut W) -> Result<(), Fault> {
        self.allowed(f)?;
        match f {
            IoFn::ReadFile => {
                let path = self.pop_str()?;
                let too_big = std::fs::metadata(&*path)
                    .is_ok_and(|m| m.len() > self.bounds.max_string_len as u64);
                if too_big {
                    return Err(fault(
                        RuntimeErrorKind::StringTooLong,
                        format!("file `{path}` is larger than the string limit"),
                    ));
                }
                let result = match std::fs::read_to_string(&*path) {
                    Ok(text) if text.len() > self.bounds.max_string_len => {
                        return Err(self.bounds.string_too_long());
                    }
                    Ok(text) => Ok(Value::Str(Rc::from(text))),
                    Err(e) => Err(format!("cannot read `{path}`: {e}")),
                };
                self.push_result(result);
            }
            IoFn::WriteFile | IoFn::AppendFile => {
                let text = self.pop_str()?;
                let path = self.pop_str()?;
                let res = if f == IoFn::WriteFile {
                    std::fs::write(&*path, text.as_bytes())
                } else {
                    std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&*path)
                        .and_then(|mut file| file.write_all(text.as_bytes()))
                };
                self.push_result(match res {
                    Ok(()) => Ok(Value::Unit),
                    Err(e) => Err(format!("cannot write `{path}`: {e}")),
                });
            }
            IoFn::FileExists => {
                let path = self.pop_str()?;
                self.stack
                    .push(Value::Bool(std::path::Path::new(&*path).exists()));
            }
            IoFn::ImageClean => {
                let to = self.pop_str()?;
                let from = self.pop_str()?;
                let done = system::clean_image(&from, &to, None);
                self.push_result(done.map(|(kind, width, height)| {
                    Value::Tuple(Rc::from(vec![
                        Value::Str(Rc::from(kind)),
                        Value::Int(width.into()),
                        Value::Int(height.into()),
                    ]))
                }));
            }
            IoFn::SqliteOpen => return self.sqlite_open(),
            _ => return self.system_call(f, out),
        }
        Ok(())
    }

    /// The operations on the other numeric types (`NUM` instruction).
    pub fn num_call(&mut self, f: NumFn) -> Result<(), Fault> {
        let n = f.arity() as usize;
        let mut args = [Num::Int(0); 2];
        for a in args[..n].iter_mut().rev() {
            *a = match self.pop()? {
                Value::Int(n) => Num::Int(n),
                Value::UInt(n) => Num::UInt(n),
                Value::Float(x) => Num::Float(x),
                Value::Float32(x) => Num::Float32(x),
                Value::Char(c) => Num::Char(c),
                _ => return Err(mismatch("expected a number")),
            };
        }
        let r = f.apply(&args[..n]).map_err(|e| {
            let kind = match e {
                NumError::Overflow(_) => RuntimeErrorKind::IntegerOverflow,
                NumError::DivisionByZero(_) => RuntimeErrorKind::DivisionByZero,
                NumError::Conversion(_) => RuntimeErrorKind::InvalidConversion,
                NumError::Mismatch => RuntimeErrorKind::TypeMismatch,
            };
            (kind, e.message())
        })?;
        self.stack.push(match r {
            Num::Int(n) => Value::Int(n),
            Num::UInt(n) => Value::UInt(n),
            Num::Float(x) => Value::Float(x),
            Num::Float32(x) => Value::Float32(x),
            Num::Bool(b) => Value::Bool(b),
            Num::Char(c) => Value::Char(c),
        });
        Ok(())
    }

    /// The math functions (`MATH` instruction).
    pub fn math_call(&mut self, f: MathFn) -> Result<(), Fault> {
        use std::cmp::Ordering;
        match f {
            MathFn::AbsInt => {
                let n = self.pop_int()?;
                let r = n.checked_abs().ok_or_else(|| {
                    fault(
                        RuntimeErrorKind::IntegerOverflow,
                        "integer overflow in negation",
                    )
                })?;
                self.stack.push(Value::Int(r));
            }
            MathFn::MinInt | MathFn::MaxInt => {
                let b = self.pop_int()?;
                let a = self.pop_int()?;
                self.stack.push(Value::Int(if f == MathFn::MinInt {
                    a.min(b)
                } else {
                    a.max(b)
                }));
            }
            MathFn::MinFloat | MathFn::MaxFloat => {
                let b = self.pop_float()?;
                let a = self.pop_float()?;
                let pick_a = match a.total_cmp(&b) {
                    Ordering::Less => f == MathFn::MinFloat,
                    Ordering::Greater => f == MathFn::MaxFloat,
                    Ordering::Equal => true,
                };
                self.stack.push(Value::Float(if pick_a { a } else { b }));
            }
            MathFn::Pow | MathFn::Atan2 => {
                let b = self.pop_float()?;
                let a = self.pop_float()?;
                let r = match f {
                    MathFn::Pow => a.powf(b),
                    _ => a.atan2(b),
                };
                self.stack.push(Value::Float(r));
            }
            _ => {
                let x = self.pop_float()?;
                let r = match f {
                    MathFn::AbsFloat => x.abs(),
                    MathFn::Sqrt => x.sqrt(),
                    MathFn::Floor => x.floor(),
                    MathFn::Ceil => x.ceil(),
                    MathFn::Round => x.round(),
                    MathFn::Sin => x.sin(),
                    MathFn::Cos => x.cos(),
                    MathFn::Tan => x.tan(),
                    MathFn::Ln => x.ln(),
                    MathFn::Asin => x.asin(),
                    MathFn::Acos => x.acos(),
                    MathFn::Atan => x.atan(),
                    MathFn::Log10 => x.log10(),
                    MathFn::Log2 => x.log2(),
                    _ => x.exp(),
                };
                self.stack.push(Value::Float(r));
            }
        }
        Ok(())
    }

    /// The list library functions (`LIST` instruction).
    pub fn list_call(&mut self, f: ListFn) -> Result<(), Fault> {
        match f {
            ListFn::Sort => {
                let mut v = self.pop_list_owned()?;
                sortable(&v)?;
                v.sort_by(order);
                self.stack.push(Value::List(Rc::new(v)));
            }
            ListFn::SortBy => {
                let keys = self.pop_list_owned()?;
                let v = self.pop_list_owned()?;
                if keys.len() != v.len() {
                    return Err(mismatch("expected one key for each element"));
                }
                sortable(&keys)?;
                let mut pairs: Vec<(Value, Value)> = keys.into_iter().zip(v).collect();
                // stable: equal keys keep the order of the list
                pairs.sort_by(|a, b| order(&a.0, &b.0));
                let out: Vec<Value> = pairs.into_iter().map(|p| p.1).collect();
                self.stack.push(Value::List(Rc::new(out)));
            }
            ListFn::Unique => {
                let v = self.pop_list_owned()?;
                sortable(&v)?;
                // sorting the places finds the repetitions; the first one stays
                let mut places: Vec<usize> = (0..v.len()).collect();
                places.sort_by(|&a, &b| order(&v[a], &v[b]));
                let mut kept = vec![true; v.len()];
                for pair in places.windows(2) {
                    if order(&v[pair[0]], &v[pair[1]]).is_eq() {
                        kept[pair[1]] = false;
                    }
                }
                let out: Vec<Value> = v
                    .into_iter()
                    .zip(kept)
                    .filter_map(|(x, keep)| keep.then_some(x))
                    .collect();
                self.stack.push(Value::List(Rc::new(out)));
            }
            ListFn::Flatten => {
                let v = self.pop_list_owned()?;
                let mut out = Vec::new();
                for part in &v {
                    let Value::List(items) = part else {
                        return Err(mismatch("expected a list of lists"));
                    };
                    if items.len() > self.bounds.max_collection_len - out.len() {
                        return Err(self.bounds.too_large());
                    }
                    out.extend(items.iter().cloned());
                }
                self.stack.push(Value::List(Rc::new(out)));
            }
            ListFn::Zip => {
                let b = self.pop_list_owned()?;
                let a = self.pop_list_owned()?;
                let out: Vec<Value> = a
                    .into_iter()
                    .zip(b)
                    .map(|(x, y)| Value::Tuple(Rc::from(vec![x, y])))
                    .collect();
                self.stack.push(Value::List(Rc::new(out)));
            }
            ListFn::Reverse => {
                let mut v = self.pop_list_owned()?;
                v.reverse();
                self.stack.push(Value::List(Rc::new(v)));
            }
            ListFn::SumInt => {
                let v = self.pop_list_owned()?;
                let mut total: i64 = 0;
                for x in &v {
                    let Value::Int(n) = x else {
                        return Err(mismatch("expected a list of Ints"));
                    };
                    total = total.checked_add(*n).ok_or_else(|| {
                        fault(
                            RuntimeErrorKind::IntegerOverflow,
                            "integer overflow in addition",
                        )
                    })?;
                }
                self.stack.push(Value::Int(total));
            }
            ListFn::SumFloat => {
                let v = self.pop_list_owned()?;
                let mut total = 0.0;
                for x in &v {
                    let Value::Float(n) = x else {
                        return Err(mismatch("expected a list of Floats"));
                    };
                    total += n;
                }
                self.stack.push(Value::Float(total));
            }
            ListFn::MinInt | ListFn::MaxInt | ListFn::MinFloat | ListFn::MaxFloat => {
                let v = self.pop_list_owned()?;
                let want_min = matches!(f, ListFn::MinInt | ListFn::MinFloat);
                let name = if want_min { "min" } else { "max" };
                if v.is_empty() {
                    return Err(fault(
                        RuntimeErrorKind::IndexOutOfBounds,
                        format!("`{name}` of an empty list"),
                    ));
                }
                let mut best = v[0].clone();
                for x in &v[1..] {
                    let ord = match (x, &best) {
                        (Value::Int(a), Value::Int(b)) => a.cmp(b),
                        (Value::Float(a), Value::Float(b)) => a.total_cmp(b),
                        _ => return Err(mismatch("expected a list of numbers")),
                    };
                    let better = if want_min {
                        ord == std::cmp::Ordering::Less
                    } else {
                        ord == std::cmp::Ordering::Greater
                    };
                    if better {
                        best = x.clone();
                    }
                }
                self.stack.push(best);
            }
            ListFn::Range => {
                let b = self.pop_int()?;
                let a = self.pop_int()?;
                let n = b.checked_sub(a).unwrap_or(i64::MAX).max(0);
                if usize::try_from(n).map_or(true, |n| n > self.bounds.max_collection_len) {
                    return Err(self.bounds.too_large());
                }
                let v: Vec<Value> = (a..a + n).map(Value::Int).collect();
                self.stack.push(Value::List(Rc::new(v)));
            }
            ListFn::Slice => {
                let count = self.pop_int()?;
                let start = self.pop_int()?;
                let v = self.pop_list_owned()?;
                let len = v.len() as i64;
                let ok =
                    start >= 0 && count >= 0 && start.checked_add(count).is_some_and(|e| e <= len);
                if !ok {
                    return Err(fault(RuntimeErrorKind::IndexOutOfBounds,
                        format!(
                            "slice of {count} elements at {start} is out of bounds for a list of {len} elements"
                        ),
                    ));
                }
                let out: Vec<Value> = v[start as usize..(start + count) as usize].to_vec();
                self.stack.push(Value::List(Rc::new(out)));
            }
        }
        Ok(())
    }

    /// `count` pieces of `size` bytes, if a text can be that long.
    fn room(&self, count: i64, size: usize) -> Result<usize, Fault> {
        let count = usize::try_from(count).map_err(|_| self.bounds.too_large())?;
        match count.checked_mul(size) {
            Some(bytes) if size == 0 || bytes <= self.bounds.max_collection_len => Ok(count),
            None if size == 0 => Ok(count),
            _ => Err(self.bounds.too_large()),
        }
    }

    /// The string library functions (`STR` instruction).
    pub fn str_call(&mut self, f: StrFn) -> Result<(), Fault> {
        match f {
            StrFn::Len => {
                let s = self.pop_str()?;
                self.stack.push(Value::Int(s.chars().count() as i64));
            }
            StrFn::Fixed => {
                let decimals = self.pop_int()?;
                let x = self.pop_float()?;
                if !(0..=17).contains(&decimals) {
                    return Err(fault(
                        RuntimeErrorKind::IndexOutOfBounds,
                        format!("`fixed` takes from 0 to 17 decimals, not {decimals}"),
                    ));
                }
                let mut text = format!("{x:.*}", decimals as usize);
                // what rounds to nothing has no sign
                if text.starts_with('-') && text.chars().all(|c| matches!(c, '-' | '0' | '.')) {
                    text.remove(0);
                }
                self.stack.push(Value::Str(Rc::from(text)));
            }
            StrFn::PadLeft | StrFn::PadRight => {
                let fill = self.pop_str()?;
                let width = self.pop_int()?;
                let s = self.pop_str()?;
                let mut fills = fill.chars();
                let (Some(c), None) = (fills.next(), fills.next()) else {
                    return Err(fault(
                        RuntimeErrorKind::IndexOutOfBounds,
                        "the filling of `pad_left` and `pad_right` is one character",
                    ));
                };
                let missing = width.saturating_sub(s.chars().count() as i64).max(0);
                let missing = self.room(missing, c.len_utf8())?;
                let filling: String = std::iter::repeat_n(c, missing).collect();
                let text = if f == StrFn::PadLeft {
                    filling + &s
                } else {
                    s.to_string() + &filling
                };
                self.stack.push(Value::Str(Rc::from(text)));
            }
            StrFn::Repeat => {
                let times = self.pop_int()?;
                let s = self.pop_str()?;
                if times < 0 {
                    return Err(fault(
                        RuntimeErrorKind::IndexOutOfBounds,
                        format!("`repeat` cannot repeat a text {times} times"),
                    ));
                }
                let times = self.room(times, s.len())?;
                // an empty text stays empty, however many times
                let text = if s.is_empty() {
                    String::new()
                } else {
                    s.repeat(times)
                };
                self.stack.push(Value::Str(Rc::from(text)));
            }
            StrFn::Contains | StrFn::StartsWith | StrFn::EndsWith => {
                let pat = self.pop_str()?;
                let s = self.pop_str()?;
                let r = match f {
                    StrFn::Contains => s.contains(&*pat),
                    StrFn::StartsWith => s.starts_with(&*pat),
                    _ => s.ends_with(&*pat),
                };
                self.stack.push(Value::Bool(r));
            }
            StrFn::Find => {
                let pat = self.pop_str()?;
                let s = self.pop_str()?;
                let r = s.find(&*pat).map_or(-1, |b| s[..b].chars().count() as i64);
                self.stack.push(Value::Int(r));
            }
            StrFn::Substr => {
                let count = self.pop_int()?;
                let start = self.pop_int()?;
                let s = self.pop_str()?;
                let len = s.chars().count() as i64;
                let end = start.checked_add(count);
                let ok = start >= 0 && count >= 0 && end.is_some_and(|e| e <= len);
                if !ok {
                    return Err(fault(RuntimeErrorKind::IndexOutOfBounds,
                        format!(
                            "substring of {count} characters at {start} is out of bounds for a string of {len} characters"
                        ),
                    ));
                }
                let out: String = s
                    .chars()
                    .skip(start as usize)
                    .take(count as usize)
                    .collect();
                self.stack.push(Value::Str(Rc::from(out)));
            }
            StrFn::ToUpper => {
                let s = self.pop_str()?;
                self.push_string(s.to_uppercase())?;
            }
            StrFn::ToLower => {
                let s = self.pop_str()?;
                self.push_string(s.to_lowercase())?;
            }
            StrFn::Trim => {
                let s = self.pop_str()?;
                self.stack.push(Value::Str(Rc::from(s.trim())));
            }
            StrFn::Replace => {
                let to = self.pop_str()?;
                let from = self.pop_str()?;
                let s = self.pop_str()?;
                if from.is_empty() {
                    self.stack.push(Value::Str(s));
                    return Ok(());
                }
                let mut out = String::new();
                let mut rest: &str = &s;
                while let Some(i) = rest.find(&*from) {
                    out.push_str(&rest[..i]);
                    out.push_str(&to);
                    rest = &rest[i + from.len()..];
                    if out.len() > self.bounds.max_string_len {
                        return Err(self.bounds.string_too_long());
                    }
                }
                out.push_str(rest);
                self.push_string(out)?;
            }
            StrFn::Split => {
                let sep = self.pop_str()?;
                let s = self.pop_str()?;
                let parts: Vec<Value> = if sep.is_empty() {
                    s.chars()
                        .map(|c| Value::Str(Rc::from(c.to_string())))
                        .collect()
                } else {
                    s.split(&*sep).map(|p| Value::Str(Rc::from(p))).collect()
                };
                if parts.len() > self.bounds.max_collection_len {
                    return Err(self.bounds.too_large());
                }
                self.stack.push(Value::List(Rc::new(parts)));
            }
            StrFn::Join => {
                let sep = self.pop_str()?;
                let Value::List(items) = self.pop()? else {
                    return Err(mismatch("expected a List operand"));
                };
                let mut out = String::new();
                for (i, v) in items.iter().enumerate() {
                    let Value::Str(p) = v else {
                        return Err(mismatch("expected a list of Strings"));
                    };
                    if i > 0 {
                        out.push_str(&sep);
                    }
                    out.push_str(p);
                    if out.len() > self.bounds.max_string_len {
                        return Err(self.bounds.string_too_long());
                    }
                }
                self.stack.push(Value::Str(Rc::from(out)));
            }
            StrFn::IntToStr => {
                let n = self.pop_int()?;
                self.stack.push(Value::Str(Rc::from(n.to_string())));
            }
            StrFn::FloatToStr => {
                let x = self.pop_float()?;
                self.stack.push(Value::Str(Rc::from(format!("{x:?}"))));
            }
            StrFn::BoolToStr => {
                let b = self.pop_bool()?;
                self.stack
                    .push(Value::Str(Rc::from(if b { "true" } else { "false" })));
            }
            StrFn::ParseInt => {
                let s = self.pop_str()?;
                let result = s.parse::<i64>().map(Value::Int).map_err(|_| {
                    // quote only the start of a long input
                    let shown: String = s.chars().take(40).collect();
                    let dots = if shown.len() < s.len() { "..." } else { "" };
                    format!("cannot parse \"{shown}{dots}\" as Int")
                });
                self.push_result(result);
            }
            StrFn::Chars | StrFn::Bytes => {
                let s = self.pop_str()?;
                let count = if f == StrFn::Chars {
                    s.chars().count()
                } else {
                    s.len()
                };
                if count > self.bounds.max_collection_len {
                    return Err(self.bounds.too_large());
                }
                let items: Vec<Value> = if f == StrFn::Chars {
                    s.chars().map(Value::Char).collect()
                } else {
                    s.bytes().map(|b| Value::Int(b.into())).collect()
                };
                self.stack.push(Value::List(Rc::new(items)));
            }
            StrFn::FromChars => {
                let list = self.pop()?;
                let Value::List(items) = &list else {
                    return Err(mismatch("expected a List operand"));
                };
                let mut text = String::new();
                for v in items.iter() {
                    let Value::Char(c) = v else {
                        return Err(mismatch("expected a list of Chars"));
                    };
                    text.push(*c);
                    if text.len() > self.bounds.max_string_len {
                        return Err(self.bounds.string_too_long());
                    }
                }
                self.stack.push(Value::Str(Rc::from(text)));
            }
            StrFn::IsInt => {
                let s = self.pop_str()?;
                self.stack.push(Value::Bool(s.parse::<i64>().is_ok()));
            }
        }
        Ok(())
    }
}
