//! Hover, definitions, completion, outline and formatting, asked as an editor
//! does. `§` marks the cursor in the sources.

use std::path::{Path, PathBuf};

use brique_lexer::{lex, TokenKind};
use brique_lsp::{Json, Server};

const URI: &str = "file:///nonexistent/a.bq";

fn position(text: &str, at: usize) -> Json {
    let (line, character) = brique_lsp::position(text, at);
    Json::obj([
        ("line", Json::int(line)),
        ("character", Json::int(character)),
    ])
}

fn send(s: &mut Server, id: Option<usize>, method: &str, params: Json) -> Vec<Json> {
    let mut m = vec![
        ("method".to_string(), Json::text(method)),
        ("params".to_string(), params),
    ];
    if let Some(id) = id {
        m.push(("id".to_string(), Json::int(id)));
    }
    s.handle(&Json::Obj(m))
}

fn open(uri: &str, text: &str) -> Server {
    let mut s = Server::new();
    let document = Json::obj([("uri", Json::text(uri)), ("text", Json::text(text))]);
    send(
        &mut s,
        None,
        "textDocument/didOpen",
        Json::obj([("textDocument", document)]),
    );
    s
}

fn ask(s: &mut Server, uri: &str, method: &str, position: Json) -> Json {
    let params = Json::obj([
        ("textDocument", Json::obj([("uri", Json::text(uri))])),
        ("position", position),
    ]);
    let reply = send(s, Some(1), &format!("textDocument/{method}"), params);
    reply[0].get("result").expect("an answer").clone()
}

fn at_cursor(method: &str, marked: &str) -> (String, Json) {
    let at = marked.find('§').expect("a cursor");
    let text = marked.replace('§', "");
    let r = ask(&mut open(URI, &text), URI, method, position(&text, at));
    (text, r)
}

fn hover(marked: &str) -> String {
    let (_, r) = at_cursor("hover", marked);
    let value = r.get("contents").and_then(|c| c.get("value"));
    value.and_then(Json::str).unwrap_or("").to_string()
}

fn number(j: &Json, path: &[&str]) -> usize {
    let mut j = j;
    for k in path {
        j = j.get(k).unwrap_or_else(|| panic!("no `{k}` in {j:?}"));
    }
    match j {
        Json::Num(n) => *n as usize,
        _ => panic!("not a number: {j:?}"),
    }
}

/// Line (from 1) and column (from 1) that the definition leads to.
fn definition(marked: &str) -> Option<(usize, usize)> {
    let (_, r) = at_cursor("definition", marked);
    (r != Json::Null).then(|| {
        assert_eq!(r.get("uri").and_then(Json::str), Some(URI));
        (
            number(&r, &["range", "start", "line"]) + 1,
            number(&r, &["range", "start", "character"]) + 1,
        )
    })
}

fn labels(marked: &str) -> Vec<String> {
    let (_, r) = at_cursor("completion", marked);
    let list = r.arr().unwrap_or(&[]).iter();
    list.map(|c| c.get("label").unwrap().str().unwrap().to_string())
        .collect()
}

const SHAPES: &str = "\
/// A place.
struct Point {
    x: Int,
    y: Int,
}

impl Point {
    /// How far it is.
    fn far(self, from: Point) -> Int {
        return abs(self.x - from.x);
    }
    fn zero() -> Point {
        return Point { x: 0, y: 0 };
    }
}

trait Named {
    fn name(self) -> String;
    fn hello(self) -> String {
        return \"hello {self.name()}\";
    }
}

impl Named for Point {
    fn name(self) -> String {
        return \"point\";
    }
}

enum Shape {
    Dot(Point),
    Empty,
}

const LIMIT: Int = 10;
";

fn with(rest: &str) -> String {
    format!("{SHAPES}{rest}")
}

#[test]
fn hover_shows_types_and_documentation() {
    assert_eq!(
        hover("let xs§ = [1, 2];\n"),
        "```brique\nlet xs: List<Int>\n```"
    );
    assert!(hover("var n = 1.5;\nn§ = 2.0;\n").contains("var n: Float"));
    let h = hover(&with("let p = Point { x: 1, y: 2 };\nprint(p.f§ar(p));\n"));
    assert!(h.contains("fn far(self, from: Point) -> Int\n```"), "{h}");
    assert!(h.ends_with("How far it is."), "{h}");
    let h = hover(&with("let p: Po§int = Point::zero();\n"));
    assert!(h.contains("struct Point {\n    x: Int,"), "{h}");
    assert!(h.ends_with("A place."), "{h}");
    let h = hover(&with("print(Point::zero().x§);\n"));
    assert!(h.contains("x: Int  // of Point"), "{h}");
    assert!(hover("print(sq§rt(2.0));\n").contains("Square root"));
    assert!(hover("let x: Li§st<Int> = [];\n").contains("List<T>"));
    assert!(hover("print(map([1], |n§| n + 1));\n").contains("n: Int"));
    assert!(hover("for c§ in chars(\"ab\") { print(c); }\n").contains("c: Char"));
    assert!(hover("let a = 1;\nprint(\"é {a§}\");\n").contains("let a: Int"));
    let some = "match parse_int(\"1\") { Ok(v) => print(v§), Err(e) => print(e) }\n";
    assert!(hover(some).contains("v: Int"));
    let generic = "fn first<T>(xs: List<T>) -> T { return x§s[0]; }\nprint(first([1]));\n";
    assert!(hover(generic).contains("xs: List<T>"));
    assert_eq!(hover("print(1);§\n"), "");
}

#[test]
fn definitions_follow_scopes() {
    assert_eq!(definition("let a = 1;\nprint(§a);\n"), Some((1, 5)));
    let shadow = "let a = 1;\nif true {\n    let a = \"x\";\n    print(a§);\n}\n";
    assert_eq!(definition(shadow), Some((3, 9)));
    let after = "let a = 1;\nif true {\n    let a = \"x\";\n}\nprint(a§);\n";
    assert_eq!(definition(after), Some((1, 5)));
    let global = "var n = 1;\nfn f() -> Int { return n§; }\nprint(f());\n";
    assert_eq!(definition(global), Some((1, 5)));
    // a variable that holds a function, and one that does not
    let holds = "fn f(n: Int) -> Int { return n; }\nfn g(f: fn(Int) -> Int) { print(f§(1)); }\n";
    assert_eq!(definition(holds), Some((2, 6)));
    let other = "fn f(n: Int) -> Int { return n; }\nfn g(f: Int) { print(f§(1)); }\n";
    assert_eq!(definition(other), Some((1, 4)));
    assert_eq!(definition("print§(1);\n"), None);
}

#[test]
fn definitions_of_members() {
    let d = |rest: &str| definition(&with(rest)).map(|(line, _)| line);
    assert_eq!(d("let p = Point { x§: 1, y: 2 };\n"), Some(3));
    assert_eq!(d("var p = Point::zero();\np.y§ = 3;\n"), Some(4));
    assert_eq!(d("print(Point::ze§ro());\n"), Some(12));
    assert_eq!(d("print(Point::zero().na§me());\n"), Some(25));
    // the default method of the trait
    assert_eq!(d("print(Point::zero().hel§lo());\n"), Some(19));
    assert_eq!(d("let s = Shape::Emp§ty;\n"), Some(32));
    assert_eq!(d("fn f<T: Named>(t: T) { print(t.nam§e()); }\n"), Some(18));
    assert_eq!(d("print(LIM§IT);\n"), Some(35));
    let nested =
        "struct Line { from: Point }\nvar l = Line { from: Point::zero() };\nl.from.y§ = 2;\n";
    assert_eq!(d(nested), Some(4));
    let pattern =
        "match Shape::Empty { Shape::Dot(Point { y§, .. }) => print(y), _ => print(0) }\n";
    assert_eq!(d(pattern), Some(4));
}

#[test]
fn completion_of_members() {
    // in the middle of writing, closed or not
    for rest in [
        "let p = Point::zero();\np.§",
        "let p = Point::zero();\np.fa§\nprint(1);\n",
        "let p = Point::zero();\nprint(p.§",
        "let p = Point::zero();\nprint(p.§)",
        "let p = Point::zero();\nprint([p.§])\nprint(1);\n",
        "let p = Point::zero();\nprint(\"{p.§}\")\n",
        "let p = Point::zero();\nif (p.§)\n",
        "fn f(p: Point) {\n    print(p.§)\n}\n",
        "let p = Point::zero();\nprint(p.§);\n",
        "let p = Point::zero();\nprint(\"{p.§}\");\n",
        "let p = Point::zero();\nif p.§\n",
        "let p = Point::zero();\nprint([p.x, max(1, p.§\nlet z = 2;\n",
        "print(Point::zero().§);\n",
    ] {
        let l = labels(&with(rest));
        assert_eq!(l, ["x", "y", "far", "name", "hello"], "{rest}");
    }
    let bounded = "fn f<T: Named>(t: T) {\n    t.§\n}\n";
    assert_eq!(labels(&with(bounded)), ["name", "hello"]);
    assert_eq!(labels("let t = (1, \"a\");\nprint(t.§);\n"), ["0", "1"]);
    assert_eq!(labels(&with("let s = Shape::§;\n")), ["Dot", "Empty"]);
    assert_eq!(
        labels(&with("let s = Point::§;\n")),
        ["far", "zero", "name", "hello"]
    );
    assert_eq!(
        labels("let r: Option<Int> = Option::§;\n"),
        ["Some", "None"]
    );
    assert!(labels("let n = 1;\nn.§\n").is_empty());
}

#[test]
fn completion_of_names() {
    let body = "fn f(size: Int) {\n    let inside = 1;\n    if true { let hidden = 2; }\n    §\n    let later = 3;\n}\nvar shared = 1;\n";
    let l = labels(body);
    for name in ["size", "inside", "shared", "f", "print", "while", "List"] {
        assert!(l.iter().any(|x| x == name), "{name}: {l:?}");
    }
    for name in ["hidden", "later"] {
        assert!(!l.iter().any(|x| x == name), "{name}");
    }
    assert!(labels("print(map([1], |num| nu§").contains(&"num".to_string()));
    // nothing in comments, texts, numbers, ranges and imports
    for none in [
        "// a§\n",
        "/* a§ */\n",
        "print(\"a§\");\n",
        "print(1§);\n",
        "import a§;\n",
    ] {
        assert!(labels(none).is_empty(), "{none}");
    }
    // but a quote in a character starts no text
    assert!(!labels("let q = '\"';\n§\n").is_empty());
    assert!(labels("let a = 1;\nfor i in 0..§ { }\n").contains(&"a".to_string()));
}

#[test]
fn a_single_colon_offers_nothing() {
    let text = "let a:";
    let mut s = open(URI, text);
    let params = Json::obj([
        ("textDocument", Json::obj([("uri", Json::text(URI))])),
        ("position", position(text, text.len())),
        (
            "context",
            Json::obj([("triggerCharacter", Json::text(":"))]),
        ),
    ]);
    let r = send(&mut s, Some(1), "textDocument/completion", params);
    assert_eq!(r[0].get("result"), Some(&Json::Null));
}

#[test]
fn outline_and_formatting() {
    let mut s = open(URI, &with("let  p=1;\n"));
    let r = ask(&mut s, URI, "documentSymbol", Json::Null);
    let names: Vec<&str> = r
        .arr()
        .unwrap()
        .iter()
        .map(|s| s.get("name").unwrap().str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Point",
            "Point.far",
            "Point.zero",
            "Named",
            "Point.name",
            "Shape",
            "LIMIT",
            "p"
        ]
    );
    let fields = r.arr().unwrap()[0].get("children").unwrap();
    assert_eq!(fields.arr().unwrap().len(), 2);

    let format = |s: &mut Server| ask(s, URI, "formatting", Json::Null);
    let edits = format(&mut s);
    let new = edits.arr().unwrap()[0].get("newText").unwrap();
    assert!(new.str().unwrap().ends_with("let p = 1;\n"));
    assert_eq!(format(&mut open(URI, "let a = 1;\r\n")), Json::Arr(vec![]));
    let edits = format(&mut open(URI, "let a=1;\r\n"));
    let new = edits.arr().unwrap()[0].get("newText").unwrap();
    assert_eq!(new.str(), Some("let a = 1;\r\n"));
    assert_eq!(format(&mut open(URI, "let = ;\n")), Json::Null);
}

fn uri_of(path: &Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    format!("file://{}{}", if p.starts_with('/') { "" } else { "/" }, p)
}

#[test]
fn modules_are_followed_from_any_file() {
    let dir = std::env::temp_dir().join(format!("brique lsp {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("geo")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "tools.bq",
        "/// Twice.\npub fn double(n: Int) -> Int { return n * 2; }\nfn hidden() { }\n",
    );
    write(
        "geo/shapes.bq",
        "import tools;\npub struct P { x: Int }\npub fn f() -> Int { return tools::double(1); }\n",
    );

    let main = dir.join("main.bq");
    let text = "import tools;\nimport geo::shapes;\nprint(tools::double(2));\nlet p = shapes::P { x: 1 };\nprint(p.x);\n";
    let uri = uri_of(&main);
    let mut s = open(&uri, text);
    let mut to = |word: &str, method: &str| {
        let at = text.find(word).unwrap() + 1;
        ask(&mut s, &uri, method, position(text, at))
    };
    let d = to("double", "definition");
    let target = d.get("uri").unwrap().str().unwrap();
    assert!(target.ends_with("/tools.bq"), "{target}");
    assert!(target.contains("brique%20lsp%20"), "{target}");
    assert_eq!(number(&d, &["range", "start", "line"]), 1);
    assert_eq!(number(&d, &["range", "start", "character"]), 7);
    let h = to("double", "hover");
    let h = h.get("contents").unwrap().get("value").unwrap();
    assert!(h.str().unwrap().contains("Twice."));
    let d = to("tools::", "definition");
    assert!(d.get("uri").unwrap().str().unwrap().ends_with("/tools.bq"));
    assert_eq!(number(&d, &["range", "start", "line"]), 0);
    let d = to("P {", "definition");
    assert_eq!(number(&d, &["range", "start", "line"]), 1);

    let writing = "import tools;\nprint(tools::);\n";
    let mut s = open(&uri, writing);
    let at = position(writing, writing.find("::").unwrap() + 2);
    let c = ask(&mut s, &uri, "completion", at);
    let c = c.arr().unwrap();
    assert_eq!(c.len(), 1); // the private one is not offered
    assert_eq!(c[0].get("label").and_then(Json::str), Some("double"));

    // a module in a folder imports from the folder of the entry file
    let shapes = dir.join("geo/shapes.bq");
    let text = std::fs::read_to_string(&shapes).unwrap();
    assert_eq!(brique_lsp::diagnostics_for(&uri_of(&shapes), &text), []);
    let _ = std::fs::remove_dir_all(&dir);
}

fn programs(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            programs(&p, out);
        } else if p.extension().is_some_and(|e| e == "bq") {
            out.push(p);
        }
    }
}

#[test]
fn every_name_of_the_test_programs_leads_somewhere() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let root = std::path::absolute(root).unwrap();
    let mut files = Vec::new();
    programs(&root.join("programs"), &mut files);
    programs(&root.join("projects"), &mut files);
    let (mut names, mut lost) = (0, Vec::new());
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let uri = uri_of(&f);
        let mut s = open(&uri, &text);
        let (tokens, _) = lex(&text);
        let mut importing = false;
        for t in &tokens {
            importing |= t.kind == TokenKind::Import;
            importing &= t.kind != TokenKind::Semi;
            let TokenKind::Ident(name) = &t.kind else {
                continue;
            };
            // `_`, type parameters, and `extern`, which is no keyword
            if importing
                || name == "_"
                || name == "extern"
                || name.len() == 1 && name.to_uppercase() == *name
            {
                continue;
            }
            names += 1;
            if ask(&mut s, &uri, "hover", position(&text, t.span.start)) == Json::Null {
                let (line, _) = brique_lsp::position(&text, t.span.start);
                lost.push(format!("{}:{}: {name}", f.display(), line + 1));
            }
        }
    }
    assert!(names > 5000, "only {names} names");
    assert!(
        lost.is_empty(),
        "{} of {names}:\n{}",
        lost.len(),
        lost.join("\n")
    );
}

#[test]
fn the_type_json() {
    let variants = ["Null", "Bool", "Int", "Float", "Text", "List", "Object"];
    assert_eq!(labels("let j = Json::§;\n"), variants);
    assert_eq!(
        labels("let j: Js§\n")
            .iter()
            .filter(|l| *l == "Json")
            .count(),
        1
    );
    assert!(hover("let j: Js§on = Json::Null;\n").contains("JSON value"));
    assert!(hover("let j = Json::In§t(1);\n").contains("Json::Int(Int)"));
    let arm =
        "let j = Json::Null;\nmatch j {\n    Json::Te§xt(t) => { print(t); }\n    _ => {}\n}\n";
    assert!(hover(arm).contains("Json::Text(String)"));
    // one of the program is an ordinary type
    let own = "enum Json {\n    Mine,\n}\nlet j = Json::§;\n";
    assert_eq!(labels(own), ["Mine"]);
}

#[test]
fn every_builtin_function_is_described() {
    for name in brique_semantics::builtin_functions() {
        let h = hover(&format!("{name}§(1);\n"));
        assert!(h.contains(name), "{name}");
    }
}

/// Sources cut and mixed at random, as while typing: no question may crash.
#[test]
fn broken_sources_are_survived() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/programs");
    let mut files = Vec::new();
    programs(&root, &mut files);
    files.sort();
    let texts: Vec<String> = files
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap())
        .collect();
    let rounds = std::env::var("BRIQUE_LSP_ROUNDS").map_or(150, |n| n.parse().unwrap());
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut random = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n.max(1) as u64) as usize
    };
    let boundary = |t: &str, mut i: usize| {
        while !t.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    for _ in 0..rounds {
        let (a, b) = (&texts[random(texts.len())], &texts[random(texts.len())]);
        let start = boundary(a, random(a.len()));
        let end = boundary(a, (start + random(12)).min(a.len()));
        let from = boundary(b, random(b.len()));
        let to = boundary(b, (from + random(30)).min(b.len())).max(from);
        let end = end.max(start);
        let text = format!("{}{}{}", &a[..start], &b[from..to], &a[end..]);
        let mut s = open(URI, &text);
        for at in [start, boundary(&text, random(text.len()))] {
            for method in ["hover", "definition", "completion"] {
                ask(&mut s, URI, method, position(&text, at));
            }
        }
        ask(&mut s, URI, "documentSymbol", Json::Null);
        ask(&mut s, URI, "formatting", Json::Null);
    }
}
