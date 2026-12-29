//! `brique.toml`: the project manifest.
//!
//! Only the small subset of TOML the manifest needs is understood: one
//! `[package]` table of `key = "string"` pairs, an empty `[dependencies]` table
//! (there is no package manager yet), `#` comments and blank lines. Anything
//! else is an error, so a typo is never silently ignored.

use std::path::{Component, Path, PathBuf};

pub const FILE_NAME: &str = "brique.toml";

/// The only language edition there is.
const EDITION: &str = "2027";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    /// Entry file, relative to the manifest's directory.
    pub entry: PathBuf,
}

fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn valid_version(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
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
                return Err(at(
                    "dependencies are not supported yet; leave `[dependencies]` empty",
                ))
            }
            None => return Err(at("expected the `[package]` section first")),
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(at("expected `key = \"value\"`"));
        };
        let (key, value) = (key.trim(), value.trim());
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .filter(|v| !v.contains(['"', '\\']))
            .ok_or_else(|| at("the value must be a plain \"string\""))?;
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
    if !valid_version(&version) {
        return Err(format!(
            "{FILE_NAME}: invalid version `{version}` (expected MAJOR.MINOR.PATCH)"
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
    })
}

/// Load `dir/brique.toml` and return the manifest with the entry file's path.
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
    Ok((m, entry))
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

/// Create a new project in `dir`: `brique.toml` and `src/main.bq`.
pub fn init(dir: &Path) -> Result<PathBuf, String> {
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
    let main = src.join("main.bq");
    if !main.exists() {
        std::fs::write(&main, "print(\"Hello from BRIQUE\");\n")
            .map_err(|e| format!("cannot write `{}`: {e}", main.display()))?;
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
        assert_eq!(m.version, "1.2.3");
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
            .contains("dependencies are not supported yet"));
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
