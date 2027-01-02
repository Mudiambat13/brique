//! Executables for Windows made on another system: getting and finding the
//! runtime they are made from, which only Windows can compile.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

/// The name of the file on the release page.
const ASSET: &str = "brique-runtime-x86_64-windows.exe";
/// Names a runtime file to use, in place of the downloaded one.
const VARIABLE: &str = "BRIQUE_WINDOWS_RUNTIME";

/// Does `--target name` ask for Windows?
pub fn is_windows(name: &str) -> bool {
    name == "windows" || name == brique_native::WINDOWS
}

/// Where `brique target add windows` keeps the runtime: one for each version,
/// since a runtime only serves the compiler it was made with.
fn kept() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .ok_or("the variable HOME is not set")?;
    Ok(PathBuf::from(home)
        .join(".brique")
        .join("targets")
        .join(env!("CARGO_PKG_VERSION"))
        .join(ASSET))
}

/// The runtime to build a Windows program with.
pub fn runtime() -> Result<Vec<u8>, String> {
    let path = match std::env::var_os(VARIABLE).filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let p = kept()?;
            if !p.is_file() {
                return Err(
                    "the files for Windows are not here yet; run `brique target add windows`"
                        .into(),
                );
            }
            p
        }
    };
    std::fs::read(&path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))
}

/// Downloads the runtime of this version, and keeps it if its checksum is the
/// one the release says.
pub fn add() -> Result<PathBuf, String> {
    let output = kept()?;
    let from = match std::env::var("BRIQUE_DOWNLOAD") {
        Ok(url) if !url.is_empty() => url,
        _ => format!(
            "https://github.com/Mudiambat13/brique/releases/download/v{}",
            env!("CARGO_PKG_VERSION")
        ),
    };
    let sums = download(&format!("{from}/SHA256SUMS"))?;
    let wanted = String::from_utf8_lossy(&sums)
        .lines()
        .filter_map(|l| l.split_once(char::is_whitespace))
        .find(|(_, name)| name.trim().trim_start_matches('*') == ASSET)
        .map(|(sum, _)| sum.to_ascii_lowercase())
        .ok_or_else(|| format!("`{from}/SHA256SUMS` does not name `{ASSET}`"))?;
    let runtime = download(&format!("{from}/{ASSET}"))?;
    let got: String = Sha256::digest(&runtime)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if got != wanted {
        return Err(format!(
            "the checksum of `{ASSET}` is wrong; nothing was kept"
        ));
    }
    write(&output, &runtime).map_err(|e| format!("cannot write `{}`: {e}", output.display()))?;
    Ok(output)
}

fn write(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // under another name first: a build must not read half a file
    let partial = path.with_extension(format!("part-{}", std::process::id()));
    std::fs::write(&partial, contents)?;
    std::fs::rename(&partial, path)
}

/// With `curl`, as the installer does.
fn download(url: &str) -> Result<Vec<u8>, String> {
    let output = Command::new("curl")
        .args(["-fsSL", "--proto", "=https,http", "--", url])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run `curl`, which downloads the file: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cannot download `{url}`: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}
