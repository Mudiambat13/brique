//! `brique test`: runs `.bq` programs as tests.
//!
//! A test is a program file. Conventions (the same ones the repository's own
//! fixtures use):
//! * first line `// error: TEXT`: compiling must fail with a message containing TEXT;
//! * first line `// runtime-error: TEXT`: running must fail with a message containing TEXT;
//! * otherwise, if the file declares `fn test_NAME()` functions (no parameters;
//!   no return value, or a `Result`), each one is a test: the file is run with a
//!   call to that function appended, and it passes when that run ends without
//!   error and, for a `Result`, returns `Ok`. Top-level statements of the file
//!   run before every test, so keep them out of test files;
//! * otherwise the program must run without error, and if `NAME.expected` sits
//!   next to `NAME.bq`, its output must equal that file exactly.

use std::path::{Path, PathBuf};

use brique_compiler::{compile_verified, load_project_with, test_functions};
use brique_diagnostics::SourceFile;
use brique_vm::{run, Limits};

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail(String),
}

/// Run one test file: one result per test (a whole file, or each `test_*`
/// function), named for display.
pub fn run_file(path: &Path, limits: Limits) -> Vec<(String, Outcome)> {
    let display = path.display().to_string();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return vec![(display, Outcome::Fail(format!("cannot read: {e}")))],
    };
    let first = text.lines().next().unwrap_or_default();
    let want_error = first.strip_prefix("// error: ");
    let want_runtime = first.strip_prefix("// runtime-error: ");
    let tests = test_functions(&text);
    if want_error.is_some() || want_runtime.is_some() || tests.is_empty() {
        let file = match load_project_with(path, "") {
            Ok(f) => f,
            Err(m) => return vec![(display, Outcome::Fail(m))],
        };
        return vec![(
            display,
            execute(path, &file, want_error, want_runtime, limits),
        )];
    }
    tests
        .into_iter()
        .map(|test| {
            let name = test.name;
            let wait = if test.is_async { "await " } else { "" };
            let call = if test.returns_result {
                format!("unwrap({wait}{name}());")
            } else {
                format!("{wait}{name}();")
            };
            let file = match load_project_with(path, &format!("\n{call}\n")) {
                Ok(f) => f,
                Err(m) => return (format!("{display}::{name}"), Outcome::Fail(m)),
            };
            let outcome = execute_plain(&file, limits);
            (format!("{display}::{name}"), outcome)
        })
        .collect()
}

/// `exit(0)` ends a test well.
fn run_test(
    module: &brique_bytecode::VerifiedModule,
    out: &mut Vec<u8>,
    limits: Limits,
) -> Result<(), brique_vm::RuntimeError> {
    match run(module, out, limits) {
        Err(e) if e.kind == brique_vm::RuntimeErrorKind::Exit(0) => Ok(()),
        r => r,
    }
}

/// Compile and run; pass when nothing fails (no `.expected` comparison).
fn execute_plain(file: &SourceFile, limits: Limits) -> Outcome {
    let module = match compile_verified(file) {
        Ok(m) => m,
        Err(diags) => {
            return Outcome::Fail(format!(
                "compile error: {}",
                diags.first().map_or(String::new(), |d| d.message.clone())
            ))
        }
    };
    match run_test(&module, &mut Vec::new(), limits) {
        Ok(()) => Outcome::Pass,
        Err(e) => Outcome::Fail(format!("{e}")),
    }
}

fn execute(
    path: &Path,
    file: &SourceFile,
    want_error: Option<&str>,
    want_runtime: Option<&str>,
    limits: Limits,
) -> Outcome {
    let module = match compile_verified(file) {
        Ok(m) => {
            if let Some(w) = want_error {
                return Outcome::Fail(format!(
                    "expected a compile error containing `{w}`, but it compiled"
                ));
            }
            m
        }
        Err(diags) => {
            return match want_error {
                Some(w) if diags.iter().any(|d| d.message.contains(w)) => Outcome::Pass,
                Some(w) => Outcome::Fail(format!(
                    "no compile error contains `{w}`; got: {}",
                    diags.first().map_or(String::new(), |d| d.message.clone())
                )),
                None => Outcome::Fail(format!(
                    "compile error: {}",
                    diags.first().map_or(String::new(), |d| d.message.clone())
                )),
            };
        }
    };
    let mut out = Vec::new();
    let result = run_test(&module, &mut out, limits);
    let text = String::from_utf8_lossy(&out).into_owned();
    match (result, want_runtime) {
        (Err(e), Some(w)) if e.message.contains(w) => Outcome::Pass,
        (Err(e), Some(w)) => Outcome::Fail(format!(
            "runtime error `{}` does not contain `{w}`",
            e.message
        )),
        (Ok(()), Some(w)) => Outcome::Fail(format!(
            "expected a runtime error containing `{w}`, but it ran fine"
        )),
        (Err(e), None) => Outcome::Fail(format!("{e}")),
        (Ok(()), None) => {
            let expected = path.with_extension("expected");
            match std::fs::read_to_string(&expected) {
                Ok(want) if want != text => Outcome::Fail(format!(
                    "output differs from {}\n--- expected\n{want}--- actual\n{text}",
                    expected.display()
                )),
                _ => Outcome::Pass,
            }
        }
    }
}

/// Test files named by `targets`: files as given, directories by their direct
/// `.bq` children, sorted.
pub fn collect(targets: &[PathBuf]) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for t in targets {
        if t.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(t)?
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "bq"))
                .collect();
            v.sort();
            files.extend(v);
        } else {
            files.push(t.clone());
        }
    }
    Ok(files)
}
