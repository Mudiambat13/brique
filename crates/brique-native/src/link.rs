//! From an object file to an executable, with the system's C compiler as the
//! linker driver. Windows needs none (see `pe.rs`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::NativeError;

/// A new directory only this process uses, deleted when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Scratch> {
        let base = std::env::temp_dir();
        let mut n = 0u32;
        loop {
            let dir = base.join(format!("brique-build-{}-{n}", std::process::id()));
            // `create_dir` fails on anything already there, links included
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Scratch(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn failed(what: &str, e: &std::io::Error) -> NativeError {
    NativeError::Backend(format!("{what}: {e}"))
}

/// Replace a running or old executable instead of writing into it.
fn remove(output: &Path) -> Result<(), NativeError> {
    if output.is_file() {
        std::fs::remove_file(output)
            .map_err(|e| failed(&format!("cannot replace `{}`", output.display()), &e))?;
    }
    Ok(())
}

/// A Windows program: the object added to a copy of the runtime.
pub fn windows(object: &[u8], runtime: &[u8], output: &Path) -> Result<(), NativeError> {
    let exe = crate::pe::link(runtime, object).map_err(NativeError::Backend)?;
    remove(output)?;
    std::fs::write(output, exe)
        .map_err(|e| failed(&format!("cannot write `{}`", output.display()), &e))
}

pub fn executable(object: &[u8], output: &Path, release: bool) -> Result<(), NativeError> {
    if cfg!(windows) {
        return windows(object, brique_runtime::archive::BYTES, output);
    }
    let scratch = Scratch::new().map_err(|e| failed("cannot create a temporary directory", &e))?;
    let file = |name: &str| scratch.0.join(name);
    let (obj, archive, exe) = (file("program.o"), file("runtime.a"), file("program"));
    std::fs::write(&obj, object)
        .and_then(|()| std::fs::write(&archive, brique_runtime::archive::BYTES))
        .map_err(|e| failed("cannot write a temporary file", &e))?;

    let cc = std::env::var_os("CC")
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "cc".into());
    let mut command = Command::new(&cc);
    command.arg(&obj).arg(&archive).arg("-o").arg(&exe);
    if cfg!(target_os = "macos") {
        command.arg("-Wl,-dead_strip");
    } else {
        command.args(["-Wl,--gc-sections", "-Wl,-z,noexecstack"]);
    }
    if release {
        command.arg("-Wl,-s");
    }
    let result = command
        .args(brique_runtime::archive::LIBRARIES.split_whitespace())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            NativeError::Backend(format!(
                "cannot run the linker `{}`: {e}; install a C compiler (gcc or clang), or name one in the variable CC",
                cc.to_string_lossy()
            ))
        })?;
    if !result.status.success() {
        let text = String::from_utf8_lossy(&result.stderr);
        return Err(NativeError::Backend(format!(
            "the linker `{}` failed:\n{}",
            cc.to_string_lossy(),
            text.trim()
        )));
    }
    remove(output)?;
    std::fs::copy(&exe, output)
        .map(|_| ())
        .map_err(|e| failed(&format!("cannot write `{}`", output.display()), &e))
}
