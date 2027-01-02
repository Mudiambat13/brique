//! End-to-end tests: run the real `brique` binary against fixture programs.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn brique() -> Command {
    Command::new(env!("CARGO_BIN_EXE_brique"))
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixtures(dir: &str) -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(root().join("tests").join(dir))
        .expect("fixture dir exists")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "bq"))
        .collect();
    v.sort();
    assert!(!v.is_empty(), "no fixtures in {dir}");
    v
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn marker(path: &Path, key: &str) -> String {
    let first = fs::read_to_string(path).unwrap();
    let first = first.lines().next().unwrap_or_default().to_string();
    first
        .strip_prefix(&format!("// {key}: "))
        .unwrap_or_else(|| panic!("{} must start with `// {key}: ...`", path.display()))
        .to_string()
}

#[test]
fn valid_programs_produce_expected_output() {
    for p in fixtures("programs") {
        let expected = fs::read_to_string(p.with_extension("expected")).unwrap();
        let out = brique().arg("run").arg(&p).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}: {}",
            p.display(),
            stderr(&out)
        );
        assert_eq!(stdout(&out), expected, "{}", p.display());
    }
}

#[test]
fn invalid_programs_are_rejected_with_the_expected_diagnostic() {
    for p in fixtures("invalid") {
        let want = marker(&p, "error");
        for cmd in ["run", "check"] {
            let out = brique().arg(cmd).arg(&p).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{cmd} {}", p.display());
            assert_eq!(stdout(&out), "", "no program output for invalid code");
            let err = stderr(&out);
            assert!(
                err.contains(&want),
                "{}: expected `{want}` in:\n{err}",
                p.display()
            );
            assert!(err.contains("-->"), "diagnostic has a location:\n{err}");
        }
    }
}

#[test]
fn runtime_errors_exit_3_and_keep_prior_output() {
    for p in fixtures("runtime") {
        let want = marker(&p, "runtime-error");
        // some fixtures fail inside a file operation
        let out = brique()
            .args(["run", "--allow-fs"])
            .arg(&p)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(3), "{}", p.display());
        let err = stderr(&out);
        assert!(err.contains(&want), "{}: {err}", p.display());
        assert!(err.contains("line "), "runtime errors name a line: {err}");
    }
    let p = root().join("tests/runtime/division_by_zero.bq");
    let out = brique().arg("run").arg(&p).output().unwrap();
    assert_eq!(
        stdout(&out),
        "before\n",
        "output before the error is preserved"
    );
}

#[test]
fn diagnostics_show_line_column_and_caret() {
    let p = root().join("tests/invalid/type_mismatch_annotation.bq");
    let err = stderr(&brique().arg("check").arg(&p).output().unwrap());
    assert!(err.contains(":2:14"), "{err}");
    assert!(err.contains("2 | let x: Int = \"no\";"), "{err}");
    assert!(err.contains("^^^^"), "{err}");
    assert!(err.contains("aborting due to 1 previous error"), "{err}");
}

#[test]
fn multiple_errors_are_reported_in_one_run() {
    let dir = tempdir("multi");
    let f = dir.join("m.bq");
    fs::write(&f, "let a: Int = true;\nlet b: Bool = 1;\nprint(zzz);\n").unwrap();
    let err = stderr(&brique().arg("check").arg(&f).output().unwrap());
    assert!(err.contains("aborting due to 3 previous errors"), "{err}");
}

#[test]
fn check_succeeds_on_valid_code() {
    let p = root().join("examples/hello.bq");
    let out = brique().arg("check").arg(&p).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(stdout(&out).contains("no errors"));
}

#[test]
fn compile_then_run_bytecode() {
    let dir = tempdir("compile");
    let bbc = dir.join("hello.bbc");
    let src = root().join("examples/hello.bq");
    let out = brique()
        .arg("compile")
        .arg(&src)
        .arg("-o")
        .arg(&bbc)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let bytes = fs::read(&bbc).unwrap();
    assert_eq!(&bytes[..4], b"BQBC");

    let run = brique().arg("run").arg(&bbc).output().unwrap();
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "BRIQUE\n42\nLanguage successfully executed\n");
}

#[test]
fn compile_defaults_output_next_to_input() {
    let dir = tempdir("default_out");
    let src = dir.join("prog.bq");
    fs::write(&src, "print(1);\n").unwrap();
    let out = brique().arg("compile").arg(&src).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(dir.join("prog.bbc").exists());
}

#[test]
fn malformed_bytecode_is_rejected_with_exit_5() {
    let dir = tempdir("badbbc");
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty.bbc", vec![]),
        ("garbage.bbc", b"this is not bytecode at all".to_vec()),
        ("magic_only.bbc", b"BQBC".to_vec()),
    ];
    for (name, bytes) in cases {
        let f = dir.join(name);
        fs::write(&f, bytes).unwrap();
        let out = brique().arg("run").arg(&f).output().unwrap();
        assert_eq!(out.status.code(), Some(5), "{name}: {}", stderr(&out));
        assert_eq!(stdout(&out), "");
    }

    // Structurally valid container whose code fails verification: PUSH_INT is
    // truncated. Build it from a real module so the header stays correct.
    let src = dir.join("ok.bq");
    fs::write(&src, "print(1);\n").unwrap();
    let bbc = dir.join("ok.bbc");
    assert_eq!(
        brique()
            .arg("compile")
            .arg(&src)
            .arg("-o")
            .arg(&bbc)
            .status()
            .unwrap()
            .code(),
        Some(0)
    );
    let mut bytes = fs::read(&bbc).unwrap();
    // Truncated file
    let truncated = dir.join("truncated.bbc");
    fs::write(&truncated, &bytes[..bytes.len() - 3]).unwrap();
    let out = brique().arg("run").arg(&truncated).output().unwrap();
    assert_eq!(out.status.code(), Some(5));

    // Corrupt every byte after the header in turn: must never crash the CLI.
    let corrupt = dir.join("corrupt.bbc");
    for i in 8..bytes.len() {
        let orig = bytes[i];
        bytes[i] = orig ^ 0xA5;
        fs::write(&corrupt, &bytes).unwrap();
        let out = brique().arg("run").arg(&corrupt).output().unwrap();
        let code = out.status.code();
        assert!(
            matches!(code, Some(0) | Some(3) | Some(5)),
            "byte {i}: unexpected exit {code:?}: {}",
            stderr(&out)
        );
        bytes[i] = orig;
    }
}

#[test]
fn missing_and_non_utf8_files_exit_4() {
    let out = brique()
        .arg("run")
        .arg("/definitely/not/here.bq")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4));
    assert!(stderr(&out).contains("cannot read"));

    let dir = tempdir("utf8");
    let f = dir.join("bad.bq");
    fs::write(&f, [0xFF, 0xFE, 0x00]).unwrap();
    let out = brique().arg("run").arg(&f).output().unwrap();
    assert_eq!(out.status.code(), Some(4));
    assert!(stderr(&out).contains("UTF-8"));
}

#[test]
fn byte_order_mark_and_crlf_are_accepted() {
    let dir = tempdir("bom");
    let f = dir.join("bom.bq");
    fs::write(&f, "\u{feff}let a = 1;\r\nprint(a);\r\n").unwrap();
    let out = brique().arg("run").arg(&f).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stdout(&out), "1\n");
}

#[test]
fn version_and_help() {
    let out = brique().arg("version").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        stdout(&out).trim(),
        format!("brique {}", env!("CARGO_PKG_VERSION"))
    );

    for flag in ["help", "--help", "-h"] {
        let out = brique().arg(flag).output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        assert!(stdout(&out).contains("USAGE"));
    }
}

#[test]
fn max_steps_stops_infinite_loops_with_exit_3() {
    let dir = tempdir("steps");
    let f = dir.join("spin.bq");
    fs::write(&f, "print(\"start\");\nloop { }\n").unwrap();
    let out = brique()
        .args(["run", "--max-steps", "5000"])
        .arg(&f)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert_eq!(stdout(&out), "start\n");
    assert!(
        stderr(&out).contains("instruction limit of 5000"),
        "{}",
        stderr(&out)
    );

    // option may also follow the file
    let out = brique()
        .arg("run")
        .arg(&f)
        .args(["--max-steps", "100"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn bad_max_steps_values_are_usage_errors() {
    for bad in [
        vec!["--max-steps"],
        vec!["--max-steps", "0"],
        vec!["--max-steps", "abc"],
        vec!["--max-steps", "-5"],
    ] {
        let out = brique().arg("run").args(&bad).arg("x.bq").output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad:?}");
    }
    let out = brique().args(["run", "--bogus", "x.bq"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn loops_compile_to_bytecode_that_runs_identically() {
    let dir = tempdir("loopbbc");
    let src = root().join("tests/programs/loops.bq");
    let bbc = dir.join("loops.bbc");
    let c = brique()
        .arg("compile")
        .arg(&src)
        .arg("-o")
        .arg(&bbc)
        .output()
        .unwrap();
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let direct = brique().arg("run").arg(&src).output().unwrap();
    let via = brique().arg("run").arg(&bbc).output().unwrap();
    assert_eq!(stdout(&direct), stdout(&via));
    assert_eq!(
        stdout(&via),
        fs::read_to_string(root().join("tests/programs/loops.expected")).unwrap()
    );
}

#[test]
fn max_depth_limits_recursion() {
    let dir = tempdir("depth");
    let f = dir.join("rec.bq");
    fs::write(
        &f,
        "fn down(n: Int) -> Int { if n == 0 { return 0; } return down(n - 1); }\nprint(down(100));\n",
    )
    .unwrap();
    // 100 recursive calls + the first + main = 102 frames
    let ok = brique()
        .args(["run", "--max-depth", "102"])
        .arg(&f)
        .output()
        .unwrap();
    assert_eq!(ok.status.code(), Some(0), "{}", stderr(&ok));
    assert_eq!(stdout(&ok), "0\n");
    let bad = brique()
        .args(["run", "--max-depth", "101"])
        .arg(&f)
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(3));
    assert!(
        stderr(&bad).contains("call stack too deep"),
        "{}",
        stderr(&bad)
    );
    assert!(stderr(&bad).contains("in `down`"), "{}", stderr(&bad));
}

#[test]
fn bad_max_depth_values_are_usage_errors() {
    for bad in [
        vec!["--max-depth"],
        vec!["--max-depth", "0"],
        vec!["--max-depth", "x"],
    ] {
        let out = brique().arg("run").args(&bad).arg("x.bq").output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad:?}");
    }
}

#[test]
fn functions_survive_the_bytecode_round_trip() {
    let dir = tempdir("fnbbc");
    let src = root().join("tests/programs/functions.bq");
    let bbc = dir.join("functions.bbc");
    let c = brique()
        .arg("compile")
        .arg(&src)
        .arg("-o")
        .arg(&bbc)
        .output()
        .unwrap();
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let via = brique().arg("run").arg(&bbc).output().unwrap();
    assert_eq!(via.status.code(), Some(0), "{}", stderr(&via));
    assert_eq!(
        stdout(&via),
        fs::read_to_string(root().join("tests/programs/functions.expected")).unwrap()
    );
}

#[test]
fn old_format_version_is_rejected_with_a_clear_message() {
    let dir = tempdir("v1");
    let f = dir.join("old.bbc");
    // header of a version-1 file: magic, version 1, reserved 0, no constants, no functions
    let mut b = b"BQBC".to_vec();
    b.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    fs::write(&f, b).unwrap();
    let out = brique().arg("run").arg(&f).output().unwrap();
    assert_eq!(out.status.code(), Some(5));
    assert!(
        stderr(&out).contains("unsupported bytecode format version 1"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn calls_with_a_wrong_argument_count_in_bytecode_are_rejected_not_executed() {
    // Compile a real program, then corrupt every byte: every outcome must be a
    // clean exit (0 run, 3 runtime error, 5 rejected), never a crash.
    let dir = tempdir("fncorrupt");
    let src = dir.join("p.bq");
    fs::write(
        &src,
        "fn f(a: Int, b: Int) -> Int { return a - b; }\nprint(f(5, 2));\n",
    )
    .unwrap();
    let bbc = dir.join("p.bbc");
    assert_eq!(
        brique()
            .arg("compile")
            .arg(&src)
            .arg("-o")
            .arg(&bbc)
            .status()
            .unwrap()
            .code(),
        Some(0)
    );
    let mut bytes = fs::read(&bbc).unwrap();
    let corrupt = dir.join("c.bbc");
    for i in 8..bytes.len() {
        for flip in [0x01u8, 0x80, 0xFF] {
            let orig = bytes[i];
            bytes[i] = orig ^ flip;
            fs::write(&corrupt, &bytes).unwrap();
            let out = brique()
                .args(["run", "--max-steps", "10000"])
                .arg(&corrupt)
                .output()
                .unwrap();
            let code = out.status.code();
            assert!(
                matches!(code, Some(0) | Some(3) | Some(5)),
                "byte {i} ^ {flip:#x}: exit {code:?}: {}",
                stderr(&out)
            );
            bytes[i] = orig;
        }
    }
}

#[test]
fn usage_errors_exit_2() {
    for args in [
        vec![],
        vec!["frobnicate"],
        vec!["run"],
        vec!["run", "a.bq", "--bogus"],
        vec!["check"],
        vec!["compile"],
        vec!["compile", "a.bq", "--bogus"],
        vec!["compile", "a.bq", "-o"],
    ] {
        let out = brique().args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn hostile_inputs_do_not_crash_the_compiler() {
    let dir = tempdir("hostile");
    let cases = [
        (
            "deep_parens.bq",
            format!("print({}1{});", "(".repeat(50_000), ")".repeat(50_000)),
        ),
        (
            "long_chain.bq",
            format!("print({});", vec!["1"; 50_000].join("+")),
        ),
        ("deep_blocks.bq", "if true {".repeat(20_000)),
        ("garbage.bq", "@#$%^&*`~\\ \u{0} \u{1F4A5}".repeat(1000)),
    ];
    for (name, src) in cases {
        let f = dir.join(name);
        fs::write(&f, src).unwrap();
        let started = std::time::Instant::now();
        let out = brique().arg("check").arg(&f).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{name}: {}", stderr(&out));
        // Regression: error cascades once produced gigabytes of output.
        assert!(
            out.stderr.len() < 200_000,
            "{name}: {} bytes of diagnostics",
            out.stderr.len()
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "{name} took {:?}",
            started.elapsed()
        );
    }
}

#[test]
fn string_doubling_bomb_hits_the_limit_instead_of_exhausting_memory() {
    let dir = tempdir("bomb");
    let mut src = String::from("let s0 = \"xxxxxxxxxxxxxxxx\";\n");
    for i in 1..=40 {
        src.push_str(&format!("let s{i} = s{} + s{};\n", i - 1, i - 1));
    }
    src.push_str("print(s40);\n");
    let f = dir.join("bomb.bq");
    fs::write(&f, src).unwrap();
    let out = brique().arg("run").arg(&f).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(
        stderr(&out).contains("exceeds the limit"),
        "{}",
        stderr(&out)
    );
}

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("brique-cli-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn warnings_are_printed_but_do_not_fail_the_run() {
    let o = brique()
        .args(["run"])
        .arg(root().join("tests/warnings/unreachable_arm.bq"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(stdout(&o), "any\n");
    assert!(stderr(&o).contains("warning: unreachable `match` arm"));
    let o = brique()
        .args(["check"])
        .arg(root().join("tests/warnings/unreachable_arm.bq"))
        .output()
        .unwrap();
    assert!(o.status.success());
    assert!(stderr(&o).contains("warning: unreachable"));
}

#[test]
fn code_that_does_nothing_is_warned_about() {
    let o = brique()
        .args(["run"])
        .arg(root().join("tests/warnings/unused.bq"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(stdout(&o), "2\n2\n");
    let said = stderr(&o);
    for what in [
        "function `forgotten` is never used",
        "function `also_forgotten` is never used",
        "unreachable code",
        "variable `spare` is never read",
        "variable `counter` is never read",
        "variable `dropped` is never read",
        "variable `i` is never read",
    ] {
        assert!(said.contains(what), "{what}: {said}");
    }
    assert_eq!(said.matches("warning:").count(), 7, "{said}");
}

#[test]
fn cancelled_tasks() {
    let dir = new_dir("cancel");
    let slow = "async fn slow() -> Int { yield_now(); return 1; }\n";
    let awaited = format!(
        "{slow}async fn waiter(t: Task<Int>) -> Int {{ return await t; }}\n\
         let t = slow();\nlet w = waiter(t);\nyield_now();\n\
         print(cancel(t));\nprint(await w);\n"
    );
    let (out, err, code) = three_ways(&dir, &awaited, &[], &[]);
    assert_eq!((out.as_str(), code), ("true\n", 3));
    assert!(err.contains("the task was cancelled (in `waiter`"), "{err}");

    let itself = "var me: List<Task<Int>> = [];\n\
         async fn own() -> Int { print(\"in\"); cancel(me[0]); return 1; }\n\
         push(me, own());\nprint(await me[0]);\n";
    let (out, err, code) = three_ways(&dir, itself, &[], &[]);
    assert_eq!((out.as_str(), code), ("in\n", 3));
    assert!(err.contains("a task cannot cancel itself"), "{err}");

    // `attempt` can take the `await`, and holds nothing back afterwards
    let taken = format!(
        "var tasks: List<Task<Int>> = [];\n{slow}\
         for i in 0..200 {{\n\
             push(tasks, slow());\n\
             cancel(tasks[i]);\n\
             let got = attempt(|| await tasks[i]);\n\
             if is_ok(got) {{ print(got); }}\n\
         }}\n\
         print(attempt(|| await tasks[0]));\n"
    );
    let (out, err, code) = three_ways(&dir, &taken, &[], &[]);
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(out.starts_with("Err(\"the task was cancelled"), "{out}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_benchmarks_still_compile() {
    let mut seen = 0;
    for entry in fs::read_dir(root().join("benchmarks")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "bq") {
            continue;
        }
        assert!(path.with_extension("expected").exists(), "{path:?}");
        let o = brique().arg("check").arg(&path).output().unwrap();
        assert!(o.status.success(), "{}", stderr(&o));
        assert!(!stderr(&o).contains("warning:"), "{}", stderr(&o));
        seen += 1;
    }
    assert_eq!(seen, 7);
}

#[test]
fn a_test_returning_err_fails() {
    let dir = std::env::temp_dir().join(format!("brique_result_test_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.bq");
    fs::write(
        &file,
        "fn test_bad() -> Result<Unit, String> {\n    return Err(\"broken\");\n}\n\
         fn test_good() -> Result<Int, String> {\n    return Ok(1);\n}\n\
         async fn test_later() -> Result<Unit, String> {\n    return Err(\"later\");\n}\n",
    )
    .unwrap();
    let o = brique().arg("test").arg(&file).output().unwrap();
    assert!(!o.status.success());
    let text = format!("{}{}", stdout(&o), stderr(&o));
    assert!(text.contains("1 passed, 2 failed"), "{text}");
    assert!(text.contains("broken") && text.contains("later"), "{text}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_ignored_result_is_a_warning() {
    let o = brique()
        .arg("run")
        .arg(root().join("tests/warnings/unused_result.bq"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(stdout(&o), "after\n");
    assert!(stderr(&o).contains("warning: unused `Result`"));
}

#[test]
fn multi_file_projects_run_with_expected_output() {
    let dir = root().join("tests/projects");
    let mut n = 0;
    for entry in fs::read_dir(&dir).unwrap() {
        let project = entry.unwrap().path();
        if !project.is_dir() {
            continue;
        }
        let o = brique()
            .arg("run")
            .arg(project.join("main.bq"))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}: {}", project.display(), stderr(&o));
        let want = fs::read_to_string(project.join("expected")).unwrap();
        assert_eq!(stdout(&o), want, "{}", project.display());
        n += 1;
    }
    assert!(n >= 2, "expected at least two project fixtures");
}

#[test]
fn multi_file_errors_name_the_right_file() {
    let dir = root().join("tests/project_errors");
    for entry in fs::read_dir(&dir).unwrap() {
        let project = entry.unwrap().path();
        let main = project.join("main.bq");
        let want = marker(&main, "error");
        let o = brique().arg("run").arg(&main).output().unwrap();
        assert_eq!(o.status.code(), Some(1), "{}", project.display());
        assert!(
            stderr(&o).contains(&want),
            "{}: {}",
            project.display(),
            stderr(&o)
        );
    }
    // an error inside a module is reported against that module's file and line
    let o = brique()
        .arg("run")
        .arg(root().join("tests/project_errors/error_in_module/main.bq"))
        .output()
        .unwrap();
    let err = stderr(&o);
    assert!(err.contains("bad.bq:2:12"), "{err}");
    assert!(err.contains("2 |     return \"s\";"), "{err}");
}

#[test]
fn init_creates_a_project_that_runs_without_arguments() {
    let dir = std::env::temp_dir().join(format!("brique-init-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let o = brique().arg("init").arg(&dir).output().unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(dir.join("brique.toml").exists() && dir.join("src/main.bq").exists());
    for cmd in ["run", "check"] {
        let o = brique().arg(cmd).current_dir(&dir).output().unwrap();
        assert!(o.status.success(), "{cmd}: {}", stderr(&o));
    }
    let o = brique().arg("run").current_dir(&dir).output().unwrap();
    assert_eq!(stdout(&o), "Hello from BRIQUE\n");
    // a second `init` refuses to overwrite
    let o = brique().arg("init").arg(&dir).output().unwrap();
    assert_eq!(o.status.code(), Some(4));
    // a broken manifest is a usage error naming the problem
    fs::write(
        dir.join("brique.toml"),
        "[package]\nname = \"x\"\nbogus = \"1\"\n",
    )
    .unwrap();
    let o = brique().arg("run").current_dir(&dir).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("unknown key `bogus`"), "{}", stderr(&o));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn no_file_and_no_manifest_is_a_usage_error() {
    let dir = std::env::temp_dir().join(format!("brique-empty-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let o = brique().arg("run").current_dir(&dir).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("no `brique.toml`"));
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(feature = "native")]
#[test]
fn native_flag_matches_the_vm() {
    let dir = std::env::temp_dir().join(format!("brique-native-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let ok = dir.join("ok.bq");
    fs::write(
        &ok,
        "fn sq(n: Int) -> Int { return n * n; }\nprint(sq(12));\nprint(2.5 * 2.0);\n",
    )
    .unwrap();
    let vm = brique().arg("run").arg(&ok).output().unwrap();
    let nat = brique()
        .args(["run", "--native"])
        .arg(&ok)
        .output()
        .unwrap();
    assert_eq!(stdout(&vm), "144\n5.0\n");
    assert_eq!(stdout(&nat), stdout(&vm));
    assert_eq!(nat.status.code(), Some(0));

    // Same runtime error, same exit code.
    let bad = dir.join("bad.bq");
    fs::write(&bad, "var z = 0;\nprint(1);\nprint(5 / z);\n").unwrap();
    let vm = brique().arg("run").arg(&bad).output().unwrap();
    let nat = brique()
        .args(["run", "--native"])
        .arg(&bad)
        .output()
        .unwrap();
    assert_eq!(vm.status.code(), Some(3));
    assert_eq!(nat.status.code(), Some(3));
    assert_eq!(stdout(&nat), "1\n");
    assert_eq!(stderr(&nat), stderr(&vm));

    // Tasks run natively too.
    let tasks = dir.join("tasks.bq");
    fs::write(
        &tasks,
        "async fn f() { print(2); }\nprint(1);\nawait f();\n",
    )
    .unwrap();
    let nat = brique()
        .args(["run", "--native"])
        .arg(&tasks)
        .output()
        .unwrap();
    assert_eq!(nat.status.code(), Some(0));
    assert_eq!(stdout(&nat), "1\n2\n");

    // Bytecode cannot be run natively.
    let nat = brique()
        .args(["run", "--native", "x.bbc"])
        .output()
        .unwrap();
    assert_eq!(nat.status.code(), Some(2));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fmt_formats_checks_and_keeps_the_program_meaning() {
    let dir = std::env::temp_dir().join(format!("brique-fmt-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("a.bq");
    let messy = "fn  sq(n:Int)->Int{return n*n;}  // square\nprint( sq(7) );\n";
    fs::write(&f, messy).unwrap();
    let before = brique().arg("run").arg(&f).output().unwrap();

    let chk = brique().args(["fmt", "--check"]).arg(&f).output().unwrap();
    assert_eq!(chk.status.code(), Some(1));
    assert!(stdout(&chk).contains("would reformat"));
    assert_eq!(
        fs::read_to_string(&f).unwrap(),
        messy,
        "--check must not write"
    );

    let done = brique().arg("fmt").arg(&f).output().unwrap();
    assert_eq!(done.status.code(), Some(0));
    let text = fs::read_to_string(&f).unwrap();
    assert_eq!(
        text,
        "fn sq(n: Int) -> Int { return n * n; } // square\nprint(sq(7));\n"
    );
    let after = brique().arg("run").arg(&f).output().unwrap();
    assert_eq!(stdout(&before), stdout(&after));
    assert_eq!(stdout(&after), "49\n");

    let again = brique().args(["fmt", "--check"]).arg(&f).output().unwrap();
    assert_eq!(again.status.code(), Some(0));

    // A file that does not lex is reported and left alone.
    let bad = dir.join("bad.bq");
    fs::write(&bad, "let s = \"open;\n").unwrap();
    let r = brique().arg("fmt").arg(&bad).output().unwrap();
    assert_eq!(r.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&bad).unwrap(), "let s = \"open;\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_command_runs_files_with_the_fixture_conventions() {
    let dir = std::env::temp_dir().join(format!("brique-test-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a_ok.bq"), "print(1 + 1);\n").unwrap();
    fs::write(dir.join("a_ok.expected"), "2\n").unwrap();
    fs::write(
        dir.join("b_err.bq"),
        "// error: mismatched\nlet x: Int = true;\n",
    )
    .unwrap();
    fs::write(
        dir.join("c_rt.bq"),
        "// runtime-error: division by zero\nvar z = 0;\nprint(1 / z);\n",
    )
    .unwrap();
    let r = brique().arg("test").arg(&dir).output().unwrap();
    assert_eq!(r.status.code(), Some(0), "{}{}", stdout(&r), stderr(&r));
    assert!(stdout(&r).contains("3 passed, 0 failed"));

    fs::write(dir.join("d_bad.bq"), "print(1);\n").unwrap();
    fs::write(dir.join("d_bad.expected"), "2\n").unwrap();
    fs::write(dir.join("e_unexpected.bq"), "var z = 0;\nprint(1 / z);\n").unwrap();
    let r = brique().arg("test").arg(&dir).output().unwrap();
    assert_eq!(r.status.code(), Some(1));
    let out = stdout(&r);
    assert!(out.contains("FAIL") && out.contains("d_bad.bq") && out.contains("e_unexpected.bq"));
    assert!(out.contains("3 passed, 2 failed"), "{out}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_command_discovers_test_functions() {
    let dir = std::env::temp_dir().join(format!("brique-testfn-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("math.bq"),
        "fn add(a: Int, b: Int) -> Int {\n    return a + b;\n}\n\nfn test_add() {\n    assert(add(2, 3) == 5);\n}\n\nfn test_add_negative() {\n    assert(add(2, -3) == -1, \"negative\");\n}\n\nfn test_broken() {\n    assert(add(1, 1) == 3, \"one plus one\");\n}\n\nfn helper(n: Int) {\n    assert(n > 0);\n}\n",
    )
    .unwrap();
    let r = brique().arg("test").arg(&dir).output().unwrap();
    let out = stdout(&r);
    assert_eq!(r.status.code(), Some(1), "{out}");
    assert!(
        out.contains("ok    ") && out.contains("math.bq::test_add\n"),
        "{out}"
    );
    assert!(out.contains("math.bq::test_add_negative"), "{out}");
    assert!(
        out.contains("FAIL  ") && out.contains("math.bq::test_broken"),
        "{out}"
    );
    assert!(out.contains("assertion failed: one plus one"), "{out}");
    assert!(!out.contains("helper"), "{out}");
    assert!(out.contains("2 passed, 1 failed"), "{out}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn repl_reads_a_script_from_stdin() {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = brique()
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            b"let n = 6;\nfn double(x: Int) -> Int {\n    return x * 2;\n}\ndouble(n)\nlet bad: Int = true;\nprint(\"still alive\");\n:source\n:quit\nprint(\"never\");\n",
        )
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let text = stdout(&out);
    assert!(text.contains("12\n"), "{text}");
    assert!(text.contains("error:"), "{text}");
    assert!(text.contains("still alive\n"), "{text}");
    assert!(text.contains("let n = 6;"), "{text}");
    assert!(!text.contains("never"), "{text}");
}

#[test]
fn doc_writes_markdown_for_a_project_with_modules() {
    let dir = std::env::temp_dir().join(format!("brique-doc-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("main.bq"),
        "//! Demo program.\nimport util;\n\n/// Entry helper.\nfn run() -> Int { return util::twice(2); }\nprint(run());\n",
    )
    .unwrap();
    fs::write(
        dir.join("util.bq"),
        "/// Doubles a number.\npub fn twice(n: Int) -> Int { return n * 2; }\n",
    )
    .unwrap();
    let out = dir.join("api.md");
    let r = brique()
        .args(["doc", "-o"])
        .arg(&out)
        .arg(dir.join("main.bq"))
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let md = fs::read_to_string(&out).unwrap();
    assert!(md.starts_with("# main\n"), "{md}");
    assert!(md.contains("Demo program."), "{md}");
    assert!(md.contains("## Module `util`"), "{md}");
    assert!(md.contains("pub fn twice(n: Int) -> Int"), "{md}");
    assert!(md.contains("Doubles a number."), "{md}");
    assert!(md.contains("Entry helper."), "{md}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lsp_reports_diagnostics_over_stdio() {
    use std::io::Write;
    use std::process::Stdio;
    fn frame(s: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{}", s.len(), s)
    }
    let mut child = brique()
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let script = [
        frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#),
        frame(r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///nonexistent/x.bq","text":"print(undefined_name);\n"}}}"#),
        frame(r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#),
        frame(r#"{"jsonrpc":"2.0","method":"exit"}"#),
    ]
    .concat();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("publishDiagnostics"), "{text}");
    assert!(text.contains("undefined_name"), "{text}");
    assert!(text.contains("\"id\":2,\"result\":null"), "{text}");
}

#[test]
fn file_access_needs_allow_fs() {
    let dir = std::env::temp_dir().join(format!("brique_nofs_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let target = dir.join("out.txt").to_string_lossy().replace('\\', "/");
    let kept = dir.join("kept.txt").to_string_lossy().replace('\\', "/");
    fs::write(&kept, "original").unwrap();
    let src = dir.join("fs.bq");
    let bytecode = dir.join("fs.bbc");
    for (call, name) in [
        (format!("print(read_file(\"{kept}\"));"), "read_file"),
        (
            format!("print(write_file(\"{kept}\", \"gone\"));"),
            "write_file",
        ),
        (
            format!("print(append_file(\"{target}\", \"x\"));"),
            "append_file",
        ),
        (format!("print(file_exists(\"{kept}\"));"), "file_exists"),
    ] {
        fs::write(&src, format!("print(1);\n{call}\n")).unwrap();
        let compiled = brique()
            .arg("compile")
            .arg(&src)
            .arg("-o")
            .arg(&bytecode)
            .output()
            .unwrap();
        assert!(compiled.status.success(), "{}", stderr(&compiled));
        // from source, from bytecode and under `brique test`
        for args in [["run"], ["test"]] {
            let out = brique().args(args).arg(&src).output().unwrap();
            let text = format!("{}{}", stdout(&out), stderr(&out));
            assert!(
                text.contains(&format!("`{name}` refused")),
                "{name}: {text}"
            );
        }
        let out = brique().arg("run").arg(&bytecode).output().unwrap();
        assert_eq!(out.status.code(), Some(3), "{name}");
        assert_eq!(stdout(&out), "1\n");
        assert!(stderr(&out).contains("--allow-fs"), "{}", stderr(&out));
    }
    // nothing was touched
    assert_eq!(fs::read_to_string(&kept).unwrap(), "original");
    assert!(!Path::new(&target).exists());

    for command in ["run", "test"] {
        fs::write(&src, format!("unwrap(write_file(\"{target}\", \"ok\"));\n")).unwrap();
        let out = brique()
            .args([command, "--allow-fs"])
            .arg(&src)
            .output()
            .unwrap();
        assert!(out.status.success(), "{command}: {}", stderr(&out));
        assert_eq!(fs::read_to_string(&target).unwrap(), "ok");
        fs::remove_file(&target).unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn io_library_reads_stdin_and_files() {
    use std::io::Write;
    use std::process::Stdio;
    let dir = std::env::temp_dir().join(format!("brique_io_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("data.txt").to_string_lossy().replace('\\', "/");
    let src = dir.join("io.bq");
    let folder = dir.to_string_lossy().replace('\\', "/");
    fs::write(
        &src,
        format!(
            "let p = \"{file}\";\n\
             print(file_exists(p));\n\
             print(write_file(p, \"x\\n\"));\n\
             unwrap(append_file(p, \"y\\n\"));\n\
             print(file_exists(p));\n\
             print(unwrap(read_file(p)) == \"x\\ny\\n\");\n\
             print(unwrap(read_line()));\n\
             print(unwrap(read_line()));\n\
             print(read_line());\n\
             print(is_err(write_file(\"{folder}\", \"z\")));\n\
             print(is_err(read_file(\"{folder}\")));\n"
        ),
    )
    .unwrap();
    let mut child = brique()
        .args(["run", "--allow-fs"])
        .arg(&src)
        .stdin(Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"first\r\nsecond")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(
        stdout(&out),
        "false\nOk()\ntrue\ntrue\nfirst\nsecond\nErr(\"end of input\")\ntrue\ntrue\n",
        "failures, including end of input, come back as `Err` values"
    );
    fs::remove_dir_all(&dir).unwrap();
}

// the fixture names `libm.so.6`
#[cfg(target_os = "linux")]
#[test]
fn extern_functions_need_allow_ffi() {
    let p = root().join("tests/ffi/libc_libm.bq");
    let expected = fs::read_to_string(p.with_extension("expected")).unwrap();

    let refused = brique().arg("run").arg(&p).output().unwrap();
    assert_eq!(refused.status.code(), Some(3), "{}", stderr(&refused));
    assert!(
        stderr(&refused).contains("--allow-ffi"),
        "{}",
        stderr(&refused)
    );

    let ok = brique()
        .args(["run", "--allow-ffi"])
        .arg(&p)
        .output()
        .unwrap();
    assert_eq!(ok.status.code(), Some(0), "{}", stderr(&ok));
    assert_eq!(stdout(&ok), expected);

    #[cfg(feature = "native")]
    {
        let native = brique()
            .args(["run", "--native", "--allow-ffi"])
            .arg(&p)
            .output()
            .unwrap();
        assert_eq!(native.status.code(), Some(0), "{}", stderr(&native));
        assert_eq!(stdout(&native), expected);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn extern_functions_survive_a_bytecode_round_trip() {
    let dir = std::env::temp_dir().join(format!("brique_ffi_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let src = root().join("tests/ffi/libc_libm.bq");
    let bbc = dir.join("ffi.bbc");
    let built = brique()
        .args(["compile"])
        .arg(&src)
        .arg("-o")
        .arg(&bbc)
        .output()
        .unwrap();
    assert_eq!(built.status.code(), Some(0), "{}", stderr(&built));
    let run = brique()
        .args(["run", "--allow-ffi"])
        .arg(&bbc)
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(0), "{}", stderr(&run));
    assert_eq!(stdout(&run), "7\n9000000000\n5.0\n24.0\n");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn async_test_functions_are_awaited() {
    let dir = std::env::temp_dir().join(format!("brique_atest_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("t.bq"),
        "async fn test_ok() { assert(true); }\n\
         async fn test_fails() { assert(1 == 2); }\n",
    )
    .unwrap();
    let out = brique().arg("test").arg(&dir).output().unwrap();
    assert_ne!(out.status.code(), Some(0), "{}", stdout(&out));
    assert!(
        stdout(&out).contains("1 passed, 1 failed"),
        "{}",
        stdout(&out)
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn closed_output_pipes_do_not_panic() {
    let dir = std::env::temp_dir().join(format!("brique-pipe-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("errors.bq");
    fs::write(&file, "let a = ;\n".repeat(20)).unwrap();
    let file = file.to_str().unwrap();
    for (args, code) in [(vec!["check", file], 1), (vec!["help"], 0)] {
        let mut child = brique()
            .args(&args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // Close our ends before the program writes, as `| head` would.
        drop(child.stdout.take());
        drop(child.stderr.take());
        assert_eq!(child.wait().unwrap().code(), Some(code), "{args:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(feature = "native")]
#[test]
fn build_makes_an_executable_that_runs_alone() {
    let dir = std::env::temp_dir().join(format!("brique-build-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("away")).unwrap();
    let exe = |path: &str| format!("{path}{}", std::env::consts::EXE_SUFFIX);
    // as shown: with `\\` on Windows
    let demo = exe(&Path::new("build").join("demo").display().to_string());
    let go = |args: &[&str]| {
        let o = brique().args(args).current_dir(&dir).output().unwrap();
        (
            o.status.code().unwrap(),
            format!("{}{}", stdout(&o), stderr(&o)),
        )
    };
    assert_eq!(go(&["init"]).0, 0);
    fs::write(
        dir.join("brique.toml"),
        "[package]\nname = \"demo\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/main.bq"),
        "import tools;\nprint(tools::twice(21));\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/tools.bq"),
        "pub fn twice(n: Int) -> Int { return n * 2; }\n",
    )
    .unwrap();
    for args in [&["build"][..], &["build", "--release"]] {
        let (code, text) = go(args);
        assert_eq!((code, text.as_str()), (0, &*format!("built {demo}\n")));
        // moved elsewhere, without its sources
        fs::rename(dir.join(&demo), dir.join(exe("away/demo"))).unwrap();
        let o = Command::new(dir.join(exe("away/demo")))
            .current_dir(std::env::temp_dir())
            .output()
            .unwrap();
        assert_eq!(stdout(&o), "42\n");
    }

    // the system it is made for
    let (code, text) = go(&["build", "--target", "sparc-sun-solaris"]);
    assert_eq!(code, 6);
    let own = text.split('`').rev().nth(1).unwrap().to_string();
    assert_eq!(go(&["build", "--target", &own]).0, 0);
    assert_eq!(go(&["clean"]), (0, format!("deleted {demo}\n")));
    assert!(!dir.join("build").exists());
    assert_eq!(go(&["clean"]), (0, "nothing to delete\n".into()));

    // errors: compile error, no linker, bad names
    fs::write(dir.join("bad.bq"), "print(x);\n").unwrap();
    assert_eq!(go(&["build", "bad.bq"]).0, 1);
    fs::write(dir.join("ok.bq"), "print(1);\n").unwrap();
    let o = brique()
        .args(["build", "ok.bq"])
        .env("CC", "/no/such/cc")
        .current_dir(&dir)
        .output()
        .unwrap();
    if cfg!(windows) {
        // no C compiler is needed there
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    } else {
        assert_eq!(o.status.code(), Some(4));
        assert!(
            stderr(&o).contains("install a C compiler"),
            "{}",
            stderr(&o)
        );
    }
    assert_eq!(go(&["build", "ok.bq", "-o", "away"]).0, 2);
    assert_eq!(go(&["build", "ok.bq", "-o", "ok.bq"]).0, 2);
    assert_eq!(
        go(&["build", "ok.bq"]),
        (0, format!("built {}\n", exe("ok")))
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_examples_print_what_is_expected() {
    let dir = std::env::temp_dir().join(format!("brique-examples-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for name in ["bank", "library", "deadline", "workers"] {
        let src = fs::read_to_string(root().join(format!("examples/{name}.bq"))).unwrap();
        let want = fs::read_to_string(root().join(format!("tests/examples/{name}.expected")))
            .unwrap()
            .replace("\r\n", "\n");
        let (out, err, code) = three_ways(&dir, &src, &[], &[]);
        assert_eq!((out, code), (want, 0), "{name}: {err}");
        assert_eq!(err, "", "{name}: no warning expected");
    }
    let _ = fs::remove_dir_all(&dir);
}

/// A program that never stops growing is stopped, and what it printed is kept.
#[test]
fn memory_is_capped() {
    let dir = std::env::temp_dir().join(format!("brique-memory-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let grows = "print(\"start\");\nvar all: List<String> = [];\nwhile true { push(all, repeat(\"x\", 1000000)); }\n";
    fs::write(dir.join("grows.bq"), grows).unwrap();
    let go = |args: &[&str], variable: &str| {
        let o = brique()
            .current_dir(&dir)
            .args(args)
            .env("BRIQUE_MAX_MEMORY", variable)
            .output()
            .unwrap();
        (stdout(&o), stderr(&o), o.status.code().unwrap())
    };
    let stopped = |(out, err, code): (String, String, i32)| {
        assert_eq!((out.as_str(), code), ("start\n", 3), "{err}");
        assert!(err.contains("more than its limit of 64 MiB"), "{err}");
    };
    // the option wins over the variable
    stopped(go(&["run", "--max-memory", "64", "grows.bq"], "0"));
    stopped(go(&["run", "grows.bq"], "64"));
    if cfg!(feature = "native") {
        stopped(go(&["run", "--native", "grows.bq"], "64"));
        assert_eq!(go(&["build", "grows.bq", "-o", "grows.exe"], "").2, 0);
        let o = Command::new(dir.join("grows.exe"))
            .env("BRIQUE_MAX_MEMORY", "64")
            .output()
            .unwrap();
        stopped((stdout(&o), stderr(&o), o.status.code().unwrap()));
    }
    assert_eq!(go(&["run", "grows.bq"], "much").2, 2);
    assert_eq!(go(&["run", "--max-memory", "much", "grows.bq"], "").2, 2);
    let _ = fs::remove_dir_all(&dir);
}

/// Without the file that only Windows can compile, cross-compiling says how to
/// get it. The build itself is tried by the release workflow, and run there.
#[test]
fn building_for_windows_needs_its_runtime() {
    if !cfg!(feature = "native") || cfg!(windows) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("brique-cross-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.bq"), "print(1);\n").unwrap();
    let go = |args: &[&str], runtime: &str| {
        let o = brique()
            .current_dir(&dir)
            .args(args)
            .env("HOME", &dir)
            .env("BRIQUE_WINDOWS_RUNTIME", runtime)
            .output()
            .unwrap();
        (stderr(&o), o.status.code().unwrap())
    };
    let (err, code) = go(&["build", "a.bq", "--target", "windows"], "");
    assert_eq!(code, 4, "{err}");
    assert!(err.contains("brique target add windows"), "{err}");
    // a file that is not a runtime makes no executable
    let (err, code) = go(&["build", "a.bq", "--target", "windows"], "a.bq");
    assert_ne!(code, 0, "{err}");
    assert!(!dir.join("a.exe").exists());
    assert_eq!(go(&["target", "add", "plan9"], "").1, 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_examples_of_the_readme_run() {
    let dir = std::env::temp_dir().join(format!("brique-readme-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for name in [
        "README.md",
        "README.fr.md",
        "docs/fr/tutoriel.md",
        "docs/tutorial.md",
    ] {
        let text = fs::read_to_string(root().join(name)).unwrap();
        let text = text.replace("\r\n", "\n");
        let mut n = 0;
        // `rust` colors them on GitHub; `bq` marks those that are BRIQUE
        // programs, which are followed by what they print
        for block in text.split("```rust bq\n").skip(1) {
            let (code, rest) = block.split_once("```\n\n```text\n").unwrap();
            let want = rest.split("```").next().unwrap();
            let file = dir.join("example.bq");
            fs::write(&file, code).unwrap();
            let o = brique()
                .args(["run", "--allow-fs"])
                .arg(&file)
                .output()
                .unwrap();
            assert!(o.status.success(), "{name}: {code}\n{}", stderr(&o));
            assert_eq!(stdout(&o), want, "{name}: {code}");
            n += 1;
        }
        assert!(n >= 8, "{name}: only {n} examples found");
    }
    let _ = fs::remove_dir_all(&dir);
}

/// Runs `src` with the VM, as machine code and as an executable; the three must
/// agree. `args` go to the program.
fn three_ways(dir: &Path, src: &str, allow: &[&str], args: &[&str]) -> (String, String, i32) {
    let file = dir.join("program.bq");
    fs::write(&file, src).unwrap();
    let ran = |o: Output| (stdout(&o), stderr(&o), o.status.code().unwrap());
    let vm = ran(brique()
        .arg("run")
        .args(allow)
        .arg(&file)
        .arg("--")
        .args(args)
        .env("BRIQUE_TEST_VAR", "été")
        .env("SSL_CERT_FILE", root().join("tests/tls/ca.pem"))
        .output()
        .unwrap());
    if cfg!(feature = "native") {
        let native = brique()
            .args(["run", "--native"])
            .args(allow)
            .arg(&file)
            .arg("--")
            .args(args)
            .env("BRIQUE_TEST_VAR", "été")
            .env("SSL_CERT_FILE", root().join("tests/tls/ca.pem"))
            .output()
            .unwrap();
        assert_eq!(ran(native), vm, "{src}");
        let built = brique()
            .arg("build")
            .args(allow)
            .arg(&file)
            .output()
            .unwrap();
        assert!(built.status.success(), "{}", stderr(&built));
        let exe = file.with_extension(std::env::consts::EXE_EXTENSION);
        let own = Command::new(&exe)
            .args(args)
            .env("BRIQUE_TEST_VAR", "été")
            .env("SSL_CERT_FILE", root().join("tests/tls/ca.pem"))
            .output()
            .unwrap();
        fs::remove_file(&exe).unwrap();
        assert_eq!(ran(own), vm, "{src}");
    }
    vm
}

fn new_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("brique_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn folders() {
    let dir = new_dir("folders");
    let d = dir.join("data").to_string_lossy().replace('\\', "/");
    let src = format!(
        "let d = \"{d}\";\n\
         print(is_dir(d));\n\
         print(create_dir(path_join(d, \"a/b\")));\n\
         print(create_dir(d));\n\
         print(is_dir(d));\n\
         let one = path_join(d, \"one.txt\");\n\
         unwrap(write_file(one, \"été\"));\n\
         print(is_dir(one));\n\
         print(file_size(one));\n\
         print(copy_file(one, path_join(d, \"two.txt\")));\n\
         print(rename(one, path_join(d, \"three.txt\")));\n\
         print(list_dir(d));\n\
         print(read_file(path_join(d, \"two.txt\")));\n\
         print(remove_file(path_join(d, \"two.txt\")));\n\
         print(is_err(remove_dir(d)));\n\
         print(is_err(list_dir(one)));\n\
         print(is_err(remove_file(one)));\n\
         print(is_err(file_size(one)));\n\
         print(is_err(rename(one, d)));\n\
         print(is_err(copy_file(one, d)));\n\
         unwrap(remove_file(path_join(d, \"three.txt\")));\n\
         unwrap(remove_dir(path_join(d, \"a/b\")));\n\
         unwrap(remove_dir(path_join(d, \"a\")));\n\
         print(list_dir(d));\n\
         print(remove_dir(d));\n\
         print(file_exists(d));\n"
    );
    let (out, err, code) = three_ways(&dir, &src, &["--allow-fs"], &[]);
    assert_eq!(
        out,
        "false\nOk()\nOk()\ntrue\nfalse\nOk(5)\nOk()\nOk()\n\
         Ok([\"a\", \"three.txt\", \"two.txt\"])\nOk(\"été\")\nOk()\n\
         true\ntrue\ntrue\ntrue\ntrue\ntrue\nOk([])\nOk()\nfalse\n"
    );
    assert_eq!((err.as_str(), code), ("", 0));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn system_functions_need_their_permission() {
    let dir = new_dir("permissions");
    let kept = dir.join("kept").to_string_lossy().replace('\\', "/");
    fs::write(dir.join("kept"), "x").unwrap();
    let all = [
        "--allow-fs",
        "--allow-env",
        "--allow-run",
        "--allow-ffi",
        "--allow-net",
    ];
    for (call, option) in [
        (format!("list_dir(\"{kept}\")"), "--allow-fs"),
        (format!("create_dir(\"{kept}2\")"), "--allow-fs"),
        (format!("remove_file(\"{kept}\")"), "--allow-fs"),
        (format!("remove_dir(\"{kept}\")"), "--allow-fs"),
        (format!("rename(\"{kept}\", \"{kept}2\")"), "--allow-fs"),
        (format!("copy_file(\"{kept}\", \"{kept}2\")"), "--allow-fs"),
        (format!("is_dir(\"{kept}\")"), "--allow-fs"),
        (format!("file_size(\"{kept}\")"), "--allow-fs"),
        ("env_var(\"PATH\")".to_string(), "--allow-env"),
        ("run_command(\"brique\", [])".to_string(), "--allow-run"),
        ("tcp_connect(\"localhost\", 1)".to_string(), "--allow-net"),
        ("tcp_listen(\"localhost\", 0)".to_string(), "--allow-net"),
        ("udp_open(\"localhost\", 0)".to_string(), "--allow-net"),
        ("http_get(\"http://localhost\")".to_string(), "--allow-net"),
        (
            "http_request(\"GET\", \"http://localhost\", {}, \"\")".to_string(),
            "--allow-net",
        ),
    ] {
        // every other permission is not enough
        let others: Vec<&str> = all.into_iter().filter(|o| *o != option).collect();
        let name = call.split('(').next().unwrap();
        let (out, err, code) = three_ways(&dir, &format!("print({call});\n"), &others, &[]);
        assert_eq!((out.as_str(), code), ("", 3), "{call}");
        assert!(err.contains(&format!("`{name}` refused")), "{err}");
        assert!(err.contains(&format!("with {option}")), "{err}");
        assert!(dir.join("kept").exists() && !dir.join("kept2").exists());
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn arguments_environment_programs_and_exit() {
    let dir = new_dir("system");
    let src = format!(
        "print(args());\n\
         print(env_var(\"BRIQUE_TEST_VAR\"));\n\
         print(env_var(\"BRIQUE_TEST_MISSING\"));\n\
         let brique = \"{}\";\n\
         match unwrap(run_command(brique, [\"--version\"])) {{\n\
             (code, text, errors) => {{ print(code); print(starts_with(text, \"brique \")); print(errors); }}\n\
         }}\n\
         match unwrap(run_command(brique, [\"check\", \"a b *.bq\"])) {{\n\
             (code, text, errors) => {{ print(code); print(text); print(contains(errors, \"a b *.bq\")); }}\n\
         }}\n\
         print(is_err(run_command(\"no such program\", [])));\n\
         fn stop(n: Int) {{ if n == 0 {{ exit(7); }} stop(n - 1); }}\n\
         async fn task() {{ stop(3); }}\n\
         await task();\n\
         print(\"never\");\n",
        env!("CARGO_BIN_EXE_brique").replace('\\', "/")
    );
    let (out, err, code) = three_ways(
        &dir,
        &src,
        &["--allow-env", "--allow-run"],
        &["one", "--two", "", "é *"],
    );
    assert_eq!(
        out,
        "[\"one\", \"--two\", \"\", \"é *\"]\nSome(\"été\")\nNone\n0\ntrue\n\n4\n\ntrue\ntrue\n"
    );
    assert_eq!((err.as_str(), code), ("", 7), "no message for `exit`");

    let (_, err, code) = three_ways(&dir, "exit(256);\n", &[], &[]);
    assert!(err.contains("between 0 and 255, not 256"), "{err}");
    assert_eq!(code, 3);
    let (_, err, code) = three_ways(&dir, "random_int(3, 3);\n", &[], &[]);
    assert!(err.contains("random_int(3, 3)"), "{err}");
    assert_eq!(code, 3);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn arguments_of_a_program_on_the_command_line() {
    let dir = new_dir("arguments");
    let o = brique()
        .args(["new", "app"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    let app = dir.join("app");
    fs::write(app.join("src/main.bq"), "print(args());\n").unwrap();
    for (args, want) in [
        (vec!["run"], "[]\n"),
        (vec!["run", "--", "--fast", "x"], "[\"--fast\", \"x\"]\n"),
        (
            vec!["run", "src/main.bq", "x", "--", "--", "y"],
            "[\"x\", \"--\", \"y\"]\n",
        ),
    ] {
        let o = brique().args(&args).current_dir(&app).output().unwrap();
        assert_eq!(stdout(&o), want, "{args:?}: {}", stderr(&o));
    }
    let o = brique()
        .args(["run", "src/main.bq", "--fast"])
        .current_dir(&app)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("write `--`"), "{}", stderr(&o));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn exit_in_tests_and_in_the_session() {
    use std::io::Write;
    use std::process::Stdio;
    let dir = new_dir("exit");
    for (code, passes) in [(0, true), (1, false)] {
        let f = dir.join(format!("t{code}.bq"));
        fs::write(&f, format!("exit({code});\n")).unwrap();
        let o = brique().arg("test").arg(&f).output().unwrap();
        assert_eq!(o.status.success(), passes, "{}", stdout(&o));
    }
    let mut child = brique()
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"let l = read_line();\nhello\nl\nexit(5)\nprint(1);\n")
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert_eq!(stdout(&o), "Ok(\"hello\")\n");
    assert_eq!(o.status.code(), Some(5));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_notes_example() {
    let dir = new_dir("notes");
    let example = root().join("examples/notes.bq");
    let run = |args: &[&str]| {
        let o = brique()
            .args(["run", "--allow-fs"])
            .arg(&example)
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        (stdout(&o), o.status.code().unwrap())
    };
    assert_eq!(run(&["list"]), ("No notes yet.\n".into(), 0));
    assert_eq!(run(&["add", "buy", "bricks"]), ("Added.\n".into(), 0));
    assert_eq!(run(&["add", "build"]).1, 0);
    let (text, code) = run(&["list"]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!((lines.len(), code), (2, 0), "{text}");
    assert!(lines[0].starts_with("1. 2") && lines[0].ends_with("  buy bricks"));
    assert!(lines[1].starts_with("2. 2") && lines[1].ends_with("  build"));
    assert_eq!(run(&["fly"]).1, 2);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn network_on_this_machine() {
    let dir = new_dir("network");
    let src = fs::read_to_string(root().join("tests/network.bq")).unwrap();
    let want = fs::read_to_string(root().join("tests/network.expected")).unwrap();
    let (out, err, code) = three_ways(&dir, &src, &["--allow-net"], &[]);
    assert_eq!(out, want);
    assert_eq!((err.as_str(), code), ("", 0));
    for call in [
        "tcp_connect(\"localhost\", 0)",
        "tcp_listen(\"localhost\", 65536)",
        "udp_open(\"localhost\", -1)",
    ] {
        let (_, err, code) = three_ways(&dir, &format!("print({call});\n"), &["--allow-net"], &[]);
        assert!(err.contains("a port is between"), "{err}");
        assert_eq!(code, 3);
    }
    fs::remove_dir_all(&dir).unwrap();
}

/// Answers each request with what `answer` makes of it.
fn http_server(answer: fn(&str, u16) -> String) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let mut s = s.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            // every test request with a body ends with a dot
            loop {
                let n = s.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&request);
                let whole = text.ends_with("\r\n\r\n") && !text.contains("Content-Length: 6");
                if n == 0 || whole || text.ends_with("été.") {
                    break;
                }
            }
            let text = String::from_utf8(request).unwrap();
            // the client may leave before the end
            let _ = s.write_all(answer(&text, port).as_bytes());
        }
    });
    port
}

#[test]
fn http_client() {
    let port = http_server(|request, port| {
        let path = request.split(' ').nth(1).unwrap_or("");
        let to = |place: String| format!("HTTP/1.1 302 Found\r\nLocation: {place}\r\n\r\n");
        match path {
            "/length" => "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nabcd".into(),
            "/chunks" => "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n1\r\nc\r\n0\r\n\r\n".into(),
            "/end" => "HTTP/1.0 418 \r\n\r\nuntil the end".into(),
            "/one" => to("two?x".into()),
            "/two?x" => to(format!("http://127.0.0.1:{port}/length")),
            "/always" => to("/always".into()),
            "/secure" => to("ftp://127.0.0.1/".into()),
            "/short" => "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabcd".into(),
            "/large" => "HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n".into(),
            "/other" => "SSH-2.0\r\n\r\n".into(),
            "/empty" => String::new(),
            _ => format!("HTTP/1.1 201 Created\r\nX-One: 1\r\nx-one: 2\r\n\r\n{request}"),
        }
    });
    let dir = new_dir("http");
    let src = "let base = \"http://127.0.0.1:{args()[0]}\";\n\
         for p in [\"length\", \"chunks\", \"end\", \"one\"] { print(http_get(\"{base}/{p}\")); }\n\
         for p in [\"always\", \"secure\", \"short\", \"large\", \"other\", \"empty\"] {\n\
             match http_get(\"{base}/{p}\") {\n\
                 Ok(_) => { print(\"no\"); }\n\
                 Err(why) => { print(split(why, \"`: \")[1]); }\n\
             }\n\
         }\n\
         match unwrap(http_request(\"POST\", \"{base}/é?q=à\", {\"X-A\": \"b\", \"host\": \"h\"}, \"été.\")) {\n\
             (status, headers, body) => { print(status); print(headers); print(body); }\n\
         }\n\
         print(unwrap(http_request(\"HEAD\", \"{base}/short\", {}, \"\")));\n\
         print(is_err(http_request(\"GET / HTTP/1.1\\r\\nA: b\", base, {}, \"\")));\n\
         print(is_err(http_request(\"GET\", base, {\"Content-Length\": \"1\"}, \"\")));\n";
    let (out, err, code) = three_ways(&dir, src, &["--allow-net"], &[&port.to_string()]);
    let want =
        "Ok((200, \"ab\"))\nOk((200, \"abc\"))\nOk((418, \"until the end\"))\nOk((200, \"ab\"))\n\
         more than 10 redirections\n\
         `ftp` addresses are not supported, only `http` and `https`\n\
         the connection ended before the message\n\
         the HTTP body is larger than the limit of 16777216 bytes\n\
         the answer is not HTTP\n\
         end of connection\n\
         201\n{\"x-one\": \"1, 2\"}\n\
         POST /%C3%A9?q=%C3%A0 HTTP/1.1\r\nUser-Agent: brique\r\nX-A: b\r\nhost: h\r\n\
         Content-Length: 6\r\nConnection: close\r\n\r\nété.\n\
         (200, {\"content-length\": \"9\"}, \"\")\ntrue\ntrue\n";
    assert_eq!(out, want);
    assert_eq!((err.as_str(), code), ("", 0));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn attempt_does_not_hide_the_end() {
    let dir = new_dir("attempt");
    let src = "print(1);\nlet _ = attempt(|| exit(4));\nprint(2);\n";
    assert_eq!(
        three_ways(&dir, src, &[], &[]),
        ("1\n".into(), String::new(), 4)
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn passwords_and_secrets() {
    let dir = new_dir("passwords");
    let src = "let kept = unwrap(password_hash(\"été\"));
print(len(split(kept, \"$\")));
print(password_check(\"été\", kept));
print(password_check(\"ete\", kept));
print(password_check(\"a\", \"a\"));
print(password_hash(\"\"));
print(unwrap(secret_token()) == unwrap(secret_token()));
print(len(unwrap(secret_token())));
print(substr(sha256(\"abc\"), 0, 8));
let listener = unwrap(tcp_listen(\"127.0.0.1\", 0));
let c = unwrap(tcp_connect(\"127.0.0.1\", local_port(listener)));
print(remote_address(c));
close(c);
print(remote_address(c) == \"\");
// the others work meanwhile
async fn slow() -> Bool {
    return unwrap(await password_check(\"été\", unwrap(await password_hash(\"été\"))));
}
let task = slow();
yield_now();
print(\"not yet\");
print(await task);
";
    let (out, err, code) = three_ways(&dir, src, &["--allow-net"], &[]);
    let want = "4\nOk(true)\nOk(false)\nErr(\"this is not what `password_hash` gives\")\n\
        Err(\"a password has from 1 to 4096 bytes\")\nfalse\n64\nba7816bf\n127.0.0.1\ntrue\nnot yet\ntrue\n";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 0));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_of_a_form_are_received() {
    let dir = new_dir("receive");
    // a GIF with one pixel, which ends with what only images have
    let gif = b"GIF89a\x01\0\x01\0\0\xff\0,\0\0\0\0\x01\0\x01\0\0\x02\0;";
    let src = r#"let listener = unwrap(tcp_listen("127.0.0.1", 0));
print(local_port(listener));
unwrap(create_dir("in"));
for _ in 0..4 {
    let c = unwrap(tcp_accept(listener));
    match await http_receive(c, "in", 2000) {
        Ok((method, path, query, headers, body, files)) => {
            var said = "{url_query(body)}";
            for f in files {
                let (field, name, place, size) = f;
                said += " {field} {name} {size} {file_size(place) == Ok(size)} {image_clean(place, "clean")}";
                unwrap(remove_file(place));
            }
            print(http_reply(c, 200, {}, said));
        }
        Err(why) => { print(http_reply(c, 413, {}, why)); }
    }
    print(list_dir("in"));
}
"#;
    fs::write(dir.join("a.bq"), src).unwrap();
    let form = |file: &[u8]| {
        let mut body = b"--=b\r\nContent-Disposition: form-data; name=\"n&\"\r\n\r\n\xc3\xa9 1\r\n--=b\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"../a.gif\"\r\nContent-Type: image/gif\r\n\r\n".to_vec();
        body.extend(file);
        body.extend(b"\r\n--=b\r\nContent-Disposition: form-data; name=\"none\"; filename=\"\"\r\n\r\n\r\n--=b--\r\n");
        ("multipart/form-data; boundary=\"=b\"", body)
    };
    for native in [false, true] {
        use std::io::{BufRead, BufReader, Read, Write};
        let _ = fs::remove_dir_all(dir.join("in"));
        let mut c = brique();
        c.args(["run", "--allow-fs", "--allow-net"]);
        if native {
            c.arg("--native");
        }
        let mut child = c
            .arg("a.bq")
            .current_dir(&dir)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut port = String::new();
        out.read_line(&mut port).unwrap();
        let ask = |(kind, body): (&str, Vec<u8>)| {
            let to = format!("127.0.0.1:{}", port.trim());
            let mut s = std::net::TcpStream::connect(to).unwrap();
            let length = body.len();
            let head = format!(
                "POST / HTTP/1.1\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\r\n"
            );
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(&body).unwrap();
            let mut answer = String::new();
            s.read_to_string(&mut answer).unwrap();
            answer.split_once("\r\n\r\n").unwrap().1.to_string()
        };
        assert_eq!(
            ask(form(gif)),
            r#"{"n&": "é 1"} photo a.gif 26 true Ok(("gif", 1, 1))"#
        );
        assert_eq!(
            ask(form(b"<script>")),
            r#"{"n&": "é 1"} photo a.gif 8 true Err("this is not a JPEG, PNG, GIF or WebP image")"#
        );
        // it was sent entirely, and the answer still arrives
        assert_eq!(
            ask(form(&[b'x'; 15_000])),
            "the HTTP body is larger than the limit of 2000 bytes"
        );
        let plain = "application/x-www-form-urlencoded";
        assert_eq!(ask((plain, b"a=b".to_vec())), r#"{"a": "b"}"#);
        let mut rest = String::new();
        out.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "Ok()\nOk([])\n".repeat(4));
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(fs::read(dir.join("clean")).unwrap(), gif);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn smaller_images() {
    let dir = new_dir("resize");
    fs::copy(root().join("assets/brique-icon-512.png"), dir.join("a.png")).unwrap();
    fs::write(dir.join("b.png"), "GIF").unwrap();
    let src = r#"let folder = args()[0];
let to = path_join(folder, "small");
async fn tick() { print("meanwhile"); }
let other = tick();
let (kind, width, height) = unwrap(await image_resize(path_join(folder, "a.png"), to, 64));
await other;
print("{kind} {max(width, height)}");
// it is small enough now
print(image_resize(to, to, 64) == Ok((kind, width, height)));
print(image_resize(path_join(folder, "b.png"), to, 64));
print(image_resize(to, to, 0));
"#;
    let path = [dir.to_str().unwrap()];
    let (out, err, code) = three_ways(&dir, src, &["--allow-fs"], &path);
    let want = "meanwhile\npng 64\ntrue\nErr(\"this is not a JPEG, PNG, GIF or WebP image\")\n\
        Err(\"the largest side of an image is from 1 to 20000\")\n";
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 0));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn databases() {
    let dir = new_dir("databases");
    let file = dir.join("fruits.db");
    let src = r#"fn names(db: Sqlite, least: Int) -> Result<List<String>, String> {
    var names: List<String> = [];
    for row in sqlite_query(db, "SELECT name FROM fruits WHERE price >= ? ORDER BY name", [Json::Int(least)])? {
        push(names, json_string(row["name"], "")?);
    }
    return Ok(names);
}
fn all() -> Result<Int, String> {
    let path = args()[0];
    if file_exists(path) { remove_file(path)?; }
    let db = sqlite_open(path)?;
    print(db);
    sqlite_run(db, "CREATE TABLE fruits (id INTEGER PRIMARY KEY, name TEXT UNIQUE, price INTEGER, good REAL)", [])?;
    let add = "INSERT INTO fruits (name, price) VALUES (?, ?)";
    print(sqlite_run(db, add, [Json::Text("mangue"), Json::Int(500)])?);
    // what a visitor writes stays a text
    print(sqlite_run(db, add, [Json::Text("x'); DROP TABLE fruits; --"), Json::Null])?);
    print(sqlite_run(db, add, [Json::Text("mangue"), Json::Int(1)]));
    print(sqlite_run(db, add, [Json::Text("a")]));
    print(sqlite_run(db, add, [Json::List([]), Json::Int(1)]));
    print(sqlite_run(db, "SELECT 1; SELECT 2", []));
    print(names(db, 100)?);
    sqlite_run(db, "BEGIN", [])?;
    print(sqlite_run(db, "UPDATE fruits SET price = ?, good = 1.5", [Json::Bool(true)])?);
    sqlite_run(db, "ROLLBACK", [])?;
    close(db);
    print(sqlite_run(db, "BEGIN", []));
    let again = sqlite_open(path)?;
    print(sqlite_query(again, "SELECT * FROM fruits", [])?);
    print(is_err(sqlite_open(path_parent(path))));
    return Ok(0);
}
print(all());
"#;
    let path = [file.to_str().unwrap()];
    let (out, err, code) = three_ways(&dir, src, &["--allow-fs"], &path);
    let want = r#"<Sqlite>
1
1
Err("UNIQUE constraint failed: fruits.name")
Err("the SQL text has 2 `?`, but 1 values are given")
Err("value 1 is a list: `json_text` makes a text of it")
Err("one statement at a time")
["mangue"]
2
Err("the database is closed")
[{"good": Json::Null, "id": Json::Int(1), "name": Json::Text("mangue"), "price": Json::Int(500)}, {"good": Json::Null, "id": Json::Int(2), "name": Json::Text("x'); DROP TABLE fruits; --"), "price": Json::Null}]
true
Ok(0)
"#;
    assert_eq!((out.as_str(), err.as_str(), code), (want, "", 0));
    let (_, err, code) = three_ways(&dir, "let _ = sqlite_open(\":memory:\");", &[], &[]);
    assert!(err.contains("--allow-fs") && code != 0, "{err}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_of_any_kind_are_sent() {
    let dir = new_dir("send-file");
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 256) as u8).collect();
    fs::write(dir.join("image.png"), &bytes).unwrap();
    let src = "let listener = unwrap(tcp_listen(\"127.0.0.1\", to_int(to_float(0))));
print(local_port(listener));
for _ in 0..3 {
    let c = unwrap(tcp_accept(listener));
    let (method, path, query, headers, body) = unwrap(http_read(c));
    match await http_send_file(c, 200, {\"Content-Type\": \"image/png\"}, substr(path, 1, len(path) - 1)) {
        Ok(_) => { print(\"sent\"); }
        Err(_) => { print(http_reply(c, 404, {}, \"none\")); }
    }
}
";
    fs::write(dir.join("a.bq"), src).unwrap();
    for native in [false, true] {
        use std::io::{BufRead, BufReader, Read, Write};
        let mut c = brique();
        c.args(["run", "--allow-fs", "--allow-net"]);
        if native {
            c.arg("--native");
        }
        let mut child = c
            .arg("a.bq")
            .current_dir(&dir)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stdout.take().unwrap());
        let mut port = String::new();
        log.read_line(&mut port).unwrap();
        let ask = |request: &str| {
            let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{}", port.trim())).unwrap();
            s.write_all(request.as_bytes()).unwrap();
            let mut all = Vec::new();
            s.read_to_end(&mut all).unwrap();
            let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            (
                String::from_utf8(all[..end].to_vec()).unwrap(),
                all[end..].to_vec(),
            )
        };
        let (head, body) = ask("GET /image.png HTTP/1.1\r\n\r\n");
        assert!(head.contains("Content-Length: 200000\r\n") && head.contains("image/png"));
        assert!(body == bytes);
        let (head, body) = ask("HEAD /image.png HTTP/1.1\r\n\r\n");
        assert!(head.contains("Content-Length: 200000\r\n") && body.is_empty());
        let (head, body) = ask("GET /nothing HTTP/1.1\r\n\r\n");
        assert!(
            head.starts_with("HTTP/1.1 404") && body == b"none",
            "{head}"
        );
        let mut rest = String::new();
        log.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "sent\nsent\nOk()\n");
        assert!(child.wait().unwrap().success());
    }
    fs::remove_dir_all(&dir).unwrap();
}

/// With answers written like those of the service, from this machine.
#[test]
fn the_weather_example() {
    let port = http_server(|request, _| {
        let path = request.split(' ').nth(1).unwrap_or("");
        let body = if path == "/v1/search?name=Saint%20Denis&count=1" {
            r#"{"results":[{"id":1,"name":"Saint-Denis","latitude":48.93564,"longitude":2.35387,
                "country":"France"}],"generationtime_ms":0.6}"#
        } else if path.starts_with("/v1/forecast?latitude=48.93564&longitude=2.35387&current=temp")
        {
            r#"{"latitude":48.94,"longitude":2.35,"utc_offset_seconds":3600,
                "current":{"time":"2027-01-01T12:00","temperature_2m":5,"wind_speed_10m":11.2},
                "daily":{"time":["2027-01-01","2027-01-02"],
                "temperature_2m_min":[1.5,-2.0],"temperature_2m_max":[6.1,3]}}"#
        } else if path.contains("Broken") {
            "<html>"
        } else {
            r#"{"generationtime_ms":0.2}"#
        };
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    });
    let dir = new_dir("weather");
    let here = format!("http://127.0.0.1:{port}");
    let src = fs::read_to_string(root().join("examples/weather.bq")).unwrap();
    let src = src
        .replace("https://geocoding-api.open-meteo.com", &here)
        .replace("https://api.open-meteo.com", &here);
    let ask = |words: &[&str]| three_ways(&dir, &src, &["--allow-net"], words);
    let (out, err, code) = ask(&["Saint", "Denis"]);
    assert_eq!(
        out,
        "Saint-Denis, France\nNow: 5.0 °C, wind 11.2 km/h\n\
         2027-01-01: 1.5 to 6.1 °C\n2027-01-02: -2.0 to 3.0 °C\n"
    );
    assert_eq!((err.as_str(), code), ("", 0));
    let (out, _, code) = ask(&["Atlantis"]);
    assert_eq!(out, "No weather: no place is called Atlantis\n");
    assert_eq!(code, 1);
    let (out, _, _) = ask(&["Broken"]);
    assert!(
        out.starts_with("No weather: not correct JSON, line 1, column 1"),
        "{out}"
    );
    assert_eq!(ask(&[]).2, 2);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_server_example() {
    use std::io::{BufRead, BufReader, Read, Write};
    let mut child = brique()
        .args(["run", "--allow-net"])
        .arg(root().join("examples/server.bq"))
        .arg("0")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut log = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    log.read_line(&mut line).unwrap();
    let address = line.trim().strip_prefix("http://").unwrap().to_string();
    let ask = |request: &str| {
        let mut s = std::net::TcpStream::connect(&address).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(20)))
            .unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut text = String::new();
        let _ = s.read_to_string(&mut text);
        text
    };
    // says nothing, and keeps nobody waiting
    let _silent = std::net::TcpStream::connect(&address).unwrap();
    let answers = [
        ask("GET / HTTP/1.1\r\n\r\n"),
        ask("GET /hello?name=%3Cb%3EJo HTTP/1.1\r\n\r\n"),
        ask("nonsense\r\n\r\n"),
        ask("GET /nowhere HTTP/1.1\r\n\r\n"),
    ];
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(answers[0].starts_with("HTTP/1.1 200 OK\r\n"), "{answers:?}");
    assert!(answers[1].contains("Hello &lt;b>Jo!"), "{answers:?}");
    assert_eq!(answers[2], "");
    assert!(answers[3].starts_with("HTTP/1.1 404 "), "{answers:?}");
}

/// A tutorial shows parts of its application: they must be the same.
fn shows_the_real_application(guide: &str, app: &str, mark: &str) {
    let app = root().join("examples").join(app);
    let text = fs::read_to_string(root().join(guide)).unwrap();
    let mut n = 0;
    for block in text.split(mark).collect::<Vec<_>>().windows(2) {
        let file = format!("{}bq", block[0].rsplit('`').next().unwrap());
        let code = block[1].split("\n```").next().unwrap();
        let whole = fs::read_to_string(app.join(&file)).unwrap();
        assert!(whole.contains(code), "{file} does not contain:\n{code}");
        n += 1;
    }
    assert!(n >= 8, "only {n} parts found in {guide}");
}

#[test]
fn the_tutorials_show_the_real_applications() {
    shows_the_real_application("docs/fr/tutoriel.md", "boutique", "bq` :\n\n```rust\n");
    shows_the_real_application("docs/tutorial.md", "shop", "bq`:\n\n```rust\n");
}

/// What the two versions of the application say.
struct Shop {
    folder: &'static str,
    guide: &'static str,
    add: &'static str,
    sell: &'static str,
    list: &'static str,
    /// Names of the fields of the forms.
    fields: [&'static str; 3],
    shown: &'static str,
    /// When only five are left.
    left: &'static str,
}

#[test]
fn the_shop_of_the_french_tutorial() {
    shop(&Shop {
        folder: "boutique",
        guide: "docs/fr/tutoriel.md",
        add: "ajouter",
        sell: "vendre",
        list: "liste",
        fields: ["nom", "quantite", "prix"],
        shown: "Savon : 7 à 500 FC\nSucre 1 kg : 4 à 3000 FC\nValeur du stock : 15500 FC\n",
        left: "il ne reste que 5 Savon",
    });
}

#[test]
fn the_shop_of_the_english_tutorial() {
    shop(&Shop {
        folder: "shop",
        guide: "docs/tutorial.md",
        add: "add",
        sell: "sell",
        list: "list",
        fields: ["name", "quantity", "price"],
        shown: "Soap: 7 at $500\nSugar 1 kg: 4 at $3000\nValue of the stock: $15500\n",
        left: "only 5 Soap left",
    });
}

fn shop(t: &Shop) {
    use std::io::{BufRead, BufReader, Read, Write};
    let dir = new_dir(t.folder);
    for folder in ["src", "tests"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let app = root().join("examples").join(t.folder);
    for file in [
        "brique.toml",
        "src/main.bq",
        "src/stock.bq",
        "src/page.bq",
        "tests/stock.bq",
    ] {
        fs::copy(app.join(file), dir.join(file)).unwrap();
    }
    let go = |args: &[&str]| {
        let o = brique().args(args).current_dir(&dir).output().unwrap();
        (stdout(&o), o.status.code().unwrap())
    };
    assert_eq!(go(&["fmt", "--check"]).1, 0);
    let (text, code) = go(&["test"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("3 passed, 0 failed"), "{text}");
    let run = |args: &[&str]| {
        let mut all = vec!["run", "--allow-fs", "--"];
        all.extend(args);
        go(&all)
    };
    let mut lines = t.shown.lines();
    let mut item = || lines.next().unwrap().split(':').next().unwrap().trim_end();
    let (soap, sugar) = (item(), item());
    assert_eq!(run(&[t.add, soap, "10", "500"]).1, 0);
    assert_eq!(run(&[t.add, sugar, "4", "3000"]).1, 0);
    assert_eq!(run(&[t.sell, soap, "3"]).1, 0);
    assert_eq!(run(&[t.sell, soap, "30"]).1, 1);
    assert_eq!(run(&[t.list]), (t.shown.to_string(), 0));
    // what the tutorial shows
    let guide = fs::read_to_string(root().join(t.guide)).unwrap();
    assert!(guide.contains(t.shown));

    let mut child = brique()
        .args(["run", "--allow-fs", "--allow-net", "--", "site", "0"])
        .current_dir(&dir)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let address = line.trim().rsplit('/').next().unwrap().to_string();
    let ask = |method: &str, path: &str, body: &str| {
        let mut s = std::net::TcpStream::connect(&address).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(20)))
            .unwrap();
        let length = body.len();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nContent-Length: {length}\r\n\r\n{body}"
        )
        .unwrap();
        let mut text = String::new();
        let _ = s.read_to_string(&mut text);
        text
    };
    // says nothing, and keeps nobody waiting
    let _silent = std::net::TcpStream::connect(&address).unwrap();
    let [name, quantity, price] = t.fields;
    let (sell, add) = (format!("/{}", t.sell), format!("/{}", t.add));
    let answers = [
        ask("POST", &sell, &format!("{name}={soap}&{quantity}=2")),
        ask("POST", &sell, &format!("{name}={soap}&{quantity}=50")),
        ask(
            "POST",
            &add,
            &format!("{name}=%3Cb%3E&{quantity}=1&{price}=5"),
        ),
        ask("GET", "/", ""),
        ask("GET", "/x", ""),
    ];
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(answers[0].starts_with("HTTP/1.1 303 "), "{answers:?}");
    assert!(answers[1].contains(t.left), "{answers:?}");
    assert!(answers[2].starts_with("HTTP/1.1 303 "), "{answers:?}");
    assert!(answers[3].contains("<td>&lt;b></td>"), "{answers:?}");
    assert!(answers[4].starts_with("HTTP/1.1 404 "), "{answers:?}");

    // a test that forgets the name of the project is told what to write
    fs::write(dir.join("tests/stock.bq"), "import stock;\n").unwrap();
    let o = brique()
        .args(["check", "tests/stock.bq"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let advice = format!("write `import {}::stock;`", t.folder);
    assert!(stderr(&o).contains(&advice), "{}", stderr(&o));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn several_visitors_at_once() {
    let dir = new_dir("visitors");
    let src = fs::read_to_string(root().join("tests/network_tasks.bq")).unwrap();
    let want = fs::read_to_string(root().join("tests/network_tasks.expected")).unwrap();
    let (out, err, code) = three_ways(&dir, &src, &["--allow-net"], &[]);
    assert_eq!((out, err.as_str(), code), (want, "", 0));
    fs::remove_dir_all(&dir).unwrap();
}

/// Waiting for somebody is not turning round for nothing.
#[test]
fn the_step_limit_starts_again_after_a_wait() {
    let dir = new_dir("steps");
    let busy = "async fn spin() { loop { yield_now(); } }\nlet t = spin();\nawait sleep(1);\nprint(\"awake\");\nawait t;\n";
    let patient =
        "for i in 0..40 {\n    for j in 0..100 { }\n    await sleep(1);\n}\nprint(\"done\");\n";
    for (src, out, code) in [(busy, "", 3), (patient, "done\n", 0)] {
        let file = dir.join("steps.bq");
        fs::write(&file, src).unwrap();
        for extra in [&[][..], &["--native"][..]] {
            if !extra.is_empty() && !cfg!(feature = "native") {
                continue;
            }
            let o = brique()
                .args(["run", "--max-steps", "3000"])
                .args(extra)
                .arg(&file)
                .output()
                .unwrap();
            assert_eq!(o.status.code(), Some(code), "{src}: {}", stderr(&o));
            if code == 0 {
                assert_eq!(stdout(&o), out);
            }
        }
    }
    fs::remove_dir_all(&dir).unwrap();
}

/// An `https` server with this certificate, which answers every request.
fn https_server(certificate: &str) -> u16 {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    use std::io::{Read, Write};
    let file = |name: &str| root().join("tests/tls").join(name);
    let chain = vec![CertificateDer::from_pem_file(file(certificate)).unwrap()];
    let key = PrivateKeyDer::from_pem_file(file("server.key")).unwrap();
    #[allow(deprecated)] // as in `brique-tls`
    let ciphers = rustls::crypto::ring::default_provider();
    let config = rustls::ServerConfig::builder_with_provider(ciphers.into())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    let config = std::sync::Arc::new(config);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let tls = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut s = rustls::StreamOwned::new(tls, s.unwrap());
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !String::from_utf8_lossy(&request).contains("\r\n\r\n") {
                // the client refuses a bad certificate, and leaves
                match s.read(&mut chunk) {
                    Ok(n) if n > 0 => request.extend_from_slice(&chunk[..n]),
                    _ => break,
                }
            }
            let request = String::from_utf8_lossy(&request).into_owned();
            let path = request.split(' ').nth(1).unwrap_or("").to_string();
            let answer = match path.as_str() {
                "/moved" => "HTTP/1.1 302 Found\r\nLocation: /here\r\n\r\n".to_string(),
                "/cut" | "/end" => "HTTP/1.1 200 OK\r\n\r\nuntil the end".to_string(),
                _ => {
                    let first = request.lines().next().unwrap_or("").to_string();
                    let n = first.len();
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {n}\r\n\r\n{first}")
                }
            };
            let _ = s.write_all(answer.as_bytes());
            if path != "/cut" {
                s.conn.send_close_notify();
            }
            let _ = s.flush();
        }
    });
    port
}

#[test]
fn https() {
    let dir = new_dir("https");
    let good = https_server("good.pem");
    // a server that does not encrypt
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let plain = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for s in listener.incoming() {
            let mut s = s.unwrap();
            let _ = s.read(&mut [0; 4096]);
            let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        }
    });
    let src = "fn ask(port: String, path: String) {\n\
             match http_get(\"https://localhost:{port}{path}\") {\n\
                 Ok(answer) => { print(answer); }\n\
                 Err(why) => { print(split(why, \"`: \")[1]); }\n\
             }\n\
         }\n\
         let ports = args();\n\
         ask(ports[0], \"/a?b\");\n\
         ask(ports[0], \"/moved\");\n\
         ask(ports[0], \"/end\");\n\
         ask(ports[0], \"/cut\");\n\
         print(is_ok(http_get(\"https://127.0.0.1:{ports[0]}/\")));\n\
         match await http_request(\"POST\", \"https://localhost:{ports[0]}/p\", {}, \"x\") {\n\
             Ok((_status, _headers, body)) => { print(body); }\n\
             Err(why) => { print(why); }\n\
         }\n\
         for port in slice(ports, 1, 4) { ask(port, \"/\"); }\n";
    let ports = [
        good,
        https_server("expired.pem"),
        https_server("other.pem"),
        https_server("alone.pem"),
        plain,
    ]
    .map(|p| p.to_string());
    let ports: Vec<&str> = ports.iter().map(String::as_str).collect();
    let (out, err, code) = three_ways(&dir, src, &["--allow-net"], &ports);
    let refused = "the certificate of the server is refused: ";
    let want = format!(
        "(200, \"GET /a?b HTTP/1.1\")\n(200, \"GET /here HTTP/1.1\")\n(200, \"until the end\")\n\
         cannot read: the connection was cut before the end\ntrue\nPOST /p HTTP/1.1\n\
         {refused}it has expired, or the date of this computer is wrong\n\
         {refused}it belongs to another server\n\
         {refused}nobody this computer trusts has signed it\n\
         the server does not speak `https` on this port\n"
    );
    assert_eq!(out, want);
    assert_eq!((err.as_str(), code), ("", 0));

    // without the authority of the tests, even the good one is refused
    let o = brique()
        .args(["run", "--allow-net"])
        .arg(dir.join("program.bq"))
        .args(&ports)
        .env_remove("SSL_CERT_FILE")
        .output()
        .unwrap();
    assert!(stdout(&o).starts_with(&format!("{refused}nobody")), "{o:?}");
    fs::remove_dir_all(&dir).unwrap();
}

/// `tls_listen`: a visitor who checks the certificate is answered, and told that the
/// answer is complete; one who does not speak `https` does not stop the server.
#[test]
fn https_server_of_a_program() {
    use rustls::pki_types::{pem::PemObject, CertificateDer, ServerName};
    use std::io::{BufRead, Read, Write};
    let dir = new_dir("tls_listen");
    let file = |name: &str| {
        let path = root().join("tests/tls").join(name);
        path.to_str().unwrap().replace('\\', "/")
    };
    let source = "fn serve() -> Result<Unit, String> {\n\
             let certificate = read_file(args()[0])?;\n\
             let key = read_file(args()[1])?;\n\
             print(is_err(tls_listen(\"127.0.0.1\", 0, \"nothing\", key)));\n\
             let listener = tls_listen(\"127.0.0.1\", 0, certificate, key)?;\n\
             print(local_port(listener));\n\
             for _ in 0..2 {\n\
                 let visitor = tcp_accept(listener)?;\n\
                 match http_read(visitor) {\n\
                     Ok((method, path, query, headers, body)) => {\n\
                         http_reply(visitor, 200, {}, \"{method} {path} {body}\")?;\n\
                     }\n\
                     Err(why) => { close(visitor); print(\"refused\"); }\n\
                 }\n\
             }\n\
             return Ok();\n\
         }\n\
         unwrap(serve());\n";
    fs::write(dir.join("server.bq"), source).unwrap();
    for native in [false, true] {
        let mut command = brique();
        command.args(["run", "--allow-fs", "--allow-net"]);
        if native {
            command.arg("--native");
        }
        let mut server = command
            .arg(dir.join("server.bq"))
            .args([file("good.pem"), file("server.key")])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(server.stdout.take().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), "true");
        let port: u16 = lines.next().unwrap().unwrap().parse().unwrap();

        // plain text where encryption is expected
        let mut plain = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        plain.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        let _ = plain.read_to_end(&mut Vec::new());
        assert_eq!(lines.next().unwrap().unwrap(), "refused");

        let mut authorities = rustls::RootCertStore::empty();
        authorities
            .add(CertificateDer::from_pem_file(file("ca.pem")).unwrap())
            .unwrap();
        #[allow(deprecated)] // as in `brique-tls`
        let ciphers = rustls::crypto::ring::default_provider();
        let config = rustls::ClientConfig::builder_with_provider(ciphers.into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(authorities)
            .with_no_client_auth();
        let name = ServerName::try_from("localhost").unwrap();
        let tls = rustls::ClientConnection::new(config.into(), name).unwrap();
        let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut visitor = rustls::StreamOwned::new(tls, stream);
        visitor
            .write_all(b"POST /hello HTTP/1.1\r\nHost: localhost\r\nContent-Length: 3\r\n\r\nabc")
            .unwrap();
        let mut answer = String::new();
        // an end without the goodbye of the encryption would be an error
        visitor.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        assert!(answer.ends_with("POST /hello abc"), "{answer}");
        assert!(server.wait().unwrap().success());
    }
    fs::remove_dir_all(&dir).unwrap();
}

/// `start_command` and the others, with `brique` itself as the other program so
/// that this runs on every system.
#[test]
fn running_programs() {
    let dir = new_dir("running");
    let echo = "while true {\n\
             match read_line() {\n\
                 Ok(line) => { if line == \"stop\" { break; } print(\"got {line}\"); }\n\
                 Err(why) => { break; }\n\
             }\n\
         }\n\
         print(\"bye\");\n";
    let source = "async fn next(program: Process) -> String {\n\
             return unwrap_or(await read_output(program), \"ended\");\n\
         }\n\
         async fn talk() -> Result<Unit, String> {\n\
             let brique = args()[0];\n\
             let child = [\"run\", args()[1]];\n\
             let (code, output, errors) = run_command_input(brique, child, \"a\\nb\\n\")?;\n\
             print(\"{code} {split(trim(output), \"\\n\")}\");\n\
             let program = start_command(brique, child)?;\n\
             write_input(program, \"one\\n\")?;\n\
             print(await next(program));\n\
             write_input(program, \"stop\\n\")?;\n\
             let (c2, o2, e2) = wait_command(program)?;\n\
             print(\"{c2} {trim(o2)} {is_running(program)}\");\n\
             // a task waits for a line that never comes, until another stops it\n\
             let silent = start_command(brique, child)?;\n\
             let waiting = next(silent);\n\
             await sleep(200);\n\
             kill_command(silent);\n\
             print(await waiting);\n\
             let (c3, o3, e3) = wait_command(silent)?;\n\
             print(c3 != 0);\n\
             close(silent);\n\
             print(is_err(wait_command(silent)));\n\
             return Ok();\n\
         }\n\
         unwrap(await talk());\n";
    fs::write(dir.join("echo.bq"), echo).unwrap();
    fs::write(dir.join("talk.bq"), source).unwrap();
    for native in [false, true] {
        let mut command = brique();
        command.args(["run", "--allow-run"]);
        if native {
            command.arg("--native");
        }
        let o = command
            .arg(dir.join("talk.bq"))
            .arg(env!("CARGO_BIN_EXE_brique"))
            .arg(dir.join("echo.bq"))
            .output()
            .unwrap();
        assert_eq!(
            stdout(&o),
            "0 [\"got a\", \"got b\", \"bye\"]\ngot one\n0 bye false\nended\ntrue\ntrue\n",
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}
