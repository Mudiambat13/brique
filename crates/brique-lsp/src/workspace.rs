//! Where a declaration is used in a whole project, and how to rename it.
//!
//! Every `.bq` file of the project is analyzed, as an entry file or as a module
//! of one, with what the editor has not saved yet. A new name is tried before it
//! is proposed: the programs must still be correct, and the name must lead to
//! the same places as the old one.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

use brique_diagnostics::{Severity, SourceFile, Span};
use brique_lexer::{lex, TokenKind};

use crate::document::folder_of_imports;
use crate::index::{Index, Item, ItemKind, Target};

/// The texts of the files open in the editor, by [`clean`] path.
pub type Overlay = HashMap<PathBuf, String>;

/// Files looked at in one project.
const MAX_FILES: usize = 2_000;
/// Folders that hold no source of the project.
const SKIPPED: &[&str] = &["build", "target", "node_modules"];

/// An absolute path without `.` and `..`, so that paths can be compared.
pub fn clean(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// Loads the program that starts at the file `path`, whose text is `text`.
pub fn load(path: &Path, text: &str, open: &Overlay) -> Result<SourceFile, String> {
    let (program, _) = brique_parser::parse(text);
    // the name only appears in messages about this file, which are not shown
    let name = path.file_name().unwrap_or(path.as_os_str());
    let entry = folder_of_imports(path, &program.imports).join(name);
    brique_compiler::load_project_over(&entry, text.to_string(), "", &|p| {
        open.get(&clean(p)).cloned()
    })
}

/// A name in a file, in bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub path: PathBuf,
    pub start: usize,
    pub end: usize,
}

/// What else is written with the same letters, in `Point { x }`: the field and
/// the variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Shared {
    No,
    AsField,
    AsVariable,
}

type Found = BTreeMap<Place, Shared>;

struct Program {
    file: SourceFile,
    index: Index,
    correct: bool,
    /// Where each part is on the disk.
    paths: Vec<PathBuf>,
}

impl Program {
    fn load(path: &Path, text: &str, open: &Overlay) -> Option<Program> {
        let file = load(path, text, open).ok()?;
        let analysis = brique_compiler::analyze(&file);
        let index = Index::new(&file, &analysis);
        let mut paths: Vec<PathBuf> = file
            .parts()
            .iter()
            .map(|p| clean(Path::new(&p.name)))
            .collect();
        // the entry may be loaded as if it were in a folder above
        if let Some(first) = paths.first_mut() {
            *first = clean(path);
        }
        Some(Program {
            correct: analysis
                .diagnostics
                .iter()
                .all(|d| d.severity != Severity::Error),
            file,
            index,
            paths,
        })
    }

    fn place(&self, span: Span) -> Option<Place> {
        let parts = self.file.parts();
        let i = parts.iter().rposition(|p| p.start <= span.start)?;
        Some(Place {
            path: self.paths[i].clone(),
            start: span.start - parts[i].start,
            end: span.end - parts[i].start,
        })
    }

    /// Where `target` is declared.
    fn declared(&self, target: Target) -> Option<Place> {
        match target {
            Target::Item(i) => self.place(self.index.items[i].name_span),
            Target::Local(i) => self.place(self.index.locals[i].span),
            Target::Module(i) => Some(Place {
                path: self.paths.get(i)?.clone(),
                start: 0,
                end: 0,
            }),
            Target::Builtin => None,
        }
    }

    /// The methods that must keep the same name as `item`: those of the trait
    /// and of the types that implement it.
    fn family(&self, item: &Item) -> Vec<Target> {
        let mut owners: BTreeSet<&str> = item.owner.as_deref().into_iter().collect();
        if item.kind != ItemKind::Method {
            return Vec::new();
        }
        let has = |owner: &str| {
            self.index.items.iter().any(|i| {
                i.kind == ItemKind::Method
                    && i.owner.as_deref() == Some(owner)
                    && i.name == item.name
            })
        };
        loop {
            let before = owners.len();
            for (ty, traits) in self.index.implemented() {
                for t in traits {
                    if has(t) && (owners.contains(ty) || owners.contains(t.as_str())) {
                        owners.insert(ty);
                        owners.insert(t);
                    }
                }
            }
            if owners.len() == before {
                break;
            }
        }
        let items = self.index.items.iter().enumerate();
        items
            .filter(|(_, i)| {
                i.kind == ItemKind::Method
                    && i.name == item.name
                    && i.owner.as_deref().is_some_and(|o| owners.contains(o))
            })
            .map(|(i, _)| Target::Item(i))
            .collect()
    }
}

/// What is at the cursor.
pub struct Subject {
    pub start: usize,
    pub end: usize,
    /// Every declaration with this meaning, among the files of the project.
    declarations: BTreeSet<Place>,
    /// Why it cannot be renamed.
    refusal: Option<String>,
    name: String,
}

pub struct Workspace<'a> {
    open: &'a Overlay,
    programs: Vec<Program>,
    /// The folder of the project; only its files are changed.
    root: PathBuf,
}

impl<'a> Workspace<'a> {
    /// The project around the file `path`: the folder with a `brique.toml`, or
    /// else the folder the imports start from, without those inside.
    pub fn around(path: &Path, open: &'a Overlay) -> Option<Workspace<'a>> {
        let path = clean(path);
        let text = open.get(&path).cloned().or_else(|| read(&path))?;
        let root = path
            .ancestors()
            .skip(1)
            .find(|d| d.join("brique.toml").is_file());
        let (root, files) = match root {
            Some(r) => (r.to_path_buf(), sources(r, true)),
            None => {
                let (program, _) = brique_parser::parse(&text);
                let folder = clean(&folder_of_imports(&path, &program.imports));
                let files = sources(&folder, false);
                (folder, files)
            }
        };
        let mut w = Workspace {
            open,
            programs: Vec::new(),
            root,
        };
        // the usual entry files first: they bring most modules along
        let first = ["src/main.bq", "src/lib.bq"].map(|f| clean(&w.root.join(f)));
        let mut order: Vec<PathBuf> = first.into_iter().filter(|f| files.contains(f)).collect();
        order.extend(files);
        order.push(path);
        w.load_all(order);
        Some(w)
    }

    fn load_all(&mut self, files: Vec<PathBuf>) {
        let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
        for f in files {
            if seen.contains(&f) {
                continue;
            }
            let Some(text) = self.open.get(&f).cloned().or_else(|| read(&f)) else {
                continue;
            };
            if let Some(p) = Program::load(&f, &text, self.open) {
                seen.extend(p.paths.iter().cloned());
                self.programs.push(p);
            }
        }
    }

    /// What is written at `offset` in the file `path`.
    pub fn subject(&self, path: &Path, offset: usize) -> Option<Subject> {
        let path = clean(path);
        let (program, at) = self.programs.iter().find_map(|p| {
            let i = p.paths.iter().position(|q| *q == path)?;
            Some((p, p.file.parts()[i].start + offset))
        })?;
        let (span, mut target) = program.index.at(at)?;
        // in `Point { x }`, `x` is rather the variable
        if let Some(i) = program.index.locals.iter().position(|l| l.span == span) {
            target = Target::Local(i);
        }
        let place = program.place(span)?;
        let name = program.file.text()[span.start..span.end].to_string();
        let refusal = match target {
            Target::Builtin => Some("it belongs to BRIQUE".to_string()),
            Target::Module(_) => Some("a module has the name of its file: rename the file".into()),
            Target::Item(i) if program.index.items[i].foreign => {
                Some("a function in C has the name its library gives it".into())
            }
            Target::Local(_) if name == "self" => Some("`self` always has this name".into()),
            _ => None,
        };
        let declarations = self.declarations(program.declared(target));
        let outside = declarations.iter().any(|d| {
            !d.path.starts_with(&self.root)
                || d.path
                    .strip_prefix(&self.root)
                    .is_ok_and(|p| p.starts_with(".brique"))
        });
        let refusal = refusal.or_else(|| {
            outside.then(|| "it is declared in a package, outside this project".to_string())
        });
        Some(Subject {
            start: place.start,
            end: place.end,
            declarations,
            refusal,
            name,
        })
    }

    /// `place` and, for a method of a trait, the other methods it stands for.
    fn declarations(&self, place: Option<Place>) -> BTreeSet<Place> {
        let mut all: BTreeSet<Place> = place.into_iter().collect();
        loop {
            let before = all.len();
            for p in &self.programs {
                for item in &p.index.items {
                    if item.kind == ItemKind::Method
                        && p.place(item.name_span).is_some_and(|d| all.contains(&d))
                    {
                        all.extend(p.family(item).into_iter().filter_map(|t| p.declared(t)));
                    }
                }
            }
            if all.len() == before {
                return all;
            }
        }
    }

    /// Everywhere these declarations are named, themselves included.
    fn named(&self, declarations: &BTreeSet<Place>) -> Found {
        let mut found = Found::new();
        for p in &self.programs {
            let wanted = |t: Target| p.declared(t).is_some_and(|d| declarations.contains(&d));
            let variables: BTreeSet<(usize, usize)> = p
                .index
                .locals
                .iter()
                .map(|l| (l.span.start, l.span.end))
                .collect();
            let fields: BTreeSet<(usize, usize)> = p
                .index
                .uses
                .iter()
                .filter(|(_, t)| {
                    matches!(t, Target::Item(i) if p.index.items[*i].kind == ItemKind::Field)
                })
                .map(|(s, _)| (s.start, s.end))
                .collect();
            let mut add = |span: Span, shared: Shared| {
                if let Some(place) = p.place(span) {
                    found.insert(place, shared);
                }
            };
            for (span, target) in &p.index.uses {
                if wanted(*target) {
                    let both = variables.contains(&(span.start, span.end));
                    add(*span, if both { Shared::AsField } else { Shared::No });
                }
            }
            for (i, item) in p.index.items.iter().enumerate() {
                if wanted(Target::Item(i)) {
                    add(item.name_span, Shared::No);
                }
            }
            for (i, l) in p.index.locals.iter().enumerate() {
                if wanted(Target::Local(i)) {
                    let both = fields.contains(&(l.span.start, l.span.end));
                    add(l.span, if both { Shared::AsVariable } else { Shared::No });
                }
            }
        }
        found
    }

    pub fn references(&self, subject: &Subject, with_declaration: bool) -> Vec<Place> {
        let all = self.named(&subject.declarations).into_keys();
        all.filter(|p| p.start < p.end)
            .filter(|p| with_declaration || !subject.declarations.contains(p))
            .collect()
    }

    fn text(&self, path: &Path) -> Option<String> {
        self.open.get(path).cloned().or_else(|| read(path))
    }

    /// The programs that contain one of these declarations.
    fn concerned<'s>(
        &'s self,
        declarations: &'s BTreeSet<Place>,
    ) -> impl Iterator<Item = &'s Program> {
        self.programs
            .iter()
            .filter(|p| declarations.iter().any(|d| p.paths.contains(&d.path)))
    }

    /// The changes that give `subject` the name `new`, or why it is not possible.
    pub fn rename(&self, subject: &Subject, new: &str) -> Result<Vec<(Place, String)>, String> {
        let old = &subject.name;
        if let Some(why) = &subject.refusal {
            return Err(format!("`{old}` cannot be renamed: {why}"));
        }
        let (tokens, problems) = lex(new);
        let name = matches!(
            tokens.as_slice(),
            [t, _] if t.kind == TokenKind::Ident(new.to_string())
        );
        if !problems.is_empty() || !name || matches!(new, "_" | "self") {
            return Err(format!("`{new}` is not a name"));
        }
        if new == old {
            return Ok(Vec::new());
        }
        if let Some(p) = self.concerned(&subject.declarations).find(|p| !p.correct) {
            return Err(format!(
                "correct the errors of `{}` first: some uses of `{old}` may be hidden",
                self.short(&p.paths[0])
            ));
        }

        let found = self.named(&subject.declarations);
        let mut changes: Vec<(Place, String)> = Vec::new();
        // where the new name will be: the same places, moved by the changes before
        let mut expected: BTreeSet<Place> = BTreeSet::new();
        let mut declared: BTreeSet<Place> = BTreeSet::new();
        let mut open = self.open.clone();
        for path in found.keys().map(|p| &p.path).collect::<BTreeSet<_>>() {
            if !path.starts_with(&self.root) {
                continue;
            }
            let mut text = self
                .text(path)
                .ok_or_else(|| format!("cannot read `{}`", self.short(path)))?;
            let mut moved = 0isize;
            for (place, shared) in found.iter().filter(|(p, _)| p.path == *path) {
                let (written, at) = match shared {
                    Shared::No => (new.to_string(), 0),
                    Shared::AsField => (format!("{new}: {old}"), 0),
                    Shared::AsVariable => (format!("{old}: {new}"), old.len() + 2),
                };
                let start = place.start.wrapping_add_signed(moved);
                let end = place.end.wrapping_add_signed(moved);
                if text.get(start..end) != Some(old.as_str()) {
                    return Err(format!(
                        "`{}` changed: save it and try again",
                        self.short(path)
                    ));
                }
                text.replace_range(start..end, &written);
                moved += written.len() as isize - (place.end - place.start) as isize;
                let now = Place {
                    path: path.clone(),
                    start: start + at,
                    end: start + at + new.len(),
                };
                if subject.declarations.contains(place) {
                    declared.insert(now.clone());
                }
                expected.insert(now);
                changes.push((place.clone(), written));
            }
            open.insert(path.clone(), text);
        }

        // try it
        let after = Workspace {
            programs: self
                .programs
                .iter()
                .filter_map(|p| {
                    let text = open
                        .get(&p.paths[0])
                        .cloned()
                        .or_else(|| read(&p.paths[0]))?;
                    Program::load(&p.paths[0], &text, &open)
                })
                .collect(),
            open: &open,
            root: self.root.clone(),
        };
        let conflict = || format!("`{new}` already has another meaning where `{old}` is used");
        if after.concerned(&declared).any(|p| !p.correct) {
            return Err(conflict());
        }
        let now: BTreeSet<Place> = after.named(&declared).into_keys().collect();
        if now != expected || after.declarations(declared.first().cloned()) != declared {
            return Err(conflict());
        }
        Ok(changes)
    }

    fn short(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.root).unwrap_or(path);
        path.display().to_string().replace('\\', "/")
    }

    pub fn refusal(subject: &Subject) -> Option<String> {
        let why = subject.refusal.as_ref()?;
        Some(format!("`{}` cannot be renamed: {why}", subject.name))
    }
}

fn read(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    // as the compiler does
    Some(
        text.strip_prefix('\u{feff}')
            .map(str::to_string)
            .unwrap_or(text),
    )
}

/// The `.bq` files of a folder, sorted.
fn sources(folder: &Path, deep: bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut todo = vec![folder.to_path_buf()];
    while let Some(dir) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            let path = e.path();
            // links are not followed: they could lead back here
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                let other = path.join("brique.toml").is_file();
                if deep && !name.starts_with('.') && !SKIPPED.contains(&&*name) && !other {
                    todo.push(path);
                }
            } else if name.ends_with(".bq") && found.len() < MAX_FILES {
                found.push(clean(&path));
            }
        }
    }
    found.sort();
    found
}
