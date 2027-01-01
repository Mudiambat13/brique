//! Files inside a form, `multipart/form-data` (RFC 7578).

use std::io::Write;
use std::path::Path;

/// More fields than any form of a person.
const MAX_PARTS: usize = 1000;

/// A field of a form.
pub(crate) struct Part<'a> {
    pub name: String,
    /// The name that the visitor's computer gives to the file, if it is one.
    pub file: Option<String>,
    pub bytes: &'a [u8],
}

/// What separates the parts, if `kind` is the `Content-Type` of such a form.
pub(crate) fn boundary(kind: &str) -> Option<String> {
    let (start, rest) = kind.split_once(';')?;
    if !start.trim().eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    let text = parameter(rest, "boundary")?;
    let right = (1..=70).contains(&text.len()) && text.bytes().all(|b| (32..127).contains(&b));
    right.then_some(text)
}

/// The value of `name` in `; a=b; name="value"`.
fn parameter(text: &str, name: &str) -> Option<String> {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([';', ' ', '\t']);
        let (key, after) = rest.split_once('=')?;
        let (value, after) = match after.strip_prefix('"') {
            Some(quoted) => {
                let mut value = String::new();
                let mut letters = quoted.char_indices();
                let end = loop {
                    match letters.next()? {
                        (i, '"') => break i,
                        // a browser writes `%22`, but others `\"`
                        (_, '\\')
                            if matches!(letters.as_str().chars().next(), Some('"' | '\\')) =>
                        {
                            value.push(letters.next()?.1);
                        }
                        (_, c) => value.push(c),
                    }
                };
                (value, &quoted[end + 1..])
            }
            None => {
                let end = after.find(';').unwrap_or(after.len());
                (after[..end].trim().to_string(), &after[end..])
            }
        };
        if key.trim().eq_ignore_ascii_case(name) {
            return Some(value);
        }
        rest = after;
    }
}

/// Where `what` is in `bytes`. It starts with `\r`, which is rare enough.
fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    let mut from = 0;
    loop {
        let at = from + bytes[from..].iter().position(|b| *b == what[0])?;
        if bytes[at..].starts_with(what) {
            return Some(at);
        }
        from = at + 1;
    }
}

/// The parts of a form.
pub(crate) fn parts<'a>(body: &'a [u8], boundary: &str) -> Result<Vec<Part<'a>>, String> {
    let malformed = || "malformed form".to_string();
    let mark = format!("\r\n--{boundary}");
    let mark = mark.as_bytes();
    // the first one may be at the very start, without a line before
    let mut rest = match body.strip_prefix(&mark[2..]) {
        Some(rest) => rest,
        None => &body[find(body, mark).ok_or_else(malformed)? + mark.len()..],
    };
    let mut all = Vec::new();
    loop {
        if rest.starts_with(b"--") {
            return Ok(all);
        }
        if all.len() >= MAX_PARTS {
            return Err(format!("more than {MAX_PARTS} fields in a form"));
        }
        // the end of the line may have spaces before
        let blank = rest.iter().take_while(|b| b" \t".contains(b)).count();
        rest = rest[blank..].strip_prefix(b"\r\n").ok_or_else(malformed)?;
        let mut name = None;
        let mut file = None;
        loop {
            let end = find(rest, b"\r\n").ok_or_else(malformed)?;
            let line = String::from_utf8_lossy(&rest[..end]).into_owned();
            rest = &rest[end + 2..];
            if line.is_empty() {
                break;
            }
            let (header, text) = line.split_once(':').ok_or_else(malformed)?;
            if header.eq_ignore_ascii_case("content-disposition") {
                let (_, text) = text.split_once(';').ok_or_else(malformed)?;
                name = parameter(text, "name");
                file = parameter(text, "filename");
            }
        }
        // the `\r\n` of an empty part is the one that ended its headers
        let (bytes, after) = match rest.strip_prefix(&mark[2..]) {
            Some(after) => (&rest[..0], after),
            None => {
                let end = find(rest, mark).ok_or_else(malformed)?;
                (&rest[..end], &rest[end + mark.len()..])
            }
        };
        rest = after;
        all.push(Part {
            name: name.ok_or_else(malformed)?,
            file,
            bytes,
        });
    }
}

/// Only the name of a file: some send the folders too.
pub(crate) fn short_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    name.chars().filter(|c| !c.is_control()).collect()
}

/// Writes `bytes` in a new file of `folder`, whose name nobody can guess, and
/// gives its path.
pub(crate) fn keep(folder: &str, bytes: &[u8]) -> Result<String, String> {
    let wrong = |e: std::io::Error| format!("cannot keep a file in `{folder}`: {e}");
    let name = crate::secret::token().map_err(|e| format!("cannot keep a file: {e}"))?;
    let path = Path::new(folder).join(&name[..32]);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(wrong)?;
    let written = file.write_all(bytes);
    drop(file);
    if let Err(e) = written {
        let _ = std::fs::remove_file(&path);
        return Err(wrong(e));
    }
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries() {
        for (kind, want) in [
            ("multipart/form-data; boundary=ab", Some("ab")),
            (
                "Multipart/Form-Data;charset=x; Boundary=\"a b\"",
                Some("a b"),
            ),
            ("multipart/form-data", None),
            ("multipart/form-data; boundary=", None),
            ("multipart/form-data; boundary=\"a", None),
            ("multipart/mixed; boundary=a", None),
            ("text/plain; boundary=a", None),
        ] {
            assert_eq!(boundary(kind).as_deref(), want, "{kind}");
        }
        assert_eq!(
            boundary(&format!("multipart/form-data; boundary={}", "a".repeat(71))),
            None
        );
    }

    #[test]
    fn forms() {
        let body = b"before\r\n--X\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n\xc3\xa9\r\n--Xno\r\n\
            --X  \r\nContent-Type: image/png\r\ncontent-disposition: form-data; filename=\"C:\\\\d\\\\\\\"b;.png\"; name=f\r\n\r\n\0\r\n\xff\r\n--X\r\n\
            Content-Disposition: form-data; name=\"\"\r\n\r\n\r\n--X--\r\nafter";
        let all = parts(body, "X");
        // `--Xno` starts like a boundary: a right sender never chooses such a one
        assert!(all.is_err());
        let body = b"--X\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n\xc3\xa9\r\n-X\r\n--X\r\n\
            Content-Disposition: form-data; filename=\"C:\\\\d\\\\\\\"b;.png\"; name=f\r\n\r\n\0\r\n\xff\r\n--X\r\n\
            Content-Disposition: form-data; name=\"e\"\r\n\r\n\r\n--X\r\n\
            Content-Disposition: form-data; name=\"z\"\r\n\r\n--X--";
        let all = parts(body, "X").unwrap();
        let seen: Vec<_> = all
            .iter()
            .map(|p| (&*p.name, p.file.as_deref(), p.bytes))
            .collect();
        assert_eq!(
            seen,
            [
                ("a", None, "é\r\n-X".as_bytes()),
                ("f", Some("C:\\d\\\"b;.png"), b"\0\r\n\xff"),
                ("e", None, b""),
                ("z", None, b""),
            ]
        );
        assert_eq!(short_name("C:\\d\\b\n;.png"), "b;.png");
        assert_eq!(short_name("../../a"), "a");
    }

    #[test]
    fn what_is_cut_is_refused() {
        let body = b"--X\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nb\r\n--X--";
        assert_eq!(parts(body, "X").unwrap().len(), 1);
        for n in 0..body.len() {
            assert!(parts(&body[..n], "X").is_err(), "{n}");
        }
        assert!(parts(b"--X\r\nno colon\r\n\r\nb\r\n--X--", "X").is_err());
        assert!(parts(b"--X\r\nA: b\r\n\r\nb\r\n--X--", "X").is_err());
        let many =
            "--X\r\nContent-Disposition: form-data; name=a\r\n\r\nb\r\n".repeat(1001) + "--X--";
        assert!(parts(many.as_bytes(), "X").is_err());
    }
}
