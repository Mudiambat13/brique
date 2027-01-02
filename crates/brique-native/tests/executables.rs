//! Executables made by `build` must behave exactly like the VM: same output,
//! same error, same exit code. They are really linked and run here.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::Duration;

use brique_compiler::{check, compile_verified};
use brique_diagnostics::SourceFile;
use brique_native::{build, NativeError, Options};
use brique_vm::{run, Limits};

/// Runs a program that was just built. On Linux, another test that starts a
/// process meanwhile can still hold the file open for writing, for an instant.
fn ran(command: &mut Command) -> Output {
    for _ in 0..50 {
        match command.output() {
            Err(e) if e.kind() == ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done.unwrap(),
        }
    }
    command.output().unwrap()
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("brique-exe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Standard output, standard error, exit code.
type Ran = (String, String, i32);

fn vm(file: &SourceFile) -> Ran {
    let module = compile_verified(file).unwrap();
    let mut out = Vec::new();
    let r = run(&module, &mut out, Limits::default());
    let text = String::from_utf8(out).unwrap();
    match r {
        Ok(()) => (text, String::new(), 0),
        Err(e) => (text, format!("{e}\n"), 3),
    }
}

/// `None` when the program does not compile.
fn executable(dir: &Dir, file: &SourceFile, release: bool) -> Option<Ran> {
    let hir = check(file).ok()?;
    let exe = dir
        .0
        .join(format!("program{}", std::env::consts::EXE_SUFFIX));
    let options = Options {
        release,
        allow_fs: false,
        allow_ffi: false,
        ..Options::default()
    };
    match build(&hir, file, &exe, options) {
        Err(NativeError::Unsupported(_)) => return None,
        r => r.unwrap(),
    }
    let o = ran(Command::new(&exe).env_clear());
    Some((
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
        o.status.code().unwrap_or(-1),
    ))
}

fn same(dir: &Dir, src: &str) -> Ran {
    let file = SourceFile::new("t.bq", src);
    let want = vm(&file);
    for release in [false, true] {
        let got = executable(dir, &file, release).expect("in the native subset");
        assert_eq!(got, want, "release: {release}\n{src}");
    }
    want
}

#[test]
fn whole_corpus_agrees() {
    let dir = Dir::new("corpus");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let mut compared = 0;
    for folder in ["programs", "runtime"] {
        for entry in std::fs::read_dir(root.join(folder)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "bq") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let file = SourceFile::new(path.display().to_string(), text);
            for release in [false, true] {
                if let Some(got) = executable(&dir, &file, release) {
                    assert_eq!(got, vm(&file), "{}", path.display());
                    compared += 1;
                }
            }
        }
    }
    assert!(compared >= 100, "only {compared} executables compared");
}

#[test]
fn text_numbers_and_errors() {
    let dir = Dir::new("values");
    let (out, _, code) = same(
        &dir,
        "fn hi(n: String) -> String { return \"é {n}\\n\"; }\nprint(hi(\"\"));\nprint(1.0 / 3.0);\nprint(7.5 % 2.0);\nprint(\"{1}{true}{2.5}\");\nprint(\"\" == \"a\");\nprint(to_int(-2.9));\n",
    );
    assert_eq!(code, 0);
    assert!(out.starts_with("é \n\n0.3333333333333333\n1.5\n"), "{out}");
    let (out, err, code) = same(
        &dir,
        "fn div(a: Int, b: Int) -> Int {\n    return a / b;\n}\nprint(\"before\");\nprint(div(1, 0));\nprint(\"after\");\n",
    );
    assert_eq!((out.as_str(), code), ("before\n", 3));
    assert_eq!(err, "runtime error: division by zero (in `div`, line 2)\n");
    same(&dir, "assert(1 > 2, \"no\");\n");
    same(&dir, "print(to_int(1.0e30));\n");
    same(&dir, "");
}

#[test]
fn deep_calls_of_large_functions_have_room() {
    let dir = Dir::new("stack");
    // four hundred variables that live across the call
    let lets: String = (0..400).map(|i| format!("let v{i} = n * {i};\n")).collect();
    let sum: String = (0..400).map(|i| format!("r += v{i} % 2;\n")).collect();
    let src = format!(
        "fn f(n: Int) -> Int {{\nif n == 0 {{ return 0; }}\n{lets}var r = f(n - 1);\n{sum}return r % 1000;\n}}\nprint(f(9000));\n"
    );
    assert_eq!(same(&dir, &src).2, 0);
    let (_, err, code) = same(&dir, &src.replace("9000", "20000"));
    assert!(code == 3 && err.contains("call stack too deep"), "{err}");
}

#[test]
fn an_executable_has_no_instruction_limit() {
    let dir = Dir::new("steps");
    let src = "var i = 0;\nwhile i < 1100000000 { i += 1; }\nprint(i);\n";
    let file = SourceFile::new("t.bq", src);
    let got = executable(&dir, &file, true).unwrap();
    assert_eq!(got, ("1100000000\n".into(), String::new(), 0));
}

#[cfg(target_os = "linux")] // where `ulimit -v` works
#[test]
fn text_made_in_a_loop_is_freed() {
    // two gigabytes of text in all: this needs the memory to be given back
    let dir = Dir::new("memory");
    let src = "var s = \"0123456789abcdef\";\nvar i = 0;\nwhile i < 16 { s = s + s; i += 1; }\nvar n = 0;\nfor k in 0..2000 { let t = s + \"{k}\"; let l = [t]; n += len(l) + len(t); }\nprint(n);\n";
    let file = SourceFile::new("t.bq", src);
    let hir = check(&file).unwrap();
    let exe = dir
        .0
        .join(format!("program{}", std::env::consts::EXE_SUFFIX));
    build(&hir, &file, &exe, Options::default()).unwrap();
    let o = Command::new("sh")
        .args(["-c", "ulimit -v 1200000; exec \"$0\""])
        .arg(&exe)
        .output()
        .unwrap();
    assert_eq!(vm(&file).0, String::from_utf8(o.stdout).unwrap());
    assert!(o.status.success());
}

#[test]
fn files_need_a_permission_given_when_building() {
    let dir = Dir::new("files");
    let file = SourceFile::new("t.bq", "print(file_exists(\"/\"));\n");
    let hir = check(&file).unwrap();
    let exe = dir
        .0
        .join(format!("program{}", std::env::consts::EXE_SUFFIX));
    for allow_fs in [false, true] {
        let options = Options {
            release: false,
            allow_fs,
            allow_ffi: false,
            ..Options::default()
        };
        build(&hir, &file, &exe, options).unwrap();
        let o = ran(&mut Command::new(&exe));
        assert_eq!(o.status.success(), allow_fs);
        assert_eq!(o.stdout == b"true\n", allow_fs);
    }
}

#[test]
fn c_functions_need_a_permission_given_when_building() {
    let dir = Dir::new("c");
    let file = SourceFile::new(
        "t.bq",
        // `long` has 32 bits on Windows, whose programs export no C functions
        if cfg!(windows) {
            "extern \"msvcrt.dll\" fn _abs64(n: Int) -> Int;\nextern \"msvcrt.dll\" fn no_such_symbol(n: Int);\nprint(_abs64(-3));\nno_such_symbol(1);\n"
        } else {
            "extern fn labs(n: Int) -> Int;\nextern fn no_such_symbol(n: Int);\nprint(labs(-3));\nno_such_symbol(1);\n"
        },
    );
    let hir = check(&file).unwrap();
    let exe = dir
        .0
        .join(format!("program{}", std::env::consts::EXE_SUFFIX));
    for allow_ffi in [false, true] {
        let options = Options {
            release: allow_ffi,
            allow_fs: false,
            allow_ffi,
            ..Options::default()
        };
        build(&hir, &file, &exe, options).unwrap();
        let o = ran(&mut Command::new(&exe));
        assert_eq!(o.status.code(), Some(3));
        assert_eq!(o.stdout == b"3\n", allow_ffi);
        let said = String::from_utf8(o.stderr).unwrap();
        let expected = if allow_ffi {
            "cannot find `no_such_symbol`"
        } else {
            "refused: foreign calls are disabled"
        };
        assert!(said.contains(expected), "{said}");
    }
}
