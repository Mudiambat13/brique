//! `brique.toml`: the project manifest.
//!
//! Only the small subset of TOML the manifest needs is understood: one
//! `[package]` table of `key = "string"` pairs, one `[dependencies]` table of
//! `name = { key = "string", .. }` lines, `#` comments and blank lines. Anything
//! else is an error, so a typo is never silently ignored.

use crate::version::{Constraint, Version};
use std::collections::BTreeMap;
use std::fmt;

use std::path::{Component, Path, PathBuf};

pub const FILE_NAME: &str = "brique.toml";

/// The file other packages import by the package's name, next to the entry file.
pub const LIB_FILE: &str = "lib.bq";

/// The only language edition there is.
const EDITION: &str = "2027";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub version: Version,
    /// Entry file, relative to the manifest's directory.
    pub entry: PathBuf,
    pub dependencies: BTreeMap<String, Dependency>,
}

/// What `[dependencies]` says about one package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub origin: Origin,
    pub version: Option<Constraint>,
}

/// Where a package comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A directory, relative to the manifest that names it.
    Path(String),
    Git {
        url: String,
        wanted: Wanted,
    },
}

/// Which commit of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    Head,
    Tag(String),
    Branch(String),
    Rev(String),
}

/// The value as it is written in `[dependencies]`.
impl fmt::Display for Dependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.origin {
            Origin::Path(p) => write!(f, "{{ path = \"{p}\"")?,
            Origin::Git { url, wanted } => {
                write!(f, "{{ git = \"{url}\"")?;
                match wanted {
                    Wanted::Head => {}
                    Wanted::Tag(t) => write!(f, ", tag = \"{t}\"")?,
                    Wanted::Branch(b) => write!(f, ", branch = \"{b}\"")?,
                    Wanted::Rev(r) => write!(f, ", rev = \"{r}\"")?,
                }
            }
        }
        if let Some(v) = &self.version {
            write!(f, ", version = \"{v}\"")?;
        }
        f.write_str(" }")
    }
}

/// The name a package is imported by: `-` is not allowed in an identifier.
pub fn import_name(package: &str) -> String {
    package.replace('-', "_")
}

/// Whether `name` can be written after `import`, and is not taken by the
/// standard library.
pub(crate) fn importable(name: &str) -> Result<(), String> {
    let id = import_name(name);
    let (tokens, errors) = brique_lexer::lex(&id);
    let plain = errors.is_empty()
        && tokens
            .first()
            .is_some_and(|t| matches!(&t.kind, brique_lexer::TokenKind::Ident(n) if *n == id));
    if !plain {
        return Err(format!("`{name}` cannot be imported: it is a keyword"));
    }
    if STANDARD_NAMES.contains(&id.as_str()) {
        return Err(format!(
            "`{name}` is the name of a standard module, so it cannot name a dependency"
        ));
    }
    Ok(())
}

/// First segments of the standard library's modules.
const STANDARD_NAMES: &[&str] = &[
    "math",
    "strings",
    "collections",
    "io",
    "filesystem",
    "system",
    "paths",
    "time",
    "random",
    "networking",
    "json",
];

fn plain_text(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(|c| c.is_control() || c == '"' || c == '\\')
}

/// A tag, branch or commit name that `git` cannot take for an option or a
/// range.
pub(crate) fn valid_reference(s: &str) -> bool {
    plain_text(s)
        && !s.starts_with(['-', '/', '.'])
        && !s.ends_with(['/', '.'])
        && !s.contains("..")
        && !s.contains("@{")
        && !s.contains(|c: char| c.is_whitespace() || "~^:?*[#".contains(c))
}

pub(crate) fn valid_url(url: &str) -> Result<(), String> {
    let rest = ["https://", "ssh://", "file://"]
        .iter()
        .find_map(|p| url.strip_prefix(p))
        .ok_or("the git address must start with `https://`, `ssh://` or `file://`")?;
    if !plain_text(url)
        || rest.is_empty()
        || rest.starts_with('-')
        || rest.contains(|c: char| c.is_whitespace() || c == '#' || c == '?')
    {
        return Err("this git address is not valid".into());
    }
    let host = rest.split('/').next().unwrap_or_default();
    if url.starts_with("https://") && host.contains('@') {
        return Err(
            "the git address contains a user name or a password; keep them out of the manifest"
                .into(),
        );
    }
    Ok(())
}

impl Dependency {
    /// Build one from its keys: the manifest's or the command line's.
    pub fn from_keys(name: &str, keys: &[(String, String)]) -> Result<Dependency, String> {
        importable(name)?;
        let get = |k: &str| keys.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        for (i, (k, _)) in keys.iter().enumerate() {
            if !["path", "git", "tag", "branch", "rev", "version"].contains(&k.as_str()) {
                return Err(format!("unknown key `{k}` for the dependency `{name}`"));
            }
            if keys[..i].iter().any(|(n, _)| n == k) {
                return Err(format!("`{k}` is given twice"));
            }
        }
        let version = get("version")
            .map(|v| {
                Constraint::parse(&v).ok_or(format!(
                    "invalid version constraint `{v}` (examples: `1.2`, `~1.2.3`, `>=1.0, <3.0`)"
                ))
            })
            .transpose()?;
        let mut wanted: Vec<Wanted> = Vec::new();
        for (key, make) in [
            ("tag", Wanted::Tag as fn(String) -> Wanted),
            ("branch", Wanted::Branch),
            ("rev", Wanted::Rev),
        ] {
            if let Some(v) = get(key) {
                let hex = v.len() >= 7 && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_hexdigit());
                if !valid_reference(&v) || (key == "rev" && !hex) {
                    return Err(format!("invalid {key} `{v}`"));
                }
                wanted.push(make(v));
            }
        }
        if wanted.len() > 1 {
            return Err("give only one of `tag`, `branch` and `rev`".into());
        }
        let wanted = wanted.pop();
        let origin = match (get("path"), get("git")) {
            (Some(_), Some(_)) => return Err("give either `path` or `git`, not both".into()),
            (None, None) => {
                return Err(format!(
                    "`{name}` needs a `path` or a `git` address; `stone add {name}` looks for it in the index"
                ))
            }
            (Some(p), None) => {
                if wanted.is_some() {
                    return Err("`tag`, `branch` and `rev` go with `git`, not with `path`".into());
                }
                if !plain_text(&p) || Path::new(&p).is_absolute() || p.starts_with('/') {
                    return Err(format!(
                        "invalid path `{p}` (a path relative to {FILE_NAME}, written with `/`)"
                    ));
                }
                Origin::Path(p)
            }
            (None, Some(url)) => {
                valid_url(&url)?;
                Origin::Git {
                    url,
                    wanted: wanted.unwrap_or(Wanted::Head),
                }
            }
        };
        Ok(Dependency { origin, version })
    }
}

/// The text between quotes.
pub(crate) fn quoted(s: &str) -> Option<&str> {
    let s = s.strip_prefix('"')?.strip_suffix('"')?;
    (!s.contains(['"', '\\'])).then_some(s)
}

/// `{ key = "value", .. }`
pub(crate) fn inline_table(s: &str) -> Option<Vec<(String, String)>> {
    let mut rest = s.strip_prefix('{')?.trim_start();
    let mut keys = Vec::new();
    loop {
        if let Some(end) = rest.strip_prefix('}') {
            return end.trim().is_empty().then_some(keys);
        }
        let (key, after) = rest.split_once('=')?;
        let (value, after) = after.trim_start().strip_prefix('"')?.split_once('"')?;
        if value.contains('\\') {
            return None;
        }
        keys.push((key.trim().to_string(), value.to_string()));
        rest = after.trim_start();
        if let Some(next) = rest.strip_prefix(',') {
            rest = next.trim_start();
        } else if !rest.starts_with('}') {
            return None;
        }
    }
}

pub fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn valid_entry(s: &str) -> bool {
    let p = Path::new(s);
    s.ends_with(".bq")
        && !p.is_absolute()
        && p.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Parse the text of a `brique.toml`.
pub fn parse(text: &str) -> Result<Manifest, String> {
    let (mut name, mut version, mut entry, mut edition) = (None, None, None, None);
    let mut dependencies = BTreeMap::new();
    let mut section = None;
    let mut seen: Vec<&str> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let at = |m: &str| format!("{FILE_NAME}:{}: {m}", i + 1);
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            if line != "[package]" && line != "[dependencies]" {
                return Err(at(&format!(
                    "unknown section `{line}` (only `[package]` and `[dependencies]` exist)"
                )));
            }
            if seen.contains(&line) {
                return Err(at(&format!("duplicate `{line}` section")));
            }
            seen.push(line);
            section = Some(line);
            continue;
        }
        match section {
            Some("[package]") => {}
            Some(_) => {
                let (dep, value) = line
                    .split_once('=')
                    .map(|(k, v)| (k.trim(), v.trim()))
                    .ok_or_else(|| at("expected `name = { path = \"..\" }`"))?;
                if !valid_name(dep) {
                    return Err(at(&format!("invalid package name `{dep}`")));
                }
                // `name = "1.0"` is a constraint without an origin
                let keys = if value.starts_with('"') {
                    Vec::new()
                } else {
                    inline_table(value).ok_or_else(|| at("expected `name = { path = \"..\" }`"))?
                };
                let d = Dependency::from_keys(dep, &keys).map_err(|m| at(&m))?;
                if let Some(other) = dependencies
                    .keys()
                    .find(|k: &&String| import_name(k) == import_name(dep))
                {
                    return Err(at(&if other == dep {
                        format!("`{dep}` is given twice")
                    } else {
                        format!("`{dep}` and `{other}` would be imported by the same name")
                    }));
                }
                dependencies.insert(dep.to_string(), d);
                continue;
            }
            None => return Err(at("expected the `[package]` section first")),
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(at("expected `key = \"value\"`"));
        };
        let (key, value) = (key.trim(), value.trim());
        let value = quoted(value).ok_or_else(|| at("the value must be a plain \"string\""))?;
        let slot = match key {
            "name" => &mut name,
            "version" => &mut version,
            "entry" => &mut entry,
            "edition" => &mut edition,
            other => return Err(at(&format!("unknown key `{other}`"))),
        };
        if slot.replace(value.to_string()).is_some() {
            return Err(at(&format!("`{key}` is given twice")));
        }
    }
    let name = name.ok_or_else(|| format!("{FILE_NAME}: missing `name` in [package]"))?;
    let version = version.ok_or_else(|| format!("{FILE_NAME}: missing `version` in [package]"))?;
    let entry = entry.unwrap_or_else(|| "src/main.bq".to_string());
    if let Some(edition) = edition.filter(|e| e != EDITION) {
        return Err(format!(
            "{FILE_NAME}: unknown edition `{edition}` (only \"{EDITION}\" exists)"
        ));
    }
    if !valid_name(&name) {
        return Err(format!(
            "{FILE_NAME}: invalid name `{name}` (lowercase letters, digits, `_` and `-`, starting with a letter)"
        ));
    }
    let version = Version::parse(&version).ok_or_else(|| {
        format!("{FILE_NAME}: invalid version `{version}` (expected MAJOR.MINOR.PATCH)")
    })?;
    if let Some(dep) = dependencies
        .keys()
        .find(|k| import_name(k) == import_name(&name))
    {
        return Err(format!(
            "{FILE_NAME}: the dependency `{dep}` has the name of the package itself"
        ));
    }
    if !valid_entry(&entry) {
        return Err(format!(
            "{FILE_NAME}: invalid entry `{entry}` (a relative `.bq` path without `..`)"
        ));
    }
    Ok(Manifest {
        name,
        version,
        entry: PathBuf::from(entry),
        dependencies,
    })
}

/// `text` with the line of the dependency `name` replaced, added or (with
/// `None`) removed. Everything else, comments included, is kept.
pub fn set_dependency(text: &str, name: &str, value: Option<&Dependency>) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let new = value.map(|d| format!("{name} = {d}"));
    let start = lines.iter().position(|l| l.trim() == "[dependencies]");
    let Some(start) = start else {
        if let Some(new) = new {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.extend(["[dependencies]".to_string(), new]);
        }
        return lines.join("\n") + "\n";
    };
    let end = (start + 1..lines.len())
        .find(|i| lines[*i].trim_start().starts_with('['))
        .unwrap_or(lines.len());
    let old = (start + 1..end).find(|i| {
        lines[*i]
            .split_once('=')
            .is_some_and(|(k, _)| k.trim() == name)
    });
    match (old, new) {
        (Some(i), Some(new)) => lines[i] = new,
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, Some(new)) => {
            let last = (start..end).rev().find(|i| !lines[*i].trim().is_empty());
            lines.insert(last.unwrap_or(start) + 1, new);
        }
        (None, None) => {}
    }
    lines.join("\n") + "\n"
}

/// Load `dir/brique.toml` and return the manifest with the path of the file to
/// start from: the entry file, or `lib.bq` beside it for a library.
pub fn load(dir: &Path) -> Result<(Manifest, PathBuf), String> {
    let path = dir.join(FILE_NAME);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("no file given and no `{FILE_NAME}` in `{}`", dir.display())
        } else {
            format!("cannot read `{}`: {e}", path.display())
        }
    })?;
    let m = parse(&text)?;
    let entry = dir.join(&m.entry);
    let lib = entry.with_file_name(LIB_FILE);
    let start = if !entry.exists() && lib.exists() {
        lib
    } else {
        entry
    };
    Ok((m, start))
}

/// A manifest name derived from a directory name.
pub fn name_from_dir(dir: &str) -> String {
    let mut s: String = dir
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    s = s.trim_matches('-').to_string();
    if !s.starts_with(|c: char| c.is_ascii_lowercase()) {
        s.insert_str(0, "app-");
    }
    s.truncate(64);
    s
}

/// Create a new project in `dir`: `brique.toml`, `.gitignore` and
/// `src/main.bq`, or `src/lib.bq` for a library.
pub fn init(dir: &Path, library: bool) -> Result<PathBuf, String> {
    let manifest = dir.join(FILE_NAME);
    if manifest.exists() {
        return Err(format!("`{}` already exists", manifest.display()));
    }
    let src = dir.join("src");
    std::fs::create_dir_all(&src).map_err(|e| format!("cannot create `{}`: {e}", src.display()))?;
    let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let name = abs
        .file_name()
        .map(|n| name_from_dir(&n.to_string_lossy()))
        .unwrap_or_else(|| "app".to_string());
    let toml = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"{EDITION}\"\n\n[dependencies]\n"
    );
    std::fs::write(&manifest, toml)
        .map_err(|e| format!("cannot write `{}`: {e}", manifest.display()))?;
    let (file, code) = if library {
        (
            LIB_FILE,
            "/// Twice `n`.\npub fn double(n: Int) -> Int {\n    return n * 2;\n}\n",
        )
    } else {
        ("main.bq", "print(\"Hello from BRIQUE\");\n")
    };
    for (path, text) in [
        (src.join(file), code),
        (dir.join(".gitignore"), "/.brique\n/build\n*.bbc\n"),
    ] {
        if !path.exists() {
            std::fs::write(&path, text)
                .map_err(|e| format!("cannot write `{}`: {e}", path.display()))?;
        }
    }
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = "# a project\n[package]\nname = \"demo-app\"\nversion = \"1.2.3\"\n";

    #[test]
    fn parses_a_manifest_with_default_entry() {
        let m = parse(OK).unwrap();
        assert_eq!(m.name, "demo-app");
        assert_eq!(m.version.to_string(), "1.2.3");
        assert_eq!(m.entry, PathBuf::from("src/main.bq"));
        let m = parse(&format!("{OK}entry = \"app/start.bq\"\n")).unwrap();
        assert_eq!(m.entry, PathBuf::from("app/start.bq"));
    }

    #[test]
    fn rejects_bad_manifests() {
        let e = |t: &str| parse(t).unwrap_err();
        assert!(e("").contains("missing `name`"));
        assert!(e("name = \"x\"").contains("`[package]` section first"));
        assert!(e("[deps]\n").contains("unknown section"));
        assert!(
            e("[package]\nname = \"a\"\nversion = \"1.0.0\"\nfoo = \"1\"").contains("unknown key")
        );
        assert!(e("[package]\nname = \"A\"\nversion = \"1.0.0\"").contains("invalid name"));
        assert!(e("[package]\nname = \"a\"\nversion = \"1.0\"").contains("invalid version"));
        assert!(
            e("[package]\nname = \"a\"\nversion = \"1.0.0\"\nentry = \"../x.bq\"")
                .contains("invalid entry")
        );
        assert!(
            e("[package]\nname = \"a\"\nversion = \"1.0.0\"\nentry = \"/x.bq\"")
                .contains("invalid entry")
        );
        assert!(e("[package]\nname = a").contains("plain \"string\""));
        assert!(e("[package]\nname = \"a\"\nname = \"b\"").contains("given twice"));
        assert!(e("[package]\n[package]\n").contains("duplicate"));
        assert!(e("[dependencies]\n[dependencies]\n").contains("duplicate"));
        assert!(e(&format!("{OK}edition = \"2021\"\n")).contains("unknown edition `2021`"));
        assert!(e(&format!("{OK}[dependencies]\nhttp = \"1.0\"\n"))
            .contains("`stone add http` looks for it"));
    }

    #[test]
    fn dependencies() {
        let deps = |t: &str| parse(&format!("{OK}[dependencies]\n{t}\n"));
        let m = deps(
            "# shapes\ngeo-shapes = { path = \"../geo\", version = \">=1.0, <2\" }\nb={git=\"https://x.org/b.git\",tag=\"v1\",}",
        )
        .unwrap();
        assert_eq!(m.dependencies.len(), 2);
        assert_eq!(
            m.dependencies["geo-shapes"].to_string(),
            "{ path = \"../geo\", version = \">=1.0, <2\" }"
        );
        assert_eq!(
            m.dependencies["b"].to_string(),
            "{ git = \"https://x.org/b.git\", tag = \"v1\" }"
        );
        for (line, want) in [
            ("a = 1", "expected `name ="),
            ("a", "expected `name ="),
            ("a = { path = \"x\" } y", "expected `name ="),
            ("a = { path = \"x\"", "expected `name ="),
            ("A = { path = \"x\" }", "invalid package name"),
            ("a = {}", "needs a `path` or a `git`"),
            ("a = { path = \"/x\" }", "invalid path"),
            ("a = { path = \"\" }", "invalid path"),
            ("a = { path = \"x\", git = \"https://x.org\" }", "not both"),
            ("a = { path = \"x\", path = \"y\" }", "given twice"),
            ("a = { path = \"x\", tag = \"v1\" }", "go with `git`"),
            (
                "a = { path = \"x\", colour = \"red\" }",
                "unknown key `colour`",
            ),
            (
                "a = { path = \"x\", version = \"new\" }",
                "invalid version constraint",
            ),
            ("a = { git = \"http://x.org/a\" }", "must start with"),
            ("a = { git = \"ext::sh -c id\" }", "must start with"),
            ("a = { git = \"ssh://-oProxyCommand=id/a\" }", "not valid"),
            ("a = { git = \"https://me:secret@x.org/a\" }", "password"),
            (
                "a = { git = \"https://x.org/a\", tag = \"--upload-pack=id\" }",
                "invalid tag",
            ),
            (
                "a = { git = \"https://x.org/a\", rev = \"main\" }",
                "invalid rev",
            ),
            (
                "a = { git = \"https://x.org/a\", tag = \"1\", branch = \"b\" }",
                "only one of",
            ),
            ("math = { path = \"x\" }", "standard module"),
            ("match = { path = \"x\" }", "keyword"),
            ("a = { path = \"x\" }\na = { path = \"y\" }", "given twice"),
            (
                "a-b = { path = \"x\" }\na_b = { path = \"y\" }",
                "same name",
            ),
            ("demo-app = { path = \"x\" }", "the package itself"),
        ] {
            let e = deps(line).unwrap_err();
            assert!(e.contains(want), "{line}: {e}");
        }
    }

    #[test]
    fn editing_keeps_the_rest_of_the_file() {
        let d = |p: &str| Dependency::from_keys("a", &[("path".into(), p.into())]).unwrap();
        let text =
            "# top\n[dependencies]\n# why\nb = { path = \"b\" }\n\n[package]\nname = \"x\"\n";
        let added = set_dependency(text, "a", Some(&d("../a")));
        assert_eq!(
            added,
            "# top\n[dependencies]\n# why\nb = { path = \"b\" }\na = { path = \"../a\" }\n\n[package]\nname = \"x\"\n"
        );
        assert!(set_dependency(&added, "a", Some(&d("z"))).contains("a = { path = \"z\" }\n\n"));
        assert_eq!(set_dependency(&added, "a", None), text);
        assert_eq!(set_dependency(text, "a", None), text);
        // `name` belongs to [package], not to the dependencies
        assert_eq!(set_dependency(text, "name", None), text);
        assert_eq!(
            set_dependency("[package]\n", "a", Some(&d("q"))),
            "[package]\n\n[dependencies]\na = { path = \"q\" }\n"
        );
    }

    #[test]
    fn accepts_the_manifest_of_the_specification() {
        let m = parse(
            "[package]\nname = \"my_application\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\n",
        )
        .unwrap();
        assert_eq!(m.name, "my_application");
        assert_eq!(m.entry, PathBuf::from("src/main.bq"));
    }

    #[test]
    fn derives_names_from_directories() {
        assert_eq!(name_from_dir("My Project"), "my-project");
        assert_eq!(name_from_dir("123"), "app-123");
        assert!(valid_name(&name_from_dir("--weird__Dir!!")));
    }
}
