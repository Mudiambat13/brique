//! The index: where the packages known by their name alone are.
//!
//! It is a git repository with one file for each package, `packages/NAME.toml`:
//!
//! ```toml
//! name = "colors"
//! description = "Colors for the terminal"
//! git = "https://github.com/someone/colors"
//!
//! [versions]
//! "1.0.0" = { tag = "v1.0.0", commit = "8c1f..." }
//! "1.0.1" = { tag = "v1.0.1", commit = "02ab...", withdrawn = "wrong green" }
//! ```
//!
//! Only `stone add`, `search` and `publish` read it. `stone add` then writes the
//! git address in `brique.toml`: a project never needs the index to be built.

use crate::manifest::{self, import_name, Dependency, Origin, Wanted};
use crate::version::{Constraint, Version};
use crate::{git, Manifest};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where the index is, unless the variable [`VARIABLE`] says something else.
pub const ADDRESS: &str = "https://github.com/Mudiambat13/stone-index";
pub const VARIABLE: &str = "STONE_INDEX";

const FOLDER: &str = "packages";
const MAX_DESCRIPTION: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub description: String,
    pub git: String,
    pub versions: BTreeMap<Version, Published>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub tag: String,
    /// The commit that the tag had: a tag can be moved.
    pub commit: String,
    /// Why nobody should start to use it.
    pub withdrawn: Option<String>,
}

fn valid_description(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= MAX_DESCRIPTION
        && !s.chars().any(|c| c.is_control() || c == '"' || c == '\\')
}

impl Entry {
    pub fn parse(text: &str) -> Result<Entry, String> {
        let (mut name, mut description, mut git) = (None, None, None);
        let mut versions = BTreeMap::new();
        let mut in_versions = false;
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            let bad = |why: &str| format!("line {}: {why}", i + 1);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "[versions]" && !in_versions {
                in_versions = true;
                continue;
            }
            let (key, value) = line.split_once('=').ok_or(bad("expected `key = value`"))?;
            let (key, value) = (key.trim(), value.trim());
            if in_versions {
                let number = manifest::quoted(key).and_then(Version::parse);
                let number = number.ok_or(bad("expected a version, as in `\"1.0.0\" = ..`"))?;
                let published = Self::published(value).ok_or(bad(
                    "expected `{ tag = \"v1.0.0\", commit = \"..\" }`, with all of the commit",
                ))?;
                if versions.insert(number, published).is_some() {
                    return Err(bad("this version is given twice"));
                }
                continue;
            }
            let value = manifest::quoted(value).ok_or(bad("the value must be a \"string\""))?;
            let slot = match key {
                "name" => &mut name,
                "description" => &mut description,
                "git" => &mut git,
                _ => return Err(bad(&format!("unknown key `{key}`"))),
            };
            if slot.replace(value.to_string()).is_some() {
                return Err(bad(&format!("`{key}` is given twice")));
            }
        }
        let entry = Entry {
            name: name.ok_or("`name` is missing")?,
            description: description.ok_or("`description` is missing")?,
            git: git.ok_or("`git` is missing")?,
            versions,
        };
        if !manifest::valid_name(&entry.name) {
            return Err(format!("invalid name `{}`", entry.name));
        }
        manifest::importable(&entry.name)?;
        manifest::valid_url(&entry.git)?;
        if !valid_description(&entry.description) {
            return Err(format!(
                "the description must be a line of at most {MAX_DESCRIPTION} characters"
            ));
        }
        if entry.versions.is_empty() {
            return Err("it has no version".into());
        }
        Ok(entry)
    }

    fn published(value: &str) -> Option<Published> {
        let (mut tag, mut commit, mut withdrawn) = (None, None, None);
        for (key, value) in manifest::inline_table(value)? {
            let slot = match key.as_str() {
                "tag" => &mut tag,
                "commit" => &mut commit,
                "withdrawn" => &mut withdrawn,
                _ => return None,
            };
            if slot.replace(value).is_some() {
                return None;
            }
        }
        let (tag, commit) = (tag?, commit?);
        let good = manifest::valid_reference(&tag)
            && git::is_commit(&commit)
            && withdrawn.as_deref().is_none_or(valid_description);
        good.then_some(Published {
            tag,
            commit,
            withdrawn,
        })
    }

    pub fn render(&self) -> String {
        let mut out = format!(
            "name = \"{}\"\ndescription = \"{}\"\ngit = \"{}\"\n\n[versions]\n",
            self.name, self.description, self.git
        );
        for (version, p) in &self.versions {
            out.push_str(&format!(
                "\"{version}\" = {{ tag = \"{}\", commit = \"{}\"",
                p.tag, p.commit
            ));
            if let Some(why) = &p.withdrawn {
                out.push_str(&format!(", withdrawn = \"{why}\""));
            }
            out.push_str(" }\n");
        }
        out
    }

    /// The latest version that is not withdrawn.
    pub fn latest(&self) -> Option<Version> {
        let mut good = self.versions.iter().rev();
        good.find(|(_, p)| p.withdrawn.is_none()).map(|(v, _)| *v)
    }

    /// The latest version that `wanted` accepts.
    fn choose(&self, wanted: Option<&Constraint>) -> Result<(Version, &Published), String> {
        let mut all = self.versions.iter().rev();
        let accepted = |v: Version| wanted.is_none_or(|w| w.accepts(v));
        let found = all.find(|(v, p)| p.withdrawn.is_none() && accepted(**v));
        if let Some((v, p)) = found {
            return Ok((*v, p));
        }
        let all: Vec<String> = self
            .versions
            .iter()
            .map(|(v, p)| match &p.withdrawn {
                Some(why) => format!("{v} (withdrawn: {why})"),
                None => v.to_string(),
            })
            .collect();
        let wanted = wanted.map_or(String::new(), |w| format!(" {w}"));
        Err(format!(
            "there is no `{}`{wanted} to add; its versions are {}",
            self.name,
            all.join(", ")
        ))
    }
}

/// A folder that disappears after use.
struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Result<Temporary, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("stone-{}-{now}", std::process::id()));
        // not one that somebody else made before
        std::fs::create_dir(&dir).map_err(|e| format!("cannot create `{}`: {e}", dir.display()))?;
        Ok(Temporary(dir))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of the index as it is now.
pub struct Index {
    dir: PathBuf,
    _copy: Option<Temporary>,
}

/// The address of the index in use.
pub fn address() -> String {
    std::env::var(VARIABLE)
        .ok()
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| ADDRESS.to_string())
}

impl Index {
    pub fn download() -> Result<Index, String> {
        let address = address();
        let fail = |why: String| format!("cannot read the index of packages, {address}: {why}");
        manifest::valid_url(&address).map_err(fail)?;
        let copy = Temporary::new()?;
        git::copy(&copy.0, &address, "index").map_err(fail)?;
        Ok(Index {
            dir: copy.0.join("index"),
            _copy: Some(copy),
        })
    }

    /// The index in a folder, as its maintainers have it.
    pub fn open(dir: &Path) -> Index {
        Index {
            dir: dir.to_path_buf(),
            _copy: None,
        }
    }

    pub fn entry(&self, name: &str) -> Result<Option<Entry>, String> {
        if !manifest::valid_name(name) {
            return Err(format!("invalid package name `{name}`"));
        }
        let path = self.dir.join(FOLDER).join(format!("{name}.toml"));
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("`{name}` in the index: {e}")),
        };
        let entry = Entry::parse(&text).map_err(|e| format!("`{name}` in the index: {e}"))?;
        if entry.name != name {
            return Err(format!("`{name}` in the index is called `{}`", entry.name));
        }
        Ok(Some(entry))
    }

    /// The names of its packages, in order, and files that should not be there.
    fn names(&self) -> Result<(Vec<String>, Vec<String>), String> {
        let (mut names, mut others) = (Vec::new(), Vec::new());
        let all = match std::fs::read_dir(self.dir.join(FOLDER)) {
            Ok(all) => all,
            // an index without any package yet
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.dir.is_dir() => {
                return Ok((names, others))
            }
            Err(e) => return Err(format!("`{}`: {e}", self.dir.join(FOLDER).display())),
        };
        for f in all {
            let file = f.map_err(|e| e.to_string())?.file_name();
            let file = file.to_string_lossy();
            match file.strip_suffix(".toml") {
                Some(name) if manifest::valid_name(name) => names.push(name.to_string()),
                _ if file == "README.md" => {}
                _ => others.push(file.into_owned()),
            }
        }
        names.sort();
        others.sort();
        Ok((names, others))
    }

    /// The packages whose name or description contains every one of `words`.
    /// One that cannot be read is left out: it must not hide the others.
    pub fn search(&self, words: &[String]) -> Result<Vec<Entry>, String> {
        let words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
        let (names, _) = self.names()?;
        let all = names.iter().filter_map(|n| self.entry(n).ok().flatten());
        Ok(all
            .filter(|e| {
                let text = format!("{} {}", e.name, e.description).to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect())
    }

    /// What to write in `brique.toml` for the package `name`, and the commit that
    /// it must be.
    pub(crate) fn dependency(
        &self,
        name: &str,
        wanted: Option<Constraint>,
    ) -> Result<(Dependency, String), String> {
        let Some(entry) = self.entry(name)? else {
            let (names, _) = self.names()?;
            let near = names
                .iter()
                .filter(|n| distance(n, name) <= 2 || n.contains(name) || name.contains(&***n));
            let near: Vec<String> = near.take(3).map(|n| format!("`{n}`")).collect();
            let hint = if near.is_empty() {
                "give its address with `--git` or `--path`".to_string()
            } else {
                format!("did you mean {}?", near.join(" or "))
            };
            return Err(format!("there is no package `{name}` in the index; {hint}"));
        };
        let (_, published) = entry.choose(wanted.as_ref())?;
        let dependency = Dependency {
            origin: Origin::Git {
                url: entry.git.clone(),
                wanted: Wanted::Tag(published.tag.clone()),
            },
            version: wanted,
        };
        Ok((dependency, published.commit.clone()))
    }

    /// Check every package: the files, and that each version is where the index
    /// says and is what it says. `public` is for an index that others use.
    /// Returns how many versions there are, and what is wrong.
    pub fn check(&self, public: bool) -> Result<(usize, Vec<String>), String> {
        let (names, others) = self.names()?;
        let mut problems: Vec<String> = others
            .iter()
            .map(|f| format!("{FOLDER}/{f}: not the name of a package and `.toml`"))
            .collect();
        let mut imports: BTreeMap<String, &str> = BTreeMap::new();
        let mut count = 0;
        for name in &names {
            let mut problem = |why: String| problems.push(format!("{name}: {why}"));
            if let Some(other) = imports.insert(import_name(name), name) {
                problem(format!("it is imported by the same name as `{other}`"));
            }
            let entry = match self.entry(name) {
                Ok(Some(e)) => e,
                Ok(None) => continue,
                Err(e) => {
                    problem(e);
                    continue;
                }
            };
            if public && !entry.git.starts_with("https://") {
                problem("its address must start with `https://`".into());
                continue;
            }
            for (version, published) in &entry.versions {
                count += 1;
                // what was withdrawn may have disappeared
                if published.withdrawn.is_none() {
                    if let Err(e) = check_version(&entry, *version, published) {
                        problem(format!("{version}: {e}"));
                    }
                }
            }
        }
        Ok((count, problems))
    }
}

fn check_version(entry: &Entry, version: Version, published: &Published) -> Result<(), String> {
    let work = Temporary::new()?;
    let wanted = Wanted::Tag(published.tag.clone());
    let (commit, dir) = git::fetch(&work.0, &entry.name, &entry.git, &wanted)?;
    if commit != published.commit {
        return Err(moved(&published.tag, &published.commit, &commit));
    }
    git::checksum(&dir)?;
    let m = manifest::parse(&crate::read_manifest(&dir)?)?;
    if m.name != entry.name || m.version != version {
        return Err(format!("the package there is `{}` {}", m.name, m.version));
    }
    usable(&dir, &m)
}

pub(crate) fn moved(tag: &str, published: &str, now: &str) -> String {
    format!(
        "the tag `{tag}` is not the commit that was published: it was {}, and it is {}",
        &published[..12],
        &now[..now.len().min(12)]
    )
}

/// Can other programs depend on this package?
fn usable(dir: &Path, m: &Manifest) -> Result<(), String> {
    let lib = m.entry.with_file_name(manifest::LIB_FILE);
    if !dir.join(&lib).is_file() {
        return Err(format!(
            "it is not a library: there is no `{}`",
            lib.display()
        ));
    }
    for (name, d) in &m.dependencies {
        if matches!(d.origin, Origin::Path(_)) {
            return Err(format!(
                "its dependency `{name}` is a folder of your computer; it must come from git"
            ));
        }
    }
    Ok(())
}

/// What to put in the index to publish a package.
#[derive(Debug)]
pub struct Publication {
    pub entry: Entry,
    pub version: Version,
    /// The index does not have this package yet.
    pub new: bool,
}

impl Publication {
    /// Its file in the index.
    pub fn file(&self) -> String {
        format!("{FOLDER}/{}.toml", self.entry.name)
    }

    /// Where to propose it, if the index is on GitHub.
    pub fn page(&self) -> Option<String> {
        let index = address();
        let index = index.trim_end_matches('/').trim_end_matches(".git");
        index.starts_with("https://github.com/").then(|| {
            if self.new {
                let text = self.entry.render();
                let file = percent(&self.file());
                format!("{index}/new/main?filename={file}&value={}", percent(&text))
            } else {
                format!("{index}/edit/main/{}", self.file())
            }
        })
    }
}

fn percent(text: &str) -> String {
    let one = |b: u8| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'/' => {
            char::from(b).to_string()
        }
        b => format!("%{b:02X}"),
    };
    text.bytes().map(one).collect()
}

/// `git@github.com:me/it.git`, as git is often set up, is for its owner only.
fn public_address(origin: &str) -> String {
    let rest = origin
        .strip_prefix("git@")
        .and_then(|r| r.split_once(':'))
        .or_else(|| origin.strip_prefix("ssh://git@")?.split_once('/'));
    match rest {
        Some((host, path)) => format!("https://{host}/{path}"),
        None => origin.to_string(),
    }
}

/// The first line of the `//!` comment of a source.
fn first_line(source: &str) -> Option<String> {
    let mut lines = source.lines().map(str::trim);
    let line = lines.find_map(|l| Some(l.strip_prefix("//!")?.trim()).filter(|l| !l.is_empty()))?;
    Some(line.trim_end_matches('.').replace('"', "'"))
}

/// See that the package in `dir` can be published as it is, and say what the
/// index must contain. Nothing is written anywhere.
pub fn publish(dir: &Path) -> Result<Publication, String> {
    let m = manifest::parse(&crate::read_manifest(dir)?)?;
    usable(dir, &m)?;
    let lib = m.entry.with_file_name(manifest::LIB_FILE);
    let source = std::fs::read_to_string(dir.join(&lib)).map_err(|e| e.to_string())?;
    let description = first_line(&source).filter(|d| valid_description(d));
    let description = description.ok_or(format!(
        "say what the package is for at the top of `{}`, in a line such as `//! Colors for the terminal.`",
        lib.display()
    ))?;
    let (name, version) = (&m.name, m.version);
    let tag = format!("v{version}");
    let head = git::ready(dir)?;
    match git::commit_of_tag(dir, &tag) {
        Some(c) if c == head => {}
        Some(_) => {
            return Err(format!(
                "the tag `{tag}` is on an older commit: for something new, change `version` in {}",
                manifest::FILE_NAME
            ))
        }
        None => {
            return Err(format!(
                "the version needs its tag: run `git tag {tag}`, then `git push origin {tag}`"
            ))
        }
    }
    let address = public_address(&git::origin(dir)?);
    manifest::valid_url(&address)?;
    let published = git::remote_tag(&address, &tag).map_err(|e| {
        format!("{address} cannot be read: does this repository exist, and is it public? ({e})")
    })?;
    if published.as_deref() != Some(&head) {
        return Err(format!(
            "{address} does not have this version: run `git push origin {tag}`"
        ));
    }
    let known = Index::download()?.entry(name)?;
    let new = known.is_none();
    let mut entry = known.unwrap_or(Entry {
        name: name.clone(),
        description: String::new(),
        git: address.clone(),
        versions: BTreeMap::new(),
    });
    let same = |a: &str| {
        a.trim_end_matches('/')
            .trim_end_matches(".git")
            .to_lowercase()
    };
    if same(&entry.git) != same(&address) {
        return Err(format!(
            "the name `{name}` is already used in the index, by {}",
            entry.git
        ));
    }
    if entry.versions.contains_key(&version) {
        return Err(format!("`{name}` {version} is already in the index"));
    }
    entry.description = description;
    let published = Published {
        tag,
        commit: head,
        withdrawn: None,
    };
    entry.versions.insert(version, published);
    Ok(Publication {
        entry,
        version,
        new,
    })
}

/// How many letters to change to go from one name to the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let changed = corner + usize::from(x != *y);
            corner = row[j + 1];
            row[j + 1] = changed.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "0123456789012345678901234567890123456789";

    fn sample() -> String {
        format!(
            "name = \"colors\"\ndescription = \"Colors, été\"\ngit = \"https://x.org/colors\"\n\n[versions]\n\"1.9.0\" = {{ tag = \"v1.9.0\", commit = \"{COMMIT}\" }}\n\"1.10.0\" = {{ tag = \"v1.10.0\", commit = \"{COMMIT}\" }}\n\"2.0.0\" = {{ tag = \"v2.0.0\", commit = \"{COMMIT}\", withdrawn = \"broken\" }}\n"
        )
    }

    #[test]
    fn what_is_written_is_read_back() {
        let e = Entry::parse(&sample()).unwrap();
        assert_eq!(e.render(), sample());
        assert_eq!(Entry::parse(&sample().replace('\n', "\r\n")).unwrap(), e);
    }

    #[test]
    fn the_latest_version_is_chosen() {
        let e = Entry::parse(&sample()).unwrap();
        let choose = |c: &str| {
            let (v, _) = e.choose(Constraint::parse(c).as_ref())?;
            Ok::<_, String>(v.to_string())
        };
        assert_eq!(e.latest().unwrap().to_string(), "1.10.0");
        assert_eq!(e.choose(None).unwrap().0.to_string(), "1.10.0");
        assert_eq!(choose("~1.9").unwrap(), "1.9.0");
        let why = choose("2").unwrap_err();
        assert!(why.contains("withdrawn: broken"), "{why}");
    }

    #[test]
    fn wrong_entries_are_refused() {
        for (from, to) in [
            ("name = \"colors\"\n", ""),
            ("name = \"colors\"", "name = \"../colors\""),
            ("name = \"colors\"", "name = \"math\""),
            ("name = \"colors\"", "name = colors"),
            ("description", "descr"),
            ("Colors, été", ""),
            ("https://x.org/colors", "http://x.org/colors"),
            ("https://x.org/colors", "ext::sh -c id"),
            ("\"1.9.0\"", "\"1.9\""),
            ("\"1.9.0\"", "\"1.10.0\""),
            ("v1.9.0", "--upload-pack=id"),
            ("0123456789", "012345678"),
            ("withdrawn", "deleted"),
            ("[versions]", "[versions]\n[versions]"),
        ] {
            let text = sample().replacen(from, to, 1);
            assert_ne!(text, sample());
            assert!(Entry::parse(&text).is_err(), "{from} -> {to}");
        }
        assert!(Entry::parse(sample().split("\"1.9").next().unwrap()).is_err());
    }

    #[test]
    fn addresses_names_and_comments() {
        for (from, to) in [
            ("git@github.com:me/it.git", "https://github.com/me/it.git"),
            ("ssh://git@github.com/me/it", "https://github.com/me/it"),
            ("https://github.com/me/it", "https://github.com/me/it"),
        ] {
            assert_eq!(public_address(from), to);
        }
        assert_eq!(distance("couleurs", "couleur"), 1);
        assert_eq!(distance("couleurs", "couluers"), 2);
        assert_eq!(distance("", "abc"), 3);
        let text = "// x\n//!\n//! Say \"hi\".\n//! More.\n";
        assert_eq!(first_line(text).unwrap(), "Say 'hi'");
        assert_eq!(first_line("pub fn f() {}"), None);
        assert_eq!(percent("a b/é\n"), "a%20b/%C3%A9%0A");
    }
}
