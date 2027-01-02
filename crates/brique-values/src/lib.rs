//! The values of a running BRIQUE program and the built-in functions on them.
//!
//! The VM and compiled programs both use this crate, so a list prints, compares
//! and sorts the same way in both. It contains no `unsafe`.

pub mod database;
mod image;
pub mod json;
pub mod library;
mod net;
mod process;
mod worker;
pub use worker::{set_worker_output, WorkerOutput, Workers};
mod secret;
mod system;
mod upload;
mod wait;

pub use library::{Bounds, Fault, Stack};
pub use net::Socket;
pub use wait::Waits;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Write;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeErrorKind {
    IntegerOverflow,
    DivisionByZero,
    StepLimitExceeded,
    StringTooLong,
    CallDepthExceeded,
    /// A list index outside `0..len`.
    IndexOutOfBounds,
    /// `map[key]` on a key that is not present.
    KeyNotFound,
    /// A list grew past [`Limits::max_collection_len`].
    CollectionTooLarge,
    /// `to_int` applied to NaN or a value outside the `Int` range.
    InvalidConversion,
    /// Execution reached code the compiler marked unreachable.
    Trap,
    /// `assert(..)` was given `false`.
    AssertionFailed,
    /// Operand of the wrong type. Unreachable for programs produced by the
    /// compiler; possible for hand-crafted bytecode.
    TypeMismatch,
    Io,
    /// `unwrap` was applied to an `Err`.
    Unwrap,
    /// A foreign function call was refused or could not be bound.
    Ffi,
    /// Too many tasks were created.
    TooManyTasks,
    /// Every task is waiting for another task.
    Deadlock,
    /// `await` of a cancelled task, or a task that cancels itself.
    TaskCancelled,
    /// Not an error: unwinds the stack of a compiled task that was cancelled.
    Unwinding,
    /// Not an error: `exit(code)` ended the program.
    Exit(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeError {
    pub kind: RuntimeErrorKind,
    pub message: String,
    pub function: String,
    /// Source line, when the bytecode carries a line table.
    pub line: Option<u32>,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "runtime error: {}", self.message)?;
        match self.line {
            Some(l) => write!(f, " (in `{}`, line {l})", self.function),
            None => write!(f, " (in `{}`)", self.function),
        }
    }
}

impl std::error::Error for RuntimeError {}

impl RuntimeErrorKind {
    /// Can `attempt` continue after it? Not after `exit`, nor after the limit that
    /// stops a program without an end.
    pub fn can_be_taken(&self) -> bool {
        !matches!(
            self,
            RuntimeErrorKind::Exit(_)
                | RuntimeErrorKind::StepLimitExceeded
                | RuntimeErrorKind::Unwinding
        )
    }
}

impl RuntimeError {
    /// What `attempt` gives: why, and where.
    pub fn summary(&self) -> String {
        let text = self.to_string();
        let text = text.strip_prefix("runtime error: ").unwrap_or(&text);
        text.to_string()
    }
}

/// Not `Eq`: `Float` follows IEEE 754 (`NaN != NaN`).
#[derive(Debug, Clone)]
pub enum Value {
    Unit,
    /// Handle of an `async fn` call: index into the scheduler's task table.
    Task(usize),
    /// Also the value of a smaller integer type.
    Int(i64),
    UInt(u64),
    Float(f64),
    Float32(f32),
    Char(char),
    Bool(bool),
    Str(Rc<str>),
    /// Lists have value semantics: the `Rc` is shared until a write, which
    /// copies first (`Rc::make_mut`).
    List(Rc<Vec<Value>>),
    Tuple(Rc<[Value]>),
    /// A user struct: definition index and field values in declaration order.
    /// Copy-on-write like lists, so structs behave as values.
    Struct(Rc<StructVal>),
    /// An enum value: definition, variant index and payload.
    Enum(Rc<EnumVal>),
    /// Ordered map; copy-on-write like lists.
    Map(Rc<BTreeMap<Key, Value>>),
    Set(Rc<BTreeSet<Key>>),
    Closure(Rc<ClosureVal>),
    Socket(Rc<Socket>),
}

/// A map key or set element: a type whose values can be ordered and compared
/// exactly.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Bool(bool),
    Int(i64),
    UInt(u64),
    Char(char),
    Str(Rc<str>),
}

impl Key {
    pub fn from_value(v: &Value) -> Option<Key> {
        match v {
            Value::Bool(b) => Some(Key::Bool(*b)),
            Value::Int(n) => Some(Key::Int(*n)),
            Value::UInt(n) => Some(Key::UInt(*n)),
            Value::Char(c) => Some(Key::Char(*c)),
            Value::Str(s) => Some(Key::Str(s.clone())),
            _ => None,
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Key::Bool(b) => Value::Bool(*b),
            Key::Int(n) => Value::Int(*n),
            Key::UInt(n) => Value::UInt(*n),
            Key::Char(c) => Value::Char(*c),
            Key::Str(s) => Value::Str(s.clone()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EnumVal {
    pub def: u32,
    pub variant: u8,
    pub fields: Vec<Value>,
}

#[derive(Debug, Clone)]
pub struct StructVal {
    pub def: u32,
    pub fields: Vec<Value>,
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        values_equal(self, other)
    }
}

/// Structural equality with an explicit work stack: recursive types allow
/// values nested far deeper than the host stack could recurse.
fn values_equal(a: &Value, b: &Value) -> bool {
    let mut stack: Vec<(&Value, &Value)> = vec![(a, b)];
    while let Some((a, b)) = stack.pop() {
        match (a, b) {
            (Value::Unit, Value::Unit) => {}
            (Value::Socket(x), Value::Socket(y)) => {
                if !Rc::ptr_eq(x, y) {
                    return false;
                }
            }
            // only inside other values: closures themselves are not compared
            (Value::Closure(x), Value::Closure(y)) => {
                if x.func != y.func || x.captures.len() != y.captures.len() {
                    return false;
                }
                stack.extend(x.captures.iter().zip(&y.captures));
            }
            (Value::Int(x), Value::Int(y)) => {
                if x != y {
                    return false;
                }
            }
            (Value::Float(x), Value::Float(y)) => {
                if x != y {
                    return false;
                }
            }
            (Value::UInt(x), Value::UInt(y)) => {
                if x != y {
                    return false;
                }
            }
            (Value::Float32(x), Value::Float32(y)) => {
                if x != y {
                    return false;
                }
            }
            (Value::Char(x), Value::Char(y)) => {
                if x != y {
                    return false;
                }
            }
            (Value::Bool(x), Value::Bool(y)) => {
                if x != y {
                    return false;
                }
            }
            (Value::Str(x), Value::Str(y)) => {
                if x != y {
                    return false;
                }
            }
            (Value::List(x), Value::List(y)) => {
                if x.len() != y.len() {
                    return false;
                }
                stack.extend(x.iter().zip(y.iter()));
            }
            (Value::Tuple(x), Value::Tuple(y)) => {
                if x.len() != y.len() {
                    return false;
                }
                stack.extend(x.iter().zip(y.iter()));
            }
            (Value::Struct(x), Value::Struct(y)) => {
                if x.def != y.def || x.fields.len() != y.fields.len() {
                    return false;
                }
                stack.extend(x.fields.iter().zip(y.fields.iter()));
            }
            (Value::Enum(x), Value::Enum(y)) => {
                if x.def != y.def || x.variant != y.variant || x.fields.len() != y.fields.len() {
                    return false;
                }
                stack.extend(x.fields.iter().zip(y.fields.iter()));
            }
            (Value::Map(x), Value::Map(y)) => {
                if x.len() != y.len() {
                    return false;
                }
                for ((k1, v1), (k2, v2)) in x.iter().zip(y.iter()) {
                    if k1 != k2 {
                        return false;
                    }
                    stack.push((v1, v2));
                }
            }
            (Value::Set(x), Value::Set(y)) => {
                if x != y {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

impl Drop for EnumVal {
    fn drop(&mut self) {
        drop_fields(std::mem::take(&mut self.fields));
    }
}

/// A function and the values it carries.
#[derive(Debug, Clone)]
pub struct ClosureVal {
    /// Index in the function table.
    pub func: u32,
    /// Address of its machine code; 0 on the VM.
    pub code: usize,
    pub captures: Vec<Value>,
}

impl Drop for ClosureVal {
    fn drop(&mut self) {
        drop_fields(std::mem::take(&mut self.captures));
    }
}

impl Drop for StructVal {
    fn drop(&mut self) {
        drop_fields(std::mem::take(&mut self.fields));
    }
}

/// Free a (possibly very deep) value without recursion: children that nobody
/// else holds are moved onto a work stack instead of being dropped in place.
fn drop_fields(fields: Vec<Value>) {
    if fields.is_empty() {
        return;
    }
    let mut stack = fields;
    while let Some(v) = stack.pop() {
        match v {
            Value::Enum(rc) => {
                if let Ok(mut inner) = Rc::try_unwrap(rc) {
                    stack.append(&mut inner.fields);
                }
            }
            Value::Struct(rc) => {
                if let Ok(mut inner) = Rc::try_unwrap(rc) {
                    stack.append(&mut inner.fields);
                }
            }
            Value::Closure(rc) => {
                if let Ok(mut inner) = Rc::try_unwrap(rc) {
                    stack.append(&mut inner.captures);
                }
            }
            Value::List(rc) => {
                if let Ok(items) = Rc::try_unwrap(rc) {
                    stack.extend(items);
                }
            }
            Value::Tuple(rc) => {
                if Rc::strong_count(&rc) == 1 {
                    stack.extend(rc.iter().cloned());
                }
            }
            Value::Map(rc) => {
                if let Ok(m) = Rc::try_unwrap(rc) {
                    stack.extend(m.into_values());
                }
            }
            _ => {}
        }
    }
}

/// Printing stops descending below this many levels and writes `...`.
const MAX_PRINT_DEPTH: usize = 200;

/// The names of the program's types, needed to print values.
#[derive(Debug, Clone, Default)]
pub struct Defs {
    pub structs: Vec<StructDef>,
    pub enums: Vec<EnumDef>,
}

#[derive(Debug, Clone)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct EnumDef {
    pub name: String,
    /// Names of the variants.
    pub variants: Vec<String>,
}

/// Longest error text quoted in the message of a failed `unwrap`.
pub(crate) const MAX_UNWRAP_MESSAGE: usize = 300;

/// Keeps only the first `.1` bytes written to it, so that formatting a huge
/// value stays cheap.
pub(crate) struct BoundedText<'a>(pub &'a mut Vec<u8>, pub usize);

impl Write for BoundedText<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let room = self.1.saturating_sub(self.0.len());
        if room == 0 {
            // stops the walk over a large value early
            return Err(std::io::Error::other("the text is long enough"));
        }
        self.0.extend_from_slice(&buf[..buf.len().min(room)]);
        Ok(buf.len().min(room))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Write `v` the way `print` shows it. Top-level strings are raw; strings
/// inside lists and tuples are quoted. Values nested deeper than
/// `MAX_PRINT_DEPTH` (possible with recursive types) print as `...`.
pub fn write_value<W: Write>(
    out: &mut W,
    defs: &Defs,
    v: &Value,
    nested: bool,
    depth: usize,
) -> std::io::Result<()> {
    if depth > MAX_PRINT_DEPTH
        && !matches!(
            v,
            Value::Int(_)
                | Value::UInt(_)
                | Value::Float(_)
                | Value::Float32(_)
                | Value::Char(_)
                | Value::Bool(_)
                | Value::Str(_)
                | Value::Unit
        )
    {
        return out.write_all(b"...");
    }
    match v {
        Value::Int(n) => write!(out, "{n}"),
        Value::Float(f) => write!(out, "{f:?}"),
        Value::UInt(n) => write!(out, "{n}"),
        Value::Closure(_) => out.write_all(b"<fn>"),
        Value::Socket(s) => write!(out, "<{}>", s.kind().name()),
        Value::Float32(f) => write!(out, "{f:?}"),
        Value::Char(c) if nested => write!(out, "{c:?}"),
        Value::Char(c) => write!(out, "{c}"),
        Value::Bool(b) => write!(out, "{b}"),
        Value::Str(s) if nested => write!(out, "{:?}", &**s),
        Value::Str(s) => write!(out, "{s}"),
        Value::Unit => write!(out, "()"),
        Value::Task(_) => write!(out, "<task>"),
        Value::List(items) => {
            out.write_all(b"[")?;
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.write_all(b", ")?;
                }
                write_value(out, defs, x, true, depth + 1)?;
            }
            out.write_all(b"]")
        }
        Value::Map(m) => {
            out.write_all(b"{")?;
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.write_all(b", ")?;
                }
                write_value(out, defs, &k.to_value(), true, depth + 1)?;
                out.write_all(b": ")?;
                write_value(out, defs, x, true, depth + 1)?;
            }
            out.write_all(b"}")
        }
        Value::Set(m) => {
            out.write_all(b"{")?;
            for (i, k) in m.iter().enumerate() {
                if i > 0 {
                    out.write_all(b", ")?;
                }
                write_value(out, defs, &k.to_value(), true, depth + 1)?;
            }
            out.write_all(b"}")
        }
        Value::Enum(ev) => {
            let def = defs.enums.get(ev.def as usize);
            let name = def.map_or("?", |d| d.name.as_str());
            let variant = def
                .and_then(|d| d.variants.get(ev.variant as usize))
                .map_or("?", |v| v.as_str());
            // A value seen through a trait is written as itself. No user type
            // has a space in its name.
            if name.starts_with("dyn ") {
                if let [inner] = ev.fields.as_slice() {
                    return write_value(out, defs, inner, nested, depth + 1);
                }
            }
            // The built-in enums are written the way they are usually typed:
            // `Ok(..)`, `Some(..)`, `None`.
            if name == "Result" || name == "Option" {
                write!(out, "{variant}")?;
                if let [Value::Unit] = ev.fields.as_slice() {
                    return out.write_all(b"()");
                }
            } else {
                write!(out, "{name}::{variant}")?;
            }
            if !ev.fields.is_empty() {
                out.write_all(b"(")?;
                for (i, x) in ev.fields.iter().enumerate() {
                    if i > 0 {
                        out.write_all(b", ")?;
                    }
                    write_value(out, defs, x, true, depth + 1)?;
                }
                out.write_all(b")")?;
            }
            Ok(())
        }
        Value::Struct(sv) => {
            // `defs[sv.def]` exists: the verifier checks every MAKE_STRUCT.
            let def = defs.structs.get(sv.def as usize);
            write!(out, "{}", def.map_or("?", |d| d.name.as_str()))?;
            out.write_all(b" { ")?;
            for (i, x) in sv.fields.iter().enumerate() {
                if i > 0 {
                    out.write_all(b", ")?;
                }
                let name = def
                    .and_then(|d| d.fields.get(i))
                    .map_or("?", |f| f.as_str());
                write!(out, "{name}: ")?;
                write_value(out, defs, x, true, depth + 1)?;
            }
            out.write_all(b" }")
        }
        Value::Tuple(items) => {
            out.write_all(b"(")?;
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.write_all(b", ")?;
                }
                write_value(out, defs, x, true, depth + 1)?;
            }
            out.write_all(b")")
        }
    }
}
