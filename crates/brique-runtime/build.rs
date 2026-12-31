//! Compiles `src/lib.rs` as a static library with `main`, so that `brique` can
//! carry it and link executables without Rust being installed.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let target = var("TARGET");
    let archive = PathBuf::from(var("OUT_DIR")).join("runtime.a");
    let output = Command::new(var("RUSTC"))
        .args(["--edition", "2021", "--crate-name", "brique_runtime"])
        .args(["--crate-type", "staticlib", "--cfg", "brique_standalone"])
        .args(["--target", &target])
        .args(["-O", "-C", "panic=abort", "-C", "lto=fat"])
        .args(["-C", "codegen-units=1", "-C", "strip=debuginfo"])
        .args(["--print", "native-static-libs", "-o"])
        .arg(&archive)
        .arg("src/lib.rs")
        .output()
        .expect("cannot run rustc");
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    // what the system linker needs besides the archive
    let libraries = text
        .lines()
        .find_map(|l| l.split_once("native-static-libs:"))
        .map_or("", |(_, l)| l.trim());
    println!("cargo:rustc-env=BRIQUE_RUNTIME_LIBS={libraries}");
    println!("cargo:rustc-env=BRIQUE_RUNTIME_TARGET={target}");
}
