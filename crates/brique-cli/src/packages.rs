//! The commands of Stone, the package manager. The work is done by `brique-stone`.

use crate::{usage_error, EXIT_IO, EXIT_OK};
use brique_stone::{manifest, Dependency, Graph};
use std::io::Write;
use std::path::Path;

const HERE: &str = ".";

fn finish(result: Result<Graph, String>) -> u8 {
    match result {
        Ok(graph) => {
            for p in graph.packages.values() {
                // `git+URL#COMMIT`: twelve digits are enough to recognize it
                let source = match p.source.split_once('#') {
                    Some((from, commit)) => format!("{from}#{}", &commit[..commit.len().min(12)]),
                    None => p.source.clone(),
                };
                outln!("{} {} ({source})", p.name, p.version);
            }
            let n = graph.packages.len();
            outln!("{n} package{} installed", if n == 1 { "" } else { "s" });
            EXIT_OK
        }
        Err(m) => {
            errln!("error: {m}");
            EXIT_IO
        }
    }
}

/// `brique new` and `brique init`.
pub fn create(new: bool, args: &[String]) -> u8 {
    let command = if new { "new" } else { "init" };
    let (mut library, mut dir) = (false, None);
    for a in args {
        match a.as_str() {
            "--lib" => library = true,
            s if s.starts_with('-') => return usage_error(&format!("unknown option `{s}`")),
            s => {
                if dir.replace(s).is_some() {
                    return usage_error(&format!("`brique {command}` takes one directory"));
                }
            }
        }
    }
    let dir = match dir {
        Some(d) => Path::new(d),
        None if new => return usage_error("`brique new` needs a directory"),
        None => Path::new(HERE),
    };
    if new && dir.exists() {
        errln!(
            "error: `{}` already exists; use `brique init` there",
            dir.display()
        );
        return EXIT_IO;
    }
    match manifest::init(dir, library) {
        Ok(path) => {
            outln!("created {}", path.display());
            EXIT_OK
        }
        Err(m) => {
            errln!("error: {m}");
            EXIT_IO
        }
    }
}

pub fn add(args: &[String]) -> u8 {
    let mut name: Option<&str> = None;
    let mut keys: Vec<(String, String)> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--path" | "--git" | "--tag" | "--branch" | "--rev" | "--version" => match it.next() {
                Some(v) => keys.push((a.trim_start_matches('-').to_string(), v.clone())),
                None => return usage_error(&format!("`{a}` needs a value")),
            },
            s if s.starts_with('-') => return usage_error(&format!("unknown option `{s}`")),
            s => {
                if name.replace(s).is_some() {
                    return usage_error("`brique add` takes one package name");
                }
            }
        }
    }
    let Some(name) = name else {
        return usage_error("`brique add` needs a package name");
    };
    match Dependency::from_keys(name, &keys) {
        Ok(d) => finish(brique_stone::add(Path::new(HERE), name, &d)),
        Err(m) => usage_error(&m),
    }
}

pub fn remove(args: &[String]) -> u8 {
    match args {
        [name] => finish(brique_stone::remove(Path::new(HERE), name)),
        _ => usage_error("`brique remove` takes one package name"),
    }
}

pub fn install(args: &[String]) -> u8 {
    match args {
        [] => finish(brique_stone::install(Path::new(HERE))),
        _ => usage_error("`brique install` takes no arguments; to add a package, use `brique add`"),
    }
}

pub fn update(args: &[String]) -> u8 {
    match args {
        [] => finish(brique_stone::update(Path::new(HERE), None)),
        [name] => finish(brique_stone::update(Path::new(HERE), Some(name))),
        _ => usage_error("`brique update` takes at most one package name"),
    }
}
