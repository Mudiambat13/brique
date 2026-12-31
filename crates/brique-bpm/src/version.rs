//! Versions (`MAJOR.MINOR.PATCH`) and the constraints put on them.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// One to three dot-separated numbers; missing ones are `None`.
fn numbers(s: &str) -> Option<(u64, Option<u64>, Option<u64>)> {
    let mut parts = Vec::new();
    for p in s.split('.') {
        let digits = !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit());
        // like semver, no leading zeros: a version has one spelling
        if !digits || (p.len() > 1 && p.starts_with('0')) {
            return None;
        }
        parts.push(p.parse().ok()?);
    }
    match parts[..] {
        [a] => Some((a, None, None)),
        [a, b] => Some((a, Some(b), None)),
        [a, b, c] => Some((a, Some(b), Some(c))),
        _ => None,
    }
}

impl Version {
    fn new(major: u64, minor: u64, patch: u64) -> Self {
        Version {
            major,
            minor,
            patch,
        }
    }

    pub fn parse(s: &str) -> Option<Version> {
        match numbers(s)? {
            (a, Some(b), Some(c)) => Some(Version::new(a, b, c)),
            _ => None,
        }
    }
}

/// A set of versions: every bound must hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constraint {
    text: String,
    /// `low <= v`, and `v < high` when there is a `high`.
    ranges: Vec<(Version, Option<Version>)>,
}

impl fmt::Display for Constraint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl Constraint {
    /// Comma-separated bounds: `1.2` and `^1.2` (compatible), `~1.2`, `=1.2.3`,
    /// `>1`, `>=1.2`, `<2`, `<=1.4`, `*`.
    pub fn parse(text: &str) -> Option<Constraint> {
        let ranges = text
            .split(',')
            .map(|part| Self::bound(part.trim()))
            .collect::<Option<Vec<_>>>()?;
        Some(Constraint {
            text: text.trim().to_string(),
            ranges,
        })
    }

    fn bound(s: &str) -> Option<(Version, Option<Version>)> {
        let zero = Version::new(0, 0, 0);
        if s == "*" {
            return Some((zero, None));
        }
        let split = s.find(|c: char| c.is_ascii_digit())?;
        let (op, number) = s.split_at(split);
        let (a, b, c) = numbers(number)?;
        let low = Version::new(a, b.unwrap_or(0), c.unwrap_or(0));
        // the first version after everything the written number stands for
        let after = match (b, c) {
            (None, _) => Version::new(a + 1, 0, 0),
            (Some(b), None) => Version::new(a, b + 1, 0),
            (Some(b), Some(c)) => Version::new(a, b, c + 1),
        };
        Some(match op.trim_end() {
            // the first non-zero number may not change
            "" | "^" => {
                let high = match (a, b, c) {
                    (0, Some(0), Some(_)) => after,
                    (0, Some(b), _) => Version::new(0, b + 1, 0),
                    _ => Version::new(a + 1, 0, 0),
                };
                (low, Some(high))
            }
            "~" => {
                let high = b.map_or(Version::new(a + 1, 0, 0), |b| Version::new(a, b + 1, 0));
                (low, Some(high))
            }
            "=" => (low, Some(after)),
            ">=" => (low, None),
            ">" => (after, None),
            "<" => (zero, Some(low)),
            "<=" => (zero, Some(after)),
            _ => return None,
        })
    }

    pub fn accepts(&self, v: Version) -> bool {
        self.ranges
            .iter()
            .all(|(low, high)| *low <= v && high.is_none_or(|h| v < h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(Version::parse("1.20.3").unwrap().to_string(), "1.20.3");
        assert!(Version::parse("1.10.0") > Version::parse("1.9.9"));
        for bad in [
            "", "1", "1.2", "1.2.3.4", "1.2.x", "01.2.3", "1..3", "-1.2.3", "1.2.3 ",
        ] {
            assert!(Version::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn constraints() {
        let cases: &[(&str, &[&str], &[&str])] = &[
            ("1.2.3", &["1.2.3", "1.9.0"], &["1.2.2", "2.0.0", "0.9.0"]),
            ("^1.2", &["1.2.0", "1.9.9"], &["1.1.9", "2.0.0"]),
            ("^1", &["1.0.0", "1.9.9"], &["0.9.9", "2.0.0"]),
            ("0.2.3", &["0.2.3", "0.2.9"], &["0.2.2", "0.3.0"]),
            ("^0.0.3", &["0.0.3"], &["0.0.2", "0.0.4"]),
            ("^0.0", &["0.0.0", "0.0.9"], &["0.1.0"]),
            ("^0", &["0.0.0", "0.9.0"], &["1.0.0"]),
            ("~1.2.3", &["1.2.3", "1.2.9"], &["1.2.2", "1.3.0"]),
            ("~1", &["1.0.0", "1.9.0"], &["2.0.0"]),
            ("=1.2.3", &["1.2.3"], &["1.2.4", "1.2.2"]),
            ("= 1.2", &["1.2.0", "1.2.7"], &["1.3.0"]),
            (">=1.2, <2", &["1.2.0", "1.99.0"], &["1.1.0", "2.0.0"]),
            (">1.2", &["1.3.0"], &["1.2.9"]),
            ("<=1.2", &["0.0.1", "1.2.9"], &["1.3.0"]),
            ("*", &["0.0.0", "9.9.9"], &[]),
        ];
        for (c, yes, no) in cases {
            let c = Constraint::parse(c).unwrap();
            for v in *yes {
                assert!(c.accepts(Version::parse(v).unwrap()), "{c} accepts {v}");
            }
            for v in *no {
                assert!(!c.accepts(Version::parse(v).unwrap()), "{c} refuses {v}");
            }
        }
        for bad in ["", "x", "^", "1.2.3.4", "!1", "1,,2", "^1.x", "==1", "1 2"] {
            assert!(Constraint::parse(bad).is_none(), "{bad}");
        }
    }
}
