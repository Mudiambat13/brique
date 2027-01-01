//! Compiles this crate with `main`, as a static library or for Windows as a
//! program, so that `brique` can
//! carry it and link executables without Rust being installed. Cargo cannot do
//! it for a dependency, so this calls `cargo` for the crates it uses and `rustc`
//! for itself.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

/// Compile the crates this one uses, without unwinding, in a folder of their
/// own; returns the libraries it made.
fn dependencies(workspace: &Path, out: &Path) -> Vec<PathBuf> {
    let target = var("TARGET");
    let folder = out.join("dependencies");
    // the last step optimizes everything together, and needs the bitcode
    let mut flags = vec!["-Cembed-bitcode=yes"];
    if target.contains("windows") {
        // no Visual C++ library to install
        flags.push("-Ctarget-feature=+crt-static");
    }
    let output = Command::new(var("CARGO"))
        .args(["build", "--release", "--target", &target])
        .args([
            "-p",
            "brique-types",
            "-p",
            "brique-values",
            "-p",
            "brique-tls",
            "-p",
            "brique-sqlite",
            "-p",
            "brique-image",
        ])
        // the same versions as the rest, which cargo has already downloaded
        .args(["--locked", "--offline"])
        .arg("--manifest-path")
        .arg(workspace.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&folder)
        // where it puts them depends on its version
        .arg("--message-format=json")
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\u{1f}"))
        .env("CARGO_PROFILE_RELEASE_PANIC", "abort")
        .env("CARGO_PROFILE_RELEASE_LTO", "off")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
        // set by `cargo clippy`
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .output()
        .expect("cannot run cargo");
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    let said = String::from_utf8_lossy(&output.stdout);
    let mut made = Vec::new();
    for line in said.lines() {
        // `"filenames":["a","b"]`, where only `\` needs an escape
        let Some((_, names)) = line.split_once("\"filenames\":[") else {
            continue;
        };
        let names = names.split(']').next().unwrap_or("");
        let names = names.split(',').map(|n| n.trim_matches('"'));
        made.extend(
            names
                .filter(|n| n.ends_with(".rlib"))
                .map(|n| PathBuf::from(n.replace("\\\\", "\\"))),
        );
    }
    made
}

/// Compile `source` and return what `rustc` said.
fn rustc(name: &str, source: &Path, out: &Path, libraries: &[PathBuf], more: &[&str]) -> String {
    let mut command = Command::new(var("RUSTC"));
    command
        .args(["--edition", "2021", "--crate-name", name])
        .args(["--target", &var("TARGET")])
        .args(["-O", "-C", "panic=abort", "-C", "codegen-units=1"])
        .args(more)
        .arg("-o")
        .arg(out)
        .arg(source);
    let folders: BTreeSet<&Path> = libraries.iter().filter_map(|l| l.parent()).collect();
    for folder in folders {
        command
            .arg("-L")
            .arg(format!("dependency={}", folder.display()));
    }
    for used in [
        "brique_types",
        "brique_values",
        "brique_tls",
        "brique_sqlite",
        "brique_image",
    ] {
        let named = |l: &&PathBuf| {
            let file = l.file_name().unwrap_or_default().to_string_lossy();
            file.starts_with(&format!("lib{used}.")) || file.starts_with(&format!("lib{used}-"))
        };
        let file = libraries
            .iter()
            .find(named)
            .unwrap_or_else(|| panic!("cargo did not make {used}: {libraries:?}"));
        command
            .arg("--extern")
            .arg(format!("{used}={}", file.display()));
    }
    let output = command.output().expect("cannot run rustc");
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{text}");
    text
}

fn main() {
    let crates = PathBuf::from(var("CARGO_MANIFEST_DIR"));
    let crates = crates.parent().expect("the folder of all the crates");
    let source = |name: &str| crates.join(name).join("src");
    for name in [
        "brique-types",
        "brique-tls",
        "brique-sqlite",
        "brique-image",
        "brique-values",
        "brique-runtime",
    ] {
        println!("cargo:rerun-if-changed={}", source(name).display());
    }
    println!("cargo:rerun-if-changed=build.rs");

    let out = PathBuf::from(var("OUT_DIR"));
    let workspace = crates.parent().expect("the folder of the workspace");
    println!(
        "cargo:rerun-if-changed={}",
        workspace.join("Cargo.lock").display()
    );
    let libraries = dependencies(workspace, &out);
    let windows = std::env::var_os("CARGO_CFG_WINDOWS").is_some();
    let mut options = vec!["--cfg", "brique_standalone", "-C", "lto=fat"];
    let linker = std::env::var("RUSTC_LINKER").map(|l| format!("linker={l}"));
    if windows {
        // a whole program, to which `brique build` adds sections
        options.extend(["--crate-type", "bin", "-C", "strip=symbols"]);
        // no Visual C++ library to install
        options.extend(["-C", "target-feature=+crt-static"]);
        if let Ok(l) = &linker {
            options.extend(["-C", l]);
        }
    } else {
        options.extend(["--crate-type", "staticlib", "-C", "strip=debuginfo"]);
        options.extend(["--print", "native-static-libs"]);
    }
    let text = rustc(
        "brique_runtime",
        &source("brique-runtime").join("lib.rs"),
        &out.join("runtime.bin"),
        &libraries,
        &options,
    );
    // what the system linker needs besides the library
    let needed = text
        .lines()
        .find_map(|l| l.split_once("native-static-libs:"))
        .map_or("", |(_, l)| l.trim());
    println!("cargo:rustc-env=BRIQUE_RUNTIME_LIBS={needed}");
    println!("cargo:rustc-env=BRIQUE_RUNTIME_TARGET={}", var("TARGET"));
}
