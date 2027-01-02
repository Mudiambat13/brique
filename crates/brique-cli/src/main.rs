//! The `brique` command-line tool (0.1.0: run, check, compile, version, help).
//!
//! Exit codes (stable):
//! * 0 success
//! * 1 compile error (syntax or type diagnostics)
//! * 2 usage error
//! * 3 runtime error in the program
//! * 4 I/O error (cannot read or write a file) or package error
//! * 5 invalid bytecode file
//! * 6 program outside what the native backend supports (`run --native`, `build`)

#[macro_use]
mod output;
#[cfg(feature = "native")]
mod cross;
mod packages;
mod repl;
mod testrun;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use brique_bytecode::{verify, Module};
use brique_compiler::{check, compile, compile_verified, warnings};
use brique_diagnostics::{Diagnostic, SourceFile};
use brique_runtime::memory;
use brique_stone::manifest;
use brique_vm::{run, Limits};

/// The name of this executable, for messages.
const PROGRAM: &str = "brique";

const EXIT_OK: u8 = 0;
const EXIT_COMPILE: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_RUNTIME: u8 = 3;
const EXIT_IO: u8 = 4;
const EXIT_BYTECODE: u8 = 5;
#[cfg(feature = "native")]
const EXIT_UNSUPPORTED: u8 = 6;

const HELP: &str = "\
BRIQUE programming language

USAGE:
    brique <COMMAND> [ARGS]

COMMANDS:
    run [OPTIONS] [file] [ARGS]    Compile (if needed), verify and run a .bq or .bbc program,
                                   or the project's. ARGS are for the program; write `--`
                                   before them if there is no file, or if one starts with `-`
                                   --max-steps N   instruction limit (default 1000000000)
                                   --max-depth N   nested call limit (default 10000)
                                   --max-memory N  memory limit in MiB (default 2048, 0: none;
                                                   also BRIQUE_MAX_MEMORY)
                                   --allow-ffi     let `extern fn` call C code (off by default:
                                                   foreign code can do anything)
                                   --allow-fs      let the program read and write files (off by
                                                   default)
                                   --allow-env     let it read environment variables
                                   --allow-run     let it run other programs
                                   --allow-net     let it use the network
                                   --native        run as machine code (JIT, Cranelift) instead of
                                                   the VM
    check [file.bq]                Parse and type-check without running
    fmt [--check] [files or dirs]  Format .bq files in place (default: the project's source
                                   directory). --check only reports files that would change
    test [--allow-fs|env|run|net] [--max-memory N] [files or dirs]
                                   Run .bq programs as tests (default: ./tests). A test passes
                                   when it runs without error and matches NAME.expected if that
                                   file exists; `// error: TEXT` / `// runtime-error: TEXT` as
                                   the first line expect that failure instead
    doc [file.bq] [-o <out.md>]    Write Markdown documentation from `///` comments (and `//!`
                                   module comments) of the entry file and its modules
    target add windows             Get what `build --target windows` needs on Linux or macOS
    lsp                            Language server for editors (LSP over stdin/stdout)
    debug                          Debugger for editors (DAP over stdin/stdout)
    repl                           Interactive session (statements, declarations, expressions)
    new [--lib] <dir>              Create a project in a new directory
    init [--lib] [dir]             Create brique.toml and src/main.bq (--lib: src/lib.bq)
    add, remove, install, update, search, publish
                                   Manage the dependencies: the same as `stone add`, etc.
                                   (see `stone help`)
    build [file.bq] [-o <out>] [--release] [--allow-..] [--target T]
                                   Make an executable; except on Windows, it needs `cc` to link.
                                   A project's goes to build/NAME. --release optimizes it.
                                   What the program may do is decided here, with the --allow-
                                   options of `run`
    clean                          Delete what `build` made for ./brique.toml
    compile [file.bq] [-o <out>]   Write verified bytecode to a .bbc file
                                   Without a file, `run`, `check`, `build` and `compile` use the
                                   `entry` of ./brique.toml
    version                        Print the version
    help                           Print this help

EXIT CODES:
    0 success   1 compile error   2 usage error
    3 runtime error   4 I/O or package error   5 invalid bytecode   6 not supported natively
";

/// Stack for the compiler, which follows the nesting of the source. The main
/// thread has only 1 MiB on Windows; what is not used takes no memory.
const STACK_SIZE: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let worker = std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(move || dispatch(&args));
    match worker.map(|t| t.join()) {
        Ok(Ok(code)) => ExitCode::from(code),
        // a panic has already been reported
        Ok(Err(_)) => ExitCode::from(101),
        Err(e) => {
            errln!("error: cannot start: {e}");
            ExitCode::from(EXIT_IO)
        }
    }
}

fn usage_error(msg: &str) -> u8 {
    errln!("error: {msg}\n\nRun `brique help` for usage.");
    EXIT_USAGE
}

fn dispatch(args: &[String]) -> u8 {
    let Some(cmd) = args.first() else {
        out!("{HELP}");
        return EXIT_USAGE;
    };
    let rest = &args[1..];
    if let Some(code) = packages::dispatch(cmd, rest) {
        return code;
    }
    match cmd.as_str() {
        "run" => parse_run_args(rest),
        "check" => match rest {
            [file] => cmd_check(Path::new(file)),
            [] => match project_entry() {
                Ok(p) => cmd_check(&p),
                Err(m) => usage_error(&m),
            },
            _ => usage_error("`brique check` takes at most one file"),
        },
        "compile" => cmd_compile(rest),
        "build" => cmd_build(rest),
        "target" => cmd_target(rest),
        "clean" => match rest {
            [] => cmd_clean(),
            _ => usage_error("`brique clean` takes no arguments"),
        },
        "fmt" => cmd_fmt(rest),
        "test" => cmd_test(rest),
        "doc" => cmd_doc(rest),
        "lsp" => match rest {
            [] => {
                let code = brique_lsp::serve(std::io::stdin().lock(), std::io::stdout().lock());
                u8::try_from(code).unwrap_or(1)
            }
            _ => usage_error("`brique lsp` takes no arguments"),
        },
        "debug" => match rest {
            [] => brique_debug::serve(std::io::stdin().lock(), std::io::stdout()),
            _ => usage_error("`brique debug` takes no arguments: the editor says what to run"),
        },
        "repl" => match rest {
            [] => repl::run_repl(),
            _ => usage_error("`brique repl` takes no arguments"),
        },
        "version" | "--version" | "-V" => {
            outln!("brique {}", env!("CARGO_PKG_VERSION"));
            EXIT_OK
        }
        "help" | "--help" | "-h" => {
            out!("{HELP}");
            EXIT_OK
        }
        other => usage_error(&format!("unknown command `{other}`")),
    }
}

enum LoadError {
    Io(String),
}

fn read_source(path: &Path) -> Result<SourceFile, LoadError> {
    brique_compiler::load_project(path).map_err(LoadError::Io)
}

/// Most diagnostics printed in one run; the rest are only counted.
const MAX_PRINTED_DIAGNOSTICS: usize = 50;

fn report(file: &SourceFile, diags: &[Diagnostic]) {
    for d in diags.iter().take(MAX_PRINTED_DIAGNOSTICS) {
        errln!("{}", file.render(d));
    }
    let n = diags.len();
    if n > MAX_PRINTED_DIAGNOSTICS {
        errln!("... and {} more not shown", n - MAX_PRINTED_DIAGNOSTICS);
    }
    errln!(
        "aborting due to {n} previous error{}",
        if n == 1 { "" } else { "s" }
    );
}

fn show_warnings(file: &SourceFile, warnings: &[Diagnostic]) {
    for d in warnings.iter().take(MAX_PRINTED_DIAGNOSTICS) {
        errln!("{}", file.render(d));
    }
}

fn is_bytecode(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "bbc")
}

fn cmd_check(path: &Path) -> u8 {
    let file = match read_source(path) {
        Ok(f) => f,
        Err(LoadError::Io(m)) => {
            errln!("error: {m}");
            return EXIT_IO;
        }
    };
    match check(&file) {
        Ok(h) => {
            show_warnings(&file, &h.warnings);
            outln!("{}: no errors", path.display());
            EXIT_OK
        }
        Err(d) => {
            report(&file, &d);
            EXIT_COMPILE
        }
    }
}

fn parse_run_args(args: &[String]) -> u8 {
    let mut limits = Limits::default();
    let mut file: Option<&str> = None;
    let mut native = false;
    let mut memory = None;
    let mut arguments: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--native" => native = true,
            "--allow-ffi" => limits.allow_ffi = true,
            "--allow-fs" => limits.allow_fs = true,
            "--allow-env" => limits.allow_env = true,
            "--allow-run" => limits.allow_run = true,
            "--allow-net" => limits.allow_net = true,
            "--" => {
                arguments.extend(it.by_ref().cloned());
            }
            "--max-steps" => match it.next().map(|v| v.parse::<u64>()) {
                Some(Ok(n)) if n > 0 => limits.max_steps = n,
                _ => return usage_error("`--max-steps` needs a positive integer"),
            },
            "--max-memory" => match it.next().and_then(|v| memory::parse_mib(v)) {
                Some(n) => memory = Some(n),
                None => return usage_error("`--max-memory` needs a number of MiB, or 0"),
            },
            "--max-depth" => match it.next().map(|v| v.parse::<usize>()) {
                Some(Ok(n)) if n > 0 => limits.max_call_depth = n,
                _ => return usage_error("`--max-depth` needs a positive integer"),
            },
            s if s.starts_with('-') => {
                return usage_error(&format!(
                    "unknown option `{s}`; write `--` before the arguments of the program"
                ))
            }
            s if file.is_none() => file = Some(s),
            s => arguments.push(s.to_string()),
        }
    }
    brique_vm::set_arguments(arguments);
    let memory = match memory.map_or_else(memory::from_environment, Ok) {
        Ok(mib) => mib,
        Err(m) => return usage_error(&m),
    };
    let go = |p: &Path| {
        memory::limit(memory);
        if native {
            cmd_run_native(p, limits)
        } else {
            cmd_run(p, limits)
        }
    };
    match file {
        Some(f) => go(Path::new(f)),
        None => match project_entry() {
            Ok(p) if p.ends_with(manifest::LIB_FILE) => usage_error(
                "this package is a library: it has no program to run (try `brique check` or `brique test`)",
            ),
            Ok(p) => go(&p),
            Err(m) => usage_error(&m),
        },
    }
}

#[cfg(not(feature = "native"))]
fn cmd_run_native(_path: &Path, _limits: Limits) -> u8 {
    usage_error("this build of brique has no native backend (built without the `native` feature)")
}

/// `brique run --native`: type-check, compile to machine code, run.
#[cfg(feature = "native")]
fn cmd_run_native(path: &Path, limits: Limits) -> u8 {
    if is_bytecode(path) {
        return usage_error("`--native` needs a .bq source file, not bytecode");
    }
    let file = match read_source(path) {
        Ok(f) => f,
        Err(LoadError::Io(m)) => {
            errln!("error: {m}");
            return EXIT_IO;
        }
    };
    let hir = match brique_compiler::check(&file) {
        Ok(h) => h,
        Err(d) => {
            report(&file, &d);
            return EXIT_COMPILE;
        }
    };
    show_warnings(&file, &hir.warnings);
    let mut out = memory::Output;
    let result = brique_native::run(&hir, &file, &mut out, limits);
    let flushed = out.flush();
    match result {
        Ok(()) => match flushed {
            Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
                errln!("error: cannot write output: {e}");
                EXIT_IO
            }
            _ => EXIT_OK,
        },
        Err(brique_native::NativeError::Unsupported(m)) => {
            errln!("error: not supported by the native backend: {m}");
            errln!("note: run it without `--native` to use the VM");
            EXIT_UNSUPPORTED
        }
        Err(brique_native::NativeError::Runtime(e)) => runtime_error(&e),
        Err(e) => {
            errln!("error: {e}");
            EXIT_UNSUPPORTED
        }
    }
}

/// The entry file named by `./brique.toml`.
fn project_entry() -> Result<PathBuf, String> {
    manifest::load(Path::new(".")).map(|(_, entry)| entry)
}

fn cmd_run(path: &Path, limits: Limits) -> u8 {
    let module = if is_bytecode(path) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                errln!("error: cannot read `{}`: {e}", path.display());
                return EXIT_IO;
            }
        };
        let decoded = match Module::decode(&bytes) {
            Ok(m) => m,
            Err(e) => {
                errln!("error: `{}`: {e}", path.display());
                return EXIT_BYTECODE;
            }
        };
        match verify(decoded) {
            Ok(v) => v,
            Err(e) => {
                errln!("error: `{}`: {e}", path.display());
                return EXIT_BYTECODE;
            }
        }
    } else {
        let file = match read_source(path) {
            Ok(f) => f,
            Err(LoadError::Io(m)) => {
                errln!("error: {m}");
                return EXIT_IO;
            }
        };
        match compile_verified(&file) {
            Ok(m) => {
                show_warnings(&file, &warnings(&file));
                m
            }
            Err(d) => {
                report(&file, &d);
                return EXIT_COMPILE;
            }
        }
    };

    // not locked: workers write to it from their own threads
    let mut out = memory::Output;
    let result = run(&module, &mut out, limits);
    // Flush program output before any error text so the order is sensible.
    let flushed = out.flush();
    match result {
        Ok(()) => {
            if let Err(e) = flushed {
                if e.kind() != std::io::ErrorKind::BrokenPipe {
                    errln!("error: cannot write output: {e}");
                    return EXIT_IO;
                }
            }
            EXIT_OK
        }
        Err(e) => runtime_error(&e),
    }
}

/// Reports why a program stopped, unless it asked to with `exit`.
fn runtime_error(e: &brique_vm::RuntimeError) -> u8 {
    if let brique_vm::RuntimeErrorKind::Exit(code) = e.kind {
        return code;
    }
    errln!("{e}");
    EXIT_RUNTIME
}

/// Where `brique build` puts the executable of a project.
const BUILD_DIR: &str = "build";

fn project_output(m: &manifest::Manifest, suffix: &str) -> PathBuf {
    Path::new(BUILD_DIR).join(format!("{}{suffix}", m.name))
}

/// How an executable for `target` ends its name.
fn suffix(target: Option<&str>) -> &'static str {
    match target {
        Some("windows" | "x86_64-pc-windows-msvc") => ".exe",
        _ => std::env::consts::EXE_SUFFIX,
    }
}

#[cfg(not(feature = "native"))]
fn cmd_target(_args: &[String]) -> u8 {
    usage_error("this build of brique has no native backend (built without the `native` feature)")
}

/// `brique target add windows`.
#[cfg(feature = "native")]
fn cmd_target(args: &[String]) -> u8 {
    match args {
        [add, name] if add == "add" && cross::is_windows(name) => {
            if brique_native::TARGET == brique_native::WINDOWS {
                outln!("nothing to add: this brique already makes Windows programs");
                return EXIT_OK;
            }
            match cross::add() {
                Ok(path) => {
                    outln!("added {}", path.display());
                    EXIT_OK
                }
                Err(m) => {
                    errln!("error: {m}");
                    EXIT_IO
                }
            }
        }
        _ => usage_error("the only target to add is Windows: `brique target add windows`"),
    }
}

#[derive(Default, Clone, Copy)]
#[cfg_attr(not(feature = "native"), allow(dead_code))]
struct BuildOptions {
    release: bool,
    allow_fs: bool,
    allow_ffi: bool,
    allow_env: bool,
    allow_run: bool,
    allow_net: bool,
}

/// `brique build`: an executable from a program.
fn cmd_build(args: &[String]) -> u8 {
    let (mut input, mut output) = (None::<&str>, None::<PathBuf>);
    let mut options = BuildOptions::default();
    let mut target = None::<&str>;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--release" => options.release = true,
            "--allow-fs" => options.allow_fs = true,
            "--allow-ffi" => options.allow_ffi = true,
            "--allow-env" => options.allow_env = true,
            "--allow-run" => options.allow_run = true,
            "--allow-net" => options.allow_net = true,
            "-o" | "--output" => match it.next() {
                Some(p) => output = Some(PathBuf::from(p)),
                None => return usage_error("`-o` needs a file name"),
            },
            "--target" => match it.next() {
                Some(t) => target = Some(t),
                None => {
                    return usage_error(
                        "`--target` needs a system, as in `x86_64-unknown-linux-gnu`",
                    )
                }
            },
            s if s.starts_with('-') => return usage_error(&format!("unknown option `{s}`")),
            s => {
                if input.replace(s).is_some() {
                    return usage_error("`brique build` takes at most one file");
                }
            }
        }
    }
    let (input, default) = match input {
        Some(f) => {
            let p = PathBuf::from(f);
            if p.extension().is_none_or(|e| e != "bq") {
                return usage_error("`brique build` needs a .bq source file");
            }
            let out = p.with_extension(suffix(target).trim_start_matches('.'));
            (p, out)
        }
        None => match manifest::load(Path::new(".")) {
            Ok((_, p)) if p.ends_with(manifest::LIB_FILE) => {
                return usage_error("this package is a library: it has no program to build")
            }
            Ok((m, p)) => (p, project_output(&m, suffix(target))),
            Err(m) => return usage_error(&m),
        },
    };
    build(&input, &output.unwrap_or(default), options, target)
}

#[cfg(not(feature = "native"))]
fn build(_input: &Path, _output: &Path, _options: BuildOptions, _target: Option<&str>) -> u8 {
    usage_error("this build of brique has no native backend (built without the `native` feature)")
}

#[cfg(feature = "native")]
fn build(input: &Path, output: &Path, options: BuildOptions, target: Option<&str>) -> u8 {
    // the runtime of another system, when building for one
    let windows = match target.filter(|t| *t != brique_native::TARGET) {
        None => None,
        // on Windows itself, `windows` is the usual build
        Some(t) if cross::is_windows(t) && brique_native::TARGET == brique_native::WINDOWS => None,
        Some(t) if cross::is_windows(t) => match cross::runtime() {
            Ok(r) => Some(r),
            Err(m) => {
                errln!("error: {m}");
                return EXIT_IO;
            }
        },
        Some(t) => {
            errln!(
                "error: cannot build for `{t}`: this brique makes executables for `{}` and for Windows",
                brique_native::TARGET
            );
            return EXIT_UNSUPPORTED;
        }
    };
    if output.is_dir() || output.extension().is_some_and(|e| e == "bq") {
        return usage_error(&format!(
            "`{}` cannot be the executable; choose a file with `-o`",
            output.display()
        ));
    }
    let file = match read_source(input) {
        Ok(f) => f,
        Err(LoadError::Io(m)) => {
            errln!("error: {m}");
            return EXIT_IO;
        }
    };
    let hir = match check(&file) {
        Ok(h) => h,
        Err(d) => {
            report(&file, &d);
            return EXIT_COMPILE;
        }
    };
    show_warnings(&file, &hir.warnings);
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(dir) {
            errln!("error: cannot create `{}`: {e}", dir.display());
            return EXIT_IO;
        }
    }
    let options = brique_native::Options {
        release: options.release,
        allow_fs: options.allow_fs,
        allow_ffi: options.allow_ffi,
        allow_env: options.allow_env,
        allow_run: options.allow_run,
        allow_net: options.allow_net,
    };
    let built = match &windows {
        None => brique_native::build(&hir, &file, output, options),
        Some(runtime) => brique_native::build_windows(&hir, &file, output, options, runtime),
    };
    match built {
        Ok(()) => {
            outln!("built {}", output.display());
            EXIT_OK
        }
        Err(e @ brique_native::NativeError::Unsupported(_)) => {
            errln!("error: {e}");
            errln!("note: `brique run` runs it on the VM");
            EXIT_UNSUPPORTED
        }
        Err(e) => {
            errln!("error: {e}");
            EXIT_IO
        }
    }
}

fn cmd_clean() -> u8 {
    let project = match manifest::load(Path::new(".")) {
        Ok((m, _)) => m,
        Err(m) => return usage_error(&m),
    };
    // the executable of this system, and the one made for Windows
    let mut outputs = vec![project_output(&project, std::env::consts::EXE_SUFFIX)];
    let windows = project_output(&project, ".exe");
    if !outputs.contains(&windows) {
        outputs.push(windows);
    }
    let mut deleted = false;
    for output in outputs {
        match std::fs::remove_file(&output) {
            Ok(()) => {
                outln!("deleted {}", output.display());
                deleted = true;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                errln!("error: cannot delete `{}`: {e}", output.display());
                return EXIT_IO;
            }
        }
    }
    if !deleted {
        outln!("nothing to delete");
    }
    // only if nothing else is in it
    let _ = std::fs::remove_dir(BUILD_DIR);
    EXIT_OK
}

fn cmd_compile(args: &[String]) -> u8 {
    let mut input: Option<&str> = None;
    let mut output: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--output" => match it.next() {
                Some(p) => output = Some(PathBuf::from(p)),
                None => return usage_error("`-o` needs a file name"),
            },
            s if s.starts_with('-') => return usage_error(&format!("unknown option `{s}`")),
            s => {
                if input.replace(s).is_some() {
                    return usage_error("`brique compile` takes exactly one input file");
                }
            }
        }
    }
    let input = match input {
        Some(i) => PathBuf::from(i),
        None => match project_entry() {
            Ok(p) => p,
            Err(m) => return usage_error(&m),
        },
    };
    let input = input.as_path();
    let output = output.unwrap_or_else(|| input.with_extension("bbc"));

    let file = match read_source(input) {
        Ok(f) => f,
        Err(LoadError::Io(m)) => {
            errln!("error: {m}");
            return EXIT_IO;
        }
    };
    let module = match compile(&file) {
        Ok(m) => {
            show_warnings(&file, &warnings(&file));
            m
        }
        Err(d) => {
            report(&file, &d);
            return EXIT_COMPILE;
        }
    };
    // Never write bytecode that our own verifier would reject.
    let module = match verify(module) {
        Ok(v) => v,
        Err(e) => {
            errln!("internal compiler error: {e}");
            return EXIT_COMPILE;
        }
    };
    let bytes = match module.module().encode() {
        Ok(b) => b,
        Err(e) => {
            errln!("error: {e}");
            return EXIT_COMPILE;
        }
    };
    if let Err(e) = std::fs::write(&output, bytes) {
        errln!("error: cannot write `{}`: {e}", output.display());
        return EXIT_IO;
    }
    outln!("wrote {}", output.display());
    EXIT_OK
}

/// All `.bq` files under `path` (or `path` itself), sorted.
fn collect_bq(path: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if path.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(path)?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(|e| e.path())
            .collect();
        entries.sort();
        for e in entries {
            let hidden = e
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.') || n == "target");
            if !hidden {
                collect_bq(&e, out)?;
            }
        }
    } else if path.extension().is_some_and(|e| e == "bq") {
        out.push(path.to_path_buf());
    }
    Ok(())
}

/// `brique fmt`: exit 0 when done (or, with `--check`, when nothing would
/// change), 1 when `--check` finds files to change or a file cannot be
/// formatted, 4 on I/O errors.
fn cmd_fmt(args: &[String]) -> u8 {
    let mut check = false;
    let mut targets: Vec<PathBuf> = Vec::new();
    for a in args {
        match a.as_str() {
            "--check" => check = true,
            s if s.starts_with('-') => return usage_error(&format!("unknown option `{s}`")),
            s => targets.push(PathBuf::from(s)),
        }
    }
    if targets.is_empty() {
        match project_entry() {
            Ok(entry) => targets.push(
                entry
                    .parent()
                    .map_or_else(|| PathBuf::from("."), Path::to_path_buf),
            ),
            Err(m) => return usage_error(&m),
        }
    }
    let mut files = Vec::new();
    for t in &targets {
        // A file named explicitly is formatted whatever its extension.
        let r = if t.is_file() {
            files.push(t.clone());
            Ok(())
        } else {
            collect_bq(t, &mut files)
        };
        if let Err(e) = r {
            errln!("error: cannot read `{}`: {e}", t.display());
            return EXIT_IO;
        }
    }
    let (mut changed, mut failed) = (0usize, 0usize);
    for f in &files {
        let src = match std::fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                errln!("error: cannot read `{}`: {e}", f.display());
                return EXIT_IO;
            }
        };
        match brique_formatter::format(&src) {
            Ok(text) if text == src => {}
            Ok(text) => {
                changed += 1;
                if check {
                    outln!("would reformat {}", f.display());
                } else if let Err(e) = std::fs::write(f, text) {
                    errln!("error: cannot write `{}`: {e}", f.display());
                    return EXIT_IO;
                } else {
                    outln!("formatted {}", f.display());
                }
            }
            Err(e) => {
                failed += 1;
                errln!("error: `{}`: {e}; file left unchanged", f.display());
            }
        }
    }
    if failed > 0 || (check && changed > 0) {
        EXIT_COMPILE
    } else {
        EXIT_OK
    }
}

/// `brique test`: exit 0 when every test passes, 1 otherwise, 4 on I/O errors.
fn cmd_test(args: &[String]) -> u8 {
    let mut targets: Vec<PathBuf> = Vec::new();
    let mut limits = Limits::default();
    let mut memory = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--max-memory" {
            match it.next().and_then(|v| memory::parse_mib(v)) {
                Some(n) => memory = Some(n),
                None => return usage_error("`--max-memory` needs a number of MiB, or 0"),
            }
            continue;
        }
        match a.as_str() {
            "--allow-fs" => limits.allow_fs = true,
            "--allow-env" => limits.allow_env = true,
            "--allow-run" => limits.allow_run = true,
            "--allow-net" => limits.allow_net = true,
            _ => {}
        }
        if a.starts_with("--allow-") && a != "--allow-ffi" {
            continue;
        }
        if a.starts_with('-') {
            return usage_error(&format!("unknown option `{a}`"));
        }
        targets.push(PathBuf::from(a));
    }
    if targets.is_empty() {
        targets.push(PathBuf::from("tests"));
    }
    let files = match testrun::collect(&targets) {
        Ok(f) => f,
        Err(e) => {
            errln!("error: cannot read tests: {e}");
            return EXIT_IO;
        }
    };
    if files.is_empty() {
        errln!("error: no .bq test files found");
        return EXIT_USAGE;
    }
    match memory.map_or_else(memory::from_environment, Ok) {
        Ok(mib) => memory::limit(mib),
        Err(m) => return usage_error(&m),
    }
    let (mut passed, mut failed) = (0usize, 0usize);
    for f in &files {
        for (name, outcome) in testrun::run_file(f, limits) {
            match outcome {
                testrun::Outcome::Pass => {
                    passed += 1;
                    outln!("ok    {name}");
                }
                testrun::Outcome::Fail(why) => {
                    failed += 1;
                    outln!("FAIL  {name}\n      {}", why.replace('\n', "\n      "));
                }
            }
        }
    }
    outln!("\n{passed} passed, {failed} failed");
    if failed == 0 {
        EXIT_OK
    } else {
        EXIT_COMPILE
    }
}

/// `brique doc`: Markdown on stdout, or into the file given with `-o`.
fn cmd_doc(args: &[String]) -> u8 {
    let mut input: Option<&str> = None;
    let mut output: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--output" => match it.next() {
                Some(p) => output = Some(PathBuf::from(p)),
                None => return usage_error("`-o` needs a file name"),
            },
            s if s.starts_with('-') => return usage_error(&format!("unknown option `{s}`")),
            s => {
                if input.replace(s).is_some() {
                    return usage_error("`brique doc` takes at most one file");
                }
            }
        }
    }
    let (entry, title) = match input {
        Some(f) => {
            let p = PathBuf::from(f);
            let t = p.file_stem().map_or_else(
                || "program".to_string(),
                |s| s.to_string_lossy().into_owned(),
            );
            (p, t)
        }
        None => match manifest::load(Path::new(".")) {
            Ok((m, entry)) => (entry, m.name),
            Err(m) => return usage_error(&m),
        },
    };
    let file = match read_source(&entry) {
        Ok(f) => f,
        Err(LoadError::Io(m)) => {
            errln!("error: {m}");
            return EXIT_IO;
        }
    };
    let modules: Vec<_> = file
        .parts()
        .iter()
        .filter(|p| !p.external && !brique_compiler::is_library(&p.name))
        .map(|p| brique_doc::document(&p.module, &file.text()[p.start..p.end]))
        .collect();
    let md = brique_doc::render(&title, &modules);
    match output {
        Some(path) => match std::fs::write(&path, md) {
            Ok(()) => {
                outln!("wrote {}", path.display());
                EXIT_OK
            }
            Err(e) => {
                errln!("error: cannot write `{}`: {e}", path.display());
                EXIT_IO
            }
        },
        None => {
            out!("{md}");
            EXIT_OK
        }
    }
}
