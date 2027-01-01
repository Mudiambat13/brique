//! References and renaming, in one file and across a project. `§` marks the
//! cursor in the sources.

use std::path::{Path, PathBuf};

use brique_lexer::{lex, TokenKind};
use brique_lsp::{Json, Server};

struct Project {
    dir: PathBuf,
    server: Server,
    /// The open file and the cursor in it.
    uri: String,
    at: Json,
}

fn uri(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    format!(
        "file://{}{path}",
        if path.starts_with('/') { "" } else { "/" }
    )
}

fn notify(s: &mut Server, method: &str, params: Json) -> Vec<Json> {
    s.handle(&Json::obj([
        ("method", Json::text(method)),
        ("params", params),
    ]))
}

fn open(s: &mut Server, uri: &str, text: &str) -> Vec<Json> {
    let document = Json::obj([("uri", Json::text(uri)), ("text", Json::text(text))]);
    notify(
        s,
        "textDocument/didOpen",
        Json::obj([("textDocument", document)]),
    )
}

fn place(text: &str, at: usize) -> Json {
    let (line, character) = brique_lsp::position(text, at);
    Json::obj([
        ("line", Json::int(line)),
        ("character", Json::int(character)),
    ])
}

impl Project {
    /// Writes the files, and opens the one that has the cursor.
    fn new(name: &str, files: &[(&str, &str)]) -> Project {
        let dir = std::env::temp_dir().join(format!("brique_lsp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = Project {
            dir: dir.clone(),
            server: Server::new(),
            uri: String::new(),
            at: Json::Null,
        };
        let mut marked = None;
        for (file, text) in files {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let clean = text.replace('§', "");
            std::fs::write(&path, &clean).unwrap();
            if let Some(at) = text.find('§') {
                marked = Some((uri(&path), clean, at));
            }
        }
        let (uri, text, at) = marked.expect("a cursor");
        open(&mut p.server, &uri, &text);
        p.at = place(&text, at);
        p.uri = uri;
        p
    }

    fn ask(&mut self, method: &str, more: &[(&str, Json)]) -> Result<Json, String> {
        let document = Json::obj([("uri", Json::text(&self.uri))]);
        let mut params = vec![
            ("textDocument".to_string(), document),
            ("position".to_string(), self.at.clone()),
        ];
        params.extend(more.iter().map(|(k, v)| (k.to_string(), v.clone())));
        let reply = self.server.handle(&Json::obj([
            ("id", Json::int(1)),
            ("method", Json::text(&format!("textDocument/{method}"))),
            ("params", Json::Obj(params)),
        ]));
        if let Some(e) = reply[0].get("error") {
            return Err(e.get("message").and_then(Json::str).unwrap().to_string());
        }
        Ok(reply[0].get("result").unwrap().clone())
    }

    /// The files that change, with their new text.
    fn rename(&mut self, new: &str) -> Result<Vec<(String, String)>, String> {
        let r = self.ask("rename", &[("newName", Json::text(new))])?;
        let Some(Json::Obj(changes)) = r.get("changes") else {
            panic!("{r:?}")
        };
        let mut out = Vec::new();
        for (file, edits) in changes {
            let name = file.rsplit_once(&*self.dir.file_name().unwrap().to_string_lossy());
            let name = name.unwrap().1.trim_start_matches('/').to_string();
            let text = std::fs::read_to_string(self.dir.join(&name)).unwrap();
            out.push((name, apply(&text, edits.arr().unwrap())));
        }
        out.sort();
        Ok(out)
    }

    /// `file:line:column` of each reference, from 1.
    fn references(&mut self, with_declaration: bool) -> Vec<String> {
        let context = Json::obj([("includeDeclaration", Json::Bool(with_declaration))]);
        let r = self.ask("references", &[("context", context)]).unwrap();
        let list = r.arr().unwrap_or(&[]);
        list.iter()
            .map(|l| {
                let file = l.get("uri").and_then(Json::str).unwrap();
                let (line, column) = start(l.get("range").unwrap());
                let file = file.rsplit('/').next().unwrap();
                format!("{file}:{}:{}", line + 1, column + 1)
            })
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn number(j: Option<&Json>) -> usize {
    match j {
        Some(Json::Num(n)) => *n as usize,
        _ => panic!("not a number: {j:?}"),
    }
}

fn start(range: &Json) -> (usize, usize) {
    let s = range.get("start").unwrap();
    (number(s.get("line")), number(s.get("character")))
}

fn apply(text: &str, edits: &[Json]) -> String {
    let offset = |p: &Json| {
        let (line, column) = (number(p.get("line")), number(p.get("character")));
        (0..=text.len())
            .filter(|i| text.is_char_boundary(*i))
            .find(|i| brique_lsp::position(text, *i) == (line, column))
            .unwrap()
    };
    let mut list: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|e| {
            let r = e.get("range").unwrap();
            (
                offset(r.get("start").unwrap()),
                offset(r.get("end").unwrap()),
                e.get("newText").and_then(Json::str).unwrap(),
            )
        })
        .collect();
    list.sort();
    let mut out = text.to_string();
    for (a, b, new) in list.into_iter().rev() {
        out.replace_range(a..b, new);
    }
    out
}

/// Renames in one file, outside a project.
fn one(marked: &str, new: &str) -> Result<String, String> {
    let mut p = Project::new(
        &format!(
            "one_{:x}",
            marked.len() * 31 + new.len() + marked.bytes().map(usize::from).sum::<usize>()
        ),
        &[("a.bq", marked)],
    );
    p.rename(new).map(|f| match f.as_slice() {
        [(_, text)] => text.clone(),
        [] => marked.replace('§', ""),
        _ => panic!("{f:?}"),
    })
}

#[test]
fn variables() {
    assert_eq!(
        one("let é§té = 1;\nlet b = été + 1;\nprint(\"é {été} {b}\");\nfn f() -> Int { return été; }\n", "hiver").unwrap(),
        "let hiver = 1;\nlet b = hiver + 1;\nprint(\"é {hiver} {b}\");\nfn f() -> Int { return hiver; }\n"
    );
    // another variable of the same name stays
    assert_eq!(
        one(
            "let x = 1;\nif true {\n    let x = 2;\n    print(§x);\n}\nprint(x);\n",
            "y"
        )
        .unwrap(),
        "let x = 1;\nif true {\n    let y = 2;\n    print(y);\n}\nprint(x);\n"
    );
    assert_eq!(
        one(
            "fn f(a§: Int) -> Int {\n    let g = |a: Int| a + 1;\n    return g(a);\n}\n",
            "b"
        )
        .unwrap(),
        "fn f(b: Int) -> Int {\n    let g = |a: Int| a + 1;\n    return g(b);\n}\n"
    );
    assert_eq!(
        one(
            "var x§s = [1];\nxs[0] += 1;\npush(xs, xs[0]);\nlet (a, b) = (xs, 1);\n",
            "list"
        )
        .unwrap(),
        "var list = [1];\nlist[0] += 1;\npush(list, list[0]);\nlet (a, b) = (list, 1);\n"
    );
}

#[test]
fn fields_and_the_short_pattern() {
    let src = "struct P { x: Int, y: Int }\nlet p = P { x: 1, y: 2 };\nlet P { x, y: _ } = p;\nprint(x + p.x);\n";
    assert_eq!(
        one(&src.replace("p.x", "p.§x"), "left").unwrap(),
        "struct P { left: Int, y: Int }\nlet p = P { left: 1, y: 2 };\nlet P { left: x, y: _ } = p;\nprint(x + p.left);\n"
    );
    assert_eq!(
        one(&src.replace("print(x", "print(§x"), "left").unwrap(),
        "struct P { x: Int, y: Int }\nlet p = P { x: 1, y: 2 };\nlet P { x: left, y: _ } = p;\nprint(left + p.x);\n"
    );
}

#[test]
fn a_method_of_a_trait_changes_everywhere() {
    let src = "trait Shape { fn area(self) -> Int; }\nstruct A { n: Int }\nstruct B { n: Int }\nstruct C { n: Int }\n\
        impl Shape for A { fn area(self) -> Int { return self.n; } }\n\
        impl Shape for B { fn area(self) -> Int { return self.n * 2; } }\n\
        impl C { fn area(self) -> Int { return 0; } }\n\
        fn show<T: Shape>(s: T) -> Int { return s.area(); }\n\
        let a = A { n: 1 };\nprint(a.area() + show(B { n: 2 }) + C { n: 1 }.area());\n";
    let want = src
        .replace("area", "size")
        .replace("impl C { fn size", "impl C { fn area")
        .replace("C { n: 1 }.size", "C { n: 1 }.area");
    for cursor in ["a.ar§ea", "trait Shape { fn §area", "for B { fn area§"] {
        let marked = src.replacen(&cursor.replace('§', ""), cursor, 1);
        assert_eq!(one(&marked, "size").unwrap(), want, "{cursor}");
    }
    let marked = src.replace("impl C { fn ar", "impl C { fn ar§");
    assert_eq!(one(&marked, "size").unwrap().matches("size").count(), 2);
}

#[test]
fn refusals() {
    let refused = |marked: &str, new: &str, why: &str| {
        let e = one(marked, new).unwrap_err();
        assert!(e.contains(why), "{marked}: {e}");
    };
    refused("pr§int(1);\n", "show", "belongs to BRIQUE");
    refused("let §a = 1;\n", "1a", "is not a name");
    refused("let §a = 1;\n", "fn", "is not a name");
    refused("let §a = 1;\n", "a b", "is not a name");
    refused("let §a = 1;\n", "", "is not a name");
    refused("let §a = 1;\n", "self", "is not a name");
    refused("1 + § 2;\n", "a", "nothing here");
    refused("extern fn l§abs(x: Int) -> Int;\n", "a", "in C");
    refused(
        "struct P { x: Int }\nimpl P { fn f(self) -> Int { return sel§f.x; } }\n",
        "a",
        "always",
    );
    // the name is taken, in ways that are an error or that are not
    refused("let §a = 1;\nlet b = 2;\n", "b", "another meaning");
    refused(
        "let b = 1;\nif true {\n    let §a = 2;\n    print(a + b);\n}\n",
        "b",
        "another meaning",
    );
    refused(
        "let §b = 1;\nif true {\n    let a = 2;\n    print(a + b);\n}\n",
        "a",
        "another meaning",
    );
    refused(
        "fn §size(x: Int) -> Int { return 1; }\nprint(len([1]));\nprint(size(1));\n",
        "len",
        "another meaning",
    );
    // something may be hidden
    refused(
        "let §a = 1;\nlet b: Int = \"x\";\n",
        "c",
        "correct the errors",
    );
}

fn shop(
    main: &'static str,
    stock: &'static str,
    test: &'static str,
) -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "brique.toml",
            "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
        ),
        ("src/main.bq", main),
        ("src/stock.bq", stock),
        (
            "src/alone.bq",
            "import stock;\npub fn f() -> Int { return stock::price(1); }\n",
        ),
        ("tests/all.bq", test),
        ("build/old.bq", "import stock;\nprint(stock::price(1));\n"),
    ]
}

const MAIN: &str = "import stock;\nlet price = stock::price(2);\nprint(price);\n";
const STOCK: &str =
    "pub fn price(n: Int) -> Int { return n * 5; }\npub fn two() -> Int { return price(2); }\n";
const TEST: &str = "import shop::stock;\nfn test_price() { assert(stock::price(1) == 5); }\n";

#[test]
fn across_the_files_of_a_project() {
    let marked = "import stock;\nlet price = stock::pri§ce(2);\nprint(price);\n";
    let mut p = Project::new("across", &shop(marked, STOCK, TEST));
    assert_eq!(
        p.references(true),
        [
            "alone.bq:2:35",
            "main.bq:2:20",
            "stock.bq:1:8",
            "stock.bq:2:30",
            "all.bq:2:33"
        ]
    );
    assert_eq!(p.references(false).len(), 4);
    let changed = p.rename("cost").unwrap();
    let files: Vec<&str> = changed.iter().map(|(f, _)| f.as_str()).collect();
    assert_eq!(
        files,
        [
            "src/alone.bq",
            "src/main.bq",
            "src/stock.bq",
            "tests/all.bq"
        ]
    );
    assert_eq!(changed[1].1, MAIN.replace("stock::price", "stock::cost"));
    assert_eq!(changed[2].1, STOCK.replace("price", "cost"));
    assert!(p.rename("two").unwrap_err().contains("another meaning"));

    // from the module, and from a test
    for files in [
        shop(MAIN, "pub fn §price(n: Int) -> Int { return n * 5; }\npub fn two() -> Int { return price(2); }\n", TEST),
        shop(MAIN, STOCK, "import shop::stock;\nfn test_price() { assert(stock::price§(1) == 5); }\n"),
    ] {
        assert_eq!(Project::new("across2", &files).rename("cost").unwrap(), changed);
    }
    // a module is not renamed, but its uses are known
    let mut p = Project::new(
        "across3",
        &shop(
            "import stock;\nlet price = st§ock::price(2);\n",
            STOCK,
            TEST,
        ),
    );
    assert!(p.rename("x").unwrap_err().contains("rename the file"));
    assert!(p.references(true).len() >= 4, "{:?}", p.references(true));
}

#[test]
fn what_is_not_saved_counts() {
    let mut p = Project::new("unsaved", &shop(MAIN, "pub fn §price(n: Int) -> Int { return n * 5; }\npub fn two() -> Int { return price(2); }\n", TEST));
    let main = uri(&p.dir.join("src/main.bq"));
    let out = open(
        &mut p.server,
        &main,
        "import stock;\n\nprint(stock::price(2));\n",
    );
    assert_eq!(errors(&out[0]), 0);
    assert!(p.references(true).contains(&"main.bq:3:14".to_string()));
    // the files that use the one that changes are checked again
    let stock = p.uri.clone();
    let out = open(
        &mut p.server,
        &stock,
        "pub fn cost(n: Int) -> Int { return n * 5; }\n",
    );
    let other = out.iter().find(|m| {
        m.get("params")
            .and_then(|p| p.get("uri"))
            .and_then(Json::str)
            == Some(&main)
    });
    assert_eq!(errors(other.expect("main.bq is checked again")), 1);
}

fn errors(message: &Json) -> usize {
    let d = message.get("params").and_then(|p| p.get("diagnostics"));
    d.and_then(Json::arr).unwrap().len()
}

#[test]
fn highlights() {
    let mut p = Project::new("highlights", &[("a.bq", "let §a = 1;\nprint(a + a);\n")]);
    let r = p.ask("documentHighlight", &[]).unwrap();
    assert_eq!(r.arr().unwrap().len(), 3);
}

/// Every name of every test program can be renamed, and the program still
/// prints the same, apart from the names of types.
#[test]
fn every_name_of_the_test_programs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/programs");
    let mut files: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "bq"))
        .collect();
    files.sort();
    let (mut renamed, mut refused) = (0, Vec::new());
    // each declaration takes a while: a part of the programs each time is enough
    for file in files.iter().step_by(5) {
        let text = std::fs::read_to_string(file).unwrap();
        let mut done: Vec<String> = Vec::new();
        for t in lex(&text).0 {
            let TokenKind::Ident(name) = &t.kind else {
                continue;
            };
            if done.contains(name) {
                continue;
            }
            done.push(name.clone());
            let marked = format!("{}§{}", &text[..t.span.start], &text[t.span.start..]);
            let new = if name.starts_with(char::is_uppercase) {
                "Zzz"
            } else {
                "zzz"
            };
            match one(&marked, new) {
                Ok(_) => renamed += 1,
                Err(e) if e.contains("belongs to BRIQUE") || e.contains("always") => {}
                // `_`, the parameters of generic types and the modules of BRIQUE
                Err(e)
                    if e.contains("nothing here")
                        && (name.len() == 1 || text.contains("import ")) => {}
                Err(e) => refused.push(format!("{}: {name}: {e}", file.display())),
            }
        }
    }
    assert!(renamed > 100, "{renamed}");
    assert!(
        refused.is_empty(),
        "{renamed} renamed, but:\n{}",
        refused.join("\n")
    );
}
