//! Compiles this crate as a static library with `main`, so that `brique` can
//! carry it and link executables without Rust being installed. Cargo cannot do
//! it for a dependency, so `rustc` is called here for this crate and the two it
//! uses.

use std::path::{Path, PathBuf};
use std::process::Command;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

/// Compile `source` and return what `rustc` said.
fn rustc(name: &str, source: &Path, out: &Path, uses: &[(&str, &Path)], more: &[&str]) -> String {
    let mut command = Command::new(var("RUSTC"));
    command
        .args(["--edition", "2021", "--crate-name", name])
        .args(["--target", &var("TARGET")])
        .args(["-O", "-C", "panic=abort", "-C", "codegen-units=1"])
        .args(more)
        .arg("-L")
        .arg(var("OUT_DIR"))
        .arg("-o")
        .arg(out)
        .arg(source);
    for (crate_name, file) in uses {
        command
            .arg("--extern")
            .arg(format!("{crate_name}={}", file.display()));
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
    for name in ["brique-types", "brique-values", "brique-runtime"] {
        println!("cargo:rerun-if-changed={}", source(name).display());
    }
    println!("cargo:rerun-if-changed=build.rs");

    let out = PathBuf::from(var("OUT_DIR"));
    let types = out.join("libbrique_types.rlib");
    let values = out.join("libbrique_values.rlib");
    let lib = ["--crate-type", "rlib"];
    rustc(
        "brique_types",
        &source("brique-types").join("lib.rs"),
        &types,
        &[],
        &lib,
    );
    rustc(
        "brique_values",
        &source("brique-values").join("lib.rs"),
        &values,
        &[("brique_types", &types)],
        &lib,
    );
    let text = rustc(
        "brique_runtime",
        &source("brique-runtime").join("lib.rs"),
        &out.join("runtime.a"),
        &[("brique_types", &types), ("brique_values", &values)],
        &[
            "--crate-type",
            "staticlib",
            "--cfg",
            "brique_standalone",
            "-C",
            "lto=fat",
            "-C",
            "strip=debuginfo",
            "--print",
            "native-static-libs",
        ],
    );
    // what the system linker needs besides the archive
    let libraries = text
        .lines()
        .find_map(|l| l.split_once("native-static-libs:"))
        .map_or("", |(_, l)| l.trim());
    println!("cargo:rustc-env=BRIQUE_RUNTIME_LIBS={libraries}");
    println!("cargo:rustc-env=BRIQUE_RUNTIME_TARGET={}", var("TARGET"));
}
