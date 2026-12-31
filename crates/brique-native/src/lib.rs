//! Native backend: compiles the typed HIR to machine code with Cranelift, and
//! either runs it in-process (JIT, [`run`]) or makes an executable ([`build`]).
//!
//! This slice supports `Int`, `Float`, `Bool`, `String` (literals, `+`, `==`,
//! `!=`, `print`), `Unit`, locals, `if`, `while`, `loop`, `break`, `continue`,
//! functions and recursion. Anything else (lists, tuples, structs, enums,
//! maps, sets) is refused with [`NativeError::Unsupported`]
//! *before* any code runs; use the VM for those programs.
//!
//! Run-time errors (overflow, division by zero, bad `to_int`, call depth) carry
//! the same message, function and line as the VM's. Two documented
//! differences: the step limit counts loop iterations and calls (not
//! instructions), and the call-depth limit is capped at [`MAX_NATIVE_DEPTH`]
//! because native frames use the real stack. Strings live in an arena that is
//! only freed when the run ends, so a run may create at most 256 MiB of string
//! data in total (the VM frees strings as they die).

mod codegen;
mod ffi;
mod link;

use std::fmt;
use std::io::Write;
use std::path::Path;

use brique_diagnostics::SourceFile;
use brique_runtime::{Ctx, Failure, FailureKind};
use brique_semantics::hir;
use brique_vm::{Limits, RuntimeError, RuntimeErrorKind};

/// Largest call depth the native backend will honour.
pub const MAX_NATIVE_DEPTH: usize = 10_000;

#[derive(Debug)]
pub enum NativeError {
    /// The program uses a feature this backend does not implement yet.
    Unsupported(String),
    /// Cranelift or the JIT failed (a bug or an unsupported host).
    Backend(String),
    /// The program itself failed at run time.
    Runtime(RuntimeError),
}

impl fmt::Display for NativeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NativeError::Unsupported(m) => write!(f, "not supported by the native backend: {m}"),
            NativeError::Backend(m) => write!(f, "native backend error: {m}"),
            NativeError::Runtime(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for NativeError {}

/// The system `build` makes executables for.
pub const TARGET: &str = brique_runtime::archive::TARGET;

/// Compile `program` to an executable that needs neither BRIQUE nor its
/// sources. `release` optimizes, and removes the names of functions.
///
/// It behaves like [`run`], without an instruction limit.
pub fn build(
    program: &hir::Program,
    file: &SourceFile,
    output: &Path,
    release: bool,
) -> Result<(), NativeError> {
    if !cfg!(unix) {
        return Err(NativeError::Unsupported(
            "making executables on this system".into(),
        ));
    }
    let object = codegen::object(program, file, release)?;
    link::executable(&object, output, release)
}

fn as_vm_error(e: Failure) -> RuntimeError {
    let kind = match e.kind {
        FailureKind::IntegerOverflow => RuntimeErrorKind::IntegerOverflow,
        FailureKind::DivisionByZero => RuntimeErrorKind::DivisionByZero,
        FailureKind::StepLimitExceeded => RuntimeErrorKind::StepLimitExceeded,
        FailureKind::StringTooLong => RuntimeErrorKind::StringTooLong,
        FailureKind::CallDepthExceeded => RuntimeErrorKind::CallDepthExceeded,
        FailureKind::InvalidConversion => RuntimeErrorKind::InvalidConversion,
        FailureKind::Trap => RuntimeErrorKind::Trap,
        FailureKind::AssertionFailed => RuntimeErrorKind::AssertionFailed,
        FailureKind::Io => RuntimeErrorKind::Io,
    };
    RuntimeError {
        kind,
        message: e.message,
        function: e.function,
        line: e.line,
    }
}

/// Compile `program` to machine code and run it, writing output to `out`.
pub fn run(
    program: &hir::Program,
    file: &SourceFile,
    out: &mut (dyn Write + Send),
    limits: Limits,
) -> Result<(), NativeError> {
    let compiled = codegen::compile(program, file)?;
    let max_depth = limits.max_call_depth.min(MAX_NATIVE_DEPTH);
    let mut ctx = Ctx {
        fuel: i64::try_from(limits.max_steps).unwrap_or(i64::MAX),
        depth: 1,
        error: 0,
        max_depth_i64: i64::try_from(max_depth).unwrap_or(i64::MAX),
        max_steps: limits.max_steps,
        max_string_len: limits.max_string_len,
        string_bytes: 0,
        max_depth,
        strings: compiled.strings.clone(),
        func_names: compiled.func_names.clone(),
        out,
        failure: None,
    };
    ffi::call_entry(&compiled, &mut ctx)
        .map_err(|e| NativeError::Backend(format!("cannot start the program: {e}")))?;
    match ctx.failure.take() {
        Some(e) => Err(NativeError::Runtime(as_vm_error(e))),
        None => Ok(()),
    }
}
