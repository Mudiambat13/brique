//! The only `unsafe` code of BRIQUE: the runtime context shared with
//! JIT-compiled code, the `extern "C"` helpers it calls, and the call of the
//! compiled entry point.
//!
//! Soundness argument: `Ctx` is created by `run_entry` on its own stack, lives
//! until the entry function returns, and is only ever reached through the
//! pointer passed to the compiled code. Compiled code never stores the pointer.
//! Helpers are called only by code generated in `codegen.rs`, which passes that
//! pointer first. The compiled code comes from the type-checked HIR, never from
//! unverified bytecode.
#![allow(unsafe_code)]

use std::io::Write;

use brique_vm::{RuntimeError, RuntimeErrorKind};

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
    pub out: &'a mut dyn Write,
    pub failure: Option<RuntimeError>,
}

/// Byte offset of `Ctx::max_depth_i64` (the fourth `i64`), for compiled code.
pub const MAX_DEPTH_OFFSET: usize = 24;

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

    fn write(&mut self, text: &str) {
        if self.error != 0 {
            return;
        }
        let r = self
            .out
            .write_all(text.as_bytes())
            .and_then(|()| self.out.write_all(b"\n"));
        if let Err(e) = r {
            self.record(
                RuntimeErrorKind::Io,
                format!("cannot write output: {e}"),
                0,
                0,
            );
        }
    }
}

pub extern "C" fn rt_print_int(ctx: *mut Ctx<'static>, v: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    ctx.write(&v.to_string());
}

pub extern "C" fn rt_print_float(ctx: *mut Ctx<'static>, v: f64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    ctx.write(&format!("{v:?}"));
}

pub extern "C" fn rt_print_bool(ctx: *mut Ctx<'static>, v: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    ctx.write(if v != 0 { "true" } else { "false" });
}

pub extern "C" fn rt_print_str(ctx: *mut Ctx<'static>, index: i64) {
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

pub extern "C" fn rt_concat(ctx: *mut Ctx<'static>, a: i64, b: i64, line: i64, func: i64) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    let (Some(x), Some(y)) = (arena_get(ctx, a), arena_get(ctx, b)) else {
        return 0;
    };
    if x.len().saturating_add(y.len()) > ctx.max_string_len {
        // report before allocating the oversized string
        let m = format!("string exceeds the limit of {} bytes", ctx.max_string_len);
        ctx.record(RuntimeErrorKind::StringTooLong, m, line, func);
        return 0;
    }
    let s = [x.as_str(), y.as_str()].concat();
    arena_push(ctx, s, line, func)
}

/// Adds `s` to the string arena and returns its index.
fn arena_push(ctx: &mut Ctx<'_>, s: String, line: i64, func: i64) -> i64 {
    if s.len() > ctx.max_string_len {
        let m = format!("string exceeds the limit of {} bytes", ctx.max_string_len);
        ctx.record(RuntimeErrorKind::StringTooLong, m, line, func);
        return 0;
    }
    if ctx.string_bytes.saturating_add(s.len()) > MAX_STRING_ARENA {
        let m = format!("native string memory limit of {MAX_STRING_ARENA} bytes exceeded");
        ctx.record(RuntimeErrorKind::StringTooLong, m, line, func);
        return 0;
    }
    ctx.string_bytes += s.len();
    ctx.strings.push(s);
    i64::try_from(ctx.strings.len() - 1).unwrap_or(0)
}

pub extern "C" fn rt_int_to_str(ctx: *mut Ctx<'static>, v: i64, line: i64, func: i64) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    arena_push(ctx, v.to_string(), line, func)
}

pub extern "C" fn rt_float_to_str(ctx: *mut Ctx<'static>, v: f64, line: i64, func: i64) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    arena_push(ctx, format!("{v:?}"), line, func)
}

pub extern "C" fn rt_bool_to_str(ctx: *mut Ctx<'static>, v: i64, line: i64, func: i64) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    arena_push(ctx, (v != 0).to_string(), line, func)
}

fn arena_get<'c>(ctx: &'c Ctx<'_>, i: i64) -> Option<&'c String> {
    usize::try_from(i).ok().and_then(|i| ctx.strings.get(i))
}

pub extern "C" fn rt_str_eq(ctx: *mut Ctx<'static>, a: i64, b: i64) -> i64 {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    i64::from(arena_get(ctx, a) == arena_get(ctx, b))
}

pub extern "C" fn rt_fail(ctx: *mut Ctx<'static>, code: i64, line: i64, func: i64) {
    // SAFETY: see the module comment.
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

pub extern "C" fn rt_fail_assert(ctx: *mut Ctx<'static>, message: i64, line: i64, func: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    let m = arena_get(ctx, message).cloned().unwrap_or_default();
    ctx.record(RuntimeErrorKind::AssertionFailed, m, line, func);
}

pub extern "C" fn rt_fail_conv(ctx: *mut Ctx<'static>, v: f64, line: i64, func: i64) {
    // SAFETY: see the module comment.
    let ctx = unsafe { &mut *ctx };
    ctx.record(
        RuntimeErrorKind::InvalidConversion,
        format!("cannot convert {v:?} to Int: not a finite value in range"),
        line,
        func,
    );
}

pub extern "C" fn rt_fmod(a: f64, b: f64) -> f64 {
    a % b
}

/// Run the entry function of `compiled` with `ctx`.
pub fn call_entry(compiled: &crate::codegen::Compiled, ctx: &mut Ctx<'_>) {
    // SAFETY: `Compiled::entry` is the finalized `brique_fn_0` generated by this
    // crate with signature `extern "C" fn(*mut Ctx)`, and `compiled` owns the
    // JIT module that keeps its code mapped for the whole call.
    unsafe {
        let f: extern "C" fn(*mut Ctx<'static>) = std::mem::transmute(compiled.entry);
        // The lifetime is erased only for the duration of this call.
        f(std::ptr::from_mut(ctx).cast::<Ctx<'static>>());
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
}
