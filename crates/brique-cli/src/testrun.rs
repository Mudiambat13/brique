//! `brique test`: runs `.bq` programs as tests.
//!
//! A test is a program file. Conventions (the same ones the repository's own
//! fixtures use):
//! * first line `// error: TEXT`: compiling must fail with a message containing TEXT;
//! * first line `// runtime-error: TEXT`: running must fail with a message containing TEXT;
//! * otherwise the program must run without error, and if `NAME.expected` sits
//!   next to `NAME.bq`, its output must equal that file exactly.

use std::path::{Path, PathBuf};

use brique_compiler::{compile_verified, load_project};
use brique_diagnostics::SourceFile;
use brique_vm::{run, Limits};

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail(String),
}

/// Run one test file.
pub fn run_test(path: &Path) -> Outcome {
    let file = match load_project(path) {
        Ok(f) => f,
        Err(m) => return Outcome::Fail(m),
    };
    let first = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.lines().next().map(str::to_string))
        .unwrap_or_default();
    let want_error = first.strip_prefix("// error: ");
    let want_runtime = first.strip_prefix("// runtime-error: ");
    execute(path, &file, want_error, want_runtime)
}

fn execute(
    path: &Path,
    file: &SourceFile,
    want_error: Option<&str>,
    want_runtime: Option<&str>,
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
    let result = run(&module, &mut out, Limits::default());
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
