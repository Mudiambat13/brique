<h1 align="center">
  <img src="assets/brique-banner.svg" alt="BRIQUE programming language" width="100%">
</h1>

BRIQUE is a statically typed programming language implemented in Rust. This
repository is a Cargo monorepo containing the compiler, bytecode format,
verifier and virtual machine.

**Status: 0.9.0 "Runtime & stdlib"** — string, list, math and input/output
functions, scalar calls into C (`extern fn`) and cooperative async tasks, on top
of the 0.8.0 tools (`fmt`, `test`, `repl`, `doc`, `lsp`, a VS Code extension),
0.7.0's `brique run --native` (Cranelift JIT, scalar subset), the 0.6.0
optimizer and predecoded VM, the 0.5.0 modules (`import`, `pub`, `brique.toml`
projects) and the 0.4.0 language: `Float`, `List<T>`, tuples, `for` loops,
structs, enums, `match`, `Map` and `Set`, recursive types, nested assignment and
warnings. Only what is listed below exists; the rest of the
[roadmap](#roadmap) is planned, not implemented.

## What works

* Types: `Int` (64-bit, checked arithmetic), `Float` (IEEE 754, explicit
  `to_float`/`to_int` conversions), `Bool`, `String`, `Unit`, `List<T>` (value
  semantics, `len`, `push`, indexing) and tuples `(A, B)` with `.0` fields
* `let` (immutable) and `var` (mutable) bindings with optional type annotation
  and local type inference; assignment and `+= -= *= /= %=`
* Arithmetic, comparison and logical operators (`&&`/`||` short-circuit)
* `if` / `else if` / `else`, `while`, `loop`, `break`, `continue`, bare blocks,
  lexical scopes and shadowing
* Functions: parameters, return values, recursion (mutual too), calls before
  declaration, `Unit` functions, call frames with a depth limit
* `print(...)`
* Standard library: strings (`split`, `join`, `replace`, `to_string`,
  `parse_int`, …), lists (`sort`, `sum`, `range`, `slice`, …), math (`sqrt`,
  `pow`, `floor`, …) and I/O (`read_line`, `read_file`, `write_file`, …)
* `Result<T, E>` with `Ok`, `Err`, `match` and `?`: I/O failures and invalid
  number input are values the program can handle
* `Option<T>` with `Some`, `None`, `match` and `?`; there is no null
* Structs and enums with methods (`impl`), traits with default methods, usable
  as types (`List<Shape>`), and constants computed by the compiler (`const`)
* Generic functions, structs and enums (`fn f<T: Shape>(..)`, `Pair<A, B>`),
  types inferred
* Cooperative tasks: `async fn`, `await`, `yield_now()` (one thread, no
  parallelism, no timers or channels)
* Calls into C: `extern "lib" fn` with `Int`, `Int32`, `Float` and `Unit` only,
  refused unless run with `--allow-ffi` (tested on Linux only)
* Stone, the package manager: local and git dependencies, version constraints, `brique.lock` with
  verified checksums (`stone add`, `install`, `update`, `remove`)
* Pipeline: lexer → Pratt parser → AST → type checker → typed HIR → bytecode →
  verifier → VM
* Compile-time diagnostics with line, column and source excerpt; parser error
  recovery (several errors per run)
* `.bbc` bytecode files (`brique compile`) that are decoded **and verified**
  before they run
* VM resource limits (instruction count, string size)

Not yet implemented: closures, traits on generic types, parallelism, the other
numeric types, a package registry.

## Projects

`brique init my-app` creates `brique.toml` and `src/main.bq`; inside the
directory, `brique run`, `brique check` and `brique compile` use the manifest's
`entry`. Modules are imported with `import a::b;` (file `a/b.bq` next to the
entry file). The manifest has `name`, `version`, and optionally `edition`
(`"2027"`) and `entry` (default `src/main.bq`).

Dependencies are handled by Stone, the package manager. They come from a local
directory or a git repository:

```sh
stone new --lib geometry
stone new my-app && cd my-app
stone add geometry --path ../geometry
stone add colors --git https://example.org/colors.git --tag v1.0.0 --version "^1.0"
```

`import geometry;` then gives access to its `src/lib.bq`. `brique.lock` pins
exact commits and checksums; `run` and `check` never use the network. Details:
[docs/stone.md](docs/stone.md).

## Build and run

```sh
cargo build --release
./target/release/brique run examples/hello.bq
```

`cargo install --path crates/brique-cli` installs the two commands, `brique`
and `stone`.

```bq
let name: String = "BRIQUE";
let answer: Int = 40 + 2;

print(name);
print(answer);

if answer == 42 {
    print("Language successfully executed");
} else {
    print("Unexpected result");
}
```

A 0.3.0 program (`tests/programs/functions.bq` and `loops.bq` have more):

```bq
fn fib(n: Int) -> Int {
    if n < 2 {
        return n;
    }
    return fib(n - 1) + fib(n - 2);
}

var i = 0;
while i < 10 {
    print(fib(i));
    i += 1;
}
```

## CLI

| Command | Purpose |
|---|---|
| `brique run [--native] [--allow-ffi] [--allow-fs] [--max-steps N] [--max-depth N] <file.bq \| file.bbc>` | compile if needed, verify, run (`--native`: JIT, see below) |
| `brique check <file.bq>` | parse and type-check only |
| `brique compile <file.bq> [-o out.bbc]` | write verified bytecode |
| `brique build [file.bq] [-o out] [--release] [--target T]` | make an executable (see below); `brique clean` deletes it |
| `brique lsp` | language server over stdin/stdout (Language Server Protocol): live diagnostics (errors and warnings) of the open file, with imported modules read from disk. No hover, go-to-definition or completion yet |
| `brique doc [file.bq] [-o out.md]` | Markdown API documentation from `///` comments on top-level `fn`/`struct`/`enum` (the run of `///` lines directly above the item) and `//!` lines at the top of a file, for the entry file and its modules |
| `brique repl` | interactive session: statements, `fn`/`struct`/`enum` declarations and bare expressions (printed); `:help`, `:source`, `:reset`, `:quit` |
| `brique test [--allow-fs] [files or dirs]` | run `.bq` programs as tests (default `./tests`): pass = runs without error and matches `NAME.expected`; first line `// error: TEXT` or `// runtime-error: TEXT` expects that failure. A file with `fn test_NAME()` functions (no parameters; no return value, or a `Result`) runs each as its own test, failing on `assert`, on any run-time error or on a returned `Err` |
| `brique fmt [--check] [files or dirs]` | format `.bq` files in place (default: the project's source directory); `--check` lists files that would change and exits 1 |
| `brique version` / `brique help` | |

Exit codes: `0` ok · `1` compile error · `2` usage · `3` runtime error ·
`4` I/O error · `5` invalid bytecode · `6` not supported natively.

### Native backend (0.7.0, scalar subset)

`brique run --native file.bq` compiles the typed HIR to machine code with
Cranelift and runs it in-process. **It supports only a subset**: `Int`, `Float`,
`Bool`, `String` (literals, `+`, `==`, `!=`, `print`), locals,
`if`/`while`/`loop`/`break`/`continue`, functions and recursion. Programs using
lists, tuples, structs, enums or maps and sets are refused up front with exit
code 6 (nothing runs); use the VM for them. Output and run-time errors (message,
function, line) are identical to the VM's; tests compare both on the corpus.
Differences: the step limit counts loop iterations and calls, not instructions,
the call-depth limit is capped at 10,000, and strings are only freed when the
run ends (at most 256 MiB of string data per run). On this machine `fib(32)` takes
0.017 s instead of 0.6 s on the VM. The backend needs Rust 1.97+; build with
`--no-default-features` on an older toolchain to leave it out. It lives in
`brique-native`. `unsafe` is confined to three crates: `brique-native` (`ffi.rs`),
`brique-runtime` (what compiled code calls), and `brique-ffi` (`call.rs`), which
runs `extern fn` calls (VM only, `--allow-ffi`).

### Executables

```sh
brique build hello.bq            # ./hello, next to the source
brique build --release           # in a project: build/NAME, optimized
```

`brique build` accepts the same subset as `run --native` and makes a real
executable: Cranelift writes an object file, which is linked with a small
runtime that `brique` carries. The result needs neither BRIQUE nor the sources.

* Linking needs a C compiler: `cc`, or the one named by the variable `CC`.
* An executable prints the same output and errors as `brique run`, with the same
  exit codes, but has **no instruction limit**. The other limits above apply.
* `--target` accepts only the system `brique` itself was built for; there is no
  cross-compilation, and no debug information. Tested on Linux x86-64; macOS is
  written but has not been tried, and Windows is refused.
* `brique clean` deletes the executable of the project.

## Quality checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The CI workflow (`.github/workflows/ci.yml`) is set up to run these on Linux,
Windows and macOS; so far they have only been run on Linux.

## Layout

```
crates/
  brique-diagnostics  spans, diagnostics, rendering
  brique-ast          syntax tree
  brique-lexer        tokens
  brique-parser       Pratt parser with error recovery
  brique-types        semantic types
  brique-semantics    name resolution, type checking, typed HIR
  brique-bytecode     instruction set, .bbc format, verifier
  brique-vm           reference virtual machine
  brique-compiler     driver: source -> verified bytecode
  brique-native       Cranelift backend (subset): JIT and executables
  brique-runtime      what compiled programs call while they run
  brique-ffi          calls scalar C functions for `extern fn`, with `unsafe` in `call.rs`
  brique-formatter    `brique fmt`: token-based formatter that keeps comments
  brique-doc          `brique doc`: Markdown from `///` comments
  brique-lsp          `brique lsp`: language server (JSON-RPC and JSON written by hand)
  brique-cli          the `brique` executable
docs/                 specification, architecture, bytecode
examples/  tests/     sample programs and end-to-end fixtures
```

Crates from the master specification that have no code yet (`brique-ir`,
`brique-codegen`, `brique-runtime`, `brique-stdlib`, `brique-project`,
`brique-package`, `brique-test`, `compiler/`, `stdlib/`, `benchmarks/`,
`tools/`) are deliberately not created as empty shells; each is
added in the milestone that needs it.

## Roadmap

0.1.0 Foundation ✅ · 0.2.0 control flow ✅ · 0.3.0 functions ✅ · 0.4.0 data types ✅ ·
0.5.0 modules ✅ (no lockfile) · 0.6.0 optimizer and faster VM ✅ (a real typed IR is not done) · 0.7.0 native (Cranelift) ⚠️ scalar subset, no cross-compilation · 0.8.0 developer
tools ✅ (LSP: diagnostics only) · 0.9.0 runtime & stdlib ✅ (VM only; no networking; FFI scalars only; async cooperative only) · 1.0.0 stable.

## Documentation

* [Language reference](docs/specification/language.md)
* [Grammar (EBNF)](docs/specification/grammar.ebnf)
* [Architecture](docs/architecture/overview.md)
* [Bytecode and VM](docs/runtime/bytecode.md)

## License

MIT. See [`LICENSE-MIT`](LICENSE-MIT).
