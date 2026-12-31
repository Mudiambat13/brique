//! `brique.lock`: the exact packages a project was resolved to.
//!
//! It is sorted and holds no date and no absolute path, so the same manifests
//! always give the same bytes.

use crate::version::Version;
use std::path::Path;

pub const FILE_NAME: &str = "brique.lock";
const HEADER: &str = "# Written by `brique install`. Commit it; do not edit it.\nversion = 1\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    pub name: String,
    pub version: Version,
    /// `path+DIR`, or `git+URL[?tag=..]#COMMIT`.
    pub source: String,
    /// Of the files, for packages that are downloaded. A local directory is
    /// meant to be edited, so it has none.
    pub checksum: Option<String>,
}

pub fn render(packages: &[Locked]) -> String {
    let mut out = HEADER.to_string();
    for p in packages {
        out.push_str(&format!(
            "\n[[package]]\nname = \"{}\"\nversion = \"{}\"\nsource = \"{}\"\n",
            p.name, p.version, p.source
        ));
        if let Some(c) = &p.checksum {
            out.push_str(&format!("checksum = \"{c}\"\n"));
        }
    }
    out
}

pub fn parse(text: &str) -> Result<Vec<Locked>, String> {
    let mut packages: Vec<Locked> = Vec::new();
    let mut lines = text.lines().enumerate().peekable();
    let mut format = None;
    while let Some((i, line)) = lines.next() {
        let bad = |i: usize| {
            format!(
                "{FILE_NAME}:{}: not a line `brique install` writes; delete the file and run it again",
                i + 1
            )
        };
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(v) = line.strip_prefix("version = ") {
            if v != "1" {
                return Err(format!(
                    "{FILE_NAME}: format {v} needs a newer version of brique"
                ));
            }
            format = Some(());
            continue;
        }
        if line != "[[package]]" || format.is_none() {
            return Err(bad(i));
        }
        let mut field = |key: &str| -> Option<String> {
            let (_, l) = lines.peek()?;
            let v = l
                .strip_prefix(key)?
                .strip_prefix(" = \"")?
                .strip_suffix('"')?;
            let v = (!v.contains(['"', '\\'])).then(|| v.to_string())?;
            lines.next();
            Some(v)
        };
        let (name, version, source) = (field("name"), field("version"), field("source"));
        let checksum = field("checksum");
        let entry = name
            .filter(|n| crate::manifest::valid_name(n))
            .zip(version.and_then(|v| Version::parse(&v)))
            .zip(source);
        let Some(((name, version), source)) = entry else {
            return Err(bad(i));
        };
        if packages.last().is_some_and(|p| p.name >= name) {
            return Err(bad(i));
        }
        packages.push(Locked {
            name,
            version,
            source,
            checksum,
        });
    }
    Ok(packages)
}

/// The lockfile in `dir`, `None` when there is none.
pub fn read(dir: &Path) -> Result<Option<Vec<Locked>>, String> {
    match std::fs::read_to_string(dir.join(FILE_NAME)) {
        Ok(text) => parse(&text).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read `{FILE_NAME}`: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Locked> {
        vec![
            Locked {
                name: "a".into(),
                version: Version::parse("1.0.0").unwrap(),
                source: "path+../a".into(),
                checksum: None,
            },
            Locked {
                name: "b".into(),
                version: Version::parse("0.2.0").unwrap(),
                source: "git+https://x.org/b?tag=v0.2.0#abc".into(),
                checksum: Some("sha256:00".into()),
            },
        ]
    }

    #[test]
    fn what_is_written_is_read_back() {
        let text = render(&sample());
        assert_eq!(parse(&text).unwrap(), sample());
        assert_eq!(parse(&text.replace('\n', "\r\n")).unwrap(), sample());
        assert_eq!(parse(&render(&[])).unwrap(), []);
    }

    #[test]
    fn damage_is_reported() {
        let text = render(&sample());
        for (from, to) in [
            ("name = \"b\"", "name = \"../b\""),
            ("name = \"b\"", "name = \"a\""),
            ("0.2.0\"\n", "0.2\"\n"),
            ("source = \"path", "sauce = \"path"),
            ("version = 1\n", ""),
            ("version = 1\n", "version = 2\n"),
            ("[[package]]", "[package]"),
        ] {
            let broken = text.replacen(from, to, 1);
            assert_ne!(broken, text);
            assert!(parse(&broken).unwrap_err().contains(FILE_NAME), "{to}");
        }
    }
}
