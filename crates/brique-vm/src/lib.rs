//! The BRIQUE virtual machine: the reference implementation of language
//! semantics. Written in safe Rust; accepts only verified bytecode.
//!
//! Semantics fixed here (and documented in `docs/specification`):
//! * `Int` is a 64-bit signed integer. `+ - * / % neg` are **checked**:
//!   overflow is a runtime error, never wrap-around.
//! * Division or remainder by zero is a runtime error.
//! * Calls run in their own frame; nesting deeper than
//!   [`Limits::max_call_depth`] is a runtime error, never a host stack overflow
//!   (the VM keeps its frames on the heap and never recurses).
//! * `String` is immutable UTF-8; `+` concatenates, bounded by
//!   [`Limits::max_string_len`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::io::Write;
use std::rc::Rc;

use brique_bytecode::{
    Const, EnumDef, Function, IoFn, ListFn, MathFn, Module, Op, StrFn, StructDef, VerifiedModule,
};

/// Resource limits applied to every run.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum number of instructions executed.
    pub max_steps: u64,
    /// Maximum byte length of any string value.
    pub max_string_len: usize,
    /// Maximum number of active call frames, including the entry function.
    pub max_call_depth: usize,
    /// Maximum number of elements in any one list.
    pub max_collection_len: usize,
    /// Maximum number of unfinished tasks, including the entry function.
    pub max_tasks: usize,
    /// Maximum number of call frames held by all tasks together.
    pub max_total_frames: usize,
    /// Whether `extern fn` calls may run. Foreign code can do anything, so
    /// this is off unless the user asks (`--allow-ffi`).
    pub allow_ffi: bool,
    /// Whether the program may touch the file system (`read_file`,
    /// `write_file`, `append_file`, `file_exists`). Off unless the user asks
    /// (`--allow-fs`): a program can otherwise read and overwrite any file
    /// its user can.
    pub allow_fs: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_steps: 1_000_000_000,
            max_string_len: 16 * 1024 * 1024,
            max_call_depth: 10_000,
            max_collection_len: 10_000_000,
            max_tasks: 100_000,
            max_total_frames: 1_000_000,
            allow_ffi: false,
            allow_fs: false,
        }
    }
}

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

/// Not `Eq`: `Float` follows IEEE 754 (`NaN != NaN`).
#[derive(Debug, Clone)]
enum Value {
    Unit,
    /// Handle of an `async fn` call: index into the scheduler's task table.
    Task(usize),
    Int(i64),
    Float(f64),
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
}

/// A map key or set element: only `Int`, `String` and `Bool` can be ordered
/// and compared exactly.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Bool(bool),
    Int(i64),
    Str(Rc<str>),
}

impl Key {
    fn from_value(v: &Value) -> Option<Key> {
        match v {
            Value::Bool(b) => Some(Key::Bool(*b)),
            Value::Int(n) => Some(Key::Int(*n)),
            Value::Str(s) => Some(Key::Str(s.clone())),
            _ => None,
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Key::Bool(b) => Value::Bool(*b),
            Key::Int(n) => Value::Int(*n),
            Key::Str(s) => Value::Str(s.clone()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EnumVal {
    def: u32,
    variant: u8,
    fields: Vec<Value>,
}

#[derive(Debug, Clone)]
pub struct StructVal {
    def: u32,
    fields: Vec<Value>,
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

/// The module's type tables, needed to print values.
struct Defs<'a> {
    structs: &'a [StructDef],
    enums: &'a [EnumDef],
}

/// Longest error text quoted in the message of a failed `unwrap`.
const MAX_UNWRAP_MESSAGE: usize = 300;

/// Keeps only the first `.1` bytes written to it, so that formatting a huge
/// value stays cheap.
struct BoundedText<'a>(&'a mut Vec<u8>, usize);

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
fn write_value<W: Write>(
    out: &mut W,
    defs: &Defs,
    v: &Value,
    nested: bool,
    depth: usize,
) -> std::io::Result<()> {
    if depth > MAX_PRINT_DEPTH
        && !matches!(
            v,
            Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Str(_) | Value::Unit
        )
    {
        return out.write_all(b"...");
    }
    match v {
        Value::Int(n) => write!(out, "{n}"),
        Value::Float(f) => write!(out, "{f:?}"),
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
                .map_or("?", |v| v.name.as_str());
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

/// Run the entry function of `module`, writing program output to `out`.
pub fn run<W: Write>(
    module: &VerifiedModule,
    out: &mut W,
    limits: Limits,
) -> Result<(), RuntimeError> {
    let m = module.module();
    let decoded: Vec<Decoded> = m.functions.iter().map(Decoded::new).collect();
    let entry = &m.functions[0]; // verified: exists
    let mut frames = vec![Frame {
        func: entry,
        dec: &decoded[0],
        stack: Vec::new(),
        locals: vec![Value::Unit; entry.local_count as usize],
        pc: 0,
    }];
    let mut steps: u64 = 0;
    let mut ffi = Ffi::new(m.externs.len());
    // Vectors from finished frames, reused so calls do not hit the allocator.
    let mut spare: Vec<Vec<Value>> = Vec::new();
    // Shared by every task. Code that reads one before it is set (only
    // possible in hand-written bytecode) finds a `Unit` and fails cleanly.
    let mut globals = vec![Value::Unit; m.global_count as usize]; // verified: bounded
                                                                  // `frames` are those of the running task; the scheduler keeps the others.
    let mut sched = Scheduler::new();
    loop {
        let depth = frames.len();
        let top = frames.last_mut().expect("frames is never empty here");
        match top.exec(m, &mut globals, out, limits, &mut steps, &mut ffi)? {
            Exit::Halt => return Ok(()),
            Exit::Call(index) => {
                let at = top.pc - 1; // instruction index
                if depth >= limits.max_call_depth {
                    return Err(top.fail(
                        at,
                        RuntimeErrorKind::CallDepthExceeded,
                        format!(
                            "call stack too deep (limit is {} nested calls)",
                            limits.max_call_depth
                        ),
                    ));
                }
                if depth + sched.parked_frames >= limits.max_total_frames {
                    return Err(top.fail(
                        at,
                        RuntimeErrorKind::CallDepthExceeded,
                        format!(
                            "too many call frames across tasks (limit is {})",
                            limits.max_total_frames
                        ),
                    ));
                }
                let i = index as usize; // verified in range
                let callee = top.callee_frame(&m.functions[i], &decoded[i], &mut spare, at)?;
                frames.push(callee);
            }
            Exit::Spawn(index) => {
                let at = top.pc - 1;
                if sched.live >= limits.max_tasks || sched.tasks.len() >= limits.max_collection_len
                {
                    return Err(top.fail(
                        at,
                        RuntimeErrorKind::TooManyTasks,
                        format!(
                            "too many tasks (limit is {} unfinished, {} in total)",
                            limits.max_tasks, limits.max_collection_len
                        ),
                    ));
                }
                let i = index as usize; // verified in range
                let first = top.callee_frame(&m.functions[i], &decoded[i], &mut spare, at)?;
                let handle = sched.spawn(first);
                top.stack.push(Value::Task(handle));
            }
            Exit::Return(value) => {
                if let Some(mut done) = frames.pop() {
                    done.stack.clear();
                    done.locals.clear();
                    spare.push(done.stack);
                    spare.push(done.locals);
                }
                match frames.last_mut() {
                    Some(caller) => caller.stack.push(value),
                    // the entry function returned
                    None if sched.current == 0 => return Ok(()),
                    None => {
                        sched.finish(value);
                        if !sched.resume(&mut frames) {
                            return Err(deadlock(m));
                        }
                    }
                }
            }
            Exit::Await(handle) => match sched.tasks.get_mut(handle) {
                Some(TaskSlot::Done(v)) => top.stack.push(v.clone()),
                Some(TaskSlot::Live { waiters, .. }) => {
                    waiters.push(sched.current);
                    sched.park(&mut frames);
                    if !sched.resume(&mut frames) {
                        return Err(deadlock(m));
                    }
                }
                None => return Err(top.mismatch(top.pc - 1, "`await` of an unknown task")),
            },
            Exit::Yield => {
                top.stack.push(Value::Unit);
                // With nobody else runnable the task simply carries on.
                if !sched.ready.is_empty() {
                    sched.ready.push_back(sched.current);
                    sched.park(&mut frames);
                    sched.resume(&mut frames);
                }
            }
        }
    }
}

fn deadlock(module: &Module) -> RuntimeError {
    RuntimeError {
        kind: RuntimeErrorKind::Deadlock,
        message: "deadlock: every task is waiting for another task".into(),
        function: module.functions[0].name.clone(),
        line: None,
    }
}

enum TaskSlot<'a> {
    /// Not finished. `frames` is empty while the task is the running one.
    Live {
        frames: Vec<Frame<'a>>,
        /// Tasks blocked in `await` on this one, in the order they blocked.
        waiters: Vec<usize>,
    },
    /// Finished; the result is kept for later `await`s.
    Done(Value),
}

/// Cooperative scheduler. Task 0 is the entry function.
struct Scheduler<'a> {
    /// One slot per task ever created; a handle is an index here.
    tasks: Vec<TaskSlot<'a>>,
    /// Runnable tasks other than the running one, oldest first.
    ready: VecDeque<usize>,
    current: usize,
    /// Number of unfinished tasks.
    live: usize,
    /// Call frames held by tasks that are not running.
    parked_frames: usize,
}

impl<'a> Scheduler<'a> {
    fn new() -> Self {
        Scheduler {
            tasks: vec![TaskSlot::Live {
                frames: Vec::new(),
                waiters: Vec::new(),
            }],
            ready: VecDeque::new(),
            current: 0,
            live: 1,
            parked_frames: 0,
        }
    }

    /// Queue a new task starting with `first`; returns its handle.
    fn spawn(&mut self, first: Frame<'a>) -> usize {
        let handle = self.tasks.len();
        self.tasks.push(TaskSlot::Live {
            frames: vec![first],
            waiters: Vec::new(),
        });
        self.ready.push_back(handle);
        self.live += 1;
        self.parked_frames += 1;
        handle
    }

    /// The running task ends with `value`: give it to the tasks waiting for it
    /// and make them runnable.
    fn finish(&mut self, value: Value) {
        let slot = std::mem::replace(&mut self.tasks[self.current], TaskSlot::Done(value.clone()));
        self.live -= 1;
        let TaskSlot::Live { waiters, .. } = slot else {
            return;
        };
        for w in waiters {
            if let TaskSlot::Live { frames, .. } = &mut self.tasks[w] {
                if let Some(f) = frames.last_mut() {
                    f.stack.push(value.clone());
                }
            }
            self.ready.push_back(w);
        }
    }

    /// Set the running task aside, keeping its frames.
    fn park(&mut self, running: &mut Vec<Frame<'a>>) {
        if let TaskSlot::Live { frames, .. } = &mut self.tasks[self.current] {
            self.parked_frames += running.len();
            *frames = std::mem::take(running);
        }
    }

    /// Make the oldest runnable task the running one; `false` if there is none.
    /// Only unfinished tasks are ever queued.
    fn resume(&mut self, running: &mut Vec<Frame<'a>>) -> bool {
        let Some(next) = self.ready.pop_front() else {
            return false;
        };
        if let TaskSlot::Live { frames, .. } = &mut self.tasks[next] {
            *running = std::mem::take(frames);
        }
        self.parked_frames -= running.len();
        self.current = next;
        true
    }
}

/// Why a frame stopped executing.
enum Exit {
    Halt,
    Call(u32),
    Return(Value),
    Spawn(u32),
    Await(usize),
    Yield,
}

/// A function's code decoded once: one `Op` per instruction, with jump
/// targets rewritten from byte offsets to instruction indexes. `offs[i]` is
/// the byte offset of instruction `i`, used to find source lines for errors.
struct Decoded {
    ops: Vec<Op>,
    offs: Vec<u32>,
}

impl Decoded {
    fn new(f: &Function) -> Decoded {
        let mut ops = Vec::new();
        let mut offs = Vec::new();
        let mut index_of = vec![u32::MAX; f.code.len() + 1];
        let mut at = 0;
        // Verified code decodes cleanly; on the impossible failure stop the
        // function with `Halt` rather than panic.
        while at < f.code.len() {
            let Ok(op) = Op::decode(&f.code, at) else {
                break;
            };
            index_of[at] = ops.len() as u32;
            offs.push(at as u32);
            at += op.len();
            ops.push(op);
        }
        index_of[at.min(f.code.len())] = ops.len() as u32;
        let target = |t: u32| index_of.get(t as usize).copied().unwrap_or(u32::MAX);
        for op in &mut ops {
            match op {
                Op::Jump(t)
                | Op::JumpIfFalse(t)
                | Op::JumpIfTrue(t)
                | Op::JumpIfNotLt(t)
                | Op::JumpIfNotLe(t)
                | Op::JumpIfNotGt(t)
                | Op::JumpIfNotGe(t) => *t = target(*t),
                _ => {}
            }
        }
        ops.push(Op::Halt);
        offs.push(f.code.len() as u32);
        Decoded { ops, offs }
    }
}

/// Foreign functions bound so far (lazily, on first call).
struct Ffi {
    loader: brique_ffi::Loader,
    bound: Vec<Option<brique_ffi::Function>>,
}

impl Ffi {
    fn new(externs: usize) -> Ffi {
        Ffi {
            loader: brique_ffi::Loader::new(),
            bound: (0..externs).map(|_| None).collect(),
        }
    }
}

impl<'a> Frame<'a> {
    /// The frame of a call to `function`, with its arguments moved off this
    /// frame's stack.
    fn callee_frame(
        &mut self,
        function: &'a Function,
        dec: &'a Decoded,
        spare: &mut Vec<Vec<Value>>,
        at: usize,
    ) -> Result<Frame<'a>, RuntimeError> {
        let Some(split) = self.stack.len().checked_sub(function.arity as usize) else {
            return Err(self.mismatch(at, "missing arguments"));
        };
        let mut locals = spare.pop().unwrap_or_default();
        locals.extend(self.stack.drain(split..));
        locals.resize(function.local_count as usize, Value::Unit);
        Ok(Frame {
            func: function,
            dec,
            stack: spare.pop().unwrap_or_default(),
            locals,
            pc: 0,
        })
    }
}

struct Frame<'a> {
    func: &'a Function,
    dec: &'a Decoded,
    stack: Vec<Value>,
    locals: Vec<Value>,
    pc: usize,
}

impl Frame<'_> {
    fn fail(&self, at: usize, kind: RuntimeErrorKind, message: impl Into<String>) -> RuntimeError {
        RuntimeError {
            kind,
            message: message.into(),
            function: self.func.name.clone(),
            line: self
                .dec
                .offs
                .get(at)
                .and_then(|&o| self.func.line_for(o as usize)),
        }
    }

    fn exec<W: Write>(
        &mut self,
        module: &Module,
        globals: &mut [Value],
        out: &mut W,
        limits: Limits,
        steps: &mut u64,
        ffi: &mut Ffi,
    ) -> Result<Exit, RuntimeError> {
        loop {
            let pc = self.pc;
            let at = pc; // instruction index; `fail` maps it to a source line
            *steps += 1;
            if *steps > limits.max_steps {
                return Err(self.fail(
                    at,
                    RuntimeErrorKind::StepLimitExceeded,
                    format!("instruction limit of {} exceeded", limits.max_steps),
                ));
            }
            // A jump target that is not an instruction cannot occur in verified
            // code; it lands on the trailing `Halt` instead of panicking.
            let op = self.dec.ops.get(pc).copied().unwrap_or(Op::Halt);
            self.pc = pc + 1;

            match op {
                Op::PushInt(v) => self.stack.push(Value::Int(v)),
                Op::PushBool(v) => self.stack.push(Value::Bool(v)),
                Op::PushString(i) => {
                    let Some(Const::Str(s)) = module.constants.get(i as usize) else {
                        return Err(self.fail(at, RuntimeErrorKind::TypeMismatch, "bad constant"));
                    };
                    self.stack.push(Value::Str(Rc::from(s.as_str())));
                }
                Op::LoadLocal(i) => {
                    let v = match &self.locals[i as usize] {
                        Value::Int(n) => Value::Int(*n),
                        other => other.clone(),
                    };
                    self.stack.push(v);
                }
                Op::StoreLocal(i) => match self.stack.pop() {
                    Some(v) => self.locals[i as usize] = v,
                    None => return Err(self.mismatch(at, "operand stack underflow")),
                },
                Op::LoadGlobal(i) => self.stack.push(globals[i as usize].clone()),
                Op::StoreGlobal(i) => {
                    let v = self.pop(at)?;
                    globals[i as usize] = v;
                }
                Op::SwapGlobal(g, slot) => {
                    std::mem::swap(&mut globals[g as usize], &mut self.locals[slot as usize]);
                }
                Op::Dup => {
                    let v = self.pop(at)?;
                    self.stack.push(v.clone());
                    self.stack.push(v);
                }
                Op::Pop => {
                    self.pop(at)?;
                }
                Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::Rem
                | Op::Lt
                | Op::Le
                | Op::Gt
                | Op::Ge
                    if self.fast_int(op) => {}
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Rem => self.arith(op, at)?,
                Op::AddImm(_) | Op::SubImm(_) | Op::MulImm(_) | Op::DivImm(_) | Op::RemImm(_)
                    if self.fast_imm(op) => {}
                Op::AddImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Add, at)?;
                }
                Op::SubImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Sub, at)?;
                }
                Op::MulImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Mul, at)?;
                }
                Op::DivImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Div, at)?;
                }
                Op::RemImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Rem, at)?;
                }
                Op::IncLocal(slot, d) if self.fast_inc(slot, d) => {}
                Op::IncLocal(slot, d) => {
                    // slow path: not an `Int`, or the sum overflows
                    match self.locals.get(slot as usize) {
                        Some(Value::Int(a)) => {
                            let what = if d < 0 { "subtraction" } else { "addition" };
                            debug_assert!(a.checked_add(i64::from(d)).is_none());
                            return Err(self.overflow(at, what));
                        }
                        _ => return Err(self.mismatch(at, "expected an Int operand")),
                    }
                }
                Op::JumpIfNotLt(t)
                | Op::JumpIfNotLe(t)
                | Op::JumpIfNotGt(t)
                | Op::JumpIfNotGe(t)
                    if self.fast_cmp_jump(op, t) => {}
                Op::JumpIfNotLt(t)
                | Op::JumpIfNotLe(t)
                | Op::JumpIfNotGt(t)
                | Op::JumpIfNotGe(t) => {
                    let b = self.pop_int(at)?;
                    let a = self.pop_int(at)?;
                    let holds = match op {
                        Op::JumpIfNotLt(_) => a < b,
                        Op::JumpIfNotLe(_) => a <= b,
                        Op::JumpIfNotGt(_) => a > b,
                        _ => a >= b,
                    };
                    if !holds {
                        self.pc = t as usize;
                    }
                }
                Op::Neg => {
                    let v = self.pop_int(at)?;
                    match v.checked_neg() {
                        Some(r) => self.stack.push(Value::Int(r)),
                        None => return Err(self.overflow(at, "negation")),
                    }
                }
                Op::Concat => {
                    let b = self.pop_str(at)?;
                    let a = self.pop_str(at)?;
                    if a.len().saturating_add(b.len()) > limits.max_string_len {
                        return Err(self.fail(
                            at,
                            RuntimeErrorKind::StringTooLong,
                            format!(
                                "string exceeds the limit of {} bytes",
                                limits.max_string_len
                            ),
                        ));
                    }
                    let mut s = String::with_capacity(a.len() + b.len());
                    s.push_str(&a);
                    s.push_str(&b);
                    self.stack.push(Value::Str(Rc::from(s)));
                }
                Op::Show => {
                    let v = self.pop(at)?;
                    let mut text = Vec::new();
                    // one byte over the limit tells "too long" from "exactly full"
                    let room = limits.max_string_len.saturating_add(1);
                    // the only possible error is the bound, checked just below
                    let _ = write_value(
                        &mut BoundedText(&mut text, room),
                        &Defs {
                            structs: &module.structs,
                            enums: &module.enums,
                        },
                        &v,
                        false,
                        0,
                    );
                    if text.len() > limits.max_string_len {
                        return Err(self.fail(
                            at,
                            RuntimeErrorKind::StringTooLong,
                            format!(
                                "string exceeds the limit of {} bytes",
                                limits.max_string_len
                            ),
                        ));
                    }
                    // `write_value` only emits whole `&str` pieces
                    let text = String::from_utf8_lossy(&text);
                    self.stack.push(Value::Str(Rc::from(&*text)));
                }
                Op::Eq | Op::Ne => {
                    let b = self.pop(at)?;
                    let a = self.pop(at)?;
                    if std::mem::discriminant(&a) != std::mem::discriminant(&b) {
                        return Err(self.mismatch(at, "equality operands differ in type"));
                    }
                    let eq = a == b;
                    self.stack
                        .push(Value::Bool(if op == Op::Eq { eq } else { !eq }));
                }
                Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                    let b = self.pop_int(at)?;
                    let a = self.pop_int(at)?;
                    let r = match op {
                        Op::Lt => a < b,
                        Op::Le => a <= b,
                        Op::Gt => a > b,
                        _ => a >= b,
                    };
                    self.stack.push(Value::Bool(r));
                }
                Op::Not => {
                    let v = self.pop_bool(at)?;
                    self.stack.push(Value::Bool(!v));
                }
                Op::Jump(t) => self.pc = t as usize,
                Op::JumpIfFalse(t) => {
                    if let Some(Value::Bool(b)) = self.stack.last() {
                        if !*b {
                            self.pc = t as usize;
                        }
                        self.stack.pop();
                        continue;
                    }
                    if !self.pop_bool(at)? {
                        self.pc = t as usize;
                    }
                }
                Op::JumpIfTrue(t) => {
                    if self.pop_bool(at)? {
                        self.pc = t as usize;
                    }
                }
                Op::Print => {
                    let v = self.pop(at)?;
                    let res = write_value(
                        out,
                        &Defs {
                            structs: &module.structs,
                            enums: &module.enums,
                        },
                        &v,
                        false,
                        0,
                    )
                    .and_then(|()| out.write_all(b"\n"));
                    if let Err(e) = res {
                        return Err(self.fail(
                            at,
                            RuntimeErrorKind::Io,
                            format!("write failed: {e}"),
                        ));
                    }
                }
                Op::PushUnit => self.stack.push(Value::Unit),
                Op::PushFloat(v) => self.stack.push(Value::Float(v)),
                Op::FAdd | Op::FSub | Op::FMul | Op::FDiv | Op::FRem => {
                    let b = self.pop_float(at)?;
                    let a = self.pop_float(at)?;
                    let r = match op {
                        Op::FAdd => a + b,
                        Op::FSub => a - b,
                        Op::FMul => a * b,
                        Op::FDiv => a / b,
                        _ => a % b,
                    };
                    self.stack.push(Value::Float(r));
                }
                Op::FNeg => {
                    let v = self.pop_float(at)?;
                    self.stack.push(Value::Float(-v));
                }
                Op::FLt | Op::FLe | Op::FGt | Op::FGe => {
                    let b = self.pop_float(at)?;
                    let a = self.pop_float(at)?;
                    let r = match op {
                        Op::FLt => a < b,
                        Op::FLe => a <= b,
                        Op::FGt => a > b,
                        _ => a >= b,
                    };
                    self.stack.push(Value::Bool(r));
                }
                Op::IntToFloat => {
                    let n = self.pop_int(at)?;
                    self.stack.push(Value::Float(n as f64));
                }
                Op::FloatToInt => {
                    let f = self.pop_float(at)?;
                    // 2^63 is exactly representable; valid results lie in [-2^63, 2^63).
                    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
                    if f.is_nan() || !(-LIMIT..LIMIT).contains(&f) {
                        return Err(self.fail(
                            at,
                            RuntimeErrorKind::InvalidConversion,
                            format!("cannot convert {f:?} to Int: not a finite value in range"),
                        ));
                    }
                    self.stack.push(Value::Int(f as i64));
                }
                Op::Call(i) => return Ok(Exit::Call(i)),
                Op::Spawn(i) => return Ok(Exit::Spawn(i)),
                Op::Await => match self.pop(at)? {
                    Value::Task(id) => return Ok(Exit::Await(id)),
                    _ => return Err(self.mismatch(at, "`await` needs a task")),
                },
                Op::Yield => return Ok(Exit::Yield),
                Op::Return => {
                    let v = self.pop(at)?;
                    return Ok(Exit::Return(v));
                }
                Op::Str(f) => self.str_call(f, at, limits)?,
                Op::ListFn(f) => self.list_call(f, at, limits)?,
                Op::Math(f) => self.math_call(f, at)?,
                Op::CallExtern(i) => self.extern_call(module, i, at, limits, ffi)?,
                Op::Io(f) => self.io_call(f, at, limits, out)?,
                Op::AssertFail(i) => {
                    let msg = match module.constants.get(i as usize) {
                        Some(Const::Str(s)) => s.clone(),
                        _ => "assertion failed".to_string(),
                    };
                    return Err(self.fail(at, RuntimeErrorKind::AssertionFailed, msg));
                }
                Op::Trap => {
                    return Err(self.fail(
                        at,
                        RuntimeErrorKind::Trap,
                        "reached the end of a function without returning a value",
                    ));
                }
                Op::NewList => self.stack.push(Value::List(Rc::new(Vec::new()))),
                Op::ListAppend => {
                    let v = self.pop(at)?;
                    let Some(Value::List(list)) = self.stack.last_mut() else {
                        return Err(self.mismatch(at, "expected a List operand"));
                    };
                    if list.len() >= limits.max_collection_len {
                        return Err(self.too_large(at, limits));
                    }
                    Rc::make_mut(list).push(v);
                }
                Op::MakeTuple(n) => {
                    let n = n as usize;
                    let Some(split) = self.stack.len().checked_sub(n) else {
                        return Err(self.mismatch(at, "operand stack underflow"));
                    };
                    let members: Rc<[Value]> = self.stack.drain(split..).collect();
                    self.stack.push(Value::Tuple(members));
                }
                Op::ListGet => {
                    let i = self.pop_int(at)?;
                    let list = self.pop_list(at)?;
                    let Some(v) = usize::try_from(i).ok().and_then(|i| list.get(i)) else {
                        return Err(self.out_of_bounds(at, i, list.len()));
                    };
                    self.stack.push(v.clone());
                }
                Op::TupleGet(k) => {
                    // also reads struct fields, which are numbered the same way
                    let v = match self.pop(at)? {
                        Value::Tuple(t) => t.get(k as usize).cloned(),
                        Value::Struct(s) => s.fields.get(k as usize).cloned(),
                        Value::Enum(e) => e.fields.get(k as usize).cloned(),
                        _ => return Err(self.mismatch(at, "expected a Tuple or struct operand")),
                    };
                    let Some(v) = v else {
                        return Err(self.mismatch(at, "field index out of range"));
                    };
                    self.stack.push(v);
                }
                Op::MakeStruct(def, n) => {
                    let n = n as usize;
                    let Some(split) = self.stack.len().checked_sub(n) else {
                        return Err(self.mismatch(at, "operand stack underflow"));
                    };
                    let fields: Vec<Value> = self.stack.drain(split..).collect();
                    self.stack
                        .push(Value::Struct(Rc::new(StructVal { def, fields })));
                }
                Op::MakeVariant(def, variant, n) => {
                    let n = n as usize;
                    let Some(split) = self.stack.len().checked_sub(n) else {
                        return Err(self.mismatch(at, "operand stack underflow"));
                    };
                    let fields: Vec<Value> = self.stack.drain(split..).collect();
                    self.stack.push(Value::Enum(Rc::new(EnumVal {
                        def,
                        variant,
                        fields,
                    })));
                }
                Op::Unwrap => {
                    let Value::Enum(e) = self.pop(at)? else {
                        return Err(self.mismatch(at, "expected a Result operand"));
                    };
                    let Some(v) = e.fields.first() else {
                        // only `None` has a variant without a value
                        let none = e.variant != 0
                            && module
                                .enums
                                .get(e.def as usize)
                                .is_some_and(|d| d.name == "Option");
                        return Err(if none {
                            self.fail(at, RuntimeErrorKind::Unwrap, "called `unwrap` on `None`")
                        } else {
                            self.mismatch(at, "expected a Result operand")
                        });
                    };
                    if e.variant != 0 {
                        let defs = Defs {
                            structs: &module.structs,
                            enums: &module.enums,
                        };
                        return Err(self.unwrap_failed(at, &defs, v));
                    }
                    self.stack.push(v.clone());
                }
                Op::IsVariant(variant) => {
                    let Value::Enum(e) = self.pop(at)? else {
                        return Err(self.mismatch(at, "expected an enum operand"));
                    };
                    self.stack.push(Value::Bool(e.variant == variant));
                }
                Op::FieldSet(slot, k) => {
                    let v = self.pop(at)?;
                    let Value::Struct(s) = &mut self.locals[slot as usize] else {
                        return Err(self.mismatch(at, "expected a struct local"));
                    };
                    let Some(field) = Rc::make_mut(s).fields.get_mut(k as usize) else {
                        return Err(self.mismatch(at, "field index out of range"));
                    };
                    *field = v;
                }
                Op::ListLen => {
                    // `len` of a list, map or set
                    let n = match self.pop(at)? {
                        Value::List(l) => l.len(),
                        Value::Map(m) => m.len(),
                        Value::Set(m) => m.len(),
                        _ => return Err(self.mismatch(at, "expected a List, Map or Set operand")),
                    };
                    self.stack.push(Value::Int(n as i64));
                }
                Op::NewMap => self.stack.push(Value::Map(Rc::new(BTreeMap::new()))),
                Op::NewSet => self.stack.push(Value::Set(Rc::new(BTreeSet::new()))),
                Op::MapInsert => {
                    let v = self.pop(at)?;
                    let k = self.pop_key(at)?;
                    let Some(Value::Map(m)) = self.stack.last_mut() else {
                        return Err(self.mismatch(at, "expected a Map operand"));
                    };
                    if m.len() >= limits.max_collection_len && !m.contains_key(&k) {
                        return Err(self.too_large(at, limits));
                    }
                    Rc::make_mut(m).insert(k, v);
                }
                Op::SetInsert => {
                    let k = self.pop_key(at)?;
                    let Some(Value::Set(m)) = self.stack.last_mut() else {
                        return Err(self.mismatch(at, "expected a Set operand"));
                    };
                    if m.len() >= limits.max_collection_len && !m.contains(&k) {
                        return Err(self.too_large(at, limits));
                    }
                    Rc::make_mut(m).insert(k);
                }
                Op::MapGet => {
                    let k = self.pop_key(at)?;
                    let Value::Map(m) = self.pop(at)? else {
                        return Err(self.mismatch(at, "expected a Map operand"));
                    };
                    let Some(v) = m.get(&k) else {
                        return Err(self.fail(
                            at,
                            RuntimeErrorKind::KeyNotFound,
                            format!("key {} is not in the map", self.show_key(&k)),
                        ));
                    };
                    self.stack.push(v.clone());
                }
                Op::Has => {
                    let k = self.pop_key(at)?;
                    let found = match self.pop(at)? {
                        Value::Map(m) => m.contains_key(&k),
                        Value::Set(m) => m.contains(&k),
                        _ => return Err(self.mismatch(at, "expected a Map or Set operand")),
                    };
                    self.stack.push(Value::Bool(found));
                }
                Op::Keys => {
                    let keys: Vec<Value> = match self.pop(at)? {
                        Value::Map(m) => m.keys().map(Key::to_value).collect(),
                        Value::Set(m) => m.iter().map(Key::to_value).collect(),
                        _ => return Err(self.mismatch(at, "expected a Map or Set operand")),
                    };
                    self.stack.push(Value::List(Rc::new(keys)));
                }
                Op::Values => {
                    let Value::Map(m) = self.pop(at)? else {
                        return Err(self.mismatch(at, "expected a Map operand"));
                    };
                    self.stack
                        .push(Value::List(Rc::new(m.values().cloned().collect())));
                }
                Op::MapSet(slot) => {
                    let v = self.pop(at)?;
                    let k = self.pop_key(at)?;
                    let Value::Map(m) = &mut self.locals[slot as usize] else {
                        return Err(self.mismatch(at, "expected a Map local"));
                    };
                    if m.len() >= limits.max_collection_len && !m.contains_key(&k) {
                        return Err(self.too_large(at, limits));
                    }
                    Rc::make_mut(m).insert(k, v);
                }
                Op::SetAdd(slot) => {
                    let k = self.pop_key(at)?;
                    let Value::Set(m) = &mut self.locals[slot as usize] else {
                        return Err(self.mismatch(at, "expected a Set local"));
                    };
                    if m.len() >= limits.max_collection_len && !m.contains(&k) {
                        return Err(self.too_large(at, limits));
                    }
                    Rc::make_mut(m).insert(k);
                }
                Op::Remove(slot) => {
                    let k = self.pop_key(at)?;
                    match &mut self.locals[slot as usize] {
                        Value::Map(m) => {
                            Rc::make_mut(m).remove(&k);
                        }
                        Value::Set(m) => {
                            Rc::make_mut(m).remove(&k);
                        }
                        _ => return Err(self.mismatch(at, "expected a Map or Set local")),
                    }
                }
                Op::ListPush(slot) => {
                    let v = self.pop(at)?;
                    let Value::List(list) = &mut self.locals[slot as usize] else {
                        return Err(self.mismatch(at, "expected a List local"));
                    };
                    if list.len() >= limits.max_collection_len {
                        return Err(self.too_large(at, limits));
                    }
                    Rc::make_mut(list).push(v);
                }
                Op::ListSet(slot) => {
                    let v = self.pop(at)?;
                    let i = self.pop_int(at)?;
                    let Value::List(list) = &mut self.locals[slot as usize] else {
                        return Err(self.mismatch(at, "expected a List local"));
                    };
                    let len = list.len();
                    let Some(i) = usize::try_from(i).ok().filter(|&i| i < len) else {
                        return Err(self.out_of_bounds(at, i, len));
                    };
                    Rc::make_mut(list)[i] = v;
                }
                Op::Halt => return Ok(Exit::Halt),
            }
        }
    }

    /// `Int` arithmetic and comparison on the top two stack values. Returns
    /// `false`, leaving the stack untouched, if the operands are not both `Int`
    /// or the operation would fail; the caller then takes the slow path.
    #[inline(always)]
    fn fast_int(&mut self, op: Op) -> bool {
        let n = self.stack.len();
        if n < 2 {
            return false;
        }
        let (Value::Int(a), Value::Int(b)) = (&self.stack[n - 2], &self.stack[n - 1]) else {
            return false;
        };
        let (a, b) = (*a, *b);
        let v = match op {
            Op::Add => a.checked_add(b).map(Value::Int),
            Op::Sub => a.checked_sub(b).map(Value::Int),
            Op::Mul => a.checked_mul(b).map(Value::Int),
            Op::Div if b != 0 => a.checked_div(b).map(Value::Int),
            Op::Rem if b != 0 => a.checked_rem(b).map(Value::Int),
            Op::Lt => Some(Value::Bool(a < b)),
            Op::Le => Some(Value::Bool(a <= b)),
            Op::Gt => Some(Value::Bool(a > b)),
            Op::Ge => Some(Value::Bool(a >= b)),
            _ => None,
        };
        let Some(v) = v else {
            return false;
        };
        self.stack.pop();
        self.stack[n - 2] = v;
        true
    }

    /// Fast path of the immediate arithmetic instructions; `false` means
    /// take the general path (not an `Int`, overflow, ...).
    #[inline(always)]
    fn fast_imm(&mut self, op: Op) -> bool {
        let Some(Value::Int(a)) = self.stack.last_mut() else {
            return false;
        };
        let r = match op {
            Op::AddImm(k) => a.checked_add(k),
            Op::SubImm(k) => a.checked_sub(k),
            Op::MulImm(k) => a.checked_mul(k),
            Op::DivImm(k) => a.checked_div(k),
            Op::RemImm(k) => a.checked_rem(k),
            _ => None,
        };
        match r {
            Some(r) => {
                *a = r;
                true
            }
            None => false,
        }
    }

    #[inline(always)]
    fn fast_inc(&mut self, slot: u32, d: i32) -> bool {
        if let Some(Value::Int(a)) = self.locals.get_mut(slot as usize) {
            if let Some(r) = a.checked_add(i64::from(d)) {
                *a = r;
                return true;
            }
        }
        false
    }

    /// Fused compare-and-branch on two `Int`s; `false` leaves the stack alone.
    #[inline(always)]
    fn fast_cmp_jump(&mut self, op: Op, target: u32) -> bool {
        let n = self.stack.len();
        if n < 2 {
            return false;
        }
        let (Value::Int(a), Value::Int(b)) = (&self.stack[n - 2], &self.stack[n - 1]) else {
            return false;
        };
        let holds = match op {
            Op::JumpIfNotLt(_) => a < b,
            Op::JumpIfNotLe(_) => a <= b,
            Op::JumpIfNotGt(_) => a > b,
            _ => a >= b,
        };
        if !holds {
            self.pc = target as usize;
        }
        self.stack.truncate(n - 2);
        true
    }

    fn arith(&mut self, op: Op, at: usize) -> Result<(), RuntimeError> {
        let b = self.pop_int(at)?;
        let a = self.pop_int(at)?;
        let (result, what) = match op {
            Op::Add => (a.checked_add(b), "addition"),
            Op::Sub => (a.checked_sub(b), "subtraction"),
            Op::Mul => (a.checked_mul(b), "multiplication"),
            Op::Div | Op::Rem => {
                if b == 0 {
                    let what = if op == Op::Div {
                        "division"
                    } else {
                        "remainder"
                    };
                    return Err(self.fail(
                        at,
                        RuntimeErrorKind::DivisionByZero,
                        format!("{what} by zero"),
                    ));
                }
                if op == Op::Div {
                    (a.checked_div(b), "division")
                } else {
                    (a.checked_rem(b), "remainder")
                }
            }
            _ => unreachable!("arith called with non-arithmetic op"),
        };
        match result {
            Some(r) => {
                self.stack.push(Value::Int(r));
                Ok(())
            }
            None => Err(self.overflow(at, what)),
        }
    }

    fn overflow(&self, at: usize, what: &str) -> RuntimeError {
        self.fail(
            at,
            RuntimeErrorKind::IntegerOverflow,
            format!("integer overflow in {what}"),
        )
    }

    fn string_too_long(&self, at: usize, limits: Limits) -> RuntimeError {
        self.fail(
            at,
            RuntimeErrorKind::StringTooLong,
            format!(
                "string exceeds the limit of {} bytes",
                limits.max_string_len
            ),
        )
    }

    /// Push a string result, enforcing the string length limit.
    fn push_string(&mut self, s: String, at: usize, limits: Limits) -> Result<(), RuntimeError> {
        if s.len() > limits.max_string_len {
            return Err(self.string_too_long(at, limits));
        }
        self.stack.push(Value::Str(Rc::from(s)));
        Ok(())
    }

    fn pop_list_owned(&mut self, at: usize) -> Result<Vec<Value>, RuntimeError> {
        match self.pop(at)? {
            Value::List(rc) => Ok(Rc::try_unwrap(rc).unwrap_or_else(|rc| (*rc).clone())),
            _ => Err(self.mismatch(at, "expected a List operand")),
        }
    }

    /// `CALL_EXTERN`: call a C function declared with `extern fn`.
    fn extern_call(
        &mut self,
        module: &Module,
        index: u32,
        at: usize,
        limits: Limits,
        ffi: &mut Ffi,
    ) -> Result<(), RuntimeError> {
        use brique_ffi::{Arg, Ret};
        let def = &module.externs[index as usize]; // verified in range
        if !limits.allow_ffi {
            return Err(self.fail(
                at,
                RuntimeErrorKind::Ffi,
                format!(
                    "call to foreign function `{}` refused: foreign calls are disabled (run with --allow-ffi)",
                    def.name
                ),
            ));
        }
        if ffi.bound[index as usize].is_none() {
            let f = ffi
                .loader
                .bind(def.lib.as_deref(), &def.name, &def.params, def.ret)
                .map_err(|e| self.fail(at, RuntimeErrorKind::Ffi, e))?;
            ffi.bound[index as usize] = Some(f);
        }
        let mut args = Vec::with_capacity(def.params.len());
        for _ in &def.params {
            args.push(match self.pop(at)? {
                Value::Int(n) => Arg::I(n),
                Value::Float(x) => Arg::F(x),
                _ => return Err(self.mismatch(at, "foreign call arguments must be Int or Float")),
            });
        }
        args.reverse();
        let f = ffi.bound[index as usize].as_ref().expect("bound above");
        let r = f
            .call(&args)
            .map_err(|e| self.fail(at, RuntimeErrorKind::Ffi, e))?;
        self.stack.push(match r {
            Ret::Int(n) => Value::Int(n),
            Ret::Float(x) => Value::Float(x),
            Ret::Unit => Value::Unit,
        });
        Ok(())
    }

    fn unwrap_failed(&self, at: usize, defs: &Defs, error: &Value) -> RuntimeError {
        let mut text = Vec::new();
        // writing to a `Vec` cannot fail
        let mut bounded = BoundedText(&mut text, MAX_UNWRAP_MESSAGE);
        let _ = write_value(&mut bounded, defs, error, false, 0);
        let mut text = String::from_utf8_lossy(&text).into_owned();
        if text.len() >= MAX_UNWRAP_MESSAGE {
            text.push_str("...");
        }
        self.fail(
            at,
            RuntimeErrorKind::Unwrap,
            format!("called `unwrap` on an `Err`: {text}"),
        )
    }

    /// Push `Ok(value)` or `Err(message)`; enum 0 is `Result`.
    fn push_result(&mut self, result: Result<Value, String>) {
        let (variant, value) = match result {
            Ok(v) => (0, v),
            Err(message) => (1, Value::Str(Rc::from(message))),
        };
        self.stack.push(Value::Enum(Rc::new(EnumVal {
            def: 0,
            variant,
            fields: vec![value],
        })));
    }

    /// The input/output functions (`IO` instruction).
    fn io_call<W: Write>(
        &mut self,
        f: IoFn,
        at: usize,
        limits: Limits,
        out: &mut W,
    ) -> Result<(), RuntimeError> {
        use std::io::{BufRead, Write as _};
        let file_function = match f {
            IoFn::ReadLine => None,
            IoFn::ReadFile => Some("read_file"),
            IoFn::WriteFile => Some("write_file"),
            IoFn::AppendFile => Some("append_file"),
            IoFn::FileExists => Some("file_exists"),
        };
        if let Some(name) = file_function.filter(|_| !limits.allow_fs) {
            return Err(self.fail(
                at,
                RuntimeErrorKind::Io,
                format!(
                    "`{name}` refused: file access is disabled (`brique run` and `brique test` allow it with --allow-fs)"
                ),
            ));
        }
        match f {
            IoFn::ReadLine => {
                // Prompts printed with `print` must be visible before we block.
                if let Err(e) = out.flush() {
                    return Err(self.fail(at, RuntimeErrorKind::Io, format!("write failed: {e}")));
                }
                let mut line = String::new();
                let result = match std::io::stdin().lock().read_line(&mut line) {
                    Ok(0) => Err("end of input".to_string()),
                    Ok(_) => {
                        while line.ends_with('\n') || line.ends_with('\r') {
                            line.pop();
                        }
                        if line.len() > limits.max_string_len {
                            return Err(self.string_too_long(at, limits));
                        }
                        Ok(Value::Str(Rc::from(line)))
                    }
                    Err(e) => Err(format!("cannot read standard input: {e}")),
                };
                self.push_result(result);
            }
            IoFn::ReadFile => {
                let path = self.pop_str(at)?;
                let too_big =
                    std::fs::metadata(&*path).is_ok_and(|m| m.len() > limits.max_string_len as u64);
                if too_big {
                    return Err(self.fail(
                        at,
                        RuntimeErrorKind::StringTooLong,
                        format!("file `{path}` is larger than the string limit"),
                    ));
                }
                let result = match std::fs::read_to_string(&*path) {
                    Ok(text) if text.len() > limits.max_string_len => {
                        return Err(self.string_too_long(at, limits));
                    }
                    Ok(text) => Ok(Value::Str(Rc::from(text))),
                    Err(e) => Err(format!("cannot read `{path}`: {e}")),
                };
                self.push_result(result);
            }
            IoFn::WriteFile | IoFn::AppendFile => {
                let text = self.pop_str(at)?;
                let path = self.pop_str(at)?;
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
                let path = self.pop_str(at)?;
                self.stack
                    .push(Value::Bool(std::path::Path::new(&*path).exists()));
            }
        }
        Ok(())
    }

    /// The math functions (`MATH` instruction).
    fn math_call(&mut self, f: MathFn, at: usize) -> Result<(), RuntimeError> {
        use std::cmp::Ordering;
        match f {
            MathFn::AbsInt => {
                let n = self.pop_int(at)?;
                let r = n.checked_abs().ok_or_else(|| {
                    self.fail(
                        at,
                        RuntimeErrorKind::IntegerOverflow,
                        "integer overflow in negation",
                    )
                })?;
                self.stack.push(Value::Int(r));
            }
            MathFn::MinInt | MathFn::MaxInt => {
                let b = self.pop_int(at)?;
                let a = self.pop_int(at)?;
                self.stack.push(Value::Int(if f == MathFn::MinInt {
                    a.min(b)
                } else {
                    a.max(b)
                }));
            }
            MathFn::MinFloat | MathFn::MaxFloat => {
                let b = self.pop_float(at)?;
                let a = self.pop_float(at)?;
                let pick_a = match a.total_cmp(&b) {
                    Ordering::Less => f == MathFn::MinFloat,
                    Ordering::Greater => f == MathFn::MaxFloat,
                    Ordering::Equal => true,
                };
                self.stack.push(Value::Float(if pick_a { a } else { b }));
            }
            MathFn::Pow => {
                let b = self.pop_float(at)?;
                let a = self.pop_float(at)?;
                self.stack.push(Value::Float(a.powf(b)));
            }
            _ => {
                let x = self.pop_float(at)?;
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
                    _ => x.exp(),
                };
                self.stack.push(Value::Float(r));
            }
        }
        Ok(())
    }

    /// The list library functions (`LIST` instruction).
    fn list_call(&mut self, f: ListFn, at: usize, limits: Limits) -> Result<(), RuntimeError> {
        match f {
            ListFn::Sort => {
                let mut v = self.pop_list_owned(at)?;
                if let Some(first) = v.first() {
                    let d = std::mem::discriminant(first);
                    let sortable = matches!(
                        first,
                        Value::Int(_) | Value::Float(_) | Value::Str(_) | Value::Bool(_)
                    );
                    if !sortable || v.iter().any(|x| std::mem::discriminant(x) != d) {
                        return Err(self.mismatch(at, "expected a list of one sortable type"));
                    }
                }
                v.sort_by(|a, b| match (a, b) {
                    (Value::Int(x), Value::Int(y)) => x.cmp(y),
                    (Value::Float(x), Value::Float(y)) => x.total_cmp(y),
                    (Value::Str(x), Value::Str(y)) => x.cmp(y),
                    (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
                    _ => std::cmp::Ordering::Equal,
                });
                self.stack.push(Value::List(Rc::new(v)));
            }
            ListFn::Reverse => {
                let mut v = self.pop_list_owned(at)?;
                v.reverse();
                self.stack.push(Value::List(Rc::new(v)));
            }
            ListFn::SumInt => {
                let v = self.pop_list_owned(at)?;
                let mut total: i64 = 0;
                for x in &v {
                    let Value::Int(n) = x else {
                        return Err(self.mismatch(at, "expected a list of Ints"));
                    };
                    total = total.checked_add(*n).ok_or_else(|| {
                        self.fail(
                            at,
                            RuntimeErrorKind::IntegerOverflow,
                            "integer overflow in addition",
                        )
                    })?;
                }
                self.stack.push(Value::Int(total));
            }
            ListFn::SumFloat => {
                let v = self.pop_list_owned(at)?;
                let mut total = 0.0;
                for x in &v {
                    let Value::Float(n) = x else {
                        return Err(self.mismatch(at, "expected a list of Floats"));
                    };
                    total += n;
                }
                self.stack.push(Value::Float(total));
            }
            ListFn::MinInt | ListFn::MaxInt | ListFn::MinFloat | ListFn::MaxFloat => {
                let v = self.pop_list_owned(at)?;
                let want_min = matches!(f, ListFn::MinInt | ListFn::MinFloat);
                let name = if want_min { "min" } else { "max" };
                if v.is_empty() {
                    return Err(self.fail(
                        at,
                        RuntimeErrorKind::IndexOutOfBounds,
                        format!("`{name}` of an empty list"),
                    ));
                }
                let mut best = v[0].clone();
                for x in &v[1..] {
                    let ord = match (x, &best) {
                        (Value::Int(a), Value::Int(b)) => a.cmp(b),
                        (Value::Float(a), Value::Float(b)) => a.total_cmp(b),
                        _ => return Err(self.mismatch(at, "expected a list of numbers")),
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
                let b = self.pop_int(at)?;
                let a = self.pop_int(at)?;
                let n = b.checked_sub(a).unwrap_or(i64::MAX).max(0);
                if usize::try_from(n).map_or(true, |n| n > limits.max_collection_len) {
                    return Err(self.too_large(at, limits));
                }
                let v: Vec<Value> = (a..a + n).map(Value::Int).collect();
                self.stack.push(Value::List(Rc::new(v)));
            }
            ListFn::Slice => {
                let count = self.pop_int(at)?;
                let start = self.pop_int(at)?;
                let v = self.pop_list_owned(at)?;
                let len = v.len() as i64;
                let ok =
                    start >= 0 && count >= 0 && start.checked_add(count).is_some_and(|e| e <= len);
                if !ok {
                    return Err(self.fail(
                        at,
                        RuntimeErrorKind::IndexOutOfBounds,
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

    /// The string library functions (`STR` instruction).
    fn str_call(&mut self, f: StrFn, at: usize, limits: Limits) -> Result<(), RuntimeError> {
        match f {
            StrFn::Len => {
                let s = self.pop_str(at)?;
                self.stack.push(Value::Int(s.chars().count() as i64));
            }
            StrFn::Contains | StrFn::StartsWith | StrFn::EndsWith => {
                let pat = self.pop_str(at)?;
                let s = self.pop_str(at)?;
                let r = match f {
                    StrFn::Contains => s.contains(&*pat),
                    StrFn::StartsWith => s.starts_with(&*pat),
                    _ => s.ends_with(&*pat),
                };
                self.stack.push(Value::Bool(r));
            }
            StrFn::Find => {
                let pat = self.pop_str(at)?;
                let s = self.pop_str(at)?;
                let r = s.find(&*pat).map_or(-1, |b| s[..b].chars().count() as i64);
                self.stack.push(Value::Int(r));
            }
            StrFn::Substr => {
                let count = self.pop_int(at)?;
                let start = self.pop_int(at)?;
                let s = self.pop_str(at)?;
                let len = s.chars().count() as i64;
                let end = start.checked_add(count);
                let ok = start >= 0 && count >= 0 && end.is_some_and(|e| e <= len);
                if !ok {
                    return Err(self.fail(
                        at,
                        RuntimeErrorKind::IndexOutOfBounds,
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
                let s = self.pop_str(at)?;
                self.push_string(s.to_uppercase(), at, limits)?;
            }
            StrFn::ToLower => {
                let s = self.pop_str(at)?;
                self.push_string(s.to_lowercase(), at, limits)?;
            }
            StrFn::Trim => {
                let s = self.pop_str(at)?;
                self.stack.push(Value::Str(Rc::from(s.trim())));
            }
            StrFn::Replace => {
                let to = self.pop_str(at)?;
                let from = self.pop_str(at)?;
                let s = self.pop_str(at)?;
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
                    if out.len() > limits.max_string_len {
                        return Err(self.string_too_long(at, limits));
                    }
                }
                out.push_str(rest);
                self.push_string(out, at, limits)?;
            }
            StrFn::Split => {
                let sep = self.pop_str(at)?;
                let s = self.pop_str(at)?;
                let parts: Vec<Value> = if sep.is_empty() {
                    s.chars()
                        .map(|c| Value::Str(Rc::from(c.to_string())))
                        .collect()
                } else {
                    s.split(&*sep).map(|p| Value::Str(Rc::from(p))).collect()
                };
                if parts.len() > limits.max_collection_len {
                    return Err(self.too_large(at, limits));
                }
                self.stack.push(Value::List(Rc::new(parts)));
            }
            StrFn::Join => {
                let sep = self.pop_str(at)?;
                let Value::List(items) = self.pop(at)? else {
                    return Err(self.mismatch(at, "expected a List operand"));
                };
                let mut out = String::new();
                for (i, v) in items.iter().enumerate() {
                    let Value::Str(p) = v else {
                        return Err(self.mismatch(at, "expected a list of Strings"));
                    };
                    if i > 0 {
                        out.push_str(&sep);
                    }
                    out.push_str(p);
                    if out.len() > limits.max_string_len {
                        return Err(self.string_too_long(at, limits));
                    }
                }
                self.stack.push(Value::Str(Rc::from(out)));
            }
            StrFn::IntToStr => {
                let n = self.pop_int(at)?;
                self.stack.push(Value::Str(Rc::from(n.to_string())));
            }
            StrFn::FloatToStr => {
                let x = self.pop_float(at)?;
                self.stack.push(Value::Str(Rc::from(format!("{x:?}"))));
            }
            StrFn::BoolToStr => {
                let b = self.pop_bool(at)?;
                self.stack
                    .push(Value::Str(Rc::from(if b { "true" } else { "false" })));
            }
            StrFn::ParseInt => {
                let s = self.pop_str(at)?;
                let result = s.parse::<i64>().map(Value::Int).map_err(|_| {
                    // quote only the start of a long input
                    let shown: String = s.chars().take(40).collect();
                    let dots = if shown.len() < s.len() { "..." } else { "" };
                    format!("cannot parse \"{shown}{dots}\" as Int")
                });
                self.push_result(result);
            }
            StrFn::IsInt => {
                let s = self.pop_str(at)?;
                self.stack.push(Value::Bool(s.parse::<i64>().is_ok()));
            }
        }
        Ok(())
    }

    fn too_large(&self, at: usize, limits: Limits) -> RuntimeError {
        self.fail(
            at,
            RuntimeErrorKind::CollectionTooLarge,
            format!(
                "list exceeds the limit of {} elements",
                limits.max_collection_len
            ),
        )
    }

    fn out_of_bounds(&self, at: usize, index: i64, len: usize) -> RuntimeError {
        self.fail(
            at,
            RuntimeErrorKind::IndexOutOfBounds,
            format!("index {index} is out of range for a list of length {len}"),
        )
    }

    fn pop_list(&mut self, at: usize) -> Result<Rc<Vec<Value>>, RuntimeError> {
        match self.pop(at)? {
            Value::List(l) => Ok(l),
            _ => Err(self.mismatch(at, "expected a List operand")),
        }
    }

    fn mismatch(&self, at: usize, msg: &str) -> RuntimeError {
        self.fail(at, RuntimeErrorKind::TypeMismatch, msg)
    }

    fn pop(&mut self, at: usize) -> Result<Value, RuntimeError> {
        // Verified code cannot underflow; stay panic-free regardless.
        self.stack
            .pop()
            .ok_or_else(|| self.mismatch(at, "operand stack underflow"))
    }

    fn pop_key(&mut self, at: usize) -> Result<Key, RuntimeError> {
        let v = self.pop(at)?;
        Key::from_value(&v).ok_or_else(|| self.mismatch(at, "expected an Int, String or Bool key"))
    }

    fn show_key(&self, k: &Key) -> String {
        match k {
            Key::Bool(b) => b.to_string(),
            Key::Int(n) => n.to_string(),
            Key::Str(s) => format!("{:?}", &**s),
        }
    }

    fn pop_int(&mut self, at: usize) -> Result<i64, RuntimeError> {
        match self.pop(at)? {
            Value::Int(n) => Ok(n),
            _ => Err(self.mismatch(at, "expected an Int operand")),
        }
    }

    fn pop_float(&mut self, at: usize) -> Result<f64, RuntimeError> {
        match self.pop(at)? {
            Value::Float(f) => Ok(f),
            _ => Err(self.mismatch(at, "expected a Float operand")),
        }
    }

    fn pop_bool(&mut self, at: usize) -> Result<bool, RuntimeError> {
        match self.pop(at)? {
            Value::Bool(b) => Ok(b),
            _ => Err(self.mismatch(at, "expected a Bool operand")),
        }
    }

    fn pop_str(&mut self, at: usize) -> Result<Rc<str>, RuntimeError> {
        match self.pop(at)? {
            Value::Str(s) => Ok(s),
            _ => Err(self.mismatch(at, "expected a String operand")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brique_bytecode::{verify, CodeBuilder, LineEntry, Module};

    fn module(ops: &[Op], locals: u32, consts: Vec<Const>) -> VerifiedModule {
        let mut b = CodeBuilder::new();
        for op in ops {
            b.emit(*op);
        }
        let m = Module {
            global_count: 0,
            externs: vec![],
            constants: consts,
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: locals,
                code: b.finish(),
                lines: vec![LineEntry { offset: 0, line: 7 }],
            }],
        };
        verify(m).expect("test program must verify")
    }

    fn run_ops(ops: &[Op]) -> Result<String, RuntimeError> {
        run_with(ops, 0, vec![], Limits::default())
    }

    fn run_with(
        ops: &[Op],
        locals: u32,
        consts: Vec<Const>,
        limits: Limits,
    ) -> Result<String, RuntimeError> {
        let m = module(ops, locals, consts);
        let mut out = Vec::new();
        run(&m, &mut out, limits)?;
        Ok(String::from_utf8(out).unwrap())
    }

    fn binop(a: i64, b: i64, op: Op) -> Result<String, RuntimeError> {
        run_ops(&[Op::PushInt(a), Op::PushInt(b), op, Op::Print, Op::Halt])
    }

    #[test]
    fn arithmetic() {
        assert_eq!(binop(40, 2, Op::Add).unwrap(), "42\n");
        assert_eq!(binop(5, 7, Op::Sub).unwrap(), "-2\n");
        assert_eq!(binop(6, 7, Op::Mul).unwrap(), "42\n");
        assert_eq!(binop(7, 2, Op::Div).unwrap(), "3\n");
        assert_eq!(binop(-7, 2, Op::Div).unwrap(), "-3\n"); // truncates toward zero
        assert_eq!(binop(-7, 2, Op::Rem).unwrap(), "-1\n"); // sign follows dividend
    }

    #[test]
    fn overflow_is_an_error() {
        for (a, b, op) in [
            (i64::MAX, 1, Op::Add),
            (i64::MIN, 1, Op::Sub),
            (i64::MAX, 2, Op::Mul),
            (i64::MIN, -1, Op::Div),
            (i64::MIN, -1, Op::Rem),
        ] {
            let e = binop(a, b, op).unwrap_err();
            assert_eq!(e.kind, RuntimeErrorKind::IntegerOverflow, "{op:?}");
            assert_eq!(e.line, Some(7));
        }
        let e = run_ops(&[Op::PushInt(i64::MIN), Op::Neg, Op::Print, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::IntegerOverflow);
    }

    #[test]
    fn boundary_values_that_do_not_overflow() {
        assert_eq!(
            binop(i64::MAX, 0, Op::Add).unwrap(),
            format!("{}\n", i64::MAX)
        );
        assert_eq!(
            binop(i64::MIN, 1, Op::Div).unwrap(),
            format!("{}\n", i64::MIN)
        );
        assert_eq!(binop(i64::MIN, 1, Op::Rem).unwrap(), "0\n");
    }

    #[test]
    fn division_by_zero() {
        for op in [Op::Div, Op::Rem] {
            let e = binop(1, 0, op).unwrap_err();
            assert_eq!(e.kind, RuntimeErrorKind::DivisionByZero);
        }
        assert!(binop(1, 0, Op::Div)
            .unwrap_err()
            .to_string()
            .contains("division by zero"));
    }

    #[test]
    fn comparisons_and_logic() {
        let t =
            |a, b, op| run_ops(&[Op::PushInt(a), Op::PushInt(b), op, Op::Print, Op::Halt]).unwrap();
        assert_eq!(t(1, 2, Op::Lt), "true\n");
        assert_eq!(t(2, 2, Op::Le), "true\n");
        assert_eq!(t(2, 2, Op::Gt), "false\n");
        assert_eq!(t(3, 2, Op::Ge), "true\n");
        assert_eq!(t(2, 2, Op::Eq), "true\n");
        assert_eq!(t(2, 3, Op::Ne), "true\n");
        let o = run_ops(&[Op::PushBool(true), Op::Not, Op::Print, Op::Halt]).unwrap();
        assert_eq!(o, "false\n");
    }

    #[test]
    fn strings_concat_and_equality() {
        let consts = vec![Const::Str("foo".into()), Const::Str("bar".into())];
        let out = run_with(
            &[
                Op::PushString(0),
                Op::PushString(1),
                Op::Concat,
                Op::Dup,
                Op::Print,
                Op::PushString(0),
                Op::Eq,
                Op::Print,
                Op::Halt,
            ],
            0,
            consts,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out, "foobar\nfalse\n");
    }

    #[test]
    fn locals() {
        let out = run_with(
            &[
                Op::PushInt(5),
                Op::StoreLocal(1),
                Op::LoadLocal(1),
                Op::LoadLocal(1),
                Op::Mul,
                Op::Print,
                Op::Halt,
            ],
            2,
            vec![],
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out, "25\n");
    }

    #[test]
    fn jumps_select_branches() {
        let mut b = CodeBuilder::new();
        b.emit(Op::PushBool(false));
        let jf = b.emit(Op::JumpIfFalse(0));
        b.emit(Op::PushInt(1));
        b.emit(Op::Print);
        let j = b.emit(Op::Jump(0));
        let else_at = b.here();
        b.emit(Op::PushInt(2));
        b.emit(Op::Print);
        let end = b.here();
        b.emit(Op::Halt);
        b.patch_jump(jf, else_at);
        b.patch_jump(j, end);
        let m = verify(Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: 0,
                code: b.finish(),
                lines: vec![],
            }],
        })
        .unwrap();
        let mut out = Vec::new();
        run(&m, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "2\n");
    }

    #[test]
    fn step_limit_stops_infinite_loops() {
        let mut b = CodeBuilder::new();
        let top = b.here();
        let j = b.emit(Op::Jump(0));
        b.patch_jump(j, top);
        let m = verify(Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: 0,
                code: b.finish(),
                lines: vec![],
            }],
        })
        .unwrap();
        let limits = Limits {
            max_steps: 1_000,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::StepLimitExceeded);
        assert_eq!(e.line, None);
    }

    #[test]
    fn string_growth_is_bounded() {
        let consts = vec![Const::Str("xxxxxxxx".into())];
        let e = run_with(
            &[
                Op::PushString(0),
                Op::PushString(0),
                Op::Concat,
                Op::Print,
                Op::Halt,
            ],
            0,
            consts,
            Limits {
                max_string_len: 10,
                ..Limits::default()
            },
        )
        .unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::StringTooLong);
    }

    #[test]
    fn hand_crafted_type_confusion_is_an_error_not_a_panic() {
        // Verifier cannot see value types; the VM must catch them.
        let e = run_ops(&[
            Op::PushBool(true),
            Op::PushInt(1),
            Op::Add,
            Op::Print,
            Op::Halt,
        ])
        .unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
        let e = run_ops(&[
            Op::PushInt(1),
            Op::PushBool(true),
            Op::Eq,
            Op::Print,
            Op::Halt,
        ])
        .unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
        let e = run_ops(&[Op::PushInt(1), Op::Not, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
    }

    fn two_fn(main: &[Op], callee: &[Op], arity: u32, locals: u32) -> VerifiedModule {
        let enc = |ops: &[Op]| {
            let mut b = CodeBuilder::new();
            for op in ops {
                b.emit(*op);
            }
            b.finish()
        };
        let mk = |name: &str, arity, local_count, code| Function {
            name: name.into(),
            arity,
            local_count,
            code,
            lines: vec![LineEntry { offset: 0, line: 3 }],
        };
        verify(Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![
                mk("main", 0, 0, enc(main)),
                mk("f", arity, locals, enc(callee)),
            ],
        })
        .expect("test module must verify")
    }

    #[test]
    fn call_passes_arguments_in_order_and_returns_a_value() {
        // f(a, b) = a - b ; main prints f(10, 3)
        let m = two_fn(
            &[
                Op::PushInt(10),
                Op::PushInt(3),
                Op::Call(1),
                Op::Print,
                Op::Halt,
            ],
            &[Op::LoadLocal(0), Op::LoadLocal(1), Op::Sub, Op::Return],
            2,
            2,
        );
        let mut out = Vec::new();
        run(&m, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "7\n");
    }

    #[test]
    fn callee_locals_beyond_parameters_start_as_unit_and_are_private() {
        // f(a): let t = a + 1; return t   (2 locals); main's own stack is untouched
        let m = two_fn(
            &[
                Op::PushInt(99),
                Op::PushInt(1),
                Op::Call(1),
                Op::Print,
                Op::Print,
                Op::Halt,
            ],
            &[
                Op::LoadLocal(0),
                Op::PushInt(1),
                Op::Add,
                Op::StoreLocal(1),
                Op::LoadLocal(1),
                Op::Return,
            ],
            1,
            2,
        );
        let mut out = Vec::new();
        run(&m, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "2\n99\n");
    }

    #[test]
    fn unbounded_recursion_hits_the_depth_limit() {
        // f() calls itself forever
        let m = two_fn(
            &[Op::Call(1), Op::Pop, Op::Halt],
            &[Op::Call(1), Op::Return],
            0,
            0,
        );
        let limits = Limits {
            max_call_depth: 50,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::CallDepthExceeded);
        assert_eq!(e.function, "f");
        assert_eq!(e.line, Some(3));
        assert!(e.message.contains("limit is 50"));
    }

    #[test]
    fn deep_but_bounded_recursion_works_and_depth_is_exact() {
        // g(n) = n == 0 ? 0 : g(n - 1)
        let mut b = CodeBuilder::new();
        b.emit(Op::LoadLocal(0));
        b.emit(Op::PushInt(0));
        b.emit(Op::Eq);
        let jf = b.emit(Op::JumpIfFalse(0));
        b.emit(Op::PushInt(0));
        b.emit(Op::Return);
        let rec = b.here();
        b.patch_jump(jf, rec);
        b.emit(Op::LoadLocal(0));
        b.emit(Op::PushInt(1));
        b.emit(Op::Sub);
        b.emit(Op::Call(1));
        b.emit(Op::Return);
        let callee = b.finish();
        let main = {
            let mut b = CodeBuilder::new();
            b.emit(Op::PushInt(998));
            b.emit(Op::Call(1));
            b.emit(Op::Print);
            b.emit(Op::Halt);
            b.finish()
        };
        let mk = |name: &str, arity, local_count, code| Function {
            name: name.into(),
            arity,
            local_count,
            code,
            lines: vec![],
        };
        let m = verify(Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![mk("main", 0, 0, main), mk("g", 1, 1, callee)],
        })
        .unwrap();
        // 998 recursive calls + the first call + main = 1000 frames
        let at_limit = Limits {
            max_call_depth: 1000,
            ..Limits::default()
        };
        let mut out = Vec::new();
        run(&m, &mut out, at_limit).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "0\n");
        let below = Limits {
            max_call_depth: 999,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), below).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::CallDepthExceeded);
    }

    #[test]
    fn trap_is_a_runtime_error() {
        let m = two_fn(&[Op::Call(1), Op::Pop, Op::Halt], &[Op::Trap], 0, 0);
        let e = run(&m, &mut Vec::new(), Limits::default()).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::Trap);
        assert_eq!(e.function, "f");
    }

    #[test]
    fn step_limit_counts_instructions_across_frames() {
        let m = two_fn(
            &[Op::Call(1), Op::Pop, Op::Halt],
            &[Op::PushUnit, Op::Return],
            0,
            0,
        );
        // main: CALL(1) .. f: PUSH_UNIT, RETURN (3) .. main: POP, HALT => 5 steps
        let ok = Limits {
            max_steps: 5,
            ..Limits::default()
        };
        assert!(run(&m, &mut Vec::new(), ok).is_ok());
        let tight = Limits {
            max_steps: 4,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), tight).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::StepLimitExceeded);
    }

    fn fbin(a: f64, b: f64, op: Op) -> String {
        run_ops(&[Op::PushFloat(a), Op::PushFloat(b), op, Op::Print, Op::Halt]).unwrap()
    }

    #[test]
    fn float_ops() {
        assert_eq!(fbin(1.5, 2.0, Op::FAdd), "3.5\n");
        assert_eq!(fbin(1.5, 2.0, Op::FSub), "-0.5\n");
        assert_eq!(fbin(1.5, 2.0, Op::FMul), "3.0\n");
        assert_eq!(fbin(1.0, 4.0, Op::FDiv), "0.25\n");
        assert_eq!(fbin(-7.5, 2.0, Op::FRem), "-1.5\n");
        assert_eq!(fbin(1.0, 0.0, Op::FDiv), "inf\n");
        assert_eq!(fbin(0.0, 0.0, Op::FDiv), "NaN\n");
        assert_eq!(fbin(1.0, 2.0, Op::FLt), "true\n");
        assert_eq!(fbin(2.0, 2.0, Op::FLe), "true\n");
        assert_eq!(fbin(f64::NAN, 2.0, Op::FGe), "false\n");
        assert_eq!(fbin(f64::NAN, f64::NAN, Op::Eq), "false\n");
        assert_eq!(fbin(f64::NAN, f64::NAN, Op::Ne), "true\n");
    }

    #[test]
    fn float_conversions_and_type_confusion() {
        let t = |ops: &[Op]| run_ops(ops);
        assert_eq!(
            t(&[Op::PushInt(3), Op::IntToFloat, Op::Print, Op::Halt]).unwrap(),
            "3.0\n"
        );
        assert_eq!(
            t(&[Op::PushFloat(-2.9), Op::FloatToInt, Op::Print, Op::Halt]).unwrap(),
            "-2\n"
        );
        let e = t(&[Op::PushFloat(f64::NAN), Op::FloatToInt, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::InvalidConversion);
        let e = t(&[Op::PushFloat(2f64.powi(63)), Op::FloatToInt, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::InvalidConversion);
        // hand-written bytecode that mixes types fails cleanly
        let e = t(&[Op::PushInt(1), Op::PushFloat(1.0), Op::FAdd, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
        let e = t(&[Op::PushFloat(1.0), Op::PushFloat(1.0), Op::Add, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
        let e = t(&[Op::PushFloat(1.0), Op::PushInt(1), Op::Eq, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
    }

    #[test]
    fn write_errors_surface() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("disk on fire"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let m = module(&[Op::PushInt(1), Op::Print, Op::Halt], 0, vec![]);
        let e = run(&m, &mut Broken, Limits::default()).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::Io);
    }

    #[test]
    fn lists_tuples_and_printing() {
        let consts = vec![Const::Str("a\"b".into())];
        let out = run_with(
            &[
                Op::NewList,
                Op::PushInt(1),
                Op::ListAppend,
                Op::PushInt(2),
                Op::ListAppend,
                Op::Print,
                Op::PushInt(7),
                Op::PushString(0),
                Op::MakeTuple(2),
                Op::Print,
                Op::NewList,
                Op::PushString(0),
                Op::ListAppend,
                Op::Print,
                Op::NewList,
                Op::Print,
                Op::PushString(0),
                Op::Print,
                Op::PushFloat(1.0),
                Op::PushBool(true),
                Op::MakeTuple(2),
                Op::TupleGet(0),
                Op::Print,
                Op::Halt,
            ],
            0,
            consts,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(
            out,
            "[1, 2]\n(7, \"a\\\"b\")\n[\"a\\\"b\"]\n[]\na\"b\n1.0\n"
        );
    }

    #[test]
    fn list_value_semantics_and_in_place_updates() {
        // var a = [1]; let b = a; push(a, 2); a[0] = 9; print a; print b
        let out = run_with(
            &[
                Op::NewList,
                Op::PushInt(1),
                Op::ListAppend,
                Op::StoreLocal(0),
                Op::LoadLocal(0),
                Op::StoreLocal(1),
                Op::PushInt(2),
                Op::ListPush(0),
                Op::PushInt(0),
                Op::PushInt(9),
                Op::ListSet(0),
                Op::LoadLocal(0),
                Op::Print,
                Op::LoadLocal(1),
                Op::Print,
                Op::LoadLocal(0),
                Op::ListLen,
                Op::Print,
                Op::LoadLocal(0),
                Op::LoadLocal(1),
                Op::Eq,
                Op::Print,
                Op::LoadLocal(1),
                Op::LoadLocal(1),
                Op::Eq,
                Op::Print,
                Op::Halt,
            ],
            2,
            vec![],
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out, "[9, 2]\n[1]\n2\nfalse\ntrue\n");
    }

    #[test]
    fn index_errors_and_collection_limit() {
        for idx in [3, -1, i64::MIN] {
            let e = run_ops(&[
                Op::NewList,
                Op::PushInt(1),
                Op::ListAppend,
                Op::PushInt(idx),
                Op::ListGet,
                Op::Halt,
            ])
            .unwrap_err();
            assert_eq!(e.kind, RuntimeErrorKind::IndexOutOfBounds);
            assert!(e.message.contains("length 1"));
        }
        let e = run_with(
            &[
                Op::NewList,
                Op::StoreLocal(0),
                Op::PushInt(0),
                Op::PushInt(1),
                Op::ListSet(0),
                Op::Halt,
            ],
            1,
            vec![],
            Limits::default(),
        )
        .unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::IndexOutOfBounds);
        // push in a loop until the limit
        let mut b = CodeBuilder::new();
        b.emit(Op::NewList);
        b.emit(Op::StoreLocal(0));
        let top = b.here();
        b.emit(Op::PushInt(1));
        b.emit(Op::ListPush(0));
        b.emit(Op::Jump(top as u32));
        let m = Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: 1,
                code: b.finish(),
                lines: vec![],
            }],
        };
        let m = verify(m).unwrap();
        let limits = Limits {
            max_collection_len: 100,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::CollectionTooLarge);
    }
}
