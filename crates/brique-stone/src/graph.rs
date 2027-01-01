//! From a manifest to the packages it needs, directly or not.

use crate::lock::{self, Locked};
use crate::manifest::{self, import_name, Dependency, Manifest, Origin, Wanted};
use crate::version::Version;
use crate::{git, PACKAGES_DIR};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// Most packages in one program, and so the longest chain of them.
const MAX_PACKAGES: usize = 256;

pub enum Mode {
    /// Only read what is installed, and hold it to the lockfile.
    Offline,
    /// Download what is missing; keep the commits of the lockfile.
    Install,
    /// Forget the locked commit of one package, or of all of them.
    Update(Option<String>),
}

#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    pub version: Version,
    pub source: String,
    pub checksum: Option<String>,
    /// The directory of its modules.
    pub modules: PathBuf,
    /// Names of the packages it depends on.
    pub dependencies: Vec<String>,
}

/// Every package of a project except the project itself.
#[derive(Debug, Default)]
pub struct Graph {
    pub packages: BTreeMap<String, Package>,
}

impl Graph {
    pub fn locked(&self) -> Vec<Locked> {
        self.packages
            .values()
            .map(|p| Locked {
                name: p.name.clone(),
                version: p.version,
                source: p.source.clone(),
                checksum: p.checksum.clone(),
            })
            .collect()
    }
}

struct Resolver<'a> {
    root: &'a Path,
    lock: &'a [Locked],
    mode: &'a Mode,
    done: BTreeMap<String, Package>,
    /// Who first asked for a package, for messages.
    asked_by: BTreeMap<String, String>,
    /// The packages being resolved, from the root down.
    chain: Vec<String>,
}

const OUTDATED: &str = "`brique.lock` does not match the manifests; run `stone install`";

pub fn resolve(root: &Path, m: &Manifest, lock: &[Locked], mode: &Mode) -> Result<Graph, String> {
    let mut r = Resolver {
        root,
        lock,
        mode,
        done: BTreeMap::new(),
        asked_by: BTreeMap::new(),
        chain: vec![m.name.clone()],
    };
    r.all(&m.dependencies, Some(""))?;
    let graph = Graph { packages: r.done };
    if matches!(mode, Mode::Offline) && !graph.packages.is_empty() && graph.locked() != lock {
        return Err(OUTDATED.into());
    }
    Ok(graph)
}

impl Resolver<'_> {
    /// `base` is the directory paths are relative to, itself relative to the
    /// root; `None` inside a downloaded package.
    fn all(
        &mut self,
        dependencies: &BTreeMap<String, Dependency>,
        base: Option<&str>,
    ) -> Result<(), String> {
        dependencies
            .iter()
            .try_for_each(|(name, d)| self.one(name, d, base))
    }

    fn one(&mut self, name: &str, d: &Dependency, base: Option<&str>) -> Result<(), String> {
        let by = self.chain.last().cloned().unwrap_or_default();
        if let Some(i) = self.chain.iter().position(|c| c == name) {
            return Err(format!(
                "packages depend on each other: {} -> {name}",
                self.chain[i..].join(" -> ")
            ));
        }
        let request = match (&d.origin, base) {
            (Origin::Path(p), Some(base)) => format!("path+{}", join(base, p)),
            (Origin::Path(_), None) => {
                return Err(format!(
                    "`{by}` comes from git, so its dependency `{name}` cannot be a local path"
                ))
            }
            (Origin::Git { url, wanted }, _) => match wanted {
                Wanted::Head => format!("git+{url}"),
                Wanted::Tag(t) => format!("git+{url}?tag={t}"),
                Wanted::Branch(b) => format!("git+{url}?branch={b}"),
                Wanted::Rev(r) => format!("git+{url}?rev={r}"),
            },
        };
        if let Some(p) = self.done.get(name) {
            let same = p.source.split('#').next() == Some(request.as_str());
            if !same {
                return Err(format!(
                    "`{name}` is wanted from two places: {} (by `{}`) and {request} (by `{by}`)",
                    p.source,
                    self.asked_by.get(name).map_or("", String::as_str),
                ));
            }
            return wants(&by, name, d, p.version);
        }
        if self.done.len() + self.chain.len() > MAX_PACKAGES {
            return Err(format!("too many packages (limit is {MAX_PACKAGES})"));
        }

        let (source, dir, checksum, inner) = match &d.origin {
            Origin::Path(_) => {
                let relative = request.trim_start_matches("path+").to_string();
                let dir = self.root.join(&relative);
                (request, dir, None, Some(relative))
            }
            Origin::Git { url, wanted } => {
                let (commit, dir, checksum) = self.git(name, &request, url, wanted)?;
                (format!("{request}#{commit}"), dir, Some(checksum), None)
            }
        };
        let file = dir.join(manifest::FILE_NAME);
        let text = std::fs::read_to_string(&file).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!(
                    "`{name}` (needed by `{by}`) is not a BRIQUE package: there is no `{}`",
                    file.display()
                )
            } else {
                format!("`{name}`: cannot read `{}`: {e}", file.display())
            }
        })?;
        let m = manifest::parse(&text).map_err(|e| format!("`{name}`: {e}"))?;
        if m.name != name {
            return Err(format!(
                "the package in `{}` is called `{}`, not `{name}`",
                dir.display(),
                m.name
            ));
        }
        wants(&by, name, d, m.version)?;
        self.chain.push(name.to_string());
        self.all(&m.dependencies, inner.as_deref())?;
        self.chain.pop();
        let modules = m
            .entry
            .parent()
            .map_or_else(|| dir.clone(), |p| dir.join(p));
        self.asked_by.insert(name.to_string(), by);
        self.done.insert(
            name.to_string(),
            Package {
                name: name.to_string(),
                version: m.version,
                source,
                checksum,
                modules,
                dependencies: m.dependencies.into_keys().collect(),
            },
        );
        Ok(())
    }

    /// The commit, directory and checksum of a package that comes from git.
    fn git(
        &self,
        name: &str,
        request: &str,
        url: &str,
        wanted: &Wanted,
    ) -> Result<(String, PathBuf, String), String> {
        let packages = self.root.join(PACKAGES_DIR);
        let forget = matches!(self.mode, Mode::Update(which)
            if which.as_deref().is_none_or(|w| w == name));
        let locked = self
            .lock
            .iter()
            .find(|l| l.name == name && !forget)
            .and_then(|l| {
                let commit = l.source.strip_prefix(request)?.strip_prefix('#')?;
                let sum = l.checksum.as_ref()?;
                git::is_commit(commit).then(|| (commit.to_string(), sum.clone()))
            });
        let sum = |dir: &Path| git::checksum(dir).map_err(|e| format!("package `{name}`: {e}"));
        let offline = matches!(self.mode, Mode::Offline);
        let Some((commit, expected)) = locked else {
            if offline {
                return Err(OUTDATED.into());
            }
            let (commit, dir) = git::fetch(&packages, name, url, wanted)?;
            let checksum = sum(&dir)?;
            return Ok((commit, dir, checksum));
        };
        let mut dir = packages.join(format!("{name}-{commit}"));
        let present = dir.is_dir();
        if present && sum(&dir)? == expected {
            return Ok((commit, dir, expected));
        }
        if offline {
            return Err(if present {
                format!("the files of `{name}` were changed since it was installed; run `stone install` to restore them")
            } else {
                format!("`{name}` is not installed; run `stone install`")
            });
        }
        (_, dir) = git::fetch(&packages, name, url, &Wanted::Rev(commit.clone()))?;
        if sum(&dir)? != expected {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!(
                "`{name}` does not have the checksum in `{}`: it is not the package that was locked",
                lock::FILE_NAME
            ));
        }
        Ok((commit, dir, expected))
    }
}

fn wants(by: &str, name: &str, d: &Dependency, found: Version) -> Result<(), String> {
    match &d.version {
        Some(c) if !c.accepts(found) => Err(format!(
            "`{by}` needs `{name}` {c}, but its version is {found}"
        )),
        _ => Ok(()),
    }
}

/// `path` seen from `base`, without `.` and with `..` only at the start.
fn join(base: &str, path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." if out.last().is_some_and(|l| *l != "..") => {
                out.pop();
            }
            p => out.push(p),
        }
    }
    if out.is_empty() {
        ".".into()
    } else {
        out.join("/")
    }
}

/// Delete installed packages the project no longer uses. A leftover is only
/// wasted space, so failing to delete one is not an error.
pub fn forget_others(root: &Path, graph: &Graph) {
    let Ok(entries) = std::fs::read_dir(root.join(PACKAGES_DIR)) else {
        return;
    };
    for e in entries.flatten() {
        let used = e.file_name().to_str().is_some_and(|n| {
            graph.packages.values().any(|p| {
                p.source
                    .split_once('#')
                    .is_some_and(|(_, commit)| n == format!("{}-{commit}", p.name))
            })
        });
        if !used {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// What the compiler has to know of a package.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// Name of the package (empty for the entry file).
    pub name: String,
    /// Put before the names of its modules. A package the project does not
    /// name itself starts with `@`, so it cannot meet a module of the project.
    pub prefix: String,
    pub modules: PathBuf,
    /// Packages its files can import, as indices.
    pub imports: BTreeMap<String, usize>,
    /// The project itself, seen from one of its tests.
    pub own: bool,
}

/// The packages the program starting at `entry` can use, the entry file first.
/// They are those of the nearest `brique.toml` above it; a file outside the
/// project's source directory (a test) can also import the project itself.
pub fn discover(entry: &Path) -> Result<Vec<View>, String> {
    let folder = entry.parent().unwrap_or(Path::new(""));
    let mut views = vec![View {
        modules: folder.to_path_buf(),
        ..View::default()
    }];
    let Ok(folder) = std::path::absolute(if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    }) else {
        return Ok(views);
    };
    let folder = clean(&folder);
    let Some(found) = folder
        .ancestors()
        .find(|d| d.join(manifest::FILE_NAME).is_file())
    else {
        return Ok(views);
    };
    // short paths in messages
    let root = std::env::current_dir()
        .ok()
        .and_then(|cwd| found.strip_prefix(clean(&cwd)).ok())
        .unwrap_or(found);
    let m = manifest::parse(&crate::read_manifest(root)?)?;
    let graph = if m.dependencies.is_empty() {
        Graph::default()
    } else {
        let locked = lock::read(root)?.unwrap_or_default();
        resolve(root, &m, &locked, &Mode::Offline)?
    };

    let direct: Vec<String> = m.dependencies.keys().cloned().collect();
    let index: BTreeMap<&str, usize> = graph.packages.keys().map(String::as_str).zip(1..).collect();
    let imports = |names: &[String]| -> BTreeMap<String, usize> {
        names
            .iter()
            .filter_map(|n| Some((import_name(n), *index.get(n.as_str())?)))
            .collect()
    };
    views[0].imports = imports(&direct);
    for p in graph.packages.values() {
        let import = import_name(&p.name);
        views.push(View {
            name: p.name.clone(),
            prefix: if direct.contains(&p.name) {
                import
            } else {
                format!("@{import}")
            },
            modules: p.modules.clone(),
            imports: imports(&p.dependencies),
            own: false,
        });
    }
    let source = m.entry.parent().unwrap_or(Path::new(""));
    if !folder.starts_with(found.join(source)) {
        let import = import_name(&m.name);
        let own = views.len();
        views[0].imports.insert(import.clone(), own);
        views.push(View {
            name: m.name,
            prefix: import,
            modules: root.join(source),
            imports: imports(&direct),
            own: true,
        });
    }
    Ok(views)
}

/// Remove `.` and `..` from an absolute path.
fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_joined_without_detours() {
        assert_eq!(join("", "../geo"), "../geo");
        assert_eq!(join("../geo", "../util"), "../util");
        assert_eq!(join("../geo", "./sub//x/"), "../geo/sub/x");
        assert_eq!(join("../geo", "../../far"), "../../far");
        assert_eq!(join("libs/a", "../.."), ".");
    }
}
