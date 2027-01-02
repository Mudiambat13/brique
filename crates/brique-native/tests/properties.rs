//! Random programs: compiled code must do exactly what the VM does.

#[path = "../../brique-compiler/tests/support/mod.rs"]
mod support;

use brique_compiler::{check, compile_verified};
use brique_diagnostics::SourceFile;
use brique_native::{run as run_native, NativeError};
use brique_vm::{run, Limits};
use proptest::prelude::*;

proptest! {
    // making machine code takes longer than making bytecode
    #![proptest_config(ProptestConfig { cases: 100, ..ProptestConfig::default() })]

    #[test]
    fn native_code_behaves_like_the_vm(p in support::program()) {
        let source = p.source();
        let file = SourceFile::new("t.bq", source.as_str());

        let module = compile_verified(&file).expect("it compiles");
        let mut out = Vec::new();
        let vm = run(&module, &mut out, Limits::default());
        let vm = (String::from_utf8(out).expect("UTF-8"), vm.err().map(|e| e.to_string()));

        let hir = check(&file).expect("it compiles");
        let mut out = Vec::new();
        let native = match run_native(&hir, &file, &mut out, Limits::default()) {
            Ok(()) => None,
            Err(NativeError::Runtime(e)) => Some(e.to_string()),
            Err(e) => return Err(TestCaseError::fail(format!("{e}\n{source}"))),
        };
        let native = (String::from_utf8(out).expect("UTF-8"), native);
        prop_assert_eq!(&native, &vm, "{}", source);
        prop_assert_eq!(native.0, p.expected().0, "{}", source);
    }
}
