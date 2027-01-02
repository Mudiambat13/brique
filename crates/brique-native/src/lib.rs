//! Native backend: compiles the typed HIR to machine code with Cranelift, and
//! either runs it in-process (JIT, [`run`]) or makes an executable ([`build`]).
//!
//! It supports the whole language. Each `async` task runs on a stack of its own
//! (see `brique-runtime`), in the order of the VM. Values
//! other than numbers, and the built-in functions, are those of the VM (crate
//! `brique-values`), reached through `brique-runtime`.
//!
//! Run-time errors carry the same message, function and line as the VM's. Two
//! documented differences: the step limit counts loop iterations and calls (not
//! instructions), and the call-depth limit is capped at [`MAX_NATIVE_DEPTH`]
//! because native frames use the real stack.

mod codegen;
mod ffi;
mod link;
mod pe;

use std::fmt;
use std::io::Write;
use std::path::Path;

use brique_diagnostics::SourceFile;
use brique_semantics::hir;
use brique_vm::{Limits, RuntimeError};

/// Largest call depth the native backend will honour.
pub const MAX_NATIVE_DEPTH: usize = 10_000;

#[derive(Debug)]
pub enum NativeError {
    /// The program cannot be compiled, or not on this system.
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
/// The one system an executable can be made for from another one: Windows needs
/// no linker, only the runtime made there (see `pe.rs`).
pub const WINDOWS: &str = "x86_64-pc-windows-msvc";

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Optimize, and leave out the names of functions.
    pub release: bool,
    /// Let the program read and write files.
    pub allow_fs: bool,
    /// Let the program call C.
    pub allow_ffi: bool,
    /// Let the program read environment variables.
    pub allow_env: bool,
    /// Let the program run other programs.
    pub allow_run: bool,
    /// Let the program use the network.
    pub allow_net: bool,
}

/// Compile `program` to an executable that needs neither BRIQUE nor its
/// sources.
///
/// It behaves like [`run`], without an instruction limit.
pub fn build(
    program: &hir::Program,
    file: &SourceFile,
    output: &Path,
    options: Options,
) -> Result<(), NativeError> {
    let object = codegen::object(program, file, options, TARGET)?;
    link::executable(&object, output, options.release)
}

/// As [`build`], for Windows from any system, with the runtime of the same
/// version of BRIQUE made on Windows.
pub fn build_windows(
    program: &hir::Program,
    file: &SourceFile,
    output: &Path,
    options: Options,
    runtime: &[u8],
) -> Result<(), NativeError> {
    let object = codegen::object(program, file, options, WINDOWS)?;
    link::windows(&object, runtime, output)
}

/// Compile `program` to machine code and run it, writing output to `out`.
pub fn run(
    program: &hir::Program,
    file: &SourceFile,
    out: &mut (dyn Write + Send),
    limits: Limits,
) -> Result<(), NativeError> {
    let compiled = codegen::compile(program, file)?;
    let limits = brique_runtime::Limits {
        max_steps: limits.max_steps,
        max_depth: limits.max_call_depth.min(MAX_NATIVE_DEPTH),
        max_total_calls: limits.max_total_frames,
        max_tasks: limits.max_tasks,
        allow_ffi: limits.allow_ffi,
        bounds: brique_runtime::Bounds {
            max_string_len: limits.max_string_len,
            max_collection_len: limits.max_collection_len,
            allow_fs: limits.allow_fs,
            allow_env: limits.allow_env,
            allow_run: limits.allow_run,
            allow_net: limits.allow_net,
        },
    };
    ffi::run(&compiled, limits, out)
        .map_err(|e| NativeError::Backend(format!("cannot start the program: {e}")))?
        .map_err(NativeError::Runtime)
}
