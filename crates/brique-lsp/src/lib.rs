//! A Language Server Protocol server for BRIQUE, over stdio.
//!
//! Implemented: full-text document sync, diagnostics (those of `brique check`),
//! hover, go to definition, completion, document symbols and formatting. Not
//! implemented: references, renaming, signature help. Unknown requests get a
//! "method not found" error, unknown notifications are ignored.
//!
//! Imported modules are read from disk next to the open file, while the open
//! file itself comes from the editor buffer. Only diagnostics located in the
//! open file are reported for it.

mod builtins;
mod document;
mod index;
mod json;

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use brique_diagnostics::Severity;
use document::Document;
use json::{parse, to_string};

pub use json::Json;

/// Largest message body accepted (protects against hostile `Content-Length`).
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub struct Server {
    docs: HashMap<String, Document>,
    shutdown_requested: bool,
    /// Set by `exit`: the process exit code.
    pub exit_code: Option<i32>,
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hi = (b[i + 1] as char).to_digit(16);
            let lo = (b[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// File path of a `file://` URI (anything else is treated as a scratch file).
pub fn uri_to_path(uri: &str) -> PathBuf {
    let Some(rest) = uri.strip_prefix("file://") else {
        return PathBuf::from("untitled.bq");
    };
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let mut p = percent_decode(rest);
    // `/C:/dir/file` on Windows
    let bytes = p.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[2] == b':' && bytes[1].is_ascii_alphabetic() {
        p.remove(0);
    }
    PathBuf::from(p)
}

/// (line, UTF-16 column), both 0-based, of byte `offset` in `text`.
pub fn position(text: &str, offset: usize) -> (usize, usize) {
    let mut end = offset.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let before = &text[..end];
    let line = before.matches('\n').count();
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let col: usize = before[line_start..].chars().map(char::len_utf16).sum();
    (line, col)
}

fn lsp_range(text: &str, start: usize, end: usize) -> Json {
    let (sl, sc) = position(text, start);
    let (el, ec) = position(text, end.max(start));
    Json::obj([
        (
            "start",
            Json::obj([("line", Json::int(sl)), ("character", Json::int(sc))]),
        ),
        (
            "end",
            Json::obj([("line", Json::int(el)), ("character", Json::int(ec))]),
        ),
    ])
}

fn lsp_diagnostic(text: &str, d: &brique_diagnostics::Diagnostic) -> Json {
    let severity = match d.severity {
        Severity::Error => 1,
        Severity::Warning => 2,
    };
    let mut message = d.message.clone();
    for n in &d.notes {
        message.push_str("\nnote: ");
        message.push_str(n);
    }
    Json::obj([
        ("range", lsp_range(text, d.span.start, d.span.end)),
        ("severity", Json::int(severity)),
        ("source", Json::text("brique")),
        ("message", Json::Str(message)),
    ])
}

/// LSP diagnostics of the buffer `text` of the file at `uri`.
pub fn diagnostics_for(uri: &str, text: &str) -> Vec<Json> {
    Document::new(uri, text).diagnostics()
}

fn publish(uri: &str, diagnostics: Vec<Json>) -> Json {
    Json::obj([
        ("jsonrpc", Json::text("2.0")),
        ("method", Json::text("textDocument/publishDiagnostics")),
        (
            "params",
            Json::obj([
                ("uri", Json::text(uri)),
                ("diagnostics", Json::Arr(diagnostics)),
            ]),
        ),
    ])
}

fn response(id: &Json, result: Json) -> Json {
    Json::obj([
        ("jsonrpc", Json::text("2.0")),
        ("id", id.clone()),
        ("result", result),
    ])
}

fn error(id: &Json, code: i64, message: &str) -> Json {
    Json::obj([
        ("jsonrpc", Json::text("2.0")),
        ("id", id.clone()),
        (
            "error",
            Json::obj([
                ("code", Json::Num(code as f64)),
                ("message", Json::text(message)),
            ]),
        ),
    ])
}

impl Server {
    pub fn new() -> Self {
        Self::default()
    }

    fn update(&mut self, uri: &str, text: &str) -> Json {
        let document = Document::new(uri, text);
        let message = publish(uri, document.diagnostics());
        self.docs.insert(uri.to_string(), document);
        message
    }

    /// The answer to a question about an open file; `None` when `method` is not
    /// one.
    fn ask(&self, method: &str, uri: Option<&str>, params: Option<&Json>) -> Option<Json> {
        let document = uri.and_then(|u| self.docs.get(u));
        let position = params.and_then(|p| p.get("position"));
        let place = document.zip(position);
        let answer = match method {
            "textDocument/hover" => place.and_then(|(d, p)| d.hover(p)),
            "textDocument/definition" => place.and_then(|(d, p)| d.definition(p)),
            "textDocument/completion" => {
                let context = params.and_then(|p| p.get("context"));
                let trigger = context
                    .and_then(|c| c.get("triggerCharacter"))
                    .and_then(Json::str);
                place
                    .and_then(|(d, p)| d.completion(p, trigger))
                    .map(Json::Arr)
            }
            "textDocument/documentSymbol" => document.map(|d| Json::Arr(d.symbols())),
            "textDocument/formatting" => document.and_then(Document::formatting).map(Json::Arr),
            _ => return None,
        };
        Some(answer.unwrap_or(Json::Null))
    }

    /// Handle one decoded message; returns the messages to send back.
    pub fn handle(&mut self, msg: &Json) -> Vec<Json> {
        let method = msg.get("method").and_then(Json::str).unwrap_or("");
        let id = msg.get("id");
        let params = msg.get("params");
        let uri = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|t| t.get("uri"))
            .and_then(Json::str)
            .map(str::to_string);
        match (method, id) {
            ("initialize", Some(id)) => vec![response(
                id,
                Json::obj([
                    (
                        "capabilities",
                        Json::obj([
                            (
                                "textDocumentSync",
                                Json::obj([
                                    ("openClose", Json::Bool(true)),
                                    ("change", Json::int(1)),
                                ]),
                            ),
                            ("hoverProvider", Json::Bool(true)),
                            ("definitionProvider", Json::Bool(true)),
                            ("documentSymbolProvider", Json::Bool(true)),
                            ("documentFormattingProvider", Json::Bool(true)),
                            (
                                "completionProvider",
                                Json::obj([(
                                    "triggerCharacters",
                                    Json::Arr(vec![Json::text("."), Json::text(":")]),
                                )]),
                            ),
                        ]),
                    ),
                    (
                        "serverInfo",
                        Json::obj([
                            ("name", Json::text("brique-lsp")),
                            ("version", Json::text(env!("CARGO_PKG_VERSION"))),
                        ]),
                    ),
                ]),
            )],
            ("shutdown", Some(id)) => {
                self.shutdown_requested = true;
                vec![response(id, Json::Null)]
            }
            ("exit", _) => {
                self.exit_code = Some(if self.shutdown_requested { 0 } else { 1 });
                vec![]
            }
            ("textDocument/didOpen", _) => {
                let text = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|t| t.get("text"))
                    .and_then(Json::str);
                match (uri, text) {
                    (Some(u), Some(t)) => {
                        vec![self.update(&u, t)]
                    }
                    _ => vec![],
                }
            }
            ("textDocument/didChange", _) => {
                // Full sync: the last change carries the whole text.
                let text = params
                    .and_then(|p| p.get("contentChanges"))
                    .and_then(Json::arr)
                    .and_then(|c| c.last())
                    .and_then(|c| c.get("text"))
                    .and_then(Json::str);
                match (uri, text) {
                    (Some(u), Some(t)) => {
                        vec![self.update(&u, t)]
                    }
                    _ => vec![],
                }
            }
            ("textDocument/didClose", _) => match uri {
                Some(u) => {
                    self.docs.remove(&u);
                    vec![publish(&u, vec![])]
                }
                None => vec![],
            },
            (_, Some(id)) => match self.ask(method, uri.as_deref(), params) {
                Some(answer) => vec![response(id, answer)],
                None => vec![error(id, -32601, &format!("method not found: {method}"))],
            },
            _ => vec![],
        }
    }
}

fn read_message<R: BufRead>(r: &mut R) -> std::io::Result<Option<Result<Json, String>>> {
    let mut length: Option<usize> = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line
            .strip_prefix("Content-Length:")
            .or_else(|| line.strip_prefix("content-length:"))
        {
            length = v.trim().parse().ok();
        }
    }
    let Some(n) = length else {
        return Ok(Some(Err("missing Content-Length header".into())));
    };
    if n > MAX_MESSAGE {
        return Ok(Some(Err(format!("message too large ({n} bytes)"))));
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body)?;
    Ok(Some(match String::from_utf8(body) {
        Ok(t) => parse(&t),
        Err(_) => Err("message is not valid UTF-8".into()),
    }))
}

fn write_message<W: Write>(w: &mut W, msg: &Json) -> std::io::Result<()> {
    let body = to_string(msg);
    write!(w, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    w.flush()
}

/// Serve until `exit` or end of input. Returns the process exit code.
pub fn serve<R: BufRead, W: Write>(mut input: R, mut output: W) -> i32 {
    let mut server = Server::new();
    loop {
        match read_message(&mut input) {
            Ok(None) | Err(_) => return server.exit_code.unwrap_or(1),
            Ok(Some(Err(m))) => {
                if write_message(&mut output, &error(&Json::Null, -32700, &m)).is_err() {
                    return 1;
                }
            }
            Ok(Some(Ok(msg))) => {
                for reply in server.handle(&msg) {
                    if write_message(&mut output, &reply).is_err() {
                        return 1;
                    }
                }
                if let Some(code) = server.exit_code {
                    return code;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(s: &str) -> Json {
        parse(s).unwrap()
    }

    fn frame(s: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{}", s.len(), s)
    }

    #[test]
    fn positions_use_utf16_columns() {
        assert_eq!(position("let é = 1;\nx", 0), (0, 0));
        // `é` is 2 bytes but 1 UTF-16 unit; `😀` is 4 bytes and 2 units
        assert_eq!(position("é😀x", 6), (0, 3));
        assert_eq!(position("a\nbc", 3), (1, 1));
        assert_eq!(position("ab", 99), (0, 2));
    }

    #[test]
    fn uris_become_paths() {
        assert_eq!(
            uri_to_path("file:///home/a%20b/x.bq"),
            PathBuf::from("/home/a b/x.bq")
        );
        assert_eq!(
            uri_to_path("file:///C:/proj/x.bq"),
            PathBuf::from("C:/proj/x.bq")
        );
        assert_eq!(
            uri_to_path("untitled:Untitled-1"),
            PathBuf::from("untitled.bq")
        );
    }

    #[test]
    fn open_change_close_publish_diagnostics() {
        let mut s = Server::new();
        let open = msg(
            r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///nonexistent/dir/a.bq","text":"let x: Int = true;\n"}}}"#,
        );
        let out = s.handle(&open);
        let diags = out[0]
            .get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap()
            .arr()
            .unwrap();
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].get("severity"), Some(&Json::Num(1.0)));
        let line = diags[0]
            .get("range")
            .unwrap()
            .get("start")
            .unwrap()
            .get("line");
        assert_eq!(line, Some(&Json::Num(0.0)));

        let fixed = msg(
            r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///nonexistent/dir/a.bq"},"contentChanges":[{"text":"let x: Int = 1;\nprint(x);\n"}]}}"#,
        );
        let out = s.handle(&fixed);
        let diags = out[0]
            .get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap()
            .arr()
            .unwrap();
        assert!(diags.is_empty());

        let close = msg(
            r#"{"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":"file:///nonexistent/dir/a.bq"}}}"#,
        );
        assert_eq!(s.handle(&close).len(), 1);
    }

    #[test]
    fn warnings_have_severity_two() {
        let d = diagnostics_for(
            "file:///nonexistent/w.bq",
            "let x = 1;\nmatch x {\n    _ => { print(1); }\n    1 => { print(2); }\n}\n",
        );
        assert!(
            d.iter().any(|x| x.get("severity") == Some(&Json::Num(2.0))),
            "{d:?}"
        );
    }

    #[test]
    fn full_session_over_framed_stdio() {
        let input = [
            frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#),
            frame(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#),
            frame(r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/rename","params":{}}"#),
            frame(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#),
            frame(r#"{"jsonrpc":"2.0","method":"exit"}"#),
        ]
        .concat();
        let mut out = Vec::new();
        let code = serve(input.as_bytes(), &mut out);
        assert_eq!(code, 0);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\"textDocumentSync\""), "{text}");
        assert!(
            text.contains("method not found: textDocument/rename"),
            "{text}"
        );
        assert!(text.contains("\"id\":3,\"result\":null"), "{text}");
    }

    #[test]
    fn exit_without_shutdown_is_an_error_code_and_bad_input_is_survived() {
        let input = [frame("not json"), frame(r#"{"method":"exit"}"#)].concat();
        let mut out = Vec::new();
        assert_eq!(serve(input.as_bytes(), &mut out), 1);
        assert!(String::from_utf8(out).unwrap().contains("-32700"));
        let mut out = Vec::new();
        assert_eq!(
            serve("Content-Length: 99999999999\r\n\r\n".as_bytes(), &mut out),
            1
        );
    }
}
