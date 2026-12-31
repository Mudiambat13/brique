//! `brique doc`: Markdown documentation from `///` comments.
//!
//! Token based, like the formatter: it never parses expressions. A doc comment
//! is the run of `///` lines that ends on the line just above a top-level
//! `const`, `fn`, `struct`, `enum` or `trait` (with an optional `pub`), or
//! above a method of an `impl` block or of a trait. `//!` lines at the very
//! top of a file document the module. Signatures are taken from the source
//! text, so they are exactly what the author wrote (normalized by the
//! formatter).

use brique_lexer::{lex, Token, TokenKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemKind {
    Constant,
    Function,
    /// A function of an `impl` block (`Type::name`) or of a trait
    /// (`Trait::name`).
    Method,
    Trait,
    Struct,
    Enum,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    pub name: String,
    pub public: bool,
    /// Declaration text: the signature of a function, the whole declaration
    /// of a struct or enum.
    pub signature: String,
    /// Doc comment text without the `///` markers (empty when undocumented).
    pub doc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleDoc {
    /// Module name (`a::b`), empty for the entry file.
    pub name: String,
    /// `//!` text at the top of the file.
    pub doc: String,
    pub items: Vec<Item>,
}

fn doc_lines(gap: &str, marker: &str) -> Vec<String> {
    // Lines of `gap` before the final (indentation-only) segment, taking the
    // contiguous run of `marker` lines that ends right above the token.
    let lines: Vec<&str> = gap.split('\n').collect();
    let mut out = Vec::new();
    if lines.len() < 2 {
        return out;
    }
    for l in lines[..lines.len() - 1].iter().rev() {
        let t = l.trim();
        match t.strip_prefix(marker) {
            Some(rest) if !(marker == "///" && rest.starts_with('/')) => {
                out.push(
                    rest.strip_prefix(' ')
                        .unwrap_or(rest)
                        .trim_end()
                        .to_string(),
                );
            }
            _ => break,
        }
    }
    out.reverse();
    out
}

fn module_doc(src: &str) -> String {
    let mut out = Vec::new();
    for line in src.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("//!") {
            out.push(
                rest.strip_prefix(' ')
                    .unwrap_or(rest)
                    .trim_end()
                    .to_string(),
            );
        } else if t.is_empty() && out.is_empty() {
            continue;
        } else {
            break;
        }
    }
    out.join("\n")
}

fn normalize(text: &str) -> String {
    match brique_formatter::format(text) {
        Ok(t) => t.trim_end().to_string(),
        Err(_) => text.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

/// Document one source text. `name` is the module name.
pub fn document(name: &str, src: &str) -> ModuleDoc {
    let src = src.replace("\r\n", "\n");
    let (tokens, diags) = lex(&src);
    let mut doc = ModuleDoc {
        name: name.to_string(),
        doc: module_doc(&src),
        items: Vec::new(),
    };
    if !diags.is_empty() {
        return doc;
    }
    let mut depth = 0i64;
    // The type of the `impl` block, or the trait, being read, and whether
    // its methods are public.
    let mut owner: Option<(String, bool)> = None;
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        match t.kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth -= 1;
                if depth == 0 {
                    owner = None;
                }
            }
            TokenKind::Impl if depth == 0 => {
                // `impl Type`, `impl<T> Type<T>` or `impl Trait for Type`
                let header = tokens[i + 1..]
                    .iter()
                    .take_while(|t| !matches!(t.kind, TokenKind::LBrace | TokenKind::Eof));
                let type_at = header
                    .enumerate()
                    .find(|(_, t)| t.kind == TokenKind::For)
                    .map_or_else(|| after_type_params(&tokens, i + 1), |(at, _)| i + 2 + at);
                if let Some(TokenKind::Ident(n)) = tokens.get(type_at).map(|t| &t.kind) {
                    owner = Some((n.clone(), false));
                }
            }
            _ => {}
        }
        let starts_item = depth == i64::from(owner.is_some())
            && (matches!(
                t.kind,
                TokenKind::Pub
                    | TokenKind::Async
                    | TokenKind::Fn
                    | TokenKind::Const
                    | TokenKind::Struct
                    | TokenKind::Enum
                    | TokenKind::Trait
            ) || is_extern(&tokens, i));
        // `pub`, `async` or `extern "lib"` already started this item.
        if !starts_item {
            i += 1;
            continue;
        }
        let public = t.kind == TokenKind::Pub;
        let mut kw = if public { i + 1 } else { i };
        let mut external = false;
        if tokens.get(kw).is_some_and(|k| k.kind == TokenKind::Async) {
            kw += 1;
        } else if is_extern(&tokens, kw) {
            external = true;
            kw += 1;
            if matches!(tokens[kw].kind, TokenKind::Str(_)) {
                kw += 1;
            }
        }
        let Some(kind) = tokens.get(kw).and_then(|k| match k.kind {
            TokenKind::Const => Some(ItemKind::Constant),
            TokenKind::Fn => Some(ItemKind::Function),
            TokenKind::Struct => Some(ItemKind::Struct),
            TokenKind::Enum => Some(ItemKind::Enum),
            TokenKind::Trait => Some(ItemKind::Trait),
            _ => None,
        }) else {
            i += 1;
            continue;
        };
        let Some(TokenKind::Ident(item_name)) = tokens.get(kw + 1).map(|k| k.kind.clone()) else {
            i += 1;
            continue;
        };
        let prev_end = if i == 0 { 0 } else { tokens[i - 1].span.end };
        let gap = &src[prev_end..t.span.start];
        let doc_text = doc_lines(gap, "///").join("\n");
        // extent: function signature stops before the body `{`; struct/enum
        // run to the matching `}`
        let (end_tok, next) = if external || kind == ItemKind::Constant {
            semicolon_extent(&tokens, kw)
        } else {
            extent(&tokens, kw, &kind)
        };
        let slice = &src[t.span.start..tokens[end_tok].span.end];
        let mut public = public;
        let (kind, item_name) = match &owner {
            Some((o, shown)) => {
                public |= *shown;
                (ItemKind::Method, format!("{o}::{item_name}"))
            }
            None => (kind, item_name),
        };
        // the methods of a trait follow, inside its braces
        if kind == ItemKind::Trait {
            owner = Some((item_name.clone(), public));
        }
        doc.items.push(Item {
            kind,
            name: item_name,
            public,
            signature: normalize(slice),
            doc: doc_text,
        });
        i = next;
    }
    doc
}

/// The token after the `<..>` that starts at `at`, or `at` if none does.
fn after_type_params(tokens: &[Token], at: usize) -> usize {
    if tokens.get(at).is_none_or(|t| t.kind != TokenKind::Lt) {
        return at;
    }
    let close = tokens[at..].iter().position(|t| t.kind == TokenKind::Gt);
    close.map_or(at, |n| at + n + 1)
}

/// `extern` is not a keyword; it modifies only `fn` or a library name.
fn is_extern(tokens: &[Token], i: usize) -> bool {
    matches!(tokens.get(i).map(|t| &t.kind), Some(TokenKind::Ident(n)) if n == "extern")
        && matches!(
            tokens.get(i + 1).map(|t| &t.kind),
            Some(TokenKind::Fn | TokenKind::Str(_))
        )
}

/// `extern` declarations and constants have no body: they end at their `;`.
fn semicolon_extent(tokens: &[Token], kw: usize) -> (usize, usize) {
    let mut j = kw;
    while j + 1 < tokens.len() && !matches!(tokens[j].kind, TokenKind::Semi | TokenKind::Eof) {
        j += 1;
    }
    (j, j + 1)
}

/// Index of the last token of the declaration's text, and where to resume.
fn extent(tokens: &[Token], kw: usize, kind: &ItemKind) -> (usize, usize) {
    let mut j = kw + 1;
    let mut paren = 0i64;
    while j < tokens.len() {
        match tokens[j].kind {
            TokenKind::LParen => paren += 1,
            TokenKind::RParen => paren -= 1,
            TokenKind::LBrace if paren == 0 => break,
            // a trait method without a body
            TokenKind::Semi if paren == 0 && *kind == ItemKind::Function => return (j, j + 1),
            TokenKind::Eof => return (j.saturating_sub(1), j),
            _ => {}
        }
        j += 1;
    }
    // `j` is the opening brace of the body / fields / variants.
    let mut depth = 0i64;
    let mut k = j;
    while k < tokens.len() {
        match tokens[k].kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            TokenKind::Eof => break,
            _ => {}
        }
        k += 1;
    }
    let last = k.min(tokens.len() - 1);
    match kind {
        ItemKind::Function => (j.saturating_sub(1), last + 1),
        // only the name: the methods are read next
        ItemKind::Trait => (j.saturating_sub(1), j),
        _ => (last, last + 1),
    }
}

/// Render modules as one Markdown document.
pub fn render(title: &str, modules: &[ModuleDoc]) -> String {
    let mut out = format!("# {title}\n");
    for m in modules {
        out.push('\n');
        let multi = modules.len() > 1;
        let h = if multi { "##" } else { "#" };
        if multi {
            let name = if m.name.is_empty() { "main" } else { &m.name };
            out.push_str(&format!("## Module `{name}`\n\n"));
        }
        if !m.doc.is_empty() {
            out.push_str(&m.doc);
            out.push_str("\n\n");
        }
        for (kind, heading) in [
            (ItemKind::Constant, "Constants"),
            (ItemKind::Function, "Functions"),
            (ItemKind::Trait, "Traits"),
            (ItemKind::Method, "Methods"),
            (ItemKind::Struct, "Structs"),
            (ItemKind::Enum, "Enums"),
        ] {
            let items: Vec<&Item> = m.items.iter().filter(|i| i.kind == kind).collect();
            if items.is_empty() {
                continue;
            }
            out.push_str(&format!("{h}# {heading}\n\n"));
            for it in items {
                out.push_str(&format!("{h}## `{}`\n\n", it.name));
                out.push_str(&format!("```bq\n{}\n```\n\n", it.signature));
                if it.doc.is_empty() {
                    out.push_str("_No documentation._\n\n");
                } else {
                    out.push_str(&it.doc);
                    out.push_str("\n\n");
                }
            }
        }
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "//! Math helpers.\n//! Second line.\n\n/// Adds two numbers.\n/// Wraps on nothing: overflow is an error.\npub fn add(a: Int, b:Int)->Int {\n    return a + b;\n}\n\n// not a doc comment\nfn hidden() {}\n\n/// A point.\nstruct Point { x: Int, y: Int }\n\n/// Cardinal directions.\npub enum Dir {\n    North,\n    South,\n}\n\n/// Separated by a blank line: not attached.\n\nfn orphan() {}\n\nprint(1);\n";

    #[test]
    fn async_and_extern_declarations_keep_their_modifiers() {
        let m = document(
            "m",
            "/// Waits.\npub async fn a() {}\n\
             /// C abs.\nextern fn labs(x: Int) -> Int;\n\
             pub extern \"libm.so.6\" fn cbrt(x: Float) -> Float;\n\
             async fn b() -> Int { return 1; }\n",
        );
        let seen: Vec<(&str, bool, &str)> = m
            .items
            .iter()
            .map(|i| (i.name.as_str(), i.public, i.signature.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("a", true, "pub async fn a()"),
                ("labs", false, "extern fn labs(x: Int) -> Int;"),
                (
                    "cbrt",
                    true,
                    "pub extern \"libm.so.6\" fn cbrt(x: Float) -> Float;"
                ),
                ("b", false, "async fn b() -> Int"),
            ]
        );
        assert_eq!(m.items[0].doc, "Waits.");
        assert_eq!(m.items[1].doc, "C abs.");
    }

    #[test]
    fn finds_items_signatures_and_docs() {
        let m = document("", SRC);
        assert_eq!(m.doc, "Math helpers.\nSecond line.");
        let names: Vec<_> = m.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["add", "hidden", "Point", "Dir", "orphan"]);
        let add = &m.items[0];
        assert!(add.public);
        assert_eq!(add.signature, "pub fn add(a: Int, b: Int) -> Int");
        assert_eq!(
            add.doc,
            "Adds two numbers.\nWraps on nothing: overflow is an error."
        );
        assert_eq!(m.items[1].doc, "");
        assert_eq!(m.items[2].signature, "struct Point { x: Int, y: Int }");
        assert_eq!(m.items[2].doc, "A point.");
        assert!(m.items[3].signature.starts_with("pub enum Dir {"));
        assert!(m.items[3].signature.contains("    North,"));
        assert_eq!(m.items[4].doc, "", "a blank line detaches the comment");
    }

    #[test]
    fn constants_are_documented() {
        let m = document(
            "",
            "/// Highest level.\npub const MAX: Int=10;\nfn f() {\n    const INNER = 1;\n}\n",
        );
        let names: Vec<_> = m.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["MAX", "f"]);
        assert!(m.items[0].public);
        assert_eq!(m.items[0].signature, "pub const MAX: Int = 10;");
        assert!(render("demo", &[m]).contains("## Constants"));
    }

    #[test]
    fn methods_are_documented_under_their_type() {
        let m = document(
            "",
            "struct P { x: Int }\nimpl P {\n    /// The x coordinate.\n    pub fn x(self)->Int {\n        if true { }\n        return self.x;\n    }\n    fn twice(self) {}\n}\nfn after() {}\n",
        );
        let seen: Vec<(&str, bool)> = m
            .items
            .iter()
            .map(|i| (i.name.as_str(), i.public))
            .collect();
        assert_eq!(
            seen,
            [
                ("P", false),
                ("P::x", true),
                ("P::twice", false),
                ("after", false)
            ]
        );
        assert_eq!(m.items[1].signature, "pub fn x(self) -> Int");
        assert_eq!(m.items[1].doc, "The x coordinate.");
        assert!(render("demo", &[m]).contains("## Methods"));
    }

    #[test]
    fn traits_and_their_methods_are_documented() {
        let m = document(
            "",
            "/// Shapes.\npub trait Shape {\n    /// Its area.\n    fn area(self) -> Int;\n    fn twice(self) -> Int { return self.area() * 2; }\n}\nstruct S { x: Int }\nimpl Shape for S {\n    fn area(self) -> Int { return 1; }\n}\nfn after() {}\n",
        );
        let seen: Vec<(&str, bool, &str)> = m
            .items
            .iter()
            .map(|i| (i.name.as_str(), i.public, i.signature.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("Shape", true, "pub trait Shape"),
                ("Shape::area", true, "fn area(self) -> Int;"),
                ("Shape::twice", true, "fn twice(self) -> Int"),
                ("S", false, "struct S { x: Int }"),
                ("S::area", false, "fn area(self) -> Int"),
                ("after", false, "fn after()"),
            ]
        );
        assert_eq!(m.items[1].doc, "Its area.");
        assert!(render("demo", &[m]).contains("## Traits"));
    }

    #[test]
    fn nested_braces_do_not_create_items() {
        let m = document("", "fn outer() {\n    if true { }\n}\nfn second() { }\n");
        assert_eq!(m.items.len(), 2);
        assert_eq!(m.items[1].name, "second");
    }

    #[test]
    fn renders_markdown() {
        let md = render("demo", &[document("", SRC)]);
        assert!(md.starts_with("# demo\n\nMath helpers.\nSecond line.\n\n## Functions\n\n### `add`\n\n```bq\npub fn add(a: Int, b: Int) -> Int\n```\n\nAdds two numbers."), "{md}");
        assert!(md.contains("### `hidden`") && md.contains("_No documentation._"));
        assert!(md.contains("## Structs") && md.contains("## Enums"));
        assert!(md.ends_with("\n") && !md.ends_with("\n\n"));
    }

    #[test]
    fn unlexable_source_yields_no_items() {
        assert!(document("", "fn f( { \"oops\n").items.is_empty());
    }
}
