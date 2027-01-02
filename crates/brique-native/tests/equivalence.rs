//! The native backend must behave exactly like the VM on every
//! program: same output, same run-time error (message, function, line).

use brique_compiler::{check, compile_verified};
use brique_diagnostics::SourceFile;
use brique_native::NativeError;
use brique_vm::{run, Limits};

fn vm(file: &SourceFile) -> Result<String, String> {
    let module = compile_verified(file).map_err(|_| "compile error".to_string())?;
    let mut out = Vec::new();
    let r = run(&module, &mut out, Limits::default());
    let text = String::from_utf8_lossy(&out).into_owned();
    match r {
        Ok(()) => Ok(text),
        Err(e) => Err(format!("{text}<<{e}>>")),
    }
}

/// `None` when the program is refused.
fn native(file: &SourceFile) -> Option<Result<String, String>> {
    let hir = check(file).ok()?;
    let mut out = Vec::new();
    let r = brique_native::run(&hir, file, &mut out, Limits::default());
    let text = String::from_utf8_lossy(&out).into_owned();
    match r {
        Ok(()) => Some(Ok(text)),
        Err(NativeError::Unsupported(_)) => None,
        Err(NativeError::Runtime(e)) => Some(Err(format!("{text}<<{e}>>"))),
        Err(e) => panic!("backend failure: {e}"),
    }
}

fn both(src: &str) -> (Result<String, String>, Result<String, String>) {
    let file = SourceFile::new("t.bq", src);
    let n = native(&file).unwrap_or_else(|| panic!("unexpectedly unsupported:\n{src}"));
    (vm(&file), n)
}

#[test]
fn scalars_loops_and_functions() {
    let src = r#"
fn fib(n: Int) -> Int {
    if n < 2 { return n; }
    return fib(n - 1) + fib(n - 2);
}
fn gcd(a: Int, b: Int) -> Int {
    var x = a;
    var y = b;
    while y != 0 {
        let t = x % y;
        x = y;
        y = t;
    }
    return x;
}
fn hyp(a: Float, b: Float) -> Float { return a * a + b * b; }
print(fib(20));
print(gcd(48, 18));
print(hyp(3.0, 4.0));
print(10 / 3);
print(-7 % 3);
print(7.5 % 2.0);
print(1.0 / 0.0);
print(0.0 / 0.0);
print(to_float(3) / 2.0);
print(to_int(-2.9));
print(true && !false || false);
print("hello");
var i = 0;
var s = 0;
loop {
    i += 1;
    if i > 100 { break; }
    if i % 2 == 0 { continue; }
    s += i;
}
print(s);
print(1 < 2);
print(2.0 >= 3.0);
"#;
    let (a, b) = both(src);
    assert_eq!(a, b);
    assert!(a.unwrap().starts_with("6765\n6\n25.0\n3\n-1\n1.5\n"));
}

#[test]
fn runtime_errors_match_the_vm() {
    for src in [
        "print(1);\nprint(9223372036854775807 + 1);\n",
        "var a = 9223372036854775807;\nvar b = 1;\nprint(a + b);\n",
        "var a = 0 - 9223372036854775807 - 1;\nprint(a - 1);\n",
        "var a = 9223372036854775807;\nvar b = 2;\nprint(a * b);\n",
        "var z = 0;\nprint(1 / z);\n",
        "var z = 0;\nprint(1 % z);\n",
        "var m = 0 - 9223372036854775807 - 1;\nvar d = 0 - 1;\nprint(m / d);\n",
        "var m = 0 - 9223372036854775807 - 1;\nvar d = 0 - 1;\nprint(m % d);\n",
        "var m = 0 - 9223372036854775807 - 1;\nprint(-m);\n",
        "var f = 0.0 / 0.0;\nprint(to_int(f));\n",
        "var f = 1.0e30;\nprint(to_int(f));\n",
        "fn f(n: Int) -> Int {\n    return n + 9223372036854775807;\n}\nprint(f(1));\n",
        "fn r(n: Int) -> Int {\n    return r(n + 1);\n}\nprint(r(0));\n",
    ] {
        let (a, b) = both(src);
        assert!(a.is_err(), "{src}");
        assert_eq!(a, b, "{src}");
    }
}

#[test]
fn strings_match_the_vm() {
    let src = r#"
fn greet(name: String) -> String { return "hello, " + name + "!"; }
let a = greet("world");
print(a);
print(a == "hello, world!");
print(a != a);
var s = "x";
var i = 0;
while i < 5 {
    s = s + s;
    i += 1;
}
print(s == "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx");
print("" + "");
print("é" + "ü");
"#;
    let (a, b) = both(src);
    assert_eq!(a, b);
    assert!(a.unwrap().starts_with("hello, world!\ntrue\nfalse\n"));
}

#[test]
fn string_length_limit_matches_the_vm() {
    let src = "var s = \"abcdefgh\";\nvar i = 0;\nwhile i < 40 {\n    s = s + s;\n    i += 1;\n}\nprint(1);\n";
    let (a, b) = both(src);
    assert!(a.as_ref().unwrap_err().contains("string exceeds the limit"));
    assert_eq!(a, b);
}

#[test]
fn deep_recursion_below_the_limit_works() {
    let src = "fn d(n: Int) -> Int {\n    if n == 0 { return 0; }\n    return 1 + d(n - 1);\n}\nprint(d(9000));\n";
    // Run on a small stack like a test thread, to prove frames are cheap.
    let (a, b) = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || both(src))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(a, b);
    assert_eq!(a.unwrap(), "9000\n");
}

#[test]
fn deep_recursion_of_a_large_function_works() {
    let lets: String = (0..400).map(|i| format!("let v{i} = n * {i};\n")).collect();
    let sum: String = (0..400).map(|i| format!("r += v{i} % 2;\n")).collect();
    let (a, b) = both(&format!(
        "fn f(n: Int) -> Int {{\nif n == 0 {{ return 0; }}\n{lets}var r = f(n - 1);\n{sum}return r % 1000;\n}}\nprint(f(9000));\n"
    ));
    assert_eq!(a, b);
    assert!(a.is_ok());
}

/// Both engines with the same limits: output, and error if any.
fn with_limits(src: &str, limits: Limits) -> [(String, Option<brique_vm::RuntimeError>); 2] {
    let file = SourceFile::new("t.bq", src);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let vm = run(&compile_verified(&file).unwrap(), &mut a, limits).err();
    let native = match brique_native::run(&check(&file).unwrap(), &file, &mut b, limits) {
        Ok(()) => None,
        Err(NativeError::Runtime(e)) => Some(e),
        Err(e) => panic!("{src}: {e}"),
    };
    [
        (String::from_utf8(a).unwrap(), vm),
        (String::from_utf8(b).unwrap(), native),
    ]
}

#[test]
fn task_limits_match_the_vm() {
    let limits = Limits {
        max_call_depth: 50,
        max_tasks: 4,
        max_total_frames: 80,
        ..Limits::default()
    };
    let one = "async fn one() -> Int {\n    yield_now();\n    return 1;\n}\n";
    let deep = "fn deep(n: Int) {\n    if n == 0 {\n        yield_now();\n        return;\n    }\n    deep(n - 1);\n}\nasync fn go(n: Int) {\n    deep(n);\n}\n";
    for (rest, message) in [
        (
            "print(await one() + await one());\none();\none();\none();\n",
            "",
        ),
        ("one();\none();\none();\none();\n", "too many tasks"),
        ("await go(45);\n", ""),
        ("await go(60);\n", "limit is 50 nested calls"),
        (
            "let a = go(45);\nlet b = go(45);\nawait a;\nawait b;\n",
            "across tasks (limit is 80)",
        ),
    ] {
        let src = format!("{one}{deep}{rest}");
        let [vm, native] = with_limits(&src, limits);
        assert_eq!(vm, native, "{src}");
        let said = vm.1.map_or(String::new(), |e| e.message);
        assert!(
            said.contains(message) && said.is_empty() == message.is_empty(),
            "{said}"
        );
    }
}

#[test]
fn a_task_cannot_use_more_than_its_stack() {
    let lets: String = (0..1200)
        .map(|i| format!("let v{i} = n * {i} + {i};\n"))
        .collect();
    let sum: String = (0..1200)
        .map(|i| format!("r = (r + v{i}) % 1000;\n"))
        .collect();
    let src = format!(
        "fn f(n: Int) -> Int {{\nif n == 0 {{ return 0; }}\n{lets}var r = f(n - 1);\n{sum}return r;\n}}\nasync fn t(n: Int) -> Int {{\nreturn f(n);\n}}\nprint(await t(1000));\nprint(await t(9500));\n"
    );
    let [vm, native] = with_limits(&src, Limits::default());
    assert_eq!(native.0, vm.0[..native.0.len()]);
    // the frames of this function are about 10 KB; the VM keeps them elsewhere
    let e = native.1.unwrap();
    assert_eq!(e.kind, brique_vm::RuntimeErrorKind::CallDepthExceeded);
}

#[cfg(unix)]
#[test]
fn c_functions_match_the_vm() {
    let src = "extern fn labs(n: Int) -> Int;\nextern fn abs(n: Int32) -> Int32;\nextern fn atof_nothing(x: Float) -> Float;\nasync fn t(n: Int) -> Int {\n    yield_now();\n    return labs(n);\n}\nprint(labs(-9000000000));\nprint(abs(-7));\nprint(map([-1, 2], labs));\nprint(await t(-5));\n";
    let limits = |allow_ffi| Limits {
        allow_ffi,
        ..Limits::default()
    };
    let [vm, native] = with_limits(src, limits(true));
    assert_eq!(vm, native);
    assert_eq!(native, ("9000000000\n7\n[1, 2]\n5\n".to_string(), None));
    let [vm, native] = with_limits(src, limits(false));
    assert_eq!(vm, native);
    assert!(native.1.unwrap().message.contains("--allow-ffi"));
    let missing = format!("{src}atof_nothing(1.0);\n");
    let [vm, native] = with_limits(&missing, limits(true));
    assert_eq!(vm, native);
    assert!(native.1.unwrap().message.contains("cannot find"));
}

#[test]
fn collection_limits_match_the_vm() {
    let limits = Limits {
        max_collection_len: 3,
        max_string_len: 8,
        ..Limits::default()
    };
    for src in [
        "var xs = [1, 2];\nwhile true { push(xs, 0); }\n",
        "print([1, 2, 3, 4]);\n",
        "var m = {1: 1};\nvar i = 0;\nwhile true { m[i] = i; i += 1; }\n",
        "print({1, 2, 3, 4});\n",
        "print(range(0, 4));\n",
        "print(\"{[1, 2, 3]}\");\n",
    ] {
        let file = SourceFile::new("t.bq", src);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        let vm = run(&compile_verified(&file).unwrap(), &mut a, limits).unwrap_err();
        match brique_native::run(&check(&file).unwrap(), &file, &mut b, limits) {
            Err(NativeError::Runtime(e)) => assert_eq!(e, vm, "{src}"),
            other => panic!("{src}: {other:?}"),
        }
        assert_eq!(a, b);
    }
}

#[test]
fn files_need_permission() {
    let src = "print(file_exists(\"/\"));\n";
    let (a, b) = both(src);
    assert!(a.as_ref().unwrap_err().contains("--allow-fs"));
    assert_eq!(a, b);
}

#[test]
fn step_limit_stops_an_endless_loop() {
    let file = SourceFile::new("t.bq", "loop { }\n");
    let hir = check(&file).unwrap();
    let mut out = Vec::new();
    let limits = Limits {
        max_steps: 1000,
        ..Limits::default()
    };
    let e = match brique_native::run(&hir, &file, &mut out, limits) {
        Err(NativeError::Runtime(e)) => e,
        other => panic!("{other:?}"),
    };
    assert_eq!(e.kind, brique_vm::RuntimeErrorKind::StepLimitExceeded);
}

#[test]
fn whole_corpus_agrees() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let mut compared = 0;
    for dir in ["programs", "runtime"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "bq") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let mut file = SourceFile::new(path.display().to_string(), text);
            brique_compiler::add_libraries(&mut file);
            let n = native(&file).unwrap_or_else(|| panic!("refused: {}", path.display()));
            assert_eq!(vm(&file), n, "{}", path.display());
            compared += 1;
        }
    }
    assert!(compared >= 50, "only {compared} programs compared");
}
