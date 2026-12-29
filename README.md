BRIQUE

A statically typed programming language built with Rust.

BRIQUE is a general-purpose programming language designed around static typing, predictable execution, a verified bytecode architecture, and a progressively expanding runtime.

Implemented in Rust, BRIQUE features its own lexer, parser, semantic analysis, compiler pipeline, bytecode format, verifier, virtual machine, and an experimental native JIT backend powered by Cranelift.

The project follows a modular Cargo workspace architecture, with a strong emphasis on correctness, portability, developer experience, and long-term extensibility.

Current release: 0.9.0 — Runtime & Standard Library

«BRIQUE is approaching its first stable release. Version 0.9.0 delivers a functional language runtime, standard library, cooperative asynchronous execution, and an expanding development toolchain.»

---

Table of Contents

- "Project Overview" (#project-overview)
- "Design Philosophy" (#design-philosophy)
- "Current Status" (#current-status)
- "Language Features" (#language-features)
- "Code Examples" (#code-examples)
- "Compiler Architecture" (#compiler-architecture)
- "Runtime and Execution" (#runtime-and-execution)
- "Native Backend" (#native-backend)
- "Standard Library" (#standard-library)
- "Project System" (#project-system)
- "Developer Toolchain" (#developer-toolchain)
- "Command-Line Interface" (#command-line-interface)
- "Installation and Build" (#installation-and-build)
- "Repository Structure" (#repository-structure)
- "Testing and Quality" (#testing-and-quality)
- "Roadmap" (#roadmap)
- "Documentation" (#documentation)
- "Contributing" (#contributing)
- "License" (#license)

---

Project Overview

BRIQUE is designed as an independent programming language ecosystem rather than a thin wrapper around an existing language.

Its architecture separates language syntax, semantic analysis, compilation, execution, and developer tooling into dedicated components.

Core characteristics

Component| Technology
Implementation language| Rust
Language typing| Static
Compiler frontend| Custom lexer and Pratt parser
Intermediate representation| Typed HIR
Execution format| Custom bytecode
Bytecode verification| Built-in verifier
Reference runtime| Custom virtual machine
Native execution| Cranelift JIT
Foreign function interface| C ABI
Async model| Cooperative tasks
Project architecture| Cargo workspace
License| MIT

Design Philosophy

BRIQUE is developed around six engineering principles:

1. Static typing: Catch type errors before execution.
2. Predictable execution: Use explicit runtime limits and verified bytecode.
3. Modular architecture: Keep compiler, runtime, tooling, and language components independent.
4. Safety: Minimize unsafe Rust and isolate low-level operations.
5. Developer experience: Provide formatting, testing, documentation, REPL, and language-server support.
6. Extensibility: Build a foundation that can support future language features without compromising the existing architecture.

---

Current Status

<details>
<summary>Version 0.9.0 — Implemented capabilities</summary>Area| Status
Lexer and parser| Implemented
Static type checker| Implemented
Typed HIR| Implemented
Bytecode compiler| Implemented
Bytecode verifier| Implemented
Virtual machine| Implemented
Optimizer| Implemented
Functions and recursion| Implemented
Modules and imports| Implemented
Structs and enums| Implemented
Lists, maps and sets| Implemented
Tuples| Implemented
Result and error propagation| Implemented
Standard library| Implemented
Cooperative async tasks| Implemented
C FFI| Implemented
Cranelift JIT| Partial
LSP| Partial
Package management| Planned
Stable native executable generation| Planned

</details>Only features implemented in the repository are considered available. Planned functionality is documented separately.

---

Language Features

1. Type System

BRIQUE currently supports:

- "Int" — 64-bit signed integer with checked arithmetic.
- "Float" — IEEE 754 floating-point number.
- "Bool" — Boolean values.
- "String" — UTF-8 strings.
- "Unit" — Unit type.
- "List<T>" — Generic built-in list container.
- Tuples — Heterogeneous ordered values.

Explicit numeric conversions are available through "to_float" and "to_int".

2. Variables and Mutability

BRIQUE distinguishes immutable and mutable bindings.

let language: String = "BRIQUE";
let version: Int = 9;

var counter: Int = 0;

counter += 1;
counter *= 2;

Type annotations are optional when the compiler can infer the type.

3. Control Flow

Supported constructs:

- "if", "else if", "else"
- "while"
- "loop"
- "break"
- "continue"
- Nested blocks
- Lexical scopes
- Variable shadowing

var number = 0;

while number < 5 {
    print(number);
    number += 1;
}

4. Functions

BRIQUE supports:

- Typed parameters.
- Return types.
- Recursive functions.
- Mutual recursion.
- Calls before declaration.
- Functions returning "Unit".
- Runtime call-depth limits.

fn factorial(n: Int) -> Int {
    if n <= 1 {
        return 1;
    }

    return n * factorial(n - 1);
}

print(factorial(5));

5. Data Structures

Implemented data structures include:

- Structs.
- Enums.
- Tuples.
- Lists.
- Maps.
- Sets.
- Recursive types.

Pattern matching is available through "match".

6. Error Handling

BRIQUE provides "Result<T, E>", "Ok", "Err", pattern matching, and the "?" propagation operator.

I/O failures and invalid numeric input can be represented as values and handled by the program.

7. Cooperative Asynchronous Execution

BRIQUE supports:

- "async fn"
- "await"
- "yield_now()"

The current implementation uses cooperative scheduling on a single thread.

It does not yet provide parallel execution, timers, or communication channels.

8. Foreign Function Interface

BRIQUE supports calls into C through:

extern "lib" fn

Supported scalar types:

- "Int"
- "Int32"
- "Float"
- "Unit"

FFI execution requires the explicit "--allow-ffi" flag.

The implementation has currently been tested on Linux.

---

Code Examples

Hello, BRIQUE

let name: String = "BRIQUE";
let answer: Int = 40 + 2;

print(name);
print(answer);

if answer == 42 {
    print("Language successfully executed");
} else {
    print("Unexpected result");
}

Recursion

fn fibonacci(n: Int) -> Int {
    if n < 2 {
        return n;
    }

    return fibonacci(n - 1) + fibonacci(n - 2);
}

var i = 0;

while i < 10 {
    print(fibonacci(i));
    i += 1;
}

Lists

var numbers: List<Int> = [5, 2, 8, 1];

numbers.push(10);

print(numbers.len());

Pattern Matching

enum Status {
    Success,
    Failure
}

fn describe(status: Status) -> String {
    match status {
        Status::Success => {
            return "Operation completed";
        },
        Status::Failure => {
            return "Operation failed";
        }
    }
}

Examples illustrate implemented language constructs; they should be checked against the current parser and standard-library signatures before being used as regression fixtures.

---

Compiler Architecture

BRIQUE uses a multi-stage compilation pipeline.

              SOURCE CODE
                   |
                   v
                 LEXER
                   |
                   v
                 PARSER
                   |
                   v
                  AST
                   |
                   v
             TYPE CHECKER
                   |
                   v
               TYPED HIR
                   |
                   v
             BYTECODE CODEGEN
                   |
                   v
              BYTECODE
                   |
                   v
               VERIFIER
                   |
                   v
             VIRTUAL MACHINE

Compiler components

Stage| Responsibility
Lexer| Tokenization
Parser| Syntax analysis and error recovery
AST| Source-level representation
Type checker| Type validation and semantic analysis
Typed HIR| Typed intermediate representation
Bytecode generator| Instruction generation
Verifier| Bytecode validation
VM| Program execution

The compiler provides diagnostics containing source locations, line numbers, columns, and source excerpts.

Parser recovery allows multiple errors to be reported in a single compilation run.

---

Runtime and Execution

The virtual machine is the reference execution environment.

It provides:

- Verified bytecode execution.
- Call frames.
- Function recursion.
- Runtime instruction limits.
- String-size limits.
- Runtime error reporting.
- Cooperative task scheduling.

Bytecode

Compiled programs use the ".bbc" file format.

brique compile src/main.bq -o build/main.bbc
brique run build/main.bbc

Bytecode is decoded and verified before execution.

Untrusted or invalid bytecode must not be executed.

---

Native Backend

BRIQUE includes an experimental native execution backend powered by Cranelift.

brique run --native examples/hello.bq

Current support

The native backend currently supports a limited scalar subset:

- "Int"
- "Float"
- "Bool"
- "String"
- Local variables.
- Conditional execution.
- Loops.
- Functions.
- Recursion.
- Basic string operations.
- Printing.

Programs requiring unsupported structures, including lists, tuples, structs, enums, maps, or sets, are rejected before execution.

Important limitations

- JIT execution only; standalone native executables are not supported.
- Step limits count loop iterations and calls rather than individual instructions.
- Call-depth limits are capped at 10,000.
- Strings are released when execution ends.
- Maximum string data per run: 256 MiB.

The VM remains the complete reference runtime.

The backend requires Rust 1.97 or later. Older toolchains can build without it using "--no-default-features".

---

Standard Library

BRIQUE 0.9.0 includes an expanding standard library.

Module| Available functionality
Strings| "split", "join", "replace", "to_string", "parse_int", etc.
Lists| "sort", "sum", "range", "slice", etc.
Mathematics| "sqrt", "pow", "floor", etc.
Input/Output| "read_line", "read_file", "write_file", etc.
Core| Printing, conversions and built-in operations
Results| "Result<T, E>", "Ok", "Err"

The standard library is implemented incrementally and is not yet a complete system API.

---

Project System

BRIQUE provides a basic project initialization workflow.

brique init my-app
cd my-app

Generated structure:

my-app/
├── brique.toml
└── src/
    └── main.bq

Project commands:

brique check
brique run
brique compile

The project manifest defines the entry point.

Modules

Modules are imported using:

import math::utils;

The corresponding module file is resolved relative to the entry file:

src/
├── main.bq
└── math/
    └── utils.bq

Public declarations use "pub".

Dependency management and lockfile generation are not implemented yet.

---

Developer Toolchain

BRIQUE 0.8.0 introduced a dedicated developer toolchain.

Formatter

brique fmt
brique fmt --check

Formats ".bq" source files while preserving comments.

Test Runner

brique test
brique test tests/

Supports expected-output tests, expected compile/runtime failures, and test functions named "test_NAME".

Test functions execute independently and fail on assertions, runtime errors, or returned "Err" values.

REPL

brique repl

Interactive environment supporting statements, declarations, and expressions.

Available commands:

- ":help"
- ":source"
- ":reset"
- ":quit"

Language Server

brique lsp

Provides Language Server Protocol communication over stdin/stdout.

Current support includes live diagnostics for open files and imported modules.

Hover, go-to-definition, and code completion are not implemented yet.

Documentation Generator

brique doc
brique doc src/main.bq -o API.md

Generates Markdown documentation from:

- "///" documentation comments.
- "//!" file-level documentation comments.

Supports top-level functions, structs, and enums.

---

Command-Line Interface

Command| Description
"brique init <name>"| Initialize a project
"brique run <file>"| Compile and execute a program
"brique run --native <file>"| Execute through the Cranelift JIT
"brique check <file>"| Parse and type-check
"brique compile <file>"| Generate verified bytecode
"brique repl"| Start interactive execution
"brique test"| Run tests
"brique fmt"| Format source files
"brique doc"| Generate documentation
"brique lsp"| Start the language server
"brique version"| Display version
"brique help"| Display help

Additional runtime flags:

- "--allow-ffi"
- "--max-steps N"
- "--max-depth N"

Exit Codes

Code| Meaning
"0"| Success
"1"| Compilation error
"2"| Usage error
"3"| Runtime error
"4"| I/O error
"5"| Invalid bytecode
"6"| Unsupported native operation

---

Installation and Build

Requirements

- Rust toolchain.
- Cargo.
- Rust 1.97+ for the Cranelift native backend.

Build from source

git clone <BRIQUE_REPOSITORY_URL>
cd brique

cargo build --release

Run an example:

./target/release/brique run examples/hello.bq

Run the test suite:

cargo test --workspace

---

Repository Structure

brique/
├── crates/
│   ├── brique-diagnostics/
│   ├── brique-ast/
│   ├── brique-lexer/
│   ├── brique-parser/
│   ├── brique-types/
│   ├── brique-semantics/
│   ├── brique-bytecode/
│   ├── brique-vm/
│   ├── brique-compiler/
│   ├── brique-native/
│   ├── brique-ffi/
│   ├── brique-formatter/
│   ├── brique-doc/
│   ├── brique-lsp/
│   └── brique-cli/
│
├── docs/
│   ├── specification/
│   ├── architecture/
│   └── runtime/
│
├── examples/
├── tests/
├── .github/
│   └── workflows/
│       └── ci.yml
│
├── Cargo.toml
├── Cargo.lock
├── LICENSE-MIT
└── README.md

Each crate has a specific responsibility.

The "brique-native" and "brique-ffi" crates are the only crates currently permitted to contain "unsafe" Rust code. Their unsafe operations are isolated in "ffi.rs" and "call.rs", respectively.

Future components are introduced when their corresponding milestones require them rather than being created as empty placeholders.

---

Testing and Quality

BRIQUE uses automated checks to maintain code quality.

cargo fmt --all -- --check

cargo clippy --workspace --all-targets -- -D warnings

cargo test --workspace

Continuous integration runs these checks on:

- Linux
- Windows
- macOS

The native backend and FFI have additional platform-specific limitations documented above.

---

Roadmap

BRIQUE follows incremental releases, with each milestone adding a coherent set of capabilities.

Version| Milestone| Status
0.1.0| Language foundation| Complete
0.2.0| Control flow| Complete
0.3.0| Functions and recursion| Complete
0.4.0| Advanced data types| Complete
0.5.0| Modules and imports| Complete
0.6.0| Optimizer and faster VM| Complete
0.7.0| Cranelift native JIT| Partial
0.8.0| Developer toolchain| Complete
0.9.0| Runtime and standard library| Complete
1.0.0| Stable language release| Planned

Future Development

The following capabilities are planned and are not part of the current implementation:

- Traits and user-defined generics.
- "Option" type.
- Additional numeric types.
- String interpolation.
- Parallel execution.
- Native executable generation.
- Complete package management.
- Dependency resolution and lockfiles.
- Expanded networking and system APIs.
- A more complete LSP experience.

The roadmap is subject to change as the language architecture evolves.

---

Documentation

Technical documentation is maintained in the "docs/" directory.

- "Language Specification" (docs/specification/language.md)
- "Grammar (EBNF)" (docs/specification/grammar.ebnf)
- "Architecture Overview" (docs/architecture/overview.md)
- "Bytecode and Virtual Machine" (docs/runtime/bytecode.md)

---

Contributing

BRIQUE is an evolving programming language project.

Contributions, technical discussions, bug reports, architectural proposals, and language-design feedback are welcome.

Before submitting changes:

1. Run the formatter.
2. Run Clippy.
3. Run the workspace test suite.
4. Update relevant documentation.
5. Include regression tests for bug fixes.

---

License

BRIQUE is distributed under the MIT License.

See "LICENSE-MIT" (LICENSE-MIT).

---

BRIQUE — Built with Rust. Designed for a new generation of software development.