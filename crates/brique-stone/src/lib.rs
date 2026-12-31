//! Stone, the BRIQUE package manager.
//!
//! * `brique.toml` says which packages a project needs ([`manifest`]).
//! * `brique install` finds them, copies the ones that come from git into
//!   `.brique/packages`, and writes `brique.lock` ([`lock`]).
//! * Compiling never downloads or writes anything: [`discover`] reads what was
//!   installed, and refuses a package that is not exactly the locked one.
//!
//! A package appears once in a program, in one version. No code of a package
//! runs when it is installed.

mod git;
mod graph;
pub mod lock;
pub mod manifest;
mod sha256;
pub mod version;

pub use graph::{discover, Graph, Package, View};
pub use manifest::{Dependency, Manifest};

use graph::Mode;
use std::path::Path;

/// Files installed for a project, next to its manifest.
pub const PACKAGES_DIR: &str = ".brique/packages";

/// Write `text` to `path` in one step: a failure leaves the old file whole.
fn write_whole(path: &Path, text: &str) -> Result<(), String> {
    let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&temporary, text)
        .and_then(|()| std::fs::rename(&temporary, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&temporary);
            format!("cannot write `{}`: {e}", path.display())
        })
}

fn read_manifest(dir: &Path) -> Result<String, String> {
    let path = dir.join(manifest::FILE_NAME);
    std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("no `{}` in `{}`", manifest::FILE_NAME, dir.display())
        } else {
            format!("cannot read `{}`: {e}", path.display())
        }
    })
}

/// Resolve the project in `dir`, install its packages and write the lockfile.
pub fn install(dir: &Path) -> Result<Graph, String> {
    apply(dir, &read_manifest(dir)?, &Mode::Install)
}

/// Like [`install`], but look again for the newest commit of the package
/// `name`, or of all of them.
pub fn update(dir: &Path, name: Option<&str>) -> Result<Graph, String> {
    let text = read_manifest(dir)?;
    if let Some(n) = name {
        let locked = lock::read(dir)?.unwrap_or_default();
        if !locked.iter().any(|p| p.name == n) {
            return Err(format!("`{n}` is not a dependency of this project"));
        }
    }
    apply(dir, &text, &Mode::Update(name.map(str::to_string)))
}

/// Add or replace a dependency. Nothing is written when it cannot be resolved.
pub fn add(dir: &Path, name: &str, dependency: &Dependency) -> Result<Graph, String> {
    if !manifest::valid_name(name) {
        return Err(format!("invalid package name `{name}`"));
    }
    let text = manifest::set_dependency(&read_manifest(dir)?, name, Some(dependency));
    let graph = apply(dir, &text, &Mode::Install)?;
    write_whole(&dir.join(manifest::FILE_NAME), &text)?;
    Ok(graph)
}

pub fn remove(dir: &Path, name: &str) -> Result<Graph, String> {
    let text = read_manifest(dir)?;
    if !manifest::parse(&text)?.dependencies.contains_key(name) {
        return Err(format!("`{name}` is not in [dependencies]"));
    }
    let text = manifest::set_dependency(&text, name, None);
    let graph = apply(dir, &text, &Mode::Install)?;
    write_whole(&dir.join(manifest::FILE_NAME), &text)?;
    Ok(graph)
}

fn apply(dir: &Path, text: &str, mode: &Mode) -> Result<Graph, String> {
    let m = manifest::parse(text)?;
    let old = lock::read(dir)?;
    let graph = graph::resolve(dir, &m, old.as_deref().unwrap_or_default(), mode)?;
    let new = graph.locked();
    if !(new.is_empty() && old.is_none()) {
        write_whole(&dir.join(lock::FILE_NAME), &lock::render(&new))?;
    }
    graph::forget_others(dir, &graph);
    Ok(graph)
}
