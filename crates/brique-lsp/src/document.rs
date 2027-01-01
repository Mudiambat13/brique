//! An open file and what is known about it, and the answers for a place in it.

use std::path::{Path, PathBuf};

use brique_ast::ImportDecl;
use brique_compiler::Analysis;
use brique_diagnostics::{SourceFile, Span};

use crate::builtins::{self, Builtin};
use crate::index::{Index, Item, ItemKind, Local, Member, Target};
use crate::json::Json;
use crate::workspace::{self, Overlay};
use crate::{lsp_diagnostic, lsp_range, uri_to_path};

struct Project {
    file: SourceFile,
    analysis: Analysis,
    index: Index,
}

pub struct Document {
    uri: String,
    text: String,
    /// `Err`: why the project could not be loaded.
    project: Result<Project, String>,
}

/// Where the imports of the file start from. The file open in the editor may be
/// a module of a program whose entry file is in a folder above.
pub fn folder_of_imports(path: &Path, imports: &[ImportDecl]) -> PathBuf {
    let own = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let found = |dir: &Path| {
        imports
            .iter()
            .filter(|i| {
                let mut p = dir.to_path_buf();
                p.extend(i.path.iter().map(|n| n.name.as_str()));
                p.set_extension("bq");
                p.is_file()
            })
            .count()
    };
    let mut best = (found(&own), own.clone());
    // a module path has at most 8 parts
    for dir in own.ancestors().skip(1).take(8) {
        if best.0 == imports.len() || own.join("brique.toml").is_file() {
            break;
        }
        let n = found(dir);
        if n > best.0 {
            best = (n, dir.to_path_buf());
        }
    }
    best.1
}

fn load(uri: &str, text: &str, open: &Overlay) -> Result<Project, String> {
    let file = workspace::load(&uri_to_path(uri), text, open)?;
    let analysis = brique_compiler::analyze(&file);
    let index = Index::new(&file, &analysis);
    Ok(Project {
        file,
        analysis,
        index,
    })
}

/// `file://` URI of a path.
pub fn path_to_uri(path: &Path) -> String {
    let clean = workspace::clean(path);
    let text = clean.to_string_lossy().replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text);
    let mut uri = "file://".to_string();
    if !text.starts_with('/') {
        uri.push('/');
    }
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// The byte offset of a position given by the editor.
pub fn offset(text: &str, line: usize, character: usize) -> usize {
    let start = if line == 0 {
        0
    } else {
        match text.match_indices('\n').nth(line - 1) {
            Some((i, _)) => i + 1,
            None => return text.len(),
        }
    };
    let mut units = 0;
    for (i, c) in text[start..].char_indices() {
        if units >= character || c == '\n' {
            return start + i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The `///` lines just above the declaration at `at`.
fn doc_comment(text: &str, at: usize) -> String {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let mut lines: Vec<&str> = text[..start]
        .lines()
        .rev()
        .map_while(|l| l.trim().strip_prefix("///"))
        .map(|l| l.strip_prefix(' ').unwrap_or(l))
        .collect();
    lines.reverse();
    lines.join("\n")
}

fn describe_local(l: &Local) -> String {
    let mut s = String::new();
    if !l.keyword.is_empty() {
        s.push_str(l.keyword);
        s.push(' ');
    }
    s.push_str(&l.name);
    if let Some(t) = &l.ty {
        s.push_str(": ");
        s.push_str(t);
    }
    s
}

fn describe_item(i: &Item) -> String {
    match (&i.owner, i.kind) {
        (Some(o), ItemKind::Field) => format!("{}  // of {o}", i.signature),
        _ => i.signature.clone(),
    }
}

fn markdown(code: &str, doc: &str) -> String {
    let mut s = format!("```brique\n{code}\n```");
    if !doc.is_empty() {
        s.push_str("\n\n");
        s.push_str(doc);
    }
    s
}

fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// What surrounds an offset, found without the lexer, which needs whole tokens.
struct Surroundings {
    /// In a comment, or in the plain part of a text.
    in_text: bool,
    /// `)` and `]` that would close what the current block has open.
    closers: String,
}

fn surroundings(before: &str) -> Surroundings {
    // '"' is a text around the rest, 'L' one on several lines
    let mut open: Vec<char> = Vec::new();
    let mut chars = before.chars().peekable();
    let mut in_text = false;
    while let Some(c) = chars.next() {
        let long = c == '"' && chars.clone().take(2).eq(['"', '"']);
        if long && open.last() != Some(&'"') {
            chars.nth(1);
            if open.last() == Some(&'L') {
                open.pop();
            } else {
                open.push('L');
            }
            continue;
        }
        let inside = open.last().copied();
        if matches!(inside, Some('"' | 'L')) {
            match c {
                '\\' => {
                    chars.next();
                }
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                }
                '{' => open.push('{'),
                // a text ends with its line
                '"' | '\n' if inside == Some('"') => {
                    open.pop();
                }
                _ => {}
            }
            continue;
        }
        match c {
            '/' if chars.peek() == Some(&'/') => {
                in_text = true;
                for c in chars.by_ref() {
                    if c == '\n' {
                        in_text = false;
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                in_text = true;
                let mut star = false;
                for c in chars.by_ref() {
                    if star && c == '/' {
                        in_text = false;
                        break;
                    }
                    star = c == '*';
                }
            }
            '\'' => {
                // a character, which may be a quote or a bracket
                let mut escaped = false;
                for c in chars.by_ref() {
                    if (c == '\'' && !escaped) || c == '\n' {
                        break;
                    }
                    escaped = c == '\\' && !escaped;
                }
            }
            '"' | '(' | '[' | '{' => open.push(c),
            ')' | ']' | '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    let closers = open
        .iter()
        .rev()
        .map_while(|c| match c {
            '(' => Some(')'),
            '[' => Some(']'),
            _ => None,
        })
        .collect();
    Surroundings {
        in_text: in_text || matches!(open.last(), Some('"' | 'L')),
        closers,
    }
}

/// Numbers of the protocol for the kinds of completions.
mod kind {
    pub const METHOD: usize = 2;
    pub const FUNCTION: usize = 3;
    pub const FIELD: usize = 5;
    pub const VARIABLE: usize = 6;
    pub const CLASS: usize = 7;
    pub const INTERFACE: usize = 8;
    pub const MODULE: usize = 9;
    pub const ENUM: usize = 13;
    pub const KEYWORD: usize = 14;
    pub const VARIANT: usize = 20;
    pub const CONSTANT: usize = 21;
    pub const STRUCT: usize = 22;
}

fn completion(label: &str, kind: usize, detail: &str, doc: &str, rank: usize) -> Json {
    let mut fields = vec![
        ("label".to_string(), Json::text(label)),
        ("kind".to_string(), Json::int(kind)),
        (
            "sortText".to_string(),
            Json::Str(format!("{rank}{}", label.to_lowercase())),
        ),
    ];
    if !detail.is_empty() {
        let line = detail.lines().next().unwrap_or("");
        fields.push(("detail".to_string(), Json::text(line)));
    }
    if !doc.is_empty() {
        let value = Json::obj([("kind", Json::text("markdown")), ("value", Json::text(doc))]);
        fields.push(("documentation".to_string(), value));
    }
    Json::Obj(fields)
}

fn builtin_completion(b: &Builtin, kind: usize) -> Json {
    completion(b.name, kind, b.signature, b.doc, 2)
}

impl Project {
    /// The module of the file being edited: `""`, or `lib` for a library that its
    /// own modules import.
    fn own(&self) -> &str {
        self.file.parts().first().map_or("", |p| &p.module)
    }

    fn part_at(&self, offset: usize) -> usize {
        let parts = self.file.parts();
        parts
            .iter()
            .rposition(|p| p.start <= offset)
            .unwrap_or_default()
    }

    fn doc_of(&self, item: &Item) -> String {
        let at = match item.kind {
            ItemKind::Field | ItemKind::Variant => item.name_span.start,
            _ => item.span.start,
        };
        doc_comment(self.file.text(), at)
    }

    fn item_completion(&self, i: &Item) -> Json {
        let kind = match i.kind {
            ItemKind::Function => kind::FUNCTION,
            ItemKind::Method => kind::METHOD,
            ItemKind::Constant => kind::CONSTANT,
            ItemKind::Struct => kind::STRUCT,
            ItemKind::Enum => kind::ENUM,
            ItemKind::Trait => kind::INTERFACE,
            ItemKind::Field => kind::FIELD,
            ItemKind::Variant => kind::VARIANT,
        };
        completion(&i.name, kind, &i.signature, &self.doc_of(i), 1)
    }

    /// After `value.`; `at` is where the name starts.
    fn members(&self, at: usize) -> Vec<Json> {
        let Some((_, of)) = self.index.members.iter().find(|(s, _)| s.start == at) else {
            return Vec::new();
        };
        let owners = match of {
            Member::Of(k) => std::slice::from_ref(k),
            Member::Bounded(traits) => traits,
            Member::Tuple(types) => {
                return types
                    .iter()
                    .enumerate()
                    .map(|(i, t)| completion(&i.to_string(), kind::FIELD, t, "", 0))
                    .collect()
            }
            Member::Other => return Vec::new(),
        };
        owners
            .iter()
            .flat_map(|k| self.index.members_of(k))
            .filter(|i| i.kind == ItemKind::Field || i.takes_self)
            .filter(|i| i.public || i.module == self.own())
            .map(|i| self.item_completion(i))
            .collect()
    }

    /// After `path::`.
    fn inside(&self, path: &str) -> Vec<Json> {
        if let Some(key) = self.index.type_key(self.own(), path) {
            let members = self.index.members_of(&key).into_iter();
            return members
                .filter(|i| matches!(i.kind, ItemKind::Variant | ItemKind::Method))
                .filter(|i| i.public || i.module == self.own())
                .map(|i| self.item_completion(i))
                .collect();
        }
        if path == "Json" {
            let all = builtins::JSON.iter();
            return all.map(|b| builtin_completion(b, kind::VARIANT)).collect();
        }
        let of_builtin: &[&str] = match path {
            "Result" => &["Ok", "Err"],
            "Option" => &["Some", "None"],
            _ => &[],
        };
        if !of_builtin.is_empty() {
            return of_builtin
                .iter()
                .filter_map(|n| builtins::find(n))
                .map(|b| builtin_completion(b, kind::VARIANT))
                .collect();
        }
        let Some(module) = self.index.imported(self.own(), path) else {
            return Vec::new();
        };
        let items = self.index.items.iter();
        items
            .filter(|i| i.module == module && i.owner.is_none() && i.public)
            .map(|i| self.item_completion(i))
            .collect()
    }

    fn everything(&self, at: usize) -> Vec<Json> {
        let mut all = Vec::new();
        for l in self.index.visible(at, self.own()) {
            let detail = describe_local(l);
            all.push(completion(&l.name, kind::VARIABLE, &detail, "", 0));
        }
        let items = self.index.items.iter();
        let own = items.filter(|i| i.module == self.own() && i.owner.is_none());
        all.extend(own.map(|i| self.item_completion(i)));
        for alias in self.index.aliases(self.own()) {
            all.push(completion(alias, kind::MODULE, "module", "", 1));
        }
        let taken: Vec<String> = all
            .iter()
            .filter_map(|c| c.get("label")?.str().map(str::to_string))
            .collect();
        let free = |b: &&Builtin| !taken.iter().any(|t| t == b.name);
        let functions = builtins::FUNCTIONS.iter().filter(free);
        all.extend(functions.map(|b| builtin_completion(b, kind::FUNCTION)));
        let types = builtins::TYPES.iter().filter(free);
        all.extend(types.map(|b| builtin_completion(b, kind::CLASS)));
        let keywords = builtins::KEYWORDS.iter();
        all.extend(keywords.map(|k| completion(k, kind::KEYWORD, "", "", 3)));
        all
    }
}

impl Document {
    pub fn new(uri: &str, text: &str, open: &Overlay) -> Document {
        Document {
            uri: uri.to_string(),
            text: text.to_string(),
            project: load(uri, text, open),
        }
    }

    pub fn diagnostics(&self) -> Vec<Json> {
        match &self.project {
            Ok(p) => {
                let end = p.file.parts().first().map_or(0, |p| p.end);
                p.analysis
                    .diagnostics
                    .iter()
                    // an error at the very end belongs to this file too
                    .filter(|d| d.span.start <= end)
                    .map(|d| lsp_diagnostic(&self.text, d))
                    .collect()
            }
            Err(m) => vec![Json::obj([
                ("range", lsp_range(&self.text, 0, 0)),
                ("severity", Json::int(1)),
                ("source", Json::text("brique")),
                ("message", Json::text(m)),
            ])],
        }
    }

    fn at(&self, position: &Json) -> Option<(&Project, Span, Target)> {
        let p = self.project.as_ref().ok()?;
        let (span, target) = p.index.at(self.offset(position)?)?;
        (span.end <= self.text.len()).then_some((p, span, target))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Does the program of this file read the file `path`, or lack a part that
    /// it may now find there?
    pub fn depends_on(&self, path: &Path) -> bool {
        match &self.project {
            Ok(p) => {
                let parts = p.file.parts().iter().skip(1);
                parts
                    .map(|p| Path::new(&p.name))
                    .any(|p| workspace::clean(p) == path)
            }
            Err(_) => true,
        }
    }

    /// The places in this file that mean the same as the one at `position`.
    pub fn highlights(&self, position: &Json) -> Option<Vec<Json>> {
        let (p, _, target) = self.at(position)?;
        if target == Target::Builtin {
            return None;
        }
        let declared = match target {
            Target::Item(i) => Some(p.index.items[i].name_span),
            Target::Local(i) => Some(p.index.locals[i].span),
            _ => None,
        };
        let uses = p.index.uses.iter().filter(|(_, t)| *t == target);
        let mut all: Vec<(usize, usize)> = uses
            .map(|(s, _)| *s)
            .chain(declared)
            .filter(|s| s.end <= self.text.len())
            .map(|s| (s.start, s.end))
            .collect();
        all.sort_unstable();
        all.dedup();
        let range = |(a, b)| Json::obj([("range", lsp_range(&self.text, a, b))]);
        Some(all.into_iter().map(range).collect())
    }

    pub fn offset(&self, position: &Json) -> Option<usize> {
        let number = |k| match position.get(k) {
            Some(Json::Num(n)) => Some(*n as usize),
            _ => None,
        };
        Some(offset(&self.text, number("line")?, number("character")?))
    }

    pub fn hover(&self, position: &Json) -> Option<Json> {
        let (p, span, target) = self.at(position)?;
        let value = match target {
            Target::Item(i) => {
                let item = &p.index.items[i];
                markdown(&describe_item(item), &p.doc_of(item))
            }
            Target::Local(i) => markdown(&describe_local(&p.index.locals[i]), ""),
            Target::Module(i) => markdown(&format!("import {};", p.file.parts()[i].module), ""),
            Target::Builtin => {
                let name = self.text[span.start..span.end].rsplit("::").next()?;
                let of_json = self.text[..span.start].trim_end().strip_suffix("::");
                let b = match of_json.map(|t| t.trim_end().ends_with("Json")) {
                    Some(true) => builtins::JSON.iter().find(|b| b.name == name.trim())?,
                    _ => builtins::find(name.trim())?,
                };
                markdown(b.signature, b.doc)
            }
        };
        Some(Json::obj([
            (
                "contents",
                Json::obj([
                    ("kind", Json::text("markdown")),
                    ("value", Json::Str(value)),
                ]),
            ),
            ("range", lsp_range(&self.text, span.start, span.end)),
        ]))
    }

    pub fn definition(&self, position: &Json) -> Option<Json> {
        let (p, _, target) = self.at(position)?;
        let span = match target {
            Target::Item(i) => p.index.items[i].name_span,
            Target::Local(i) => p.index.locals[i].span,
            Target::Module(i) => {
                let start = p.file.parts()[i].start;
                Span::new(start, start)
            }
            Target::Builtin => return None,
        };
        let i = p.part_at(span.start);
        let part = &p.file.parts()[i];
        let text = &p.file.text()[part.start..part.end];
        let uri = if i == 0 {
            self.uri.clone()
        } else {
            path_to_uri(Path::new(&part.name))
        };
        let range = lsp_range(text, span.start - part.start, span.end - part.start);
        Some(Json::obj([("uri", Json::Str(uri)), ("range", range)]))
    }

    /// `trigger` is the character that asked for it, if one did.
    pub fn completion(
        &self,
        position: &Json,
        trigger: Option<&str>,
        open: &Overlay,
    ) -> Option<Vec<Json>> {
        let at = self.offset(position)?;
        let text = &self.text;
        let start = text[..at]
            .char_indices()
            .rev()
            .take_while(|(_, c)| is_word(*c))
            .last()
            .map_or(at, |(i, _)| i);
        let end = text[at..]
            .find(|c| !is_word(c))
            .map_or(text.len(), |i| at + i);
        let before = &text[..start];
        let around = surroundings(before);
        let line = before.rsplit('\n').next().unwrap_or("").trim_start();
        if around.in_text || line.starts_with("import ") {
            return None;
        }
        if text[start..end].starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let path = before.strip_suffix("::");
        let member = before.ends_with('.') && !before.ends_with("..");
        if trigger == Some(":") && path.is_none() || trigger == Some(".") && !member {
            return None;
        }

        // The program with a name where one is being written, completed in the
        // way that leaves the fewest syntax errors.
        let closers = &around.closers;
        // editors close brackets and quotes by themselves
        let rest = &text[end..];
        let (closed, after) = rest.split_at(
            rest.find(|c| !matches!(c, ')' | ']' | '}' | '"'))
                .unwrap_or(rest.len()),
        );
        let attempts = [
            (String::new(), rest),
            (format!("{closed};"), after),
            (";".to_string(), rest),
            (closers.clone(), rest),
            (format!("{closers};"), rest),
            (format!("{closed} {{}}"), after),
            (" {}".to_string(), rest),
            (format!("{closers} {{}}"), rest),
        ];
        let mut best: Option<(usize, String)> = None;
        for (tail, rest) in attempts {
            let whole = format!("{before}x{tail}{rest}");
            let errors = brique_parser::parse(&whole).1.len();
            if best.as_ref().is_none_or(|(n, _)| errors < *n) {
                best = Some((errors, whole));
            }
            if errors == 0 {
                break;
            }
        }
        let project = load(&self.uri, &best?.1, open).ok()?;
        Some(match path {
            Some(p) => {
                let from = p
                    .rfind(|c| !is_word(c) && c != ':')
                    .map_or(0, |i| i + p[i..].chars().next().map_or(1, char::len_utf8));
                project.inside(&p[from..])
            }
            None if member => project.members(start),
            None => project.everything(start),
        })
    }

    /// The declarations of the file, for the outline.
    pub fn symbols(&self) -> Vec<Json> {
        let Ok(p) = &self.project else {
            return Vec::new();
        };
        let end = self.text.len();
        let mut found: Vec<(Span, Span, String, usize)> = Vec::new();
        for i in &p.index.items {
            let name = match (&i.owner, i.kind) {
                (Some(o), ItemKind::Method) => format!("{o}.{}", i.name),
                _ => i.name.clone(),
            };
            let kind = match i.kind {
                ItemKind::Function => 12,
                ItemKind::Method => 6,
                ItemKind::Constant => 14,
                ItemKind::Struct => 23,
                ItemKind::Enum => 10,
                ItemKind::Trait => 11,
                ItemKind::Field => 8,
                ItemKind::Variant => 22,
            };
            if i.module == p.own() && i.span.end <= end {
                found.push((i.span, i.name_span, name, kind));
            }
        }
        for l in p.index.locals.iter().filter(|l| l.is_shared()) {
            found.push((l.span, l.span, l.name.clone(), 13));
        }
        // outer declarations before what they hold
        found.sort_by_key(|(s, ..)| (s.start, std::cmp::Reverse(s.end)));
        let mut list = found.into_iter().peekable();
        let mut out = Vec::new();
        while let Some((span, name_span, name, kind)) = list.next() {
            let mut children = Vec::new();
            while let Some((s, n, name, k)) = list.next_if(|(s, ..)| s.end <= span.end) {
                children.push(self.symbol(s, n, &name, k, Vec::new()));
            }
            out.push(self.symbol(span, name_span, &name, kind, children));
        }
        out
    }

    fn symbol(&self, span: Span, at: Span, name: &str, kind: usize, children: Vec<Json>) -> Json {
        Json::obj([
            ("name", Json::text(name)),
            ("kind", Json::int(kind)),
            ("range", lsp_range(&self.text, span.start, span.end)),
            ("selectionRange", lsp_range(&self.text, at.start, at.end)),
            ("children", Json::Arr(children)),
        ])
    }

    /// The edit that formats the file; `None` when it has a syntax error.
    pub fn formatting(&self) -> Option<Vec<Json>> {
        if !brique_parser::parse(&self.text).1.is_empty() {
            return None;
        }
        let mut new = brique_formatter::format(&self.text).ok()?;
        if self.text.contains("\r\n") {
            new = new.replace('\n', "\r\n");
        }
        if new == self.text {
            return Some(Vec::new());
        }
        Some(vec![Json::obj([
            ("range", lsp_range(&self.text, 0, self.text.len())),
            ("newText", Json::Str(new)),
        ])])
    }
}
