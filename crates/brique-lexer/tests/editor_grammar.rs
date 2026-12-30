//! The VS Code grammar must stay in step with the lexer's keyword list.

use brique_lexer::{lex, TokenKind, RESERVED};

const KEYWORDS: &[&str] = &[
    "let", "var", "fn", "return", "while", "for", "struct", "import", "pub", "enum", "match", "in",
    "loop", "break", "continue", "if", "else", "true", "false", "async", "await", "const", "impl",
];

fn grammar() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../editors/vscode/syntaxes/brique.tmLanguage.json");
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn every_lexer_keyword_is_highlighted() {
    let g = grammar();
    let words: std::collections::HashSet<&str> = g
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .collect();
    for k in KEYWORDS.iter().chain(RESERVED) {
        assert!(
            words.contains(k),
            "keyword `{k}` is missing from the grammar"
        );
    }
}

#[test]
fn grammar_keywords_are_real_keywords() {
    let g = grammar();
    let mut checked = 0;
    for line in g.lines().filter(|l| {
        (l.contains("\"name\": \"keyword.")
            || l.contains("constant.language.boolean")
            || l.contains("invalid.illegal.reserved"))
            && l.contains("\"match\": \"\\\\b(")
            && !l.contains("captures")
    }) {
        let start = line.find("\\\\b(").expect("keyword pattern") + 4;
        let end = line[start..].find(")\\\\b").expect("end of pattern") + start;
        for w in line[start..end].split('|') {
            let (tokens, _) = lex(w);
            assert!(
                !matches!(tokens[0].kind, TokenKind::Ident(_)),
                "`{w}` is highlighted as a keyword but the lexer treats it as an identifier"
            );
            checked += 1;
        }
    }
    assert!(checked >= 20, "only {checked} keywords checked");
}
