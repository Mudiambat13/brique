//! `brique debug`, used as an editor does.

use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use brique_lsp::{read_message, write_message, Json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Editor {
    child: Child,
    to: ChildStdin,
    from: Receiver<Json>,
    sent: usize,
    /// Events that came while something else was expected.
    events: Vec<Json>,
    /// What the program and the debugger wrote.
    console: String,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text<'j>(j: &'j Json, path: &[&str]) -> &'j str {
    let found = path.iter().try_fold(j, |j, k| j.get(k));
    found.and_then(Json::str).unwrap_or("")
}

fn number(j: &Json, key: &str) -> usize {
    match j.get(key) {
        Some(Json::Num(n)) => *n as usize,
        _ => panic!("no number `{key}` in {j:?}"),
    }
}

fn texts(all: &[&str]) -> Json {
    Json::Arr(all.iter().map(|t| Json::text(t)).collect())
}

impl Editor {
    fn open() -> Editor {
        let mut child = Command::new(env!("CARGO_BIN_EXE_brique"))
            .arg("debug")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let (sender, from) = channel();
        std::thread::spawn(move || {
            while let Ok(Some(Ok(m))) = read_message(&mut out) {
                if sender.send(m).is_err() {
                    return;
                }
            }
        });
        let mut e = Editor {
            to: child.stdin.take().unwrap(),
            child,
            from,
            sent: 0,
            events: Vec::new(),
            console: String::new(),
        };
        e.ask("initialize", Json::obj([])).unwrap();
        e
    }

    /// Ready for breakpoints.
    fn launch(program: PathBuf, more: Vec<(&str, Json)>) -> Editor {
        let mut e = Editor::open();
        e.try_launch(program, more).unwrap();
        e.wait("initialized");
        e
    }

    fn try_launch(&mut self, program: PathBuf, more: Vec<(&str, Json)>) -> Result<Json, String> {
        let mut all = vec![("program", Json::text(&program.to_string_lossy()))];
        all.extend(more);
        let all = all.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        self.ask("launch", Json::Obj(all))
    }

    fn message(&mut self) -> Json {
        let wait = Duration::from_secs(60);
        let m = self.from.recv_timeout(wait).expect("the debugger answers");
        if text(&m, &["event"]) == "output" {
            self.console.push_str(text(&m, &["body", "output"]));
        }
        m
    }

    fn ask(&mut self, command: &str, arguments: Json) -> Result<Json, String> {
        self.sent += 1;
        let request = Json::obj([
            ("seq", Json::int(self.sent)),
            ("type", Json::text("request")),
            ("command", Json::text(command)),
            ("arguments", arguments),
        ]);
        write_message(&mut self.to, &request).unwrap();
        loop {
            let m = self.message();
            if text(&m, &["type"]) == "event" {
                self.events.push(m);
                continue;
            }
            assert_eq!(number(&m, "request_seq"), self.sent);
            return match m.get("success") {
                Some(Json::Bool(true)) => Ok(m.get("body").cloned().unwrap()),
                _ => Err(text(&m, &["message"]).to_string()),
            };
        }
    }

    /// The body of the next event of this name.
    fn wait(&mut self, event: &str) -> Json {
        loop {
            let m = if self.events.is_empty() {
                self.message()
            } else {
                self.events.remove(0)
            };
            if text(&m, &["event"]) == event {
                return m.get("body").cloned().unwrap();
            }
        }
    }

    /// Breakpoints in a file; gives the lines they have.
    fn breakpoints(&mut self, file: &str, lines: &[usize]) -> Vec<Option<usize>> {
        let path = root().join("tests/debug").join(file);
        let lines = lines.iter().map(|l| Json::obj([("line", Json::int(*l))]));
        let arguments = Json::obj([
            (
                "source",
                Json::obj([("path", Json::text(&path.to_string_lossy()))]),
            ),
            ("breakpoints", Json::Arr(lines.collect())),
        ]);
        let all = self.ask("setBreakpoints", arguments).unwrap();
        let all = all.get("breakpoints").and_then(Json::arr).unwrap();
        all.iter()
            .map(|b| (b.get("verified") == Some(&Json::Bool(true))).then(|| number(b, "line")))
            .collect()
    }

    /// One breakpoint with a condition; gives what the debugger says of it.
    fn breakpoint_if(&mut self, file: &std::path::Path, line: usize, condition: &str) -> Json {
        let breakpoint = Json::obj([
            ("line", Json::int(line)),
            ("condition", Json::text(condition)),
        ]);
        let source = Json::obj([("path", Json::text(&file.to_string_lossy()))]);
        let arguments = Json::obj([
            ("source", source),
            ("breakpoints", Json::Arr(vec![breakpoint])),
        ]);
        let all = self.ask("setBreakpoints", arguments).unwrap();
        all.get("breakpoints").and_then(Json::arr).unwrap()[0].clone()
    }

    fn start(&mut self) {
        self.ask("configurationDone", Json::obj([])).unwrap();
    }

    /// Why the program stopped, and the calls in progress.
    fn stopped(&mut self) -> String {
        let reason = self.wait("stopped");
        let calls = self.ask("stackTrace", Json::obj([("threadId", Json::int(1))]));
        let calls = calls.unwrap();
        let calls = calls.get("stackFrames").and_then(Json::arr).unwrap();
        let calls: Vec<String> = calls
            .iter()
            .map(|f| format!("{}:{}", text(f, &["name"]), number(f, "line")))
            .collect();
        format!("{} {}", text(&reason, &["reason"]), calls.join(" "))
    }

    /// Go on, then [`Editor::stopped`].
    fn go(&mut self, how: &str) -> String {
        self.ask(how, Json::obj([("threadId", Json::int(1))]))
            .unwrap();
        self.stopped()
    }

    fn inside(&mut self, reference: usize) -> Vec<Json> {
        let arguments = Json::obj([("variablesReference", Json::int(reference))]);
        let all = self.ask("variables", arguments).unwrap();
        all.get("variables").and_then(Json::arr).unwrap().to_vec()
    }

    /// `Scope: a = 1, b = 2; ...` for a call, the latest being 1.
    fn variables(&mut self, frame: usize) -> String {
        let scopes = self.ask("scopes", Json::obj([("frameId", Json::int(frame))]));
        let scopes = scopes.unwrap();
        let mut all = Vec::new();
        for s in scopes.get("scopes").and_then(Json::arr).unwrap() {
            let values: Vec<String> = self
                .inside(number(s, "variablesReference"))
                .iter()
                .map(|v| format!("{} = {}", text(v, &["name"]), text(v, &["value"])))
                .collect();
            all.push(format!("{}: {}", text(s, &["name"]), values.join(", ")));
        }
        all.join("; ")
    }

    fn evaluate(&mut self, expression: &str) -> Result<Json, String> {
        let arguments = [
            ("expression", Json::text(expression)),
            ("frameId", Json::int(1)),
            ("context", Json::text("repl")),
        ];
        self.ask("evaluate", Json::obj(arguments))
    }

    fn value(&mut self, expression: &str) -> String {
        match self.evaluate(expression) {
            Ok(v) => text(&v, &["result"]).to_string(),
            Err(e) => e,
        }
    }

    /// The program ends with this code.
    fn ends(&mut self, code: usize) {
        assert_eq!(number(&self.wait("exited"), "exitCode"), code);
        self.wait("terminated");
        self.ask("disconnect", Json::obj([])).unwrap();
        assert!(self.child.wait().unwrap().success());
    }
}

fn example(more: Vec<(&str, Json)>) -> Editor {
    Editor::launch(root().join("tests/debug/main.bq"), more)
}

/// A program of its own, in a new folder.
fn written(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("brique-debug-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.bq");
    std::fs::write(&file, source).unwrap();
    file
}

#[test]
fn breakpoints_steps_and_variables() {
    let mut e = example(vec![("stopOnEntry", Json::Bool(true))]);
    // on a comment, it goes to the next statement; after the end, nowhere
    assert_eq!(
        e.breakpoints("main.bq", &[1, 18, 99]),
        [Some(4), Some(18), None]
    );
    assert_eq!(e.breakpoints("util.bq", &[9]), [Some(9)]);
    assert_eq!(e.breakpoints("nothing.bq", &[1]), [None]);
    e.breakpoints("main.bq", &[19]);
    e.start();
    assert_eq!(e.stopped(), "entry main:4");
    // at each turn of the loop
    assert_eq!(e.go("continue"), "breakpoint util::total:9 main:15");
    assert_eq!(e.go("continue"), "breakpoint util::total:9 main:15");
    let items = r#"[Item { name: "brick", price: 2.5 }, Item { name: "sand", price: 10.0 }]"#;
    let sand = r#"Item { name: "sand", price: 10.0 }"#;
    assert_eq!(
        e.variables(1),
        format!("Local: items = {items}, sum = 2.5, item = {sand}; Top level: count = 0")
    );
    assert_eq!(e.variables(2), format!("Local: count = 0, items = {items}"));
    assert_eq!(e.go("next"), "step util::total:8 main:15");
    assert_eq!(e.go("next"), "step util::total:11 main:15");
    assert_eq!(e.go("next"), "step main:16");
    assert!(e.console.ends_with("12.5\n"), "{}", e.console);
    // into the closure, and out of it
    assert_eq!(e.go("stepIn"), "step closure:16 main:16");
    assert_eq!(e.variables(1), "Local: x = 1; Top level: count = 0");
    assert_eq!(e.go("stepOut"), "step main:17");
    // the breakpoint is at 19, in an arm
    assert_eq!(e.go("continue"), "breakpoint main:19");
    assert!(e
        .variables(1)
        .ends_with("doubled = [2, 4, 6], p = 1, q = \"two\", n = 5"));
    assert_eq!(e.go("stepIn"), "step bump:7 main:19");
    assert_eq!(e.go("stepOut"), "step main:22");
    assert_eq!(e.value("count"), "2");
    assert_eq!(e.go("next"), "step main:23");
}

#[test]
fn values_open_and_can_be_asked() {
    let mut e = example(vec![]);
    e.breakpoints("main.bq", &[23]);
    e.start();
    assert_eq!(e.stopped(), "breakpoint main:23");
    for (asked, answer) in [
        ("items[1].name", "\"sand\""),
        (" count ; ", "2"),
        ("stock[\"a\"][0].price", "2.5"),
        ("stock[\"z\"]", "there is no key \"z\""),
        ("items[2]", "index 2 is out of range for a list of length 2"),
        ("items[1].colour", "Item has no field `colour`"),
        ("nothing", "there is no variable `nothing` here"),
    ] {
        assert_eq!(e.value(asked), answer, "{asked}");
    }
    for wrong in ["", "items[", "items[\"]", "bump(1)", "é[", "."] {
        assert!(e.evaluate(wrong).is_err(), "{wrong}");
    }
    for (asked, answer) in [
        ("count + 1", "3"),
        ("count * 10 - 1 == 19 && !false", "true"),
        ("items[count - 1].price / 4.0", "2.5"),
        ("items[0].price > 2.0 || items[9].price > 0.0", "true"),
        ("len(items) + len(\"été\")", "5"),
        ("contains(stock, \"a\")", "true"),
        ("contains(doubled, 5)", "false"),
        ("contains(items[0].name, \"ric\")", "true"),
        ("q + \"!\"", "\"two!\""),
        ("\"{p} and {q}\" // both", "\"1 and two\""),
        ("(p, q) == (1, \"two\")", "true"),
        ("-count % 3", "-2"),
        // the rules of the language
        ("count + 1.5", "`+` does not work on Int and Float"),
        ("count && true", "`&&` does not work on Int"),
        ("count / 0", "division by zero"),
        ("9223372036854775807 + 1", "the number is too large"),
        ("1; 2", "only one expression can be written here"),
        (
            "bump(1)",
            "`bump` cannot be called here: only `len` and `contains` can",
        ),
    ] {
        assert_eq!(e.value(asked), answer, "{asked}");
    }
    assert_eq!(e.value("count"), "2");
    // opened little by little, as in the panel
    let stock = e.evaluate("stock").unwrap();
    assert_eq!(text(&stock, &["type"]), "Map, 2 elements");
    let lists = e.inside(number(&stock, "variablesReference"));
    assert_eq!(text(&lists[0], &["evaluateName"]), "stock[\"a\"]");
    assert_eq!(number(&lists[1], "variablesReference"), 0);
    let items = e.inside(number(&lists[0], "variablesReference"));
    let brick = e.inside(number(&items[0], "variablesReference"));
    assert_eq!(text(&brick[1], &["evaluateName"]), "stock[\"a\"][0].price");
    assert_eq!(text(&brick[1], &["type"]), "Float");
}

#[test]
fn breakpoints_with_conditions() {
    let src = "enum Size {
    Small,
    Other(Int),
}
struct Item {
    price: Int,
    weight: UInt,
    size: Size,
    note: Option<String>,
}
fn check(i: Item) {
    print(i.price);
}
for n in 1..6 {
    var size = Size::Other(n);
    if n == 2 { size = Size::Small; }
    var note: Option<String> = None;
    if n == 4 { note = Some(\"last\"); }
    check(Item { price: n * 500, weight: to_uint(n), size: size, note: note });
}
";
    let file = written("conditions", src);
    // the prices at which the program stops
    let prices = |condition: &str| {
        let mut e = Editor::launch(file.clone(), vec![]);
        let b = e.breakpoint_if(&file, 12, condition);
        assert_eq!(b.get("verified"), Some(&Json::Bool(true)), "{b:?}");
        e.start();
        let mut prices = Vec::new();
        loop {
            let m = if e.events.is_empty() {
                e.message()
            } else {
                e.events.remove(0)
            };
            match text(&m, &["event"]) {
                "terminated" => return (prices.join(" "), e.console.clone()),
                "stopped" => {
                    assert_eq!(text(&m, &["body", "reason"]), "breakpoint");
                    prices.push(e.value("i.price"));
                    e.ask("continue", Json::obj([])).unwrap();
                }
                _ => {}
            }
        }
    };
    for (condition, want) in [
        ("", "500 1000 1500 2000 2500"),
        ("i.price > 1000", "1500 2000 2500"),
        ("i.price > 1000 && i.price < 2500;", "1500 2000"),
        ("i.weight >= 4", "2000 2500"),
        ("i.size == Size::Small", "1000"),
        ("i.size == Size::Other(3)", "1500"),
        ("i.note == Some(\"last\")", "2000"),
        ("i.note != None", "2000"),
        ("false", ""),
    ] {
        assert_eq!(prices(condition).0, want, "{condition}");
    }
    // one that means nothing stops the program, and says why
    for (condition, why) in [
        ("i.colour == 1", "Item has no field `colour`"),
        ("i.price", "must be a Bool, not Int"),
        ("j > 1", "there is no variable `j` here"),
    ] {
        let (stops, console) = prices(condition);
        assert_eq!(stops, "500 1000 1500 2000 2500", "{condition}");
        assert!(console.contains(why), "{console}");
    }
    // and one that is not correct is refused at once
    let mut e = Editor::launch(file.clone(), vec![]);
    for (condition, why) in [
        ("i.price >", "expected expression"),
        ("check(i)", "cannot be called"),
        ("i.price = 3", "condition: "),
    ] {
        let b = e.breakpoint_if(&file, 12, condition);
        assert_eq!(b.get("verified"), Some(&Json::Bool(false)), "{b:?}");
        assert!(text(&b, &["message"]).contains(why), "{b:?}");
    }
    e.start();
    e.ends(0);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn reads_lines_and_stops_on_errors() {
    let mut e = example(vec![]);
    e.start();
    // the program asks; the answer is written in the console
    while !e.console.contains("waits for a line") {
        let m = e.message();
        e.events.push(m);
    }
    assert!(e.console.contains("name?\n"), "{}", e.console);
    assert!(e.ask("stackTrace", Json::obj([])).is_err());
    assert_eq!(e.value("Ada"), "");
    assert_eq!(e.stopped(), "exception main:26");
    assert!(e.console.ends_with("hello Ada\n"), "{}", e.console);
    let why = e.ask("exceptionInfo", Json::obj([])).unwrap();
    assert!(text(&why, &["description"]).contains("index 3"), "{why:?}");
    assert_eq!(e.value("doubled"), "[2, 4, 6]");
    e.ask("continue", Json::obj([])).unwrap();
    e.ends(3);
    assert!(e.console.contains("runtime error: "));
}

#[test]
fn a_program_without_end_can_be_paused() {
    let src = "var n = 0;\nwhile true {\n    n += 1;\n    if n < 0 { break; }\n}\n";
    let file = written("pause", src);
    let mut e = Editor::launch(file.clone(), vec![]);
    e.start();
    std::thread::sleep(Duration::from_millis(50));
    e.ask("pause", Json::obj([])).unwrap();
    assert!(e.stopped().starts_with("pause main:"));
    assert_ne!(e.value("n"), "0");
    // and left while it runs
    e.ask("continue", Json::obj([])).unwrap();
    e.ask("disconnect", Json::obj([])).unwrap();
    assert!(e.child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_step_stays_in_its_task() {
    let src = "async fn work(n: Int) -> Int {
    yield_now();
    let m = n * 2;
    return m;
}
let a = work(1);
let b = work(2);
yield_now();
print(await a + await b);
print(\"end\");
";
    let file = written("tasks", src);
    let mut e = Editor::launch(file.clone(), vec![("stopOnEntry", Json::Bool(true))]);
    e.start();
    assert_eq!(e.stopped(), "entry main:6");
    for line in [7, 8, 9, 10] {
        assert_eq!(e.go("next"), format!("step main:{line}"));
    }
    e.ask("continue", Json::obj([])).unwrap();
    e.ends(0);
    assert_eq!(e.console, "6\nend\n");
    // from the last line of a task to whatever runs next
    let mut e = Editor::launch(file.clone(), vec![("stopOnEntry", Json::Bool(true))]);
    e.start();
    e.stopped();
    e.go("next");
    e.go("next");
    assert_eq!(e.go("stepIn"), "step work:2");
    assert_eq!(e.value("n"), "1");
    assert_eq!(e.go("next"), "step work:3");
    assert_eq!(e.go("next"), "step work:4");
    assert_eq!(e.go("next"), "step work:3");
    assert_eq!(e.value("n"), "2");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn what_the_editor_gives_to_the_program() {
    let src = "print(args());\nprint(is_ok(list_dir(\".\")));\nprint(file_exists(\"main.bq\"));\nexit(7);\n";
    let file = written("options", src);
    let dir = file.parent().unwrap().to_path_buf();
    let more = |allow: &[&str]| {
        vec![
            ("cwd", Json::text(&dir.to_string_lossy())),
            ("args", texts(&["a", "b c"])),
            ("allow", texts(allow)),
        ]
    };
    let mut e = Editor::launch(file.clone(), more(&["fs"]));
    e.start();
    e.ends(7);
    assert_eq!(e.console, "[\"a\", \"b c\"]\ntrue\ntrue\n");
    // without the permission
    let mut e = Editor::launch(file.clone(), more(&[]));
    e.start();
    assert_eq!(e.stopped(), "exception main:2");
    let mut e = Editor::open();
    let why = e.try_launch(file.clone(), more(&["files"])).unwrap_err();
    assert!(why.contains("`files`"), "{why}");
    // without the debugger: neither breakpoint nor stop
    let plain = vec![
        ("noDebug", Json::Bool(true)),
        ("stopOnEntry", Json::Bool(true)),
    ];
    let mut e = Editor::launch(file.clone(), plain);
    e.start();
    e.ends(3);
    // Windows keeps the folder of a program that still runs
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn programs_that_cannot_start() {
    let file = written("wrong", "let x: Int = \"a\";\n");
    let mut e = Editor::open();
    let why = e.try_launch(file.clone(), vec![]).unwrap_err();
    assert!(why.contains("debug console"), "{why}");
    assert!(e.console.contains("mismatched types"), "{}", e.console);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
    assert!(e.try_launch(file, vec![]).is_err());
    assert!(e.ask("attach", Json::obj([])).is_err());
    assert!(e.ask("nonsense", Json::obj([])).is_err());
    assert!(e.ask("setBreakpoints", Json::obj([])).is_err());
    // something that is not a message does not stop it
    e.to.write_all(b"Content-Length: 3\r\n\r\n{x}").unwrap();
    assert!(e.ask("threads", Json::obj([])).is_ok());
    // a folder with a project: its entry
    let shop = root().join("examples/shop");
    assert!(e.try_launch(shop, vec![]).is_ok());
}

/// Every test program gives under the debugger, line by line, what it gives
/// without it.
#[test]
fn watched_programs_do_the_same() {
    let dir = root().join("tests/programs");
    let mut tried = 0;
    for f in std::fs::read_dir(dir).unwrap() {
        let path = f.unwrap().path();
        let expected = path.with_extension("expected");
        let source = std::fs::read_to_string(&path).unwrap_or_default();
        if path.extension().is_none_or(|e| e != "bq") || source.contains("read_line") {
            continue;
        }
        let Ok(want) = std::fs::read_to_string(&expected) else {
            continue;
        };
        tried += 1;
        // one that measures time would see the steps
        let step = tried % 2 == 0 && !source.contains("sleep(");
        let dir = path.parent().unwrap().to_string_lossy().into_owned();
        let mut more = vec![("allow", texts(&["fs"])), ("cwd", Json::text(&dir))];
        more.push(("stopOnEntry", Json::Bool(step)));
        let mut e = Editor::launch(path.clone(), more);
        e.start();
        let mut steps = 0;
        loop {
            let m = if e.events.is_empty() {
                e.message()
            } else {
                e.events.remove(0)
            };
            match text(&m, &["event"]) {
                "terminated" => break,
                "stopped" => {
                    e.variables(1);
                    steps += 1;
                    let how = if steps < 300 { "stepIn" } else { "continue" };
                    e.ask(how, Json::obj([])).unwrap();
                }
                _ => {}
            }
        }
        assert_eq!(e.console, want.replace("\r\n", "\n"), "{}", path.display());
    }
    assert!(tried > 40, "{tried}");
}
