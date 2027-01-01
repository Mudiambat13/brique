//! The commands of Stone, the package manager, for `stone` and `brique`. The
//! work is done by `brique-stone`.

use crate::{usage_error, EXIT_IO, EXIT_OK, PROGRAM};
use brique_stone::version::Constraint;
use brique_stone::{index, manifest, Dependency, Graph, Index};
use std::io::Write;
use std::path::Path;

const HERE: &str = ".";

/// Run `command` if it belongs to the package manager.
pub fn dispatch(command: &str, args: &[String]) -> Option<u8> {
    Some(match command {
        "new" | "init" => create(command == "new", args),
        "add" => add(args),
        "remove" => remove(args),
        "install" => install(args),
        "update" => update(args),
        "search" => search(args),
        "publish" => publish(args),
        "check-index" => check_index(args),
        _ => return None,
    })
}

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
fn create(new: bool, args: &[String]) -> u8 {
    let command = if new { "new" } else { "init" };
    let (mut library, mut dir) = (false, None);
    for a in args {
        match a.as_str() {
            "--lib" => library = true,
            s if s.starts_with('-') => return usage_error(&format!("unknown option `{s}`")),
            s => {
                if dir.replace(s).is_some() {
                    return usage_error(&format!("`{PROGRAM} {command}` takes one directory"));
                }
            }
        }
    }
    let dir = match dir {
        Some(d) => Path::new(d),
        None if new => return usage_error(&format!("`{PROGRAM} new` needs a directory")),
        None => Path::new(HERE),
    };
    if new && dir.exists() {
        errln!(
            "error: `{}` already exists; use `{PROGRAM} init` there",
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

fn add(args: &[String]) -> u8 {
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
                    return usage_error(&format!("`{PROGRAM} add` takes one package name"));
                }
            }
        }
    }
    let Some(name) = name else {
        return usage_error(&format!("`{PROGRAM} add` needs a package name"));
    };
    // no address: the index knows it
    let address = ["path", "git", "tag", "branch", "rev"];
    if !keys.iter().any(|(k, _)| address.contains(&k.as_str())) {
        if !manifest::valid_name(name) {
            return usage_error(&format!("invalid package name `{name}`"));
        }
        let version = match keys.as_slice() {
            [] => None,
            [(_, v)] => match Constraint::parse(v) {
                Some(c) => Some(c),
                None => return usage_error(&format!("invalid version constraint `{v}`")),
            },
            _ => return usage_error("`version` is given twice"),
        };
        return finish(brique_stone::add_by_name(Path::new(HERE), name, version));
    }
    match Dependency::from_keys(name, &keys) {
        Ok(d) => finish(brique_stone::add(Path::new(HERE), name, &d)),
        Err(m) => usage_error(&m),
    }
}

fn remove(args: &[String]) -> u8 {
    match args {
        [name] => finish(brique_stone::remove(Path::new(HERE), name)),
        _ => usage_error(&format!("`{PROGRAM} remove` takes one package name")),
    }
}

fn install(args: &[String]) -> u8 {
    match args {
        [] => finish(brique_stone::install(Path::new(HERE))),
        _ => usage_error(&format!(
            "`{PROGRAM} install` takes no arguments; to add a package, use `{PROGRAM} add`"
        )),
    }
}

fn update(args: &[String]) -> u8 {
    match args {
        [] => finish(brique_stone::update(Path::new(HERE), None)),
        [name] => finish(brique_stone::update(Path::new(HERE), Some(name))),
        _ => usage_error(&format!(
            "`{PROGRAM} update` takes at most one package name"
        )),
    }
}

fn search(words: &[String]) -> u8 {
    if let Some(o) = words.iter().find(|w| w.starts_with('-')) {
        return usage_error(&format!("unknown option `{o}`"));
    }
    match Index::download().and_then(|i| i.search(words)) {
        Ok(found) => {
            for e in &found {
                let version = match e.latest() {
                    Some(v) => v.to_string(),
                    None => "withdrawn".to_string(),
                };
                outln!("{} {version}: {}", e.name, e.description);
            }
            let n = found.len();
            outln!("{n} package{} found", if n == 1 { "" } else { "s" });
            EXIT_OK
        }
        Err(m) => {
            errln!("error: {m}");
            EXIT_IO
        }
    }
}

/// Say what to add to the index for the package of this folder.
fn publish(args: &[String]) -> u8 {
    if !args.is_empty() {
        return usage_error(&format!("`{PROGRAM} publish` takes no arguments"));
    }
    let publication = library_is_correct().and_then(|()| index::publish(Path::new(HERE)));
    let p = match publication {
        Ok(p) => p,
        Err(m) => {
            errln!("error: {m}");
            return EXIT_IO;
        }
    };
    outln!("`{}` {} can be published.\n", p.entry.name, p.version);
    let verb = if p.new { "Add" } else { "Replace" };
    outln!("{verb} the file `{}` of the index with:\n", p.file());
    outln!("{}", p.entry.render());
    match p.page() {
        Some(page) => outln!("Propose it here (a GitHub account is enough):\n{page}"),
        None => outln!("The index is {}", index::address()),
    }
    EXIT_OK
}

/// Other programs could not use a library with an error.
fn library_is_correct() -> Result<(), String> {
    let (_, start) = manifest::load(Path::new(HERE))?;
    let lib = start.with_file_name(manifest::LIB_FILE);
    if !lib.is_file() {
        return Err(format!(
            "only a library can be published: there is no `{}`",
            lib.display()
        ));
    }
    let file = brique_compiler::load_project(&lib)?;
    match brique_compiler::check(&file) {
        Ok(_) => Ok(()),
        Err(errors) => Err(format!(
            "the library has errors\n\n{}",
            errors.first().map_or(String::new(), |e| file.render(e))
        )),
    }
}

/// For those who keep an index: is every package in this folder right?
fn check_index(args: &[String]) -> u8 {
    let [dir] = args else {
        return usage_error(&format!(
            "`{PROGRAM} check-index` needs the folder of an index"
        ));
    };
    // an index of one's own can contain folders of this computer
    let public = std::env::var_os(index::VARIABLE).is_none();
    match Index::open(Path::new(dir)).check(public) {
        Ok((n, problems)) if problems.is_empty() => {
            outln!("{n} version{} checked", if n == 1 { "" } else { "s" });
            EXIT_OK
        }
        Ok((_, problems)) => {
            for p in problems {
                errln!("error: {p}");
            }
            EXIT_IO
        }
        Err(m) => {
            errln!("error: {m}");
            EXIT_IO
        }
    }
}
