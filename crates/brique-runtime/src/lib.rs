//! What a compiled BRIQUE program calls while it runs: printing, strings,
//! errors. The JIT uses it as an ordinary crate. Executables are linked with a
//! copy of it that also has `main` (see `build.rs`), so this file depends on
//! nothing but the standard library.
//!
//! Soundness argument: `Ctx` is created by the caller of the compiled entry
//! function, on its own stack, lives until that function returns, and is only
//! ever reached through the pointer passed to the compiled code. Compiled code
//! never stores the pointer. Helpers are called only by code `brique-native`
//! generated, which passes that pointer first. That code comes from the
//! type-checked HIR, never from unverified bytecode.
#![allow(unsafe_code)]

use std::fmt;
use std::io::Write;

/// The kinds of error a compiled program can stop with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    IntegerOverflow,
    DivisionByZero,
    StepLimitExceeded,
    StringTooLong,
    CallDepthExceeded,
    InvalidConversion,
    Trap,
    AssertionFailed,
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
    pub function: String,
    pub line: Option<u32>,
}

/// The same text as the VM's errors.
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "runtime error: {}", self.message)?;
        match self.line {
            Some(l) => write!(f, " (in `{}`, line {l})", self.function),
            None => write!(f, " (in `{}`)", self.function),
        }
    }
}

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
}

/// Layout shared with generated code: the first three fields are read and
/// written by compiled code at fixed offsets (0, 8, 16).
#[repr(C)]
pub struct Ctx<'a> {
    /// Remaining budget; each loop iteration and each call costs 1.
    pub fuel: i64,
    /// Active call frames, including the entry function.
    pub depth: i64,
    /// Non-zero once a run-time error was recorded.
    pub error: i64,
    /// Depth limit, read by compiled code at `MAX_DEPTH_OFFSET`.
    pub max_depth_i64: i64,
    pub max_steps: u64,
    pub max_depth: usize,
    pub max_string_len: usize,
    /// Bytes held by `strings` (strings are never freed during a run).
    pub string_bytes: usize,
    /// String arena: literals first, then every string built at run time.
    /// A string value in compiled code is an index into this vector.
    pub strings: Vec<String>,
    pub func_names: Vec<String>,
    pub out: &'a mut (dyn Write + Send),
    pub failure: Option<Failure>,
}

/// Byte offset of `Ctx::max_depth_i64` (the fourth `i64`), for compiled code.
pub const MAX_DEPTH_OFFSET: usize = 24;

impl Ctx<'_> {
    fn record(&mut self, kind: FailureKind, message: String, line: i64, func: i64) {
        if self.failure.is_some() {
            return;
        }
        self.error = 1;
        self.failure = Some(Failure {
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

    fn write(&mut self, text: &str) {
        if self.error != 0 {
            return;
        }
        let r = self
            .out
            .write_all(text.as_bytes())
            .and_then(|()| self.out.write_all(b"\n"));
        if let Err(e) = r {
            self.record(FailureKind::Io, format!("cannot write output: {e}"), 0, 0);
        }
    }
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_print_int(ctx: *mut Ctx<'static>, v: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    ctx.write(&v.to_string());
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_print_float(ctx: *mut Ctx<'static>, v: f64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    ctx.write(&format!("{v:?}"));
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_print_bool(ctx: *mut Ctx<'static>, v: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    ctx.write(if v != 0 { "true" } else { "false" });
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_print_str(ctx: *mut Ctx<'static>, index: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    let s = usize::try_from(index)
        .ok()
        .and_then(|i| ctx.strings.get(i))
        .cloned()
        .unwrap_or_default();
    ctx.write(&s);
}

/// Most bytes of string data a native run may create in total.
pub const MAX_STRING_ARENA: usize = 256 * 1024 * 1024;

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_concat(
    ctx: *mut Ctx<'static>,
    a: i64,
    b: i64,
    line: i64,
    func: i64,
) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    let (Some(x), Some(y)) = (arena_get(ctx, a), arena_get(ctx, b)) else {
        return 0;
    };
    if x.len().saturating_add(y.len()) > ctx.max_string_len {
        // report before allocating the oversized string
        let m = format!("string exceeds the limit of {} bytes", ctx.max_string_len);
        ctx.record(FailureKind::StringTooLong, m, line, func);
        return 0;
    }
    let s = [x.as_str(), y.as_str()].concat();
    arena_push(ctx, s, line, func)
}

/// Adds `s` to the string arena and returns its index.
fn arena_push(ctx: &mut Ctx<'_>, s: String, line: i64, func: i64) -> i64 {
    if s.len() > ctx.max_string_len {
        let m = format!("string exceeds the limit of {} bytes", ctx.max_string_len);
        ctx.record(FailureKind::StringTooLong, m, line, func);
        return 0;
    }
    if ctx.string_bytes.saturating_add(s.len()) > MAX_STRING_ARENA {
        let m = format!("native string memory limit of {MAX_STRING_ARENA} bytes exceeded");
        ctx.record(FailureKind::StringTooLong, m, line, func);
        return 0;
    }
    ctx.string_bytes += s.len();
    ctx.strings.push(s);
    i64::try_from(ctx.strings.len() - 1).unwrap_or(0)
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_int_to_str(
    ctx: *mut Ctx<'static>,
    v: i64,
    line: i64,
    func: i64,
) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    arena_push(ctx, v.to_string(), line, func)
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_float_to_str(
    ctx: *mut Ctx<'static>,
    v: f64,
    line: i64,
    func: i64,
) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    arena_push(ctx, format!("{v:?}"), line, func)
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_bool_to_str(
    ctx: *mut Ctx<'static>,
    v: i64,
    line: i64,
    func: i64,
) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    arena_push(ctx, (v != 0).to_string(), line, func)
}

fn arena_get<'c>(ctx: &'c Ctx<'_>, i: i64) -> Option<&'c String> {
    usize::try_from(i).ok().and_then(|i| ctx.strings.get(i))
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_str_eq(ctx: *mut Ctx<'static>, a: i64, b: i64) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    i64::from(arena_get(ctx, a) == arena_get(ctx, b))
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_fail(ctx: *mut Ctx<'static>, code: i64, line: i64, func: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    let (kind, message) = match code {
        code::ADD => overflow("addition"),
        code::SUB => overflow("subtraction"),
        code::MUL => overflow("multiplication"),
        code::NEG => overflow("negation"),
        code::DIV_OVERFLOW => overflow("division"),
        code::REM_OVERFLOW => overflow("remainder"),
        code::DIV_ZERO => (FailureKind::DivisionByZero, "division by zero".to_string()),
        code::REM_ZERO => (FailureKind::DivisionByZero, "remainder by zero".to_string()),
        code::CALL_DEPTH => (
            FailureKind::CallDepthExceeded,
            format!(
                "call stack too deep (limit is {} nested calls)",
                ctx.max_depth
            ),
        ),
        code::STEPS => (
            FailureKind::StepLimitExceeded,
            format!("instruction limit of {} exceeded", ctx.max_steps),
        ),
        _ => (
            FailureKind::Trap,
            "reached the end of a function without returning a value".to_string(),
        ),
    };
    ctx.record(kind, message, line, func);
}

fn overflow(what: &str) -> (FailureKind, String) {
    (
        FailureKind::IntegerOverflow,
        format!("integer overflow in {what}"),
    )
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_fail_assert(
    ctx: *mut Ctx<'static>,
    message: i64,
    line: i64,
    func: i64,
) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    let m = arena_get(ctx, message).cloned().unwrap_or_default();
    ctx.record(FailureKind::AssertionFailed, m, line, func);
}

/// # Safety
/// `ctx` must be the context the compiled program was started with.
#[no_mangle]
pub unsafe extern "C" fn rt_fail_conv(ctx: *mut Ctx<'static>, v: f64, line: i64, func: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    ctx.record(
        FailureKind::InvalidConversion,
        format!("cannot convert {v:?} to Int: not a finite value in range"),
        line,
        func,
    );
}

#[no_mangle]
pub extern "C" fn rt_fmod(a: f64, b: f64) -> f64 {
    a % b
}

/// The runtime compiled for executables (see `build.rs`).
#[cfg(not(brique_standalone))]
pub mod archive {
    pub static BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime.a"));
    /// Linker arguments it needs.
    pub const LIBRARIES: &str = env!("BRIQUE_RUNTIME_LIBS");
    /// The only system it can be linked for.
    pub const TARGET: &str = env!("BRIQUE_RUNTIME_TARGET");
}

/// Stack for running compiled code: room for 10,000 frames of 50 KB, that is of
/// functions with thousands of variables. Only the part that is used takes
/// memory.
pub const STACK_SIZE: usize = 512 * 1024 * 1024;

/// The texts an executable carries: function names, then string literals. Each
/// list is its length, then for each text its length and its bytes; lengths are
/// little-endian `u64`.
pub fn encode_texts(names: &[String], strings: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for list in [names, strings] {
        out.extend((list.len() as u64).to_le_bytes());
        for text in list {
            out.extend((text.len() as u64).to_le_bytes());
            out.extend(text.as_bytes());
        }
    }
    out
}

/// The inverse of [`encode_texts`]; `None` if the data is damaged.
pub fn decode_texts(mut data: &[u8]) -> Option<(Vec<String>, Vec<String>)> {
    fn length(data: &mut &[u8]) -> Option<usize> {
        let (n, rest) = data.split_first_chunk::<8>()?;
        *data = rest;
        usize::try_from(u64::from_le_bytes(*n)).ok()
    }
    let mut list = || {
        let mut texts = Vec::new();
        for _ in 0..length(&mut data)? {
            let n = length(&mut data)?;
            let text = data.get(..n)?;
            data = &data[n..];
            texts.push(std::str::from_utf8(text).ok()?.to_string());
        }
        Some(texts)
    };
    Some((list()?, list()?))
}

/// The start of an executable made by `brique build`.
#[cfg(brique_standalone)]
mod standalone {
    use super::*;

    extern "C" {
        // defined by the object file of the program
        fn brique_entry(ctx: *mut Ctx<'static>);
        static brique_texts: u8;
        static brique_texts_length: u64;
    }

    const MAX_DEPTH: usize = 10_000;
    const MAX_STRING_LEN: usize = 16 * 1024 * 1024;

    /// Exit codes, as those of `brique run`.
    const RUNTIME_ERROR: i32 = 3;
    const IO_ERROR: i32 = 4;

    #[no_mangle]
    pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
        let thread = std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn(program);
        match thread.map(|t| t.join()) {
            Ok(Ok(code)) => code,
            _ => {
                let _ = writeln!(std::io::stderr(), "error: cannot start the program");
                IO_ERROR
            }
        }
    }

    fn program() -> i32 {
        // SAFETY: `brique build` defines both symbols, the second being the
        // size of the first, in memory that is never written.
        let data = unsafe {
            std::slice::from_raw_parts(&raw const brique_texts, brique_texts_length as usize)
        };
        let Some((func_names, strings)) = decode_texts(data) else {
            return IO_ERROR;
        };
        let mut out = std::io::BufWriter::new(std::io::stdout());
        let mut ctx = Ctx {
            // an executable has no instruction limit: 2^63 is out of reach
            fuel: i64::MAX,
            depth: 1,
            error: 0,
            max_depth_i64: MAX_DEPTH as i64,
            max_steps: u64::MAX,
            max_depth: MAX_DEPTH,
            max_string_len: MAX_STRING_LEN,
            string_bytes: 0,
            strings,
            func_names,
            out: &mut out,
            failure: None,
        };
        // SAFETY: see the module comment; the lifetime is erased only for the
        // duration of this call.
        unsafe { brique_entry(std::ptr::from_mut(&mut ctx).cast::<Ctx<'static>>()) };
        let failure = ctx.failure.take();
        let flushed = out.flush();
        if let Some(e) = failure {
            let _ = writeln!(std::io::stderr(), "{e}");
            return RUNTIME_ERROR;
        }
        if let Err(e) = flushed {
            if e.kind() != std::io::ErrorKind::BrokenPipe {
                let _ = writeln!(std::io::stderr(), "error: cannot write output: {e}");
                return IO_ERROR;
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_what_generated_code_assumes() {
        assert_eq!(std::mem::offset_of!(Ctx<'static>, fuel), 0);
        assert_eq!(std::mem::offset_of!(Ctx<'static>, depth), 8);
        assert_eq!(std::mem::offset_of!(Ctx<'static>, error), 16);
        assert_eq!(
            std::mem::offset_of!(Ctx<'static>, max_depth_i64),
            MAX_DEPTH_OFFSET
        );
    }

    #[test]
    fn texts_are_read_back() {
        let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (names, strings) = (list(&["main", "f"]), list(&["", "é\n\0", "x"]));
        let data = encode_texts(&names, &strings);
        assert_eq!(decode_texts(&data), Some((names, strings)));
        for n in 0..data.len() {
            assert_eq!(decode_texts(&data[..n]), None, "{n}");
        }
    }
}
