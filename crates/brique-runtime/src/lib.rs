//! What a compiled BRIQUE program calls while it runs: values, printing,
//! errors. The JIT uses it as an ordinary crate. Executables are linked with a
//! copy of it that also has `main` (see `build.rs`).
//!
//! # How values are represented
//!
//! `Int`, `Float` and `Bool` are plain machine values. Everything else is a
//! `*mut Value`: a box that belongs to exactly one variable or temporary of the
//! compiled program. Passing such a value on means either giving the box away
//! or making another with [`rt_clone`], which only copies a reference count.
//! Where a value of any type goes through one parameter, it is a pair: 64 bits
//! and one of the codes of [`kind`].
//!
//! # Safety of the functions
//!
//! `Ctx` is created by [`start`], lives until the program's entry function
//! returns, and is only reached through the pointer passed to compiled code,
//! which never stores it. The functions are called only by code that
//! `brique-native` generated from type-checked HIR, never from unverified
//! bytecode. That code passes this context, boxes it owns (or borrows from a
//! variable nothing changes meanwhile), and never uses a box it gave away.
#![cfg_attr(all(brique_standalone, windows), no_main)]
#![allow(unsafe_code)]

#[cfg(brique_standalone)]
mod dl;
mod fiber;
pub mod image;
pub mod memory;
mod tasks;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::rc::Rc;
use std::sync::Arc;

use brique_types::{IoFn, JsonFn, ListFn, MathFn, NumFn, StrFn};
use brique_values::library::{self, Fault};
pub use tasks::{rt_await, rt_task, rt_yield};

pub use brique_values::{Bounds, Defs, EnumDef, RuntimeError, RuntimeErrorKind, StructDef};
use brique_values::{ClosureVal, EnumVal, Key, Stack, StructVal, Value, WorkerOutput, Workers};

/// Error codes passed from generated code to [`rt_fail`].
pub mod code {
    pub const ADD: i64 = 1;
    pub const SUB: i64 = 2;
    pub const MUL: i64 = 3;
    pub const NEG: i64 = 4;
    pub const DIV_OVERFLOW: i64 = 5;
    pub const REM_OVERFLOW: i64 = 6;
    pub const DIV_ZERO: i64 = 7;
    pub const REM_ZERO: i64 = 8;
    pub const CALL_DEPTH: i64 = 9;
    pub const STEPS: i64 = 10;
    pub const NO_RETURN: i64 = 11;
    pub const STACK: i64 = 12;
}

/// What the 64 bits of a value of any type are.
pub mod kind {
    pub const INT: i64 = 0;
    pub const FLOAT: i64 = 1;
    pub const BOOL: i64 = 2;
    /// A box given to the callee.
    pub const OWNED: i64 = 3;
    /// A box, or a place inside one, that the callee may only read.
    pub const BORROWED: i64 = 4;
    pub const UNIT: i64 = 5;
    pub const UINT: i64 = 6;
    pub const FLOAT32: i64 = 7;
    pub const CHAR: i64 = 8;
    /// The handle of a task.
    pub const TASK: i64 = 9;
}

/// Operations of [`rt_op`]: a family, and in the bits above it which member.
pub mod op {
    pub const STRING: i64 = 0;
    pub const LIST: i64 = 1;
    pub const MATH: i64 = 2;
    pub const IO: i64 = 3;
    pub const TUPLE: i64 = 4;
    pub const STRUCT: i64 = 5;
    /// The member is the definition, and above 40 bits the variant.
    pub const ENUM: i64 = 6;
    pub const NEW_LIST: i64 = 7;
    pub const NEW_MAP: i64 = 8;
    pub const NEW_SET: i64 = 9;
    pub const MAP_GET: i64 = 10;
    pub const HAS: i64 = 11;
    pub const KEYS: i64 = 12;
    pub const VALUES: i64 = 13;
    pub const LEN: i64 = 14;
    pub const EQUAL: i64 = 15;
    pub const SHOW: i64 = 16;
    pub const NUM: i64 = 17;
    /// The member is the function; the first argument is its address.
    pub const CLOSURE: i64 = 18;
    /// The first arguments are the address of the code and the kind of what it
    /// returns.
    pub const SPAWN: i64 = 19;
    /// A function for which `await` waits; gives its task.
    pub const IO_START: i64 = 20;
    /// The definition of the enum `Json` is above 40 bits.
    pub const JSON: i64 = 21;

    pub const MEMBER_SHIFT: u32 = 8;
    pub const VARIANT_SHIFT: u32 = 40;
}

/// Layout shared with generated code: the first fields are read and written by
/// compiled code at the offsets of [`offset`].
#[repr(C)]
pub struct Ctx<'a> {
    /// Remaining budget; each loop iteration and each call costs 1.
    fuel: i64,
    /// Active call frames, including the entry function.
    depth: i64,
    /// Non-zero once a run-time error was recorded.
    error: i64,
    max_depth: i64,
    /// Two cells for each global: numbers in the first, boxes in the second.
    globals: *mut u64,
    /// The string literals, as places to borrow.
    literals: *const *const Value,
    /// Compiled code makes no call with a stack pointer below this address; 0
    /// for the stack of the thread, which has a limit of its own.
    stack_limit: usize,
    max_steps: u64,
    bounds: Bounds,
    texts: Vec<String>,
    func_names: Vec<String>,
    defs: Defs,
    out: &'a mut (dyn Write + Send),
    tasks: tasks::Tasks,
    /// The limits `max_depth` comes from: for one task, and for all together.
    call_limit: i64,
    total_calls: i64,
    max_tasks: usize,
    largest_frame: usize,
    allow_ffi: bool,
    externs: Vec<Extern>,
    /// Address of each C function already used.
    addresses: Vec<Option<usize>>,
    find: &'a mut Find,
    failure: Option<RuntimeError>,
    /// What the threads of workers need to run this program.
    program: Arc<Program>,
    limits: Limits,
    /// Waited for before the program ends.
    workers: Workers,
}

/// Byte offsets of the fields of [`Ctx`] that compiled code uses.
pub mod offset {
    pub const FUEL: i32 = 0;
    pub const DEPTH: i32 = 8;
    pub const ERROR: i32 = 16;
    pub const MAX_DEPTH: i32 = 24;
    pub const GLOBALS: i32 = 32;
    pub const LITERALS: i32 = 40;
    pub const STACK_LIMIT: i32 = 48;
}

/// The part of a compiled program that is not code.
#[derive(Debug, Clone, Default)]
pub struct Program {
    pub func_names: Vec<String>,
    /// String literals and messages.
    pub texts: Vec<String>,
    pub defs: Defs,
    pub globals: usize,
    /// Bytes of stack that the largest function uses.
    pub largest_frame: usize,
    pub externs: Vec<Extern>,
}

/// A C function: the library, or the whole process, and its name there.
#[derive(Debug, Clone)]
pub struct Extern {
    pub library: Option<String>,
    pub symbol: String,
}

/// Finds the address of a C function, or says why it cannot.
pub type Find = dyn FnMut(&Extern) -> Result<usize, String> + Send;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_steps: u64,
    pub max_depth: usize,
    /// Calls active in all the tasks together.
    pub max_total_calls: usize,
    pub max_tasks: usize,
    /// Whether C functions may be called.
    pub allow_ffi: bool,
    pub bounds: Bounds,
}

/// The entry function of a compiled program.
pub type Entry = unsafe extern "C" fn(*mut Ctx<'static>);

/// Stack for running compiled code: room for 10,000 frames of 50 KB, that is of
/// functions with thousands of variables. Only the part that is used takes
/// memory.
const STACK_SIZE: usize = 512 * 1024 * 1024;

/// Run a compiled program. The outer error is that it could not start.
///
/// # Safety
/// `entry` must be the entry function `brique-native` made for `program`.
pub unsafe fn start(
    entry: Entry,
    program: Program,
    limits: Limits,
    find: &mut Find,
    out: &mut (dyn Write + Send),
) -> std::io::Result<Result<(), RuntimeError>> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn_scoped(scope, move || run(entry, program, limits, find, out))?;
        thread
            .join()
            .map_err(|_| std::io::Error::other("the runtime failed"))
    })
}

fn run(
    entry: Entry,
    program: Program,
    limits: Limits,
    find: &mut Find,
    out: &mut (dyn Write + Send),
) -> Result<(), RuntimeError> {
    let program = Arc::new(program);
    run_from(Start::Entry(entry), program, limits, find, out)
}

/// Where a thread starts: the program, or the function of a worker with its end
/// of the link.
enum Start {
    Entry(Entry),
    Worker(usize, Value),
}

/// Stack of the thread of a worker.
const WORKER_STACK: usize = 64 * 1024 * 1024;

fn run_from(
    start: Start,
    program: Arc<Program>,
    limits: Limits,
    find: &mut Find,
    out: &mut (dyn Write + Send),
) -> Result<(), RuntimeError> {
    let literals: Vec<Value> = program
        .texts
        .iter()
        .map(|t| Value::Str(Rc::from(t.as_str())))
        .collect();
    let places: Vec<*const Value> = literals.iter().map(std::ptr::from_ref).collect();
    let mut globals = vec![0u64; program.globals * 2];
    let call_limit = i64::try_from(limits.max_depth).unwrap_or(i64::MAX);
    let mut ctx = Ctx {
        fuel: i64::try_from(limits.max_steps).unwrap_or(i64::MAX),
        depth: 1,
        error: 0,
        max_depth: call_limit,
        globals: globals.as_mut_ptr(),
        literals: places.as_ptr(),
        stack_limit: 0,
        max_steps: limits.max_steps,
        bounds: limits.bounds,
        texts: program.texts.clone(),
        func_names: program.func_names.clone(),
        defs: program.defs.clone(),
        out,
        tasks: tasks::Tasks::new(),
        call_limit,
        total_calls: i64::try_from(limits.max_total_calls).unwrap_or(i64::MAX),
        max_tasks: limits.max_tasks,
        largest_frame: program.largest_frame,
        allow_ffi: limits.allow_ffi,
        addresses: vec![None; program.externs.len()],
        externs: program.externs.clone(),
        program: program.clone(),
        limits,
        workers: Workers::default(),
        find,
        failure: None,
    };
    // SAFETY: `start`'s caller vouches for `entry`; the context and what it
    // points to live until it returns, and the lifetime is erased only for
    // that long.
    unsafe {
        let context = std::ptr::from_mut(&mut ctx).cast::<Ctx<'static>>();
        match start {
            Start::Entry(entry) => entry(context),
            Start::Worker(code, link) => {
                // the function of a worker takes its link and returns nothing
                let code = std::mem::transmute::<
                    usize,
                    unsafe extern "C" fn(*mut Ctx<'static>, *const u64) -> u64,
                >(code);
                let args = [give(link)];
                code(context, args.as_ptr());
            }
        }
    }
    // the code must stay where it is until they have ended
    drop(std::mem::take(&mut ctx.workers));
    let failure = ctx.failure.take();
    for cell in globals.iter().skip(1).step_by(2) {
        // SAFETY: the second cell of a global is null or a box it owns.
        unsafe { rt_drop(*cell as *mut Value) };
    }
    failure.map_or(Ok(()), Err)
}

impl Ctx<'_> {
    fn record(&mut self, kind: RuntimeErrorKind, message: String, line: i64, func: i64) {
        if self.failure.is_some() {
            return;
        }
        self.error = 1;
        self.failure = Some(RuntimeError {
            kind,
            message,
            function: self
                .func_names
                .get(func as usize)
                .cloned()
                .unwrap_or_default(),
            line: u32::try_from(line).ok().filter(|l| *l > 0),
        });
    }

    /// The result, or a neutral one after recording the error.
    fn check<T>(&mut self, r: Result<T, Fault>, or: T, line: i64, func: i64) -> T {
        r.unwrap_or_else(|(kind, message)| {
            self.record(kind, message, line, func);
            or
        })
    }
}

fn boxed(v: Value) -> *mut Value {
    Box::into_raw(Box::new(v))
}

/// The value given as `bits` of kind `k`.
///
/// # Safety
/// A box must be what the kind says.
unsafe fn take(bits: u64, k: i64) -> Value {
    match k {
        kind::INT => Value::Int(bits as i64),
        kind::FLOAT => Value::Float(f64::from_bits(bits)),
        kind::BOOL => Value::Bool(bits & 0xff != 0),
        kind::UINT => Value::UInt(bits),
        kind::FLOAT32 => Value::Float32(f32::from_bits(bits as u32)),
        // compiled code only makes characters from characters
        kind::TASK => Value::Task(bits as usize),
        kind::CHAR => Value::Char(char::from_u32(bits as u32).unwrap_or_default()),
        // SAFETY: the caller gave this box away.
        kind::OWNED => *unsafe { Box::from_raw(bits as *mut Value) },
        // SAFETY: the caller lent it.
        kind::BORROWED => unsafe { (*(bits as *const Value)).clone() },
        _ => Value::Unit,
    }
}

/// A result for compiled code, which knows its type.
fn give(v: Value) -> u64 {
    match v {
        Value::Int(n) => n as u64,
        Value::Float(x) => x.to_bits(),
        Value::Bool(b) => u64::from(b),
        Value::UInt(n) => n,
        Value::Float32(x) => u64::from(x.to_bits()),
        Value::Char(c) => u64::from(u32::from(c)),
        Value::Task(id) => id as u64,
        Value::Unit => 0,
        v => boxed(v) as u64,
    }
}

/// The same for a value that stays where it is.
fn read(v: &Value) -> u64 {
    match v {
        Value::Int(n) => *n as u64,
        Value::Float(x) => x.to_bits(),
        Value::Bool(b) => u64::from(*b),
        Value::UInt(n) => *n,
        Value::Float32(x) => u64::from(x.to_bits()),
        Value::Char(c) => u64::from(u32::from(*c)),
        Value::Task(id) => *id as u64,
        Value::Unit => 0,
        v => std::ptr::from_ref(v) as u64,
    }
}

/// Keys come from the type checker, so there is always one.
fn key(v: &Value) -> Result<Key, Fault> {
    Key::from_value(v).ok_or_else(|| library::mismatch("expected an Int, String or Bool key"))
}

// Every function below: see "Safety of the functions" above.

/// Another box with the same value.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_clone(v: *const Value) -> *mut Value {
    boxed(unsafe { (*v).clone() })
}

/// Free a box; null is ignored.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_drop(v: *mut Value) {
    if !v.is_null() {
        drop(unsafe { Box::from_raw(v) });
    }
}

/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_print(ctx: *mut Ctx<'static>, bits: u64, k: i64, line: i64, func: i64) {
    let ctx = unsafe { &mut *ctx };
    let owned;
    let v = if k == kind::BORROWED {
        unsafe { &*(bits as *const Value) }
    } else {
        owned = unsafe { take(bits, k) };
        &owned
    };
    let r = brique_values::write_value(&mut ctx.out, &ctx.defs, v, false, 0)
        .and_then(|()| ctx.out.write_all(b"\n"));
    if let Err(e) = r {
        ctx.record(
            RuntimeErrorKind::Io,
            format!("write failed: {e}"),
            line,
            func,
        );
    }
}

/// `a + b` on strings, both only read.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_concat(
    ctx: *mut Ctx<'static>,
    a: *const Value,
    b: *const Value,
    line: i64,
    func: i64,
) -> *mut Value {
    let ctx = unsafe { &mut *ctx };
    let r = match unsafe { (&*a, &*b) } {
        (Value::Str(a), Value::Str(b)) => library::concat(a, b, &ctx.bounds),
        _ => Err(library::mismatch("expected a String operand")),
    };
    boxed(ctx.check(r, Value::Unit, line, func))
}

/// The address of the machine code of a closure.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_code(v: *const Value) -> i64 {
    match unsafe { &*v } {
        Value::Closure(c) => c.code as i64,
        _ => 0,
    }
}

/// The variant of an enum value.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_variant(v: *const Value) -> i64 {
    match unsafe { &*v } {
        Value::Enum(e) => i64::from(e.variant),
        _ => -1,
    }
}

/// Member `k` of a tuple, struct or enum: a number, or a place inside it.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_field(v: *const Value, k: i64) -> u64 {
    library::field(unsafe { &*v }, k as u8).map_or(0, read)
}

/// `list[i]`: a number, or a place inside the list.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_index(
    ctx: *mut Ctx<'static>,
    list: *const Value,
    i: i64,
    line: i64,
    func: i64,
) -> u64 {
    match library::list_get(unsafe { &*list }, i) {
        Ok(v) => read(v),
        Err(e) => unsafe { &mut *ctx }.check(Err(e), 0, line, func),
    }
}

/// The value in an `Ok` or a `Some`, as a new one.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_unwrap(
    ctx: *mut Ctx<'static>,
    v: *const Value,
    line: i64,
    func: i64,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let r = library::unwrap(unsafe { &*v }, &ctx.defs);
    give(ctx.check(r, Value::Unit, line, func))
}

/// The end of `attempt(f)`: the value that `f` gave in an `Ok`, or its error in an
/// `Err`. What `f` used when it failed is not freed: see the crate's documentation.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_attempt(ctx: *mut Ctx<'static>, bits: u64, value_kind: i64) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let result = match &ctx.failure {
        None => Ok(unsafe { take(bits, value_kind) }),
        // it goes on to the end of the program
        Some(e) if !e.kind.can_be_taken() => return 0,
        Some(e) => Err(e.summary()),
    };
    ctx.failure = None;
    ctx.error = 0;
    give(library::result(result))
}

/// `s.k = value`
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_set_field(
    ctx: *mut Ctx<'static>,
    s: *mut Value,
    k: i64,
    bits: u64,
    value_kind: i64,
    line: i64,
    func: i64,
) {
    let v = unsafe { take(bits, value_kind) };
    let r = library::set_field(unsafe { &mut *s }, k as u8, v);
    unsafe { &mut *ctx }.check(r, (), line, func);
}

/// `list[i] = value`
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_set_index(
    ctx: *mut Ctx<'static>,
    list: *mut Value,
    i: i64,
    bits: u64,
    value_kind: i64,
    line: i64,
    func: i64,
) {
    let v = unsafe { take(bits, value_kind) };
    let r = library::list_set(unsafe { &mut *list }, i, v);
    unsafe { &mut *ctx }.check(r, (), line, func);
}

/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_push(
    ctx: *mut Ctx<'static>,
    list: *mut Value,
    bits: u64,
    value_kind: i64,
    line: i64,
    func: i64,
) {
    let ctx = unsafe { &mut *ctx };
    let v = unsafe { take(bits, value_kind) };
    let r = library::list_push(unsafe { &mut *list }, v, &ctx.bounds);
    ctx.check(r, (), line, func);
}

/// `map[key] = value`
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_map_set(
    ctx: *mut Ctx<'static>,
    map: *mut Value,
    key_bits: u64,
    key_kind: i64,
    bits: u64,
    value_kind: i64,
    line: i64,
    func: i64,
) {
    let ctx = unsafe { &mut *ctx };
    let (k, v) = unsafe { (take(key_bits, key_kind), take(bits, value_kind)) };
    let r = key(&k).and_then(|k| library::map_set(unsafe { &mut *map }, k, v, &ctx.bounds));
    ctx.check(r, (), line, func);
}

/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_set_add(
    ctx: *mut Ctx<'static>,
    set: *mut Value,
    bits: u64,
    value_kind: i64,
    line: i64,
    func: i64,
) {
    let ctx = unsafe { &mut *ctx };
    let k = unsafe { take(bits, value_kind) };
    let r = key(&k).and_then(|k| library::set_add(unsafe { &mut *set }, k, &ctx.bounds));
    ctx.check(r, (), line, func);
}

/// Remove a key from a map or a set.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_remove(
    ctx: *mut Ctx<'static>,
    c: *mut Value,
    bits: u64,
    value_kind: i64,
    line: i64,
    func: i64,
) {
    let k = unsafe { take(bits, value_kind) };
    let r = key(&k).and_then(|k| library::remove(unsafe { &mut *c }, &k));
    unsafe { &mut *ctx }.check(r, (), line, func);
}

/// One argument of [`rt_op`].
#[repr(C)]
pub struct Arg {
    bits: u64,
    kind: i64,
}

/// The operations that need no speed: `what` is a code of [`op`], `args`
/// points to `n` arguments.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_op(
    ctx: *mut Ctx<'static>,
    what: i64,
    args: *const Arg,
    n: i64,
    line: i64,
    func: i64,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let mut stack = Vec::with_capacity(n as usize);
    for i in 0..n as usize {
        let a = unsafe { &*args.add(i) };
        stack.push(unsafe { take(a.bits, a.kind) });
    }
    let r = operation(ctx, what, stack);
    give(ctx.check(r, Value::Unit, line, func))
}

/// `start_worker`: `args` holds the address of the code of its function.
fn start_worker(ctx: &mut Ctx<'_>, args: &[Value]) -> Result<Value, Fault> {
    let [Value::Int(code)] = args else {
        return Err(library::mismatch("unknown operation"));
    };
    let code = *code as usize;
    // what was printed comes before what the worker prints
    ctx.out.flush().map_err(|e| {
        let why = format!("cannot write output: {e}");
        (RuntimeErrorKind::Io, why)
    })?;
    let program = ctx.program.clone();
    let mut limits = ctx.limits;
    // its calls are on its own stack, which is smaller
    let frame = program.largest_frame.max(1024);
    limits.max_depth = limits.max_depth.min((WORKER_STACK / 2 / frame).max(1));
    limits.allow_ffi = false;
    let started = ctx.workers.start(WORKER_STACK, move |link| {
        let mut out = WorkerOutput;
        // C functions are refused when the program is checked
        let mut find = |_: &Extern| Err("a worker cannot call C".to_string());
        let start = Start::Worker(code, link);
        run_from(start, program, limits, &mut find, &mut out).map_err(|e| match e.kind {
            RuntimeErrorKind::Exit(code) => format!("it called exit({code})"),
            _ => e.to_string(),
        })
    });
    Ok(library::result(started))
}

fn operation(ctx: &mut Ctx<'_>, what: i64, mut stack: Vec<Value>) -> Result<Value, Fault> {
    let family = what & ((1 << op::MEMBER_SHIFT) - 1);
    let member = what >> op::MEMBER_SHIFT;
    let code = member as u8;
    let unknown = || library::mismatch("unknown operation");
    match family {
        op::IO if code == IoFn::StartWorker.code() => start_worker(ctx, &stack),
        op::STRING | op::LIST | op::MATH | op::IO | op::NUM | op::JSON => {
            let mut s = Stack {
                stack: &mut stack,
                bounds: ctx.bounds,
            };
            match family {
                op::STRING => s.str_call(StrFn::from_code(code).ok_or_else(unknown)?)?,
                op::LIST => s.list_call(ListFn::from_code(code).ok_or_else(unknown)?)?,
                op::NUM => s.num_call(NumFn::from_code(code).ok_or_else(unknown)?)?,
                op::JSON => s.json_call(
                    JsonFn::from_code(code).ok_or_else(unknown)?,
                    (what >> op::VARIANT_SHIFT) as u32,
                )?,
                op::MATH => s.math_call(MathFn::from_code(code).ok_or_else(unknown)?)?,
                _ => s.io_call(IoFn::from_code(code).ok_or_else(unknown)?, &mut ctx.out)?,
            }
            stack.pop().ok_or_else(unknown)
        }
        op::IO_START => ctx.start(IoFn::from_code(code).ok_or_else(unknown)?, stack),
        op::TUPLE => Ok(Value::Tuple(Rc::from(stack))),
        op::CLOSURE => {
            let captures = stack.split_off(1.min(stack.len()));
            let Some(Value::Int(code)) = stack.pop() else {
                return Err(unknown());
            };
            Ok(Value::Closure(Rc::new(ClosureVal {
                func: member as u32,
                code: code as usize,
                captures,
            })))
        }
        op::SPAWN => ctx.spawn(stack),
        op::STRUCT => Ok(Value::Struct(Rc::new(StructVal {
            def: member as u32,
            fields: stack,
        }))),
        op::ENUM => Ok(Value::Enum(Rc::new(EnumVal {
            def: member as u32,
            variant: (what >> op::VARIANT_SHIFT) as u8,
            fields: stack,
        }))),
        op::NEW_LIST => Ok(Value::List(Rc::new(Vec::new()))),
        op::NEW_MAP => Ok(Value::Map(Rc::new(BTreeMap::new()))),
        op::NEW_SET => Ok(Value::Set(Rc::new(BTreeSet::new()))),
        _ => match (family, stack.as_slice()) {
            (op::MAP_GET, [m, k]) => library::map_get(m, &key(k)?),
            (op::HAS, [c, k]) => library::has(c, &key(k)?).map(Value::Bool),
            (op::KEYS, [c]) => library::keys(c),
            (op::VALUES, [m]) => library::values(m),
            (op::LEN, [c]) => library::len(c).map(Value::Int),
            (op::EQUAL, [a, b]) => Ok(Value::Bool(a == b)),
            (op::SHOW, [v]) => library::show(v, &ctx.defs, &ctx.bounds),
            _ => Err(unknown()),
        },
    }
}

/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_fail(ctx: *mut Ctx<'static>, code: i64, line: i64, func: i64) {
    let ctx = unsafe { &mut *ctx };
    let (kind, message) = match code {
        code::ADD => overflow("addition"),
        code::SUB => overflow("subtraction"),
        code::MUL => overflow("multiplication"),
        code::NEG => overflow("negation"),
        code::DIV_OVERFLOW => overflow("division"),
        code::REM_OVERFLOW => overflow("remainder"),
        code::DIV_ZERO => (
            RuntimeErrorKind::DivisionByZero,
            "division by zero".to_string(),
        ),
        code::REM_ZERO => (
            RuntimeErrorKind::DivisionByZero,
            "remainder by zero".to_string(),
        ),
        code::CALL_DEPTH if ctx.max_depth < ctx.call_limit => (
            RuntimeErrorKind::CallDepthExceeded,
            format!(
                "too many call frames across tasks (limit is {})",
                ctx.total_calls
            ),
        ),
        code::STACK => (
            RuntimeErrorKind::CallDepthExceeded,
            "call stack too deep: the task has used all the memory of its stack".to_string(),
        ),
        code::CALL_DEPTH => (
            RuntimeErrorKind::CallDepthExceeded,
            format!(
                "call stack too deep (limit is {} nested calls)",
                ctx.max_depth
            ),
        ),
        code::STEPS => (
            RuntimeErrorKind::StepLimitExceeded,
            format!("instruction limit of {} exceeded", ctx.max_steps),
        ),
        _ => (
            RuntimeErrorKind::Trap,
            "reached the end of a function without returning a value".to_string(),
        ),
    };
    ctx.record(kind, message, line, func);
}

fn overflow(what: &str) -> (RuntimeErrorKind, String) {
    (
        RuntimeErrorKind::IntegerOverflow,
        format!("integer overflow in {what}"),
    )
}

/// The address of the C function `index`.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_extern(ctx: *mut Ctx<'static>, index: i64, func: i64) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let index = index as usize;
    if let Some(Some(address)) = ctx.addresses.get(index) {
        return *address as u64;
    }
    let r = if ctx.allow_ffi {
        (ctx.find)(&ctx.externs[index])
    } else {
        Err(format!(
            "call to foreign function `{}` refused: foreign calls are disabled (run with --allow-ffi)",
            ctx.externs[index].symbol
        ))
    };
    if let Ok(address) = r {
        ctx.addresses[index] = Some(address);
    }
    ctx.check(r.map_err(|e| (RuntimeErrorKind::Ffi, e)), 0, 0, func) as u64
}

/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_fail_assert(ctx: *mut Ctx<'static>, text: i64, line: i64, func: i64) {
    let ctx = unsafe { &mut *ctx };
    let m = ctx.texts.get(text as usize).cloned().unwrap_or_default();
    ctx.record(RuntimeErrorKind::AssertionFailed, m, line, func);
}

/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_fail_conv(ctx: *mut Ctx<'static>, v: f64, line: i64, func: i64) {
    unsafe { &mut *ctx }.record(
        RuntimeErrorKind::InvalidConversion,
        format!("cannot convert {v:?} to Int: not a finite value in range"),
        line,
        func,
    );
}

/// Makes `https` work. Compiled code calls it before the functions that may
/// need it, and only this call makes the linker keep the encryption.
#[no_mangle]
pub extern "C" fn rt_https() {
    library::set_encryption(
        |host, stream| Ok(Box::new(brique_tls::connect(host, stream)?)),
        |certificate, key| {
            let identity = brique_tls::Identity::new(certificate, key)?;
            Ok(std::sync::Arc::new(move |stream| {
                Ok(Box::new(identity.accept(stream)?) as Box<_>)
            }))
        },
    );
}

/// As `rt_https`, for `image_resize`.
#[no_mangle]
pub extern "C" fn rt_images() {
    library::set_resize(brique_image::resize);
}

/// As `rt_https`, for `sqlite_open`.
#[no_mangle]
pub extern "C" fn rt_sqlite() {
    library::set_sqlite(brique_sqlite::open);
}

#[no_mangle]
pub extern "C" fn rt_fmod(a: f64, b: f64) -> f64 {
    a % b
}

/// The runtime compiled for executables (see `build.rs`).
#[cfg(not(brique_standalone))]
pub mod archive {
    /// A library to link with, or on Windows a program to add to.
    pub static BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime.bin"));
    /// Linker arguments it needs.
    pub const LIBRARIES: &str = env!("BRIQUE_RUNTIME_LIBS");
    /// The only system it can be linked for.
    pub const TARGET: &str = env!("BRIQUE_RUNTIME_TARGET");
}

/// What an executable may do, decided when it is built.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Allowed {
    pub files: bool,
    pub ffi: bool,
    pub env: bool,
    pub run: bool,
    pub net: bool,
}

/// `program`, and what it may do, as the bytes an executable carries:
/// numbers are little-endian `u64`, a text is its length and its bytes, a list
/// is its length and its items.
pub fn encode(program: &Program, allowed: Allowed) -> Vec<u8> {
    fn number(out: &mut Vec<u8>, n: usize) {
        out.extend((n as u64).to_le_bytes());
    }
    fn text(out: &mut Vec<u8>, t: &str) {
        number(out, t.len());
        out.extend(t.as_bytes());
    }
    fn texts(out: &mut Vec<u8>, list: &[String]) {
        number(out, list.len());
        for t in list {
            text(out, t);
        }
    }
    let mut out = Vec::new();
    for yes in [
        allowed.files,
        allowed.ffi,
        allowed.env,
        allowed.run,
        allowed.net,
    ] {
        number(&mut out, usize::from(yes));
    }
    number(&mut out, program.largest_frame);
    number(&mut out, program.globals);
    texts(&mut out, &program.func_names);
    texts(&mut out, &program.texts);
    number(&mut out, program.defs.structs.len());
    for d in &program.defs.structs {
        text(&mut out, &d.name);
        texts(&mut out, &d.fields);
    }
    number(&mut out, program.defs.enums.len());
    for d in &program.defs.enums {
        text(&mut out, &d.name);
        texts(&mut out, &d.variants);
    }
    number(&mut out, program.externs.len());
    for x in &program.externs {
        texts(&mut out, x.library.as_slice());
        text(&mut out, &x.symbol);
    }
    out
}

/// The inverse of [`encode`]; `None` if the data is damaged.
pub fn decode(mut data: &[u8]) -> Option<(Program, Allowed)> {
    fn number(data: &mut &[u8]) -> Option<usize> {
        let (n, rest) = data.split_first_chunk::<8>()?;
        *data = rest;
        usize::try_from(u64::from_le_bytes(*n)).ok()
    }
    fn text(data: &mut &[u8]) -> Option<String> {
        let n = number(data)?;
        let (t, rest) = data.split_at_checked(n)?;
        *data = rest;
        Some(std::str::from_utf8(t).ok()?.to_string())
    }
    fn list<T>(data: &mut &[u8], item: fn(&mut &[u8]) -> Option<T>) -> Option<Vec<T>> {
        (0..number(data)?).map(|_| item(data)).collect()
    }
    let d = &mut data;
    let allowed = Allowed {
        files: number(d)? != 0,
        ffi: number(d)? != 0,
        env: number(d)? != 0,
        run: number(d)? != 0,
        net: number(d)? != 0,
    };
    let program = Program {
        largest_frame: number(d)?,
        globals: number(d)?,
        func_names: list(d, text)?,
        texts: list(d, text)?,
        defs: Defs {
            structs: list(d, |d| {
                Some(StructDef {
                    name: text(d)?,
                    fields: list(d, text)?,
                })
            })?,
            enums: list(d, |d| {
                Some(EnumDef {
                    name: text(d)?,
                    variants: list(d, text)?,
                })
            })?,
        },
        externs: list(d, |d| {
            Some(Extern {
                library: list(d, text)?.pop(),
                symbol: text(d)?,
            })
        })?,
    };
    Some((program, allowed))
}

/// The start of an executable made by `brique build`.
#[cfg(brique_standalone)]
mod standalone {
    use super::*;

    #[cfg(windows)]
    use crate::image::table::program;

    #[cfg(not(windows))]
    fn program() -> Option<(Entry, &'static [u8])> {
        extern "C" {
            // defined by the object file of the program
            fn brique_entry(ctx: *mut Ctx<'static>);
            static brique_program: u8;
            static brique_program_length: u64;
        }
        // SAFETY: `brique build` defines the last two, one being the size of
        // the other, in memory that is never written.
        let data = unsafe {
            std::slice::from_raw_parts(&raw const brique_program, brique_program_length as usize)
        };
        Some((brique_entry, data))
    }

    /// Exit codes, as those of `brique run`.
    const USAGE_ERROR: i32 = 2;
    const RUNTIME_ERROR: i32 = 3;
    const IO_ERROR: i32 = 4;

    #[no_mangle]
    pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
        // as in any Rust program: writing to a pipe that nobody reads any more is
        // an error, not the end of this one
        #[cfg(unix)]
        {
            extern "C" {
                fn signal(signal: i32, handler: usize) -> usize;
            }
            // SIGPIPE is 13 and SIG_IGN is 1 on Linux and macOS
            // SAFETY: ignoring a signal installs no code of ours
            unsafe { signal(13, 1) };
        }
        let Some((entry, data)) = program() else {
            let _ = writeln!(std::io::stderr(), "error: this file has no program in it");
            return IO_ERROR;
        };
        let Some((program, allowed)) = decode(data) else {
            return IO_ERROR;
        };
        match memory::from_environment() {
            Ok(mib) => memory::limit(mib),
            Err(m) => {
                let _ = writeln!(std::io::stderr(), "error: {m}");
                return USAGE_ERROR;
            }
        }
        let limits = Limits {
            // an executable has no instruction limit: 2^63 is out of reach
            max_steps: u64::MAX,
            max_depth: 10_000,
            max_total_calls: 1_000_000,
            max_tasks: 100_000,
            allow_ffi: allowed.ffi,
            bounds: Bounds {
                max_string_len: 16 * 1024 * 1024,
                max_collection_len: 10_000_000,
                allow_fs: allowed.files,
                allow_env: allowed.env,
                allow_run: allowed.run,
                allow_net: allowed.net,
            },
        };
        library::set_arguments(
            std::env::args_os()
                .skip(1)
                .map(|a| a.to_string_lossy().into_owned()),
        );
        let mut out = memory::Output;
        let mut find = |x: &Extern| dl::find(x.library.as_deref(), &x.symbol);
        // SAFETY: `brique build` put this entry function and `data` together.
        let result = unsafe { start(entry, program, limits, &mut find, &mut out) };
        let flushed = out.flush();
        let (code, message) = match (result, flushed) {
            (Ok(Err(e)), _) if matches!(e.kind, RuntimeErrorKind::Exit(_)) => {
                let RuntimeErrorKind::Exit(code) = e.kind else {
                    return 0;
                };
                return i32::from(code);
            }
            (Ok(Err(e)), _) => (RUNTIME_ERROR, e.to_string()),
            (Err(e), _) => (IO_ERROR, format!("error: cannot start the program: {e}")),
            (_, Err(e)) if e.kind() != std::io::ErrorKind::BrokenPipe => {
                (IO_ERROR, format!("error: cannot write output: {e}"))
            }
            _ => return 0,
        };
        let _ = writeln!(std::io::stderr(), "{message}");
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_what_generated_code_assumes() {
        for (real, used) in [
            (std::mem::offset_of!(Ctx<'static>, fuel), offset::FUEL),
            (std::mem::offset_of!(Ctx<'static>, depth), offset::DEPTH),
            (std::mem::offset_of!(Ctx<'static>, error), offset::ERROR),
            (
                std::mem::offset_of!(Ctx<'static>, max_depth),
                offset::MAX_DEPTH,
            ),
            (std::mem::offset_of!(Ctx<'static>, globals), offset::GLOBALS),
            (
                std::mem::offset_of!(Ctx<'static>, literals),
                offset::LITERALS,
            ),
            (
                std::mem::offset_of!(Ctx<'static>, stack_limit),
                offset::STACK_LIMIT,
            ),
        ] {
            assert_eq!(real, used as usize);
        }
        assert_eq!(std::mem::size_of::<Arg>(), 16);
    }

    #[test]
    fn a_program_is_read_back() {
        let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let p = Program {
            func_names: list(&["main", "f"]),
            texts: list(&["", "é\n\0", "x"]),
            defs: Defs {
                structs: vec![StructDef {
                    name: "P".into(),
                    fields: list(&["x", "y"]),
                }],
                enums: vec![EnumDef {
                    name: "E".into(),
                    variants: list(&["A"]),
                }],
            },
            globals: 3,
            largest_frame: 48,
            externs: vec![
                Extern {
                    library: None,
                    symbol: "labs".into(),
                },
                Extern {
                    library: Some("libm.so.6".into()),
                    symbol: "hypot".into(),
                },
            ],
        };
        let data = encode(
            &p,
            Allowed {
                files: true,
                run: true,
                ..Allowed::default()
            },
        );
        let (q, allowed) = decode(&data).unwrap();
        assert!(allowed.files && !allowed.ffi && !allowed.env && allowed.run);
        assert_eq!(format!("{p:?}"), format!("{q:?}"));
        for n in 0..data.len() {
            assert!(decode(&data[..n]).is_none(), "{n}");
        }
    }
}
