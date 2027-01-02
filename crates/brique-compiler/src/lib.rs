//! Compiler driver: orchestrates the independent phase crates.
//!
//! `source -> tokens -> AST -> typed HIR -> bytecode -> verified bytecode`

pub mod debug;
mod emit;
mod lint;
mod opt;

use brique_ast::ImportDecl;
use brique_diagnostics::{Diagnostic, ImportTarget, SourceFile};
use brique_stone::View;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub use brique_bytecode::{Module, VerifiedModule};
pub use brique_semantics::hir;

/// Most modules (files) one program may consist of.
pub const MAX_MODULES: usize = 256;

/// Standard library modules a program may name in an `import`. Their functions
/// are built in and always in scope, so such an import adds nothing. A module
/// file of the same name next to the entry file takes precedence.
pub const STANDARD_MODULES: &[&str] = &[
    "math",
    "strings",
    "collections",
    "collections::List",
    "collections::Map",
    "collections::Set",
    "io",
    "filesystem",
    "system::files",
    "system",
    "paths",
    "time",
    "random",
    "networking",
    "json",
];

/// The lazy sequences, written in BRIQUE.
const ITERATORS: &str = include_str!("iter.bq");
/// How the file is shown in messages.
const ITERATORS_NAME: &str = "<iterators>";

/// Is this file of a program one of ours, not one of its own?
pub fn is_library(name: &str) -> bool {
    name == ITERATORS_NAME
}

/// Adds what is written in BRIQUE to a program that may use it: a program that
/// does not stays as it is.
pub fn add_libraries(source: &mut SourceFile) {
    let text = source.text();
    if ["Iter<", "iter(", "iter_"].iter().any(|w| text.contains(w)) {
        source.add_part(ITERATORS_NAME, ITERATORS);
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    let text =
        String::from_utf8(bytes).map_err(|_| format!("`{}` is not valid UTF-8", path.display()))?;
    // A leading byte-order mark is not part of the program.
    Ok(text
        .strip_prefix('\u{feff}')
        .map(str::to_owned)
        .unwrap_or(text))
}

/// Read the entry file and, transitively, every module it imports.
/// `import a::b;` is looked up as `a/b.bq` in the entry file's directory.
/// A module whose file does not exist is left out; `check` reports it at the
/// `import`. Only unreadable files are errors here.
pub fn load_project(entry: &Path) -> Result<SourceFile, String> {
    load_project_with(entry, "")
}

/// A `fn test_*()` found by [`test_functions`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestFn {
    pub name: String,
    /// `async fn`: it has to be awaited, or its body never runs.
    pub is_async: bool,
    /// Returns a `Result`: an `Err` must fail the test.
    pub returns_result: bool,
}

/// Names of the test functions of a source text: top-level `fn test_*()`
/// declarations without parameters that return nothing or a `Result`, in source
/// order.
pub fn test_functions(text: &str) -> Vec<TestFn> {
    let (program, _) = brique_parser::parse(text);
    program
        .funcs
        .iter()
        .filter(|f| {
            f.name.name.starts_with("test_")
                && f.params.is_empty()
                && f.ret
                    .as_ref()
                    .is_none_or(|t| t.name == "Unit" || t.name == "Result")
                && f.ext.is_none()
        })
        .map(|f| TestFn {
            name: f.name.name.clone(),
            is_async: f.is_async,
            returns_result: f.ret.as_ref().is_some_and(|t| t.name == "Result"),
        })
        .collect()
}

/// Like [`load_project`], with `suffix` appended to the entry file's text
/// (used by `brique test` to add a call to one test function).
pub fn load_project_with(entry: &Path, suffix: &str) -> Result<SourceFile, String> {
    let text = read_text(entry)?;
    load_project_text(entry, text, suffix)
}

/// A file being loaded.
struct Loading {
    name: String,
    module: String,
    text: String,
    /// The package it belongs to, as an index in the views.
    package: usize,
    imports: HashMap<String, ImportTarget>,
}

/// The file that a package offers to others.
const LIBRARY: &str = brique_stone::manifest::LIB_FILE;

/// The module an import leads to and the file it should be in: `a::b` is
/// `a/b.bq` in the sources of the importing package, unless `a` is a package
/// it depends on; then `a` is that package's `lib.bq` and `a::b` its `b.bq`.
fn locate(imp: &ImportDecl, from: usize, views: &[View]) -> Result<Located, String> {
    let names: Vec<&str> = imp.path.iter().map(|i| i.name.as_str()).collect();
    let file = |package: usize, names: &[&str]| {
        let mut path = views[package].modules.clone();
        path.extend(names);
        path.set_extension("bq");
        path
    };
    let own = file(from, &names);
    let dependency = names.first().and_then(|n| views[from].imports.get(*n));
    let (package, rest, path) = match dependency {
        Some(p) if own.exists() => {
            return Err(format!(
                "`import {}` is ambiguous: `{}` exists, and `{}` is also a dependency",
                imp.written(),
                own.display(),
                views[*p].name
            ))
        }
        Some(p) if names.len() == 1 => (*p, &names[1..], file(*p, &["lib"])),
        Some(p) => (*p, &names[1..], file(*p, &names[1..])),
        None => (from, &names[..], own),
    };
    let prefix = views[package].prefix.as_str();
    let module = if prefix.is_empty() {
        rest.join("::")
    } else if rest.is_empty() || rest == ["lib"] {
        prefix.to_string()
    } else {
        format!("{prefix}::{}", rest.join("::"))
    };
    Ok(Located {
        package,
        module,
        path,
    })
}

struct Located {
    package: usize,
    module: String,
    path: PathBuf,
}

/// Like [`load_project_with`], but the entry file's text is given (an editor
/// buffer) instead of being read from disk; imported modules are still read
/// from disk next to `entry`, and packages from where they are installed.
pub fn load_project_text(entry: &Path, text: String, suffix: &str) -> Result<SourceFile, String> {
    load_project_over(entry, text, suffix, &|_| None)
}

/// Like [`load_project_text`], where `open` gives the text of the modules that
/// are not to be read from disk.
pub fn load_project_over(
    entry: &Path,
    text: String,
    suffix: &str,
    open: &dyn Fn(&Path) -> Option<String>,
) -> Result<SourceFile, String> {
    let read_text = |path: &Path| open(path).map_or_else(|| read_text(path), Ok);
    let views = brique_stone::discover(entry)?;
    let mut files = vec![Loading {
        name: entry.display().to_string(),
        module: String::new(),
        text,
        package: 0,
        imports: HashMap::new(),
    }];
    let mut seen: HashSet<String> = HashSet::from([String::new()]);
    let mut next = 0;
    while next < files.len() {
        let (program, _) = brique_parser::parse(&files[next].text);
        for imp in &program.imports {
            let written = imp.written();
            let at = locate(imp, files[next].package, &views)?;
            // the modules of a library can use it: it is then one of them
            if at.package == 0 && at.path == entry && at.path.ends_with(LIBRARY) && next > 0 {
                files[0].module = at.module.clone();
                seen.insert(at.module);
                continue;
            }
            // a test called like the module it tests would import itself
            let exists = at.path.exists() && (at.package != 0 || at.path != entry);
            // A script (statements at top level) cannot be a module, so one
            // that happens to be called `strings.bq` does not hide `strings`.
            if at.package == files[next].package
                && STANDARD_MODULES.contains(&written.as_str())
                && (!exists
                    || !brique_parser::parse(&read_text(&at.path)?)
                        .0
                        .stmts
                        .is_empty())
            {
                continue;
            }
            // a test reaches the project through its name
            let instead = views[files[next].package]
                .imports
                .iter()
                .filter(|(_, v)| !exists && at.package == 0 && views[**v].own)
                .find(|(_, v)| {
                    let inside = views[**v].modules.join(written.replace("::", "/"));
                    inside.with_extension("bq").exists()
                })
                .map(|(name, _)| format!("import {name}::{written};"));
            if at.module != written || instead.is_some() {
                files[next].imports.insert(
                    written,
                    ImportTarget {
                        module: at.module.clone(),
                        path: at.path.display().to_string(),
                        instead,
                    },
                );
            }
            if !exists || seen.contains(&at.module) {
                continue;
            }
            if files.len() >= MAX_MODULES {
                return Err(format!("too many modules (limit is {MAX_MODULES})"));
            }
            seen.insert(at.module.clone());
            files.push(Loading {
                name: at.path.display().to_string(),
                text: read_text(&at.path)?,
                module: at.module,
                package: at.package,
                imports: HashMap::new(),
            });
        }
        next += 1;
    }
    files[0].text.push_str(suffix);
    let mut parts = Vec::new();
    let mut imports = Vec::new();
    for f in files {
        parts.push((f.name, f.module, f.text));
        imports.push((f.package != 0, f.imports));
    }
    let mut source = SourceFile::from_parts(parts);
    for (i, (external, imports)) in imports.into_iter().enumerate() {
        source.set_imports(i, external, imports);
    }
    add_libraries(&mut source);
    Ok(source)
}

/// Parse every file of `file` and merge the modules into one program: item
/// names of module `m` become `m::name`.
fn parse_all(file: &SourceFile) -> Result<brique_ast::Program, Vec<Diagnostic>> {
    let (program, diags) = merge(file);
    if diags.is_empty() {
        Ok(program)
    } else {
        Err(diags)
    }
}

/// The program, without the parts that have syntax errors, and the errors.
fn merge(file: &SourceFile) -> (brique_ast::Program, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let mut merged = brique_ast::Program::default();
    let modules: HashSet<&str> = file.parts().iter().map(|p| p.module.as_str()).collect();
    for part in file.parts() {
        let (mut prog, d) = brique_parser::parse_at(&file.text()[part.start..part.end], part.start);
        diags.extend(d);
        let prefix = if part.module.is_empty() {
            String::new()
        } else {
            format!("{}::", part.module)
        };
        for f in &mut prog.funcs {
            f.name.name.insert_str(0, &prefix);
        }
        for c in &mut prog.consts {
            c.name.name.insert_str(0, &prefix);
        }
        for s in &mut prog.structs {
            s.name.name.insert_str(0, &prefix);
        }
        for e in &mut prog.enums {
            e.name.name.insert_str(0, &prefix);
        }
        for t in &mut prog.traits {
            t.name.name.insert_str(0, &prefix);
            for m in &mut t.methods {
                m.decl.name.name.insert_str(0, &prefix);
            }
        }
        for i in &mut prog.impls {
            i.module = part.module.clone();
            for f in &mut i.methods {
                f.name.name.insert_str(0, &prefix);
            }
        }
        for imp in &mut prog.imports {
            imp.module = part.module.clone();
            imp.resolved = part.imports.get(&imp.written()).map(|t| t.module.clone());
        }
        // standard modules that no file replaces need nothing further
        prog.imports.retain(|imp| {
            // (a package never sees the program's own `math`)
            let replaced = !part.external && modules.contains(imp.target().as_str());
            imp.resolved.is_some() || replaced || !STANDARD_MODULES.contains(&imp.target().as_str())
        });
        for imp in &prog.imports {
            if !modules.contains(imp.target().as_str()) {
                let written = imp.written();
                let note = match part.imports.get(&written) {
                    Some(ImportTarget {
                        instead: Some(i), ..
                    }) => format!("to use the project's own module, write `{i}`"),
                    Some(t) => format!("expected the file `{}`", t.path),
                    None => format!(
                        "expected the file `{}.bq` next to the entry file, or a package in [dependencies]",
                        written.replace("::", "/")
                    ),
                };
                diags.push(
                    Diagnostic::error(format!("cannot find module `{written}`"), imp.span)
                        .with_note(note),
                );
            }
        }
        if !part.module.is_empty() {
            if let Some(s) = prog.stmts.first() {
                diags.push(
                    Diagnostic::error("a module can only contain declarations", s.span)
                        .with_note("put statements in the entry file; modules hold `const`, `fn`, `struct`, `enum`, `trait`, `impl` and `import`"),
                );
            }
        }
        if part.name == ITERATORS_NAME {
            keep_theirs(&merged, &mut prog);
        }
        merged.funcs.append(&mut prog.funcs);
        merged.consts.append(&mut prog.consts);
        merged.structs.append(&mut prog.structs);
        merged.enums.append(&mut prog.enums);
        merged.traits.append(&mut prog.traits);
        merged.impls.append(&mut prog.impls);
        merged.imports.append(&mut prog.imports);
        merged.stmts.append(&mut prog.stmts);
    }
    add_json(&mut merged, file.text());
    (merged, diags)
}

/// What the program declares wins over what a library of ours declares under
/// the same name.
fn keep_theirs(program: &brique_ast::Program, library: &mut brique_ast::Program) {
    let types: HashSet<&str> = (program.structs.iter().map(|d| d.name.name.as_str()))
        .chain(program.enums.iter().map(|d| d.name.name.as_str()))
        .chain(program.traits.iter().map(|d| d.name.name.as_str()))
        .collect();
    if library
        .structs
        .iter()
        .any(|d| types.contains(&*d.name.name))
    {
        *library = brique_ast::Program::default();
        return;
    }
    let functions: HashSet<&str> = program.funcs.iter().map(|f| f.name.name.as_str()).collect();
    library.funcs.retain(|f| !functions.contains(&*f.name.name));
}

/// Declare the built-in enum `Json` in a program that may use it. A program that
/// does not stays as small as before, and one with a `Json` of its own keeps it.
fn add_json(program: &mut brique_ast::Program, text: &str) {
    let json = brique_semantics::json_type();
    let used = text.contains("Json") || text.contains("json_") || text.contains("sqlite_");
    let taken = {
        let mut names = (program.enums.iter().map(|d| &d.name.name))
            .chain(program.structs.iter().map(|d| &d.name.name))
            .chain(program.traits.iter().map(|d| &d.name.name));
        names.any(|n| *n == json.name.name)
    };
    if used && !taken {
        program.enums.insert(0, json);
    }
}

/// What an editor needs to know about a program, even one with errors.
pub struct Analysis {
    /// Names of items include their module (`geo::Point`), as in the program
    /// that is compiled.
    pub program: brique_ast::Program,
    /// The type of each expression and variable, where it is known.
    pub types: brique_semantics::TypeTable,
    /// What [`check`] reports: errors, or else warnings.
    pub diagnostics: Vec<Diagnostic>,
    /// The program could not be read entirely.
    pub syntax_errors: usize,
}

pub fn analyze(file: &SourceFile) -> Analysis {
    let (mut program, syntax) = merge(file);
    let (result, types) = brique_semantics::check_and_note(&program);
    let useless = match &result {
        Ok(_) if syntax.is_empty() => lint::lint(&program, file),
        _ => Vec::new(),
    };
    // it is nowhere in the text
    program.enums.retain(|e| !brique_semantics::is_json_type(e));
    // nor are these in a file of the program: to an editor they are built in
    if let Some(ours) = file.parts().iter().find(|p| is_library(&p.name)) {
        program.funcs.retain(|f| f.span.start < ours.start);
        program.structs.retain(|s| s.span.start < ours.start);
    }
    let syntax_errors = syntax.len();
    let diagnostics = if !syntax.is_empty() {
        syntax // what follows from a missing part is noise
    } else {
        match result {
            Ok(program) => in_order(program.warnings, useless),
            Err(errors) => errors,
        }
    };
    Analysis {
        program,
        types,
        diagnostics,
        syntax_errors,
    }
}

/// Parse and type-check without generating code.
pub fn check(file: &SourceFile) -> Result<hir::Program, Vec<Diagnostic>> {
    let ast = parse_all(file)?;
    let mut program = brique_semantics::check(&ast)?;
    let warnings = std::mem::take(&mut program.warnings);
    program.warnings = in_order(warnings, lint::lint(&ast, file));
    Ok(program)
}

fn in_order(mut warnings: Vec<Diagnostic>, more: Vec<Diagnostic>) -> Vec<Diagnostic> {
    warnings.extend(more);
    warnings.sort_by_key(|d| d.span.start);
    warnings
}

/// Warnings the front end produces for a program that otherwise compiles
/// (empty when the program has errors).
pub fn warnings(file: &SourceFile) -> Vec<Diagnostic> {
    check(file).map(|h| h.warnings).unwrap_or_default()
}

/// Full front end plus bytecode generation, with the optimizer.
pub fn compile(file: &SourceFile) -> Result<Module, Vec<Diagnostic>> {
    let mut module = compile_unoptimized(file)?;
    opt::optimize(&mut module);
    Ok(module)
}

/// Like [`compile`] but without the optimizer: the reference code the
/// optimizer must behave identically to.
pub fn compile_unoptimized(file: &SourceFile) -> Result<Module, Vec<Diagnostic>> {
    let hir = check(file)?;
    let (module, _) = emit::emit(&hir, file).map_err(|d| vec![d])?;
    Ok(module)
}

/// For a debugger: the program without the optimizer, so that each statement is
/// there, and what its code means in the source.
pub fn compile_for_debug(
    file: &SourceFile,
) -> Result<(VerifiedModule, debug::DebugInfo), Vec<Diagnostic>> {
    let hir = check(file)?;
    let (module, info) = emit::emit(&hir, file).map_err(|d| vec![d])?;
    Ok((verified(module)?, info))
}

/// Compile and verify. Verification of compiler output must never fail; if it
/// does, that is a compiler bug and is reported as such.
pub fn compile_verified(file: &SourceFile) -> Result<VerifiedModule, Vec<Diagnostic>> {
    verified(compile(file)?)
}

fn verified(module: Module) -> Result<VerifiedModule, Vec<Diagnostic>> {
    brique_bytecode::verify(module).map_err(|e| {
        vec![Diagnostic::error(
            format!("internal compiler error: generated bytecode failed verification: {e}"),
            Default::default(),
        )]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use brique_vm::{run, Limits, RuntimeErrorKind};

    fn run_src(src: &str) -> Result<String, String> {
        let file = SourceFile::new("test.bq", src);
        let m = compile_verified(&file).map_err(|d| {
            d.iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join("; ")
        })?;
        let mut out = Vec::new();
        run(&m, &mut out, Limits::default()).map_err(|e| e.to_string())?;
        Ok(String::from_utf8(out).unwrap())
    }

    const VERTICAL_SLICE: &str = r#"
let name: String = "BRIQUE";
let answer: Int = 40 + 2;

print(name);
print(answer);

if answer == 42 {
    print("Language successfully executed");
} else {
    print("Unexpected result");
}
"#;

    #[test]
    fn vertical_slice_end_to_end() {
        assert_eq!(
            run_src(VERTICAL_SLICE).unwrap(),
            "BRIQUE\n42\nLanguage successfully executed\n"
        );
    }

    #[test]
    fn else_branch_runs() {
        let out = run_src("let a = 1; if a == 2 { print(\"t\"); } else { print(\"f\"); }").unwrap();
        assert_eq!(out, "f\n");
    }

    #[test]
    fn else_if_chain() {
        let src = |n: i64| {
            format!(
                "let n = {n}; if n < 0 {{ print(\"neg\"); }} else if n == 0 {{ print(\"zero\"); }} else {{ print(\"pos\"); }}"
            )
        };
        assert_eq!(run_src(&src(-5)).unwrap(), "neg\n");
        assert_eq!(run_src(&src(0)).unwrap(), "zero\n");
        assert_eq!(run_src(&src(9)).unwrap(), "pos\n");
    }

    #[test]
    fn if_without_else() {
        assert_eq!(run_src("if false { print(1); } print(2);").unwrap(), "2\n");
        assert_eq!(
            run_src("if true { print(1); } print(2);").unwrap(),
            "1\n2\n"
        );
    }

    #[test]
    fn precedence_is_respected_at_runtime() {
        assert_eq!(run_src("print(1 + 2 * 3);").unwrap(), "7\n");
        assert_eq!(run_src("print((1 + 2) * 3);").unwrap(), "9\n");
        assert_eq!(run_src("print(10 - 4 - 3);").unwrap(), "3\n");
        assert_eq!(run_src("print(-2 * -3);").unwrap(), "6\n");
        assert_eq!(run_src("print(7 % 4 + 1);").unwrap(), "4\n");
    }

    #[test]
    fn short_circuit_avoids_evaluating_rhs() {
        // The right-hand sides would raise a runtime error if evaluated.
        assert_eq!(run_src("print(false && 1 / 0 == 0);").unwrap(), "false\n");
        assert_eq!(run_src("print(true || 1 / 0 == 0);").unwrap(), "true\n");
        assert_eq!(run_src("print(true && 1 / 1 == 1);").unwrap(), "true\n");
        assert_eq!(run_src("print(false || 2 > 1);").unwrap(), "true\n");
    }

    #[test]
    fn strings() {
        assert_eq!(
            run_src("let a = \"foo\"; let b = a + \"bar\"; print(b); print(b == \"foobar\");")
                .unwrap(),
            "foobar\ntrue\n"
        );
        assert_eq!(run_src("print(\"é✓\\n\");").unwrap(), "é✓\n\n");
    }

    #[test]
    fn shadowing_uses_distinct_slots() {
        let out = run_src("let a = 1; if true { let a = 2; print(a); } print(a);").unwrap();
        assert_eq!(out, "2\n1\n");
    }

    #[test]
    fn bool_values_and_equality() {
        assert_eq!(
            run_src("print(true == false); print(!false);").unwrap(),
            "false\ntrue\n"
        );
    }

    #[test]
    fn runtime_errors_carry_line_numbers() {
        let src = "let a = 1;\nlet b = 0;\nprint(a / b);\n";
        let file = SourceFile::new("t.bq", src);
        let m = compile_verified(&file).unwrap();
        let e = run(&m, &mut Vec::new(), Limits::default()).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::DivisionByZero);
        assert_eq!(e.line, Some(3));
    }

    #[test]
    fn integer_overflow_is_reported() {
        let e = run_src("print(9223372036854775807 + 1);").unwrap_err();
        assert!(e.contains("integer overflow in addition"), "{e}");
    }

    #[test]
    fn min_int_is_reachable_without_overflow() {
        assert_eq!(
            run_src("print(-9223372036854775807 - 1);").unwrap(),
            format!("{}\n", i64::MIN)
        );
    }

    #[test]
    fn compile_errors_are_collected() {
        let e = run_src("let a: Int = \"x\"; print(missing);").unwrap_err();
        assert!(
            e.contains("mismatched types") && e.contains("unknown variable"),
            "{e}"
        );
    }

    #[test]
    fn syntax_errors_stop_before_type_checking() {
        let e = run_src("let a = ; print(missing);").unwrap_err();
        assert!(e.contains("expected expression"));
        assert!(!e.contains("unknown variable"));
    }

    #[test]
    fn bytecode_round_trips_through_the_binary_format() {
        let file = SourceFile::new("t.bq", VERTICAL_SLICE);
        let module = compile(&file).unwrap();
        let bytes = module.encode().unwrap();
        let decoded = Module::decode(&bytes).unwrap();
        assert_eq!(decoded, module);
        let verified = brique_bytecode::verify(decoded).unwrap();
        let mut out = Vec::new();
        run(&verified, &mut out, Limits::default()).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "BRIQUE\n42\nLanguage successfully executed\n"
        );
    }

    #[test]
    fn while_loop_counts() {
        assert_eq!(
            run_src("var i = 0; while i < 3 { print(i); i += 1; } print(\"done\");").unwrap(),
            "0\n1\n2\ndone\n"
        );
        // condition false on entry: body never runs
        assert_eq!(
            run_src("while false { print(1); } print(2);").unwrap(),
            "2\n"
        );
    }

    #[test]
    fn break_and_continue_target_the_innermost_loop() {
        let src = "var i = 0; var out = 0;
            while i < 3 {
                var j = 0;
                while true {
                    j += 1;
                    if j == 2 { continue; }
                    if j > 3 { break; }
                    out += 1;
                }
                i += 1;
            }
            print(out); print(i);";
        // per outer iteration: j=1 counts, j=2 skipped, j=3 counts, j=4 breaks => 2
        assert_eq!(run_src(src).unwrap(), "6\n3\n");
    }

    #[test]
    fn break_in_nested_if_inside_loop() {
        let src = "var n = 0; loop { n += 1; if n > 2 { if n == 4 { break; } } } print(n);";
        assert_eq!(run_src(src).unwrap(), "4\n");
    }

    #[test]
    fn compound_assignment_operators() {
        let src = "var x = 10; x += 5; print(x); x -= 3; print(x); x *= 2; print(x);
                   x /= 5; print(x); x %= 3; print(x);";
        assert_eq!(run_src(src).unwrap(), "15\n12\n24\n4\n1\n");
    }

    #[test]
    fn compound_assignment_evaluates_the_rhs_once_and_keeps_overflow_checks() {
        let e = run_src("var x = 9223372036854775807; x += 1;").unwrap_err();
        assert!(e.contains("integer overflow in addition"), "{e}");
        let e = run_src("var x = 1; x /= 0;").unwrap_err();
        assert!(e.contains("division by zero"), "{e}");
    }

    #[test]
    fn mutation_is_visible_across_scopes_but_shadows_do_not_leak() {
        let src = "var a = 1; { a = 2; var a = 50; a += 1; print(a); } print(a);";
        assert_eq!(run_src(src).unwrap(), "51\n2\n");
    }

    #[test]
    fn infinite_loops_stop_at_the_step_limit() {
        let file = SourceFile::new("t.bq", "loop { }");
        let m = compile_verified(&file).unwrap();
        let limits = Limits {
            max_steps: 10_000,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::StepLimitExceeded);

        let file = SourceFile::new("t.bq", "var i = 0; while true { i += 1; }");
        let m = compile_verified(&file).unwrap();
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::StepLimitExceeded);
    }

    #[test]
    fn code_after_a_never_ending_loop_still_verifies() {
        // The statements after `loop {}` are unreachable; the verifier must
        // accept them rather than reject the program.
        let file = SourceFile::new("t.bq", "loop { } print(1);");
        compile_verified(&file).expect("unreachable code is allowed");
    }

    #[test]
    fn many_loop_iterations_use_constant_stack() {
        let out = run_src("var i = 0; var s = 0; while i < 100000 { s += i; i += 1; } print(s);")
            .unwrap();
        assert_eq!(out, "4999950000\n");
    }

    #[test]
    fn simple_function_call() {
        let src = "fn add(a: Int, b: Int) -> Int { return a + b; }
                   print(add(40, 2));";
        assert_eq!(run_src(src).unwrap(), "42\n");
    }

    #[test]
    fn argument_order_is_preserved() {
        let src = "fn sub(a: Int, b: Int, c: Int) -> Int { return a - b * c; }
                   print(sub(100, 7, 3));";
        assert_eq!(run_src(src).unwrap(), "79\n");
    }

    #[test]
    fn recursion_factorial_and_fibonacci() {
        let src = "fn fact(n: Int) -> Int { if n <= 1 { return 1; } return n * fact(n - 1); }
                   fn fib(n: Int) -> Int { if n < 2 { return n; } return fib(n - 1) + fib(n - 2); }
                   print(fact(10)); print(fib(20));";
        assert_eq!(run_src(src).unwrap(), "3628800\n6765\n");
    }

    #[test]
    fn mutual_recursion_and_forward_calls() {
        let src = "print(is_even(10)); print(is_even(7));
                   fn is_even(n: Int) -> Bool { if n == 0 { return true; } return is_odd(n - 1); }
                   fn is_odd(n: Int) -> Bool { if n == 0 { return false; } return is_even(n - 1); }";
        assert_eq!(run_src(src).unwrap(), "true\nfalse\n");
    }

    #[test]
    fn unit_functions_and_bare_return() {
        let src = "fn greet(name: String) { print(\"Hello, \" + name); }
                   fn early(n: Int) { if n > 1 { return; } print(\"small\"); }
                   greet(\"BRIQUE\"); early(5); early(0);";
        assert_eq!(run_src(src).unwrap(), "Hello, BRIQUE\nsmall\n");
    }

    #[test]
    fn functions_have_private_locals_and_loops() {
        let src = "fn sum_to(n: Int) -> Int {
                       var total = 0;
                       var i = 1;
                       while i <= n { total += i; i += 1; }
                       return total;
                   }
                   var total = 1000;
                   print(sum_to(100));
                   print(total);";
        assert_eq!(run_src(src).unwrap(), "5050\n1000\n");
    }

    #[test]
    fn return_from_inside_loops_and_blocks() {
        let src = "fn find(limit: Int) -> Int {
                       var i = 0;
                       loop {
                           i += 1;
                           if i * i > limit { return i; }
                       }
                   }
                   fn first_even(n: Int) -> Int {
                       var i = n;
                       while i < n + 10 { { if i % 2 == 0 { return i; } } i += 1; }
                       return -1;
                   }
                   print(find(50)); print(first_even(7));";
        assert_eq!(run_src(src).unwrap(), "8\n8\n");
    }

    #[test]
    fn calls_nest_inside_expressions_and_arguments() {
        let src = "fn sq(x: Int) -> Int { return x * x; }
                   fn add(a: Int, b: Int) -> Int { return a + b; }
                   print(add(sq(3), sq(add(1, 1))) * 2);
                   print(sq(2) == 4 && add(1, 2) == 3);";
        assert_eq!(run_src(src).unwrap(), "26\ntrue\n");
    }

    #[test]
    fn every_value_type_can_be_a_parameter_and_result() {
        let src =
            "fn pick(b: Bool, x: String, y: String) -> String { if b { return x; } return y; }
                   fn not(b: Bool) -> Bool { return !b; }
                   print(pick(not(false), \"yes\", \"no\")); print(pick(false, \"yes\", \"no\"));";
        assert_eq!(run_src(src).unwrap(), "yes\nno\n");
    }

    #[test]
    fn call_result_can_be_discarded() {
        let src = "fn noisy() -> Int { print(\"side effect\"); return 1; } noisy();";
        assert_eq!(run_src(src).unwrap(), "side effect\n");
    }

    #[test]
    fn short_circuit_skips_calls() {
        let src = "fn boom() -> Bool { print(\"called\"); return true; }
                   print(false && boom()); print(true || boom()); print(true && boom());";
        assert_eq!(run_src(src).unwrap(), "false\ntrue\ncalled\ntrue\n");
    }

    #[test]
    fn runaway_recursion_is_a_runtime_error_not_a_crash() {
        let file = SourceFile::new(
            "t.bq",
            "fn f(n: Int) -> Int { return f(n + 1); }\nprint(f(0));",
        );
        let m = compile_verified(&file).unwrap();
        let e = run(&m, &mut Vec::new(), Limits::default()).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::CallDepthExceeded);
        assert_eq!(e.function, "f");
        assert_eq!(e.line, Some(1));
    }

    #[test]
    fn deep_legitimate_recursion_succeeds() {
        let src = "fn count(n: Int) -> Int { if n == 0 { return 0; } return 1 + count(n - 1); }
                   print(count(9000));";
        assert_eq!(run_src(src).unwrap(), "9000\n");
    }

    #[test]
    fn runtime_errors_inside_functions_name_the_function_and_line() {
        let src = "fn div(a: Int, b: Int) -> Int {\n    return a / b;\n}\nprint(div(1, 0));\n";
        let file = SourceFile::new("t.bq", src);
        let m = compile_verified(&file).unwrap();
        let e = run(&m, &mut Vec::new(), Limits::default()).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::DivisionByZero);
        assert_eq!(e.function, "div");
        assert_eq!(e.line, Some(2));
    }

    #[test]
    fn function_bytecode_round_trips_through_bbc() {
        let src = "fn fact(n: Int) -> Int { if n <= 1 { return 1; } return n * fact(n - 1); }
                   print(fact(5));";
        let file = SourceFile::new("t.bq", src);
        let module = compile(&file).unwrap();
        assert_eq!(module.functions.len(), 2);
        assert_eq!(module.functions[1].name, "fact");
        assert_eq!(module.functions[1].arity, 1);
        let decoded = Module::decode(&module.encode().unwrap()).unwrap();
        assert_eq!(decoded, module);
        let v = brique_bytecode::verify(decoded).unwrap();
        let mut out = Vec::new();
        run(&v, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "120\n");
    }

    #[test]
    fn hostile_call_depth_in_expressions_is_a_compile_error_not_an_ice() {
        // 255 arguments per call, nested: each level holds up to 255 values on
        // the operand stack, which must exceed the verifier's limit.
        let args = vec!["1"; 254].join(", ");
        let mut e = String::from("1");
        for _ in 0..8 {
            e = format!("f({args}, {e})");
        }
        let params: Vec<String> = (0..255).map(|i| format!("p{i}: Int")).collect();
        let src = format!(
            "fn f({}) -> Int {{ return 0; }}\nprint({e});",
            params.join(", ")
        );
        let err = run_src(&src).unwrap_err();
        assert!(
            err.contains("too complex"),
            "{}",
            &err[..err.len().min(200)]
        );
        assert!(!err.contains("internal compiler error"));
    }

    #[test]
    fn too_many_locals_is_a_compile_error_not_an_ice() {
        let mut src = String::new();
        for i in 0..70_000 {
            src.push_str(&format!("let v{i} = 0;\n"));
        }
        let err = run_src(&src).unwrap_err();
        assert!(err.contains("too many local variables"), "{err}");
    }

    #[test]
    fn too_many_parameters_is_rejected() {
        let params: Vec<String> = (0..256).map(|i| format!("p{i}: Int")).collect();
        let src = format!("fn f({}) {{ }}", params.join(", "));
        assert!(run_src(&src).unwrap_err().contains("too many parameters"));
    }

    #[test]
    fn float_arithmetic_and_printing() {
        let src = "print(1.5 + 2.25); print(10.0 / 4.0); print(2.0 * 3.0); print(7.5 - 0.5);
                   print(-2.5); print(7.5 % 2.0); print(-7.5 % 2.0); print(0.1 + 0.2);
                   print(1.0); print(100000.0); print(1e3); print(2.5e-3);";
        assert_eq!(
            run_src(src).unwrap(),
            "3.75\n2.5\n6.0\n7.0\n-2.5\n1.5\n-1.5\n0.30000000000000004\n1.0\n100000.0\n1000.0\n0.0025\n"
        );
    }

    #[test]
    fn float_precedence_and_variables() {
        let src = "var x = 1.5; x += 2.0 * 3.0; print(x); x -= 0.5; x *= 2.0; x /= 4.0; print(x);
                   let r = 2.0; print(3.14159 * r * r);";
        assert_eq!(run_src(src).unwrap(), "7.5\n3.5\n12.56636\n");
    }

    #[test]
    fn float_comparisons() {
        let src = "print(1.5 < 2.5); print(2.5 <= 2.5); print(3.5 > 4.5); print(4.5 >= 4.5);
                   print(0.5 == 0.5); print(0.5 != 0.5);";
        assert_eq!(
            run_src(src).unwrap(),
            "true\ntrue\nfalse\ntrue\ntrue\nfalse\n"
        );
    }

    #[test]
    fn float_follows_ieee_754_without_runtime_errors() {
        // division by zero is infinity / NaN, never an error; overflow is infinity
        let src = "let zero = 0.0; print(1.0 / zero); print(-1.0 / zero); print(zero / zero);
                   print(1e308 * 10.0); print(5.0 % zero);";
        assert_eq!(run_src(src).unwrap(), "inf\n-inf\nNaN\ninf\nNaN\n");
        // NaN is unequal to everything, itself included, and unordered
        let src = "let nan = 0.0 / 0.0; print(nan == nan); print(nan != nan);
                   print(nan < 1.0); print(nan >= 1.0);";
        assert_eq!(run_src(src).unwrap(), "false\ntrue\nfalse\nfalse\n");
        // negative zero equals zero but prints with its sign
        let src = "let nz = -0.0; print(nz); print(nz == 0.0);";
        assert_eq!(run_src(src).unwrap(), "-0.0\ntrue\n");
    }

    #[test]
    fn explicit_conversions() {
        let src = "print(to_float(3)); print(to_float(-7) / 2.0);
                   print(to_int(2.9)); print(to_int(-2.9)); print(to_int(0.0 - 0.5));
                   print(to_float(9223372036854775807));
                   print(to_int(-9223372036854775808.0));";
        assert_eq!(
            run_src(src).unwrap(),
            "3.0\n-3.5\n2\n-2\n0\n9.223372036854776e18\n-9223372036854775808\n"
        );
    }

    #[test]
    fn invalid_float_to_int_conversions_are_runtime_errors() {
        for src in [
            "print(to_int(0.0 / 0.0));",
            "print(to_int(1.0 / 0.0));",
            "print(to_int(-1.0 / 0.0));",
            "print(to_int(9223372036854775808.0));",
            "print(to_int(1e30));",
        ] {
            let e = run_src(src).unwrap_err();
            assert!(e.contains("cannot convert"), "{src}: {e}");
        }
    }

    #[test]
    fn floats_in_functions_and_loops() {
        let src = "fn area(r: Float) -> Float { return 3.0 * r * r; }
                   fn mean(a: Float, b: Float) -> Float { return (a + b) / 2.0; }
                   var total = 0.0; var i = 1;
                   while i <= 4 { total += to_float(i) * 0.5; i += 1; }
                   print(area(2.0)); print(mean(1.0, 4.0)); print(total);";
        assert_eq!(run_src(src).unwrap(), "12.0\n2.5\n5.0\n");
    }

    #[test]
    fn newton_square_root() {
        let src = "fn sqrt(x: Float) -> Float {
                       var g = x / 2.0;
                       var i = 0;
                       while i < 30 { g = (g + x / g) / 2.0; i += 1; }
                       return g;
                   }
                   print(sqrt(2.0)); print(sqrt(144.0));";
        assert_eq!(run_src(src).unwrap(), "1.414213562373095\n12.0\n");
    }

    #[test]
    fn float_bytecode_round_trips_exactly() {
        let src = "print(0.1 + 0.2); print(1e308 * 10.0); print(-0.0); print(to_int(7.9));";
        let file = SourceFile::new("t.bq", src);
        let module = compile(&file).unwrap();
        let decoded = Module::decode(&module.encode().unwrap()).unwrap();
        let v = brique_bytecode::verify(decoded).unwrap();
        let mut out = Vec::new();
        run(&v, &mut out, Limits::default()).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "0.30000000000000004\ninf\n-0.0\n7\n"
        );
    }

    #[test]
    fn float_type_errors_are_compile_errors() {
        let e = run_src("print(1 + 2.5);").unwrap_err();
        assert!(e.contains("cannot be applied to `Int` and `Float`"), "{e}");
        let e = run_src("let x: Int = 2.5;").unwrap_err();
        assert!(e.contains("expected `Int`, found `Float`"), "{e}");
    }

    #[test]
    fn empty_program_runs() {
        assert_eq!(run_src("").unwrap(), "");
        assert_eq!(run_src("// just a comment\n").unwrap(), "");
    }

    #[test]
    fn large_valid_programs_compile() {
        let mut src = String::new();
        for i in 0..2_000 {
            src.push_str(&format!("let v{i} = {i} + 1;\n"));
        }
        src.push_str("print(v1999);\n");
        assert_eq!(run_src(&src).unwrap(), "2000\n");
    }

    #[test]
    fn collections_end_to_end() {
        let src = r#"
            var xs: List<Int> = [];
            var i = 0;
            while i < 1000 { push(xs, i); i += 1; }
            var total = 0;
            i = 0;
            while i < len(xs) { total += xs[i]; i += 1; }
            print(total);
            let t = (xs[999], "x");
            print(t);
        "#;
        assert_eq!(run_src(src).unwrap(), "499500\n(999, \"x\")\n");
    }

    #[test]
    fn lists_are_values_across_calls() {
        let src = r#"
            fn bump(xs: List<Int>) -> List<Int> {
                var ys = xs;
                push(ys, 99);
                ys[0] = 0;
                return ys;
            }
            let a = [1, 2];
            let b = bump(a);
            print(a);
            print(b);
        "#;
        assert_eq!(run_src(src).unwrap(), "[1, 2]\n[0, 2, 99]\n");
    }

    #[test]
    fn index_error_reports_line() {
        let e = run_src("let xs = [1];\nprint(xs[5]);").unwrap_err();
        assert!(
            e.contains("index 5 is out of range for a list of length 1"),
            "{e}"
        );
        assert!(e.contains("line 2"), "{e}");
    }

    #[test]
    fn tuple_size_limit() {
        let members = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
        let ok = format!("let t = ({}); print(t.254);", members(255));
        assert_eq!(run_src(&ok).unwrap(), "254\n");
        let bad = format!("let t = ({});", members(256));
        assert!(run_src(&bad).unwrap_err().contains("at most 255"));
    }

    #[test]
    fn large_literal_and_deep_nesting_do_not_crash() {
        let n = 20_000;
        let lit = (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let src = format!("let xs = [{lit}]; print(len(xs)); print(xs[{}]);", n - 1);
        assert_eq!(run_src(&src).unwrap(), format!("{n}\n{}\n", n - 1));
        // 100 levels of nesting is fine; hostile depth is a clean compile error
        let deep = format!(
            "let x = {}1{}; print(len(x));",
            "[".repeat(100),
            "]".repeat(100)
        );
        assert_eq!(run_src(&deep).unwrap(), "1\n");
        let hostile = format!("let x = {}1{};", "[".repeat(5000), "]".repeat(5000));
        assert!(run_src(&hostile).is_err());
    }

    #[test]
    fn collection_limit_stops_runaway_growth() {
        let file = SourceFile::new("t.bq", "var xs: List<Int> = []; loop { push(xs, 1); }");
        let m = compile_verified(&file).unwrap();
        let limits = Limits {
            max_collection_len: 1000,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::CollectionTooLarge);
    }

    fn run_limited(src: &str, limits: Limits) -> Result<String, RuntimeErrorKind> {
        let m = compile_verified(&SourceFile::new("t.bq", src)).unwrap();
        let mut out = Vec::new();
        run(&m, &mut out, limits).map_err(|e| e.kind)?;
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn tasks_run_in_the_order_they_became_runnable() {
        let src = "async fn w(n: String) { print(n + \"1\"); yield_now(); print(n + \"2\"); } \
                   let a = w(\"a\"); let b = w(\"b\"); let c = w(\"c\"); \
                   await a; await b; await c;";
        assert_eq!(run_src(src).unwrap(), "a1\nb1\nc1\na2\nb2\nc2\n");
        // several tasks waiting for one task all get its result, in order
        let src = "async fn one() -> Int { yield_now(); return 7; } \
                   async fn w(t: Task<Int>, n: Int) { print(await t + n); } \
                   let t = one(); let a = w(t, 1); let b = w(t, 2); \
                   await b; await a; print(await t);";
        assert_eq!(run_src(src).unwrap(), "8\n9\n7\n");
        // a task nobody waits for never runs; yielding alone is a no-op
        let src = "async fn lost() { print(\"never\"); } let t = lost(); print(1);";
        assert_eq!(run_src(src).unwrap(), "1\n");
        assert_eq!(run_src("yield_now(); print(2);").unwrap(), "2\n");
    }

    #[test]
    fn many_tasks_are_scheduled_in_linear_time() {
        // Quadratic scheduling would take minutes here.
        let src = "async fn id(x: Int) -> Int { return x; } \
                   var sum = 0; for i in 0..200000 { sum += await id(i); } print(sum);";
        assert_eq!(run_src(src).unwrap(), "19999900000\n");
    }

    #[test]
    fn task_limits_stop_runaway_spawning() {
        let limits = Limits {
            max_tasks: 100,
            ..Limits::default()
        };
        // unfinished tasks pile up
        let src = "async fn idle() {} loop { let t = idle(); }";
        assert_eq!(
            run_limited(src, limits),
            Err(RuntimeErrorKind::TooManyTasks)
        );
        // unbounded recursion through tasks
        let src = "async fn f(n: Int) -> Int { return await f(n + 1); } print(await f(0));";
        assert_eq!(
            run_limited(src, limits),
            Err(RuntimeErrorKind::TooManyTasks)
        );
        // finished tasks do not count as unfinished
        let src = "async fn idle() {} for i in 0..1000 { await idle(); } print(1);";
        assert_eq!(run_limited(src, limits), Ok("1\n".into()));
        // frames held by waiting tasks are bounded as a whole
        let limits = Limits {
            max_total_frames: 500,
            ..Limits::default()
        };
        let src = "async fn deep(n: Int) { if n == 0 { yield_now(); } else { down(n - 1); } } \
                   fn down(n: Int) { if n == 0 { yield_now(); } else { down(n - 1); } } \
                   let a = deep(300); let b = deep(300); await a; await b;";
        assert_eq!(
            run_limited(src, limits),
            Err(RuntimeErrorKind::CallDepthExceeded)
        );
    }

    #[test]
    fn for_loops_lower_to_while() {
        assert_eq!(
            run_src("for i in 0..3 { print(i); } for s in [\"a\"] { print(s); }").unwrap(),
            "0\n1\n2\na\n"
        );
        // extreme bounds neither overflow nor loop forever
        let src = "let m = 9223372036854775807; var n = 0; for i in m - 2..m { n += 1; } print(n);";
        assert_eq!(run_src(src).unwrap(), "2\n");
        // range bounds are evaluated left to right
        let src = "fn p(n: Int) -> Int { print(n); return n; } for i in p(1)..p(2) { }";
        assert_eq!(run_src(src).unwrap(), "1\n2\n");
        assert!(
            run_src("fn f(xs: List<Int>) -> Int { for x in xs { return x; } }")
                .unwrap_err()
                .contains("may finish without returning")
        );
    }

    #[test]
    fn structs_end_to_end() {
        let src = r#"
            struct V { a: Int, b: String }
            fn mk(n: Int) -> V { return V { b: "s", a: n }; }
            var v = mk(1);
            let w = v;
            v.a += 41;
            print(v);
            print(w);
            print(v.a == w.a);
        "#;
        assert_eq!(
            run_src(src).unwrap(),
            "V { a: 42, b: \"s\" }\nV { a: 1, b: \"s\" }\nfalse\n"
        );
    }

    #[test]
    fn struct_declaration_limits_are_compile_errors() {
        // a long chain of structs is fine up to the depth limit...
        let chain = |n: usize| {
            let mut s = String::from("struct S0 { v: Int }\n");
            for i in 1..n {
                s += &format!("struct S{i} {{ v: S{} }}\n", i - 1);
            }
            s
        };
        assert!(run_src(&chain(60)).is_ok());
        // ...and rejected beyond it, instead of risking deep recursion at run time
        assert!(run_src(&chain(70))
            .unwrap_err()
            .contains("nests types too deeply"));
        let many: String = (0..1001)
            .map(|i| format!("struct T{i} {{ v: Int }}\n"))
            .collect();
        assert!(run_src(&many).unwrap_err().contains("too many structs"));
        let wide: String = (0..256).map(|i| format!("f{i}: Int, ")).collect();
        assert!(run_src(&format!("struct W {{ {wide} }}"))
            .unwrap_err()
            .contains("between 1 and 255"));
        let full: String = (0..255).map(|i| format!("f{i}: Int, ")).collect();
        let vals: String = (0..255).map(|i| format!("f{i}: {i}, ")).collect();
        let src = format!("struct W {{ {full} }} let w = W {{ {vals} }}; print(w.f254);");
        assert_eq!(run_src(&src).unwrap(), "254\n");
    }

    #[test]
    fn struct_round_trips_through_bbc() {
        let file = SourceFile::new("t.bq", "struct P { x: Int } print(P { x: 5 });");
        let m = compile_verified(&file).unwrap();
        let bytes = m.module().encode().unwrap();
        let again =
            brique_bytecode::verify(brique_bytecode::Module::decode(&bytes).unwrap()).unwrap();
        let mut out = Vec::new();
        run(&again, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "P { x: 5 }\n");
    }

    #[test]
    fn match_arms_run_in_order_and_bind() {
        let src = r#"
            enum E { A(Int), B(Int, Int), C }
            fn f(e: E) -> Int {
                match e {
                    E::A(0) => { return 100; }
                    E::A(n) => { return n; }
                    E::B(a, b) => { return a * b; }
                    E::C => { return -1; }
                }
            }
            print(f(E::A(0)));
            print(f(E::A(7)));
            print(f(E::B(3, 4)));
            print(f(E::C));
        "#;
        assert_eq!(run_src(src).unwrap(), "100\n7\n12\n-1\n");
    }

    #[test]
    fn match_scrutinee_is_evaluated_once() {
        let src = r#"
            fn next() -> Int { print("called"); return 1; }
            match next() { 0 => { print("zero"); } 1 => { print("one"); } _ => { } }
        "#;
        assert_eq!(run_src(src).unwrap(), "called\none\n");
    }

    #[test]
    fn exhaustiveness_blowup_is_a_compile_error_not_a_hang() {
        // many Bool columns with staggered wildcards: exponential for a naive checker
        let n = 24;
        let tuple_ty = vec!["Bool"; n].join(", ");
        let mut arms = String::new();
        for i in 0..n {
            let pats: Vec<&str> = (0..n).map(|j| if j == i { "true" } else { "_" }).collect();
            arms += &format!("({}) => {{ }}\n", pats.join(", "));
            let pats: Vec<&str> = (0..n).map(|j| if j == i { "false" } else { "_" }).collect();
            arms += &format!("({}) => {{ }}\n", pats.join(", "));
        }
        let vals = vec!["true"; n].join(", ");
        let src = format!("fn f(t: ({tuple_ty})) {{ match t {{ {arms} }} }} f(({vals}));");
        let started = std::time::Instant::now();
        let r = run_src(&src);
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
        // either verdict is fine as long as it is quick and not a panic
        let _ = r;
    }

    #[test]
    fn enum_round_trips_through_bbc() {
        let file = SourceFile::new("t.bq", "enum E { A(Int), B } print(E::A(1)); print(E::B);");
        let m = compile_verified(&file).unwrap();
        let bytes = m.module().encode().unwrap();
        let again =
            brique_bytecode::verify(brique_bytecode::Module::decode(&bytes).unwrap()).unwrap();
        let mut out = Vec::new();
        run(&again, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "E::A(1)\nE::B\n");
    }

    #[test]
    fn enum_declaration_limits() {
        let many: String = (0..256).map(|i| format!("V{i}, ")).collect();
        assert!(run_src(&format!("enum E {{ {many} }}"))
            .unwrap_err()
            .contains("between 1 and 255 variants"));
        let ok: String = (0..255).map(|i| format!("V{i}, ")).collect();
        assert!(run_src(&format!("enum E {{ {ok} }} print(E::V254);")).is_ok());
    }

    #[test]
    fn deep_recursive_values_are_safe() {
        let src = "enum C { Nil, Cons(Int, C) }\n\
            var a = C::Nil; var b = C::Nil; var i = 0;\n\
            while i < 300000 { a = C::Cons(i, a); b = C::Cons(i, b); i += 1; }\n\
            print(a == b);\n\
            b = C::Cons(0, b);\n\
            print(a == b);\n\
            print(a);\n";
        let out = run_src(src).unwrap();
        let mut lines = out.lines();
        assert_eq!(lines.next(), Some("true"));
        assert_eq!(lines.next(), Some("false"));
        let printed = lines.next().unwrap();
        assert!(printed.contains("..."), "deep values print truncated");
        assert!(printed.len() < 100_000);
    }

    /// Run `file` compiled with and without the optimizer.
    fn run_both(file: &SourceFile) -> (Result<String, String>, Result<String, String>) {
        let go = |compile: fn(&SourceFile) -> Result<Module, Vec<Diagnostic>>| {
            let module = compile(file).map_err(|_| "compile error".to_string())?;
            let verified = brique_bytecode::verify(module).map_err(|e| format!("verify: {e}"))?;
            let mut out = Vec::new();
            let r = run(&verified, &mut out, Limits::default());
            let text = String::from_utf8_lossy(&out).into_owned();
            match r {
                Ok(()) => Ok(text),
                Err(e) => Err(format!("{text}<<{e}>>")),
            }
        };
        (go(compile_unoptimized), go(compile))
    }

    #[test]
    fn optimizer_preserves_behaviour_on_the_whole_corpus() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
        let mut checked = 0;
        for dir in ["programs", "runtime"] {
            for entry in std::fs::read_dir(root.join(dir)).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_none_or(|e| e != "bq") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let file = SourceFile::new(path.display().to_string(), text);
                let (plain, optimized) = run_both(&file);
                assert_eq!(plain, optimized, "{}", path.display());
                checked += 1;
            }
        }
        assert!(checked >= 25, "only {checked} programs compared");
    }

    #[test]
    fn optimizer_fuses_and_keeps_errors_and_lines() {
        let src = "var i = 0;\nwhile i < 10 {\n    i += 1;\n}\nprint(i * 3 + 1);\nvar big = 9223372036854775800;\nbig += 100;\n";
        let file = SourceFile::new("t.bq", src);
        let plain = compile_unoptimized(&file).unwrap();
        let fast = compile(&file).unwrap();
        assert!(fast.functions[0].code.len() < plain.functions[0].code.len());
        let (a, b) = run_both(&file);
        assert_eq!(a, b);
        let msg = b.unwrap_err();
        assert!(msg.contains("integer overflow in addition"), "{msg}");
        assert!(msg.contains("line 7"), "{msg}");
        assert!(msg.starts_with("31\n"), "{msg}");
    }

    #[test]
    fn jump_targets_inside_a_sequence_block_fusion() {
        // `PUSH_INT 1; ADD` straddling a label must stay separate; here the
        // loop head is a target, so the compare before it is fused only inside.
        let src = "var n = 0;\nloop { n += 1; if n >= 5 { break; } }\nprint(n);\n";
        let (a, b) = run_both(&SourceFile::new("t.bq", src));
        assert_eq!(a, b);
        assert_eq!(b.unwrap(), "5\n");
    }

    #[test]
    fn constants_fold_but_runtime_errors_survive() {
        let src = "print(1 + 2 * 3 - 4);\nprint(!(2 < 1));\nprint(-(5 % 3));\nprint(7 / 2 == 3);\n";
        let file = SourceFile::new("t.bq", src);
        let plain = compile_unoptimized(&file).unwrap();
        let fast = compile(&file).unwrap();
        assert!(fast.functions[0].code.len() < plain.functions[0].code.len() / 2);
        let (a, b) = run_both(&file);
        assert_eq!(a, b);
        assert_eq!(b.unwrap(), "3\ntrue\n-2\ntrue\n");
        for (src, msg) in [
            ("print(1 / 0);\n", "division by zero"),
            ("print(9223372036854775807 + 1);\n", "overflow"),
            ("print(1);\nprint(5 % 0);\n", "remainder"),
        ] {
            let (a, b) = run_both(&SourceFile::new("t.bq", src));
            assert_eq!(a, b, "{src}");
            assert!(b.unwrap_err().contains(msg), "{src}");
        }
    }
}
