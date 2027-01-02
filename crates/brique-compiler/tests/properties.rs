//! Properties that must hold for any program, tried on random ones.

mod support;

use brique_compiler::{check, compile, compile_unoptimized};
use brique_diagnostics::SourceFile;
use brique_vm::{run, Limits};
use proptest::prelude::*;

/// What a program prints on the VM, and the error that stops it.
fn ran(module: brique_bytecode::Module) -> (String, Option<String>) {
    let module = brique_bytecode::verify(module).expect("the compiler's code is accepted");
    let mut out = Vec::new();
    let end = run(&module, &mut out, Limits::default());
    let text = String::from_utf8(out).expect("UTF-8");
    (text, end.err().map(|e| e.message))
}

fn matches(found: &(String, Option<String>), want: &(String, Option<&str>)) -> bool {
    let error = match (&found.1, want.1) {
        (None, None) => true,
        (Some(e), Some(w)) => e.contains(w),
        _ => false,
    };
    found.0 == want.0 && error
}

/// Any text made of the words of the language, most of it nonsense.
fn words() -> impl Strategy<Value = String> {
    let word = prop::sample::select(vec![
        "fn", "let", "var", "if", "else", "for", "in", "while", "match", "return", "struct",
        "enum", "impl", "trait", "async", "await", "import", "const", "pub", "Int", "String",
        "List", "x", "y", "f", "print", "Some", "None", "Ok", "1", "2.5", "\"a{x}\"", "'c'", "(",
        ")", "{", "}", "[", "]", "<", ">", ",", ";", ":", "::", ".", "..", "->", "=>", "=", "==",
        "+", "-", "*", "/", "%", "!", "&&", "||", "|", "?", "_", "\n",
    ]);
    prop::collection::vec(word, 0..60).prop_map(|w| w.join(" "))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]

    /// The optimizer changes nothing, and both agree with a plain interpreter.
    #[test]
    fn programs_print_what_they_should(p in support::program()) {
        let source = p.source();
        let file = SourceFile::new("t.bq", source.as_str());
        let want = p.expected();
        let plain = compile_unoptimized(&file).map_err(|d| {
            TestCaseError::fail(format!("does not compile: {d:?}\n{source}"))
        })?;
        let optimized = compile(&file).expect("it compiled");
        let plain = ran(plain);
        prop_assert!(matches(&plain, &want), "{plain:?} instead of {want:?}\n{source}");
        prop_assert_eq!(ran(optimized), plain, "{}", source);
    }

    /// Formatting keeps the meaning, and formatting again changes nothing.
    #[test]
    fn formatting_is_stable(p in support::program()) {
        let source = p.source();
        let formatted = brique_formatter::format(&source).expect("it parses");
        let again = brique_formatter::format(&formatted).expect("it parses");
        prop_assert_eq!(&again, &formatted);
        let before = compile(&SourceFile::new("t.bq", source.as_str())).expect("it compiles");
        let after = compile(&SourceFile::new("t.bq", formatted.as_str())).map_err(|d| {
            TestCaseError::fail(format!("no longer compiles: {d:?}\n{formatted}"))
        })?;
        prop_assert_eq!(ran(after), ran(before), "{}", formatted);
    }

    /// The compiled file can be written and read back.
    #[test]
    fn bytecode_survives_its_file(p in support::program()) {
        let module = compile(&SourceFile::new("t.bq", p.source())).expect("it compiles");
        let bytes = module.encode().expect("it is small");
        prop_assert_eq!(brique_bytecode::Module::decode(&bytes).expect("just written"), module);
    }

    /// A damaged file is refused, or runs within its limits: never a crash.
    #[test]
    fn damaged_bytecode_is_harmless(
        p in support::program(),
        damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..4),
    ) {
        let module = compile(&SourceFile::new("t.bq", p.source())).expect("it compiles");
        let mut bytes = module.encode().expect("it is small");
        for (at, value) in damage {
            let i = at.index(bytes.len());
            bytes[i] = value;
        }
        let decoded = brique_bytecode::Module::decode(&bytes);
        if let Ok(module) = decoded.map_err(drop).and_then(|m| {
            brique_bytecode::verify(m).map_err(drop)
        }) {
            let limits = Limits {
                max_steps: 10_000,
                max_string_len: 10_000,
                max_collection_len: 10_000,
                ..Limits::default()
            };
            let _ = run(&module, &mut Vec::new(), limits);
        }
    }

    /// Whatever the text, the front end answers.
    #[test]
    fn the_checker_never_crashes(text in prop_oneof![words(), any::<String>()]) {
        let _ = check(&SourceFile::new("t.bq", text.as_str()));
        let _ = brique_formatter::format(&text);
    }
}
