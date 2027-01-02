<h1 align="center">
  <img src="assets/brique-banner.svg" alt="BRIQUE programming language" width="100%">
</h1>

**English** · [Français](README.fr.md)

**A statically typed programming language built with Rust.**

BRIQUE is a general-purpose programming language designed around static typing,
predictable execution and a verified bytecode architecture. It has its own
lexer, parser, type checker, bytecode format, verifier and virtual machine, a
native backend powered by Cranelift, and its own package manager, Stone.

> **Status:** 0.26.0, before the first stable release. Until 1.0.0, any version
> may change the language: see the [changelog](CHANGELOG.md).

```rust bq
// Any type that has an area is a shape.
trait Shape {
    fn area(self) -> Float;
}

struct Circle {
    radius: Float
}

impl Shape for Circle {
    fn area(self) -> Float {
        return 3.14159 * self.radius * self.radius;
    }
}

// Works on a list of any one kind of shape.
fn total<T: Shape>(shapes: List<T>) -> Float {
    var sum = 0.0;
    for s in shapes {
        sum += s.area();
    }
    return sum;
}

let circles = [Circle { radius: 1.0 }, Circle { radius: 2.0 }];
print("Total area: {total(circles)}");
```

```text
Total area: 15.70795
```

## Table of contents

- [Getting started](#getting-started)
- [Design philosophy](#design-philosophy)
- [Current status](#current-status)
- [Language tour](#language-tour)
- [Projects and packages](#projects-and-packages)
- [Native executables](#native-executables)
- [Command-line interface](#command-line-interface)
- [Compiler architecture](#compiler-architecture)
- [Repository structure](#repository-structure)
- [Testing and quality](#testing-and-quality)
- [Roadmap](#roadmap)
- [Documentation](#documentation)
- [Contributing](#contributing)
- [License](#license)

## Getting started

Linux and macOS:

```sh
curl -fsSL https://github.com/Mudiambat13/brique/releases/latest/download/install.sh | sh
```

Windows, in PowerShell:

```powershell
irm https://github.com/Mudiambat13/brique/releases/latest/download/install.ps1 | iex
```

Then, in a new terminal:

```sh
stone new hello
cd hello
brique run
```

You can also [download an archive](https://github.com/Mudiambat13/brique/releases/latest),
or build it with [Rust](https://rustup.rs) 1.97 or newer and a C compiler:

```sh
git clone https://github.com/Mudiambat13/brique
cd brique
cargo install --path crates/brique-cli
```

`brique` compiles and runs programs; `stone` manages packages.

## Design philosophy

1. **Static typing.** Catch type errors before execution. There is no null and
   no implicit conversion between numbers.
2. **Predictable execution.** Integer overflow is an error, limits are explicit,
   and bytecode is verified before it runs.
3. **Modular architecture.** The compiler, the runtime and the tools are
   independent crates.
4. **Safety.** `unsafe` Rust is confined to three crates. Programs cannot use
   files or call C code without permission.
5. **Developer experience.** Formatter, tests, documentation, REPL and language
   server come with the language.
6. **Extensibility.** The language grows without compromising what exists.

## Current status

| Area | Status |
|---|---|
| Lexer, parser, type checker, typed HIR | ✅ |
| Bytecode, verifier, optimizer, virtual machine | ✅ |
| Functions, modules, constants | ✅ |
| Structs, enums, methods, pattern matching | ✅ |
| Traits and generics | ✅ no trait on a generic type yet |
| Lists, maps, sets, tuples | ✅ |
| `Result`, `Option` and `?` | ✅ |
| Cooperative `async` tasks | ✅ one thread; `sleep` and functions that wait |
| C calls | ✅ numbers only |
| Standard library | 🟡 strings, lists, math, files, folders, processes, time zones, TCP, UDP, HTTP and `https`, iterators |
| Native code and executables | 🟡 the whole language; cross-compilation to Windows only |
| Packages (Stone) | ✅ local, git, and by name with an index |
| Language server | ✅ errors, completion, hover, definitions, references, renaming, outline, formatting |
| Closures and functions as values | ✅ `map`, `filter`, `fold`, `any`, `all` |
| Parallelism | ✅ workers with messages; no shared memory |

## Language tour

### Variables and types

`let` is immutable, `var` is mutable. Types are inferred when possible.

```rust bq
let language: String = "BRIQUE";  // immutable, with its type
var counter = 20;                 // mutable, type inferred

counter += 1;
counter *= 2;

print("{language}: {counter}");
```

```text
BRIQUE: 42
```

The basic types are `Int` (64 bits, checked), `Float` (IEEE 754), `Bool`,
`Char`, `String` (UTF-8) and `Unit`. There are also `UInt`, `Int8` to `Int32`,
`UInt8` to `UInt32` and `Float32`. Numbers are converted explicitly:

```rust bq
let level: UInt8 = 200;
print(to_int(level) * 1000);
print(to_float(level) / 3.0);
print(chars("été"));
```

```text
200000
66.66666666666667
['é', 't', 'é']
```

### Control flow and functions

`if`, `while`, `loop`, `for`, `break` and `continue`. Functions can be called
before they are declared, and can be recursive.

```rust bq
fn factorial(n: Int) -> Int {
    if n <= 1 {
        return 1;
    }

    return n * factorial(n - 1);
}

for i in 1..6 {
    print(factorial(i));
}
```

```text
1
2
6
24
120
```

### Collections

Lists, maps, sets and tuples are values: a copy never changes with the original.

```rust bq
// List
var numbers = [5, 2, 8, 1];
push(numbers, 10);
print(sort(numbers));

// Map
var ages = {"Ada": 36};
ages["Alan"] = 41;
print(ages);

// Set and tuple
print({3, 1, 3});
print(("BRIQUE", 2027));
```

```text
[1, 2, 5, 8, 10]
{"Ada": 36, "Alan": 41}
{1, 3}
("BRIQUE", 2027)
```

### Enums and pattern matching

`match` must cover every case.

```rust bq
enum Status {
    Success(Int),
    Failure
}

fn describe(status: Status) -> String {
    return match status {
        Status::Success(n) => "Completed in {n} steps",
        Status::Failure => "Failed",
    };
}

print(describe(Status::Success(3)));
print(describe(Status::Failure));
```

```text
Completed in 3 steps
Failed
```

### Generics

Type arguments are inferred, and each set of types is compiled on its own.

```rust bq
struct Pair<A, B> {
    first: A,
    second: B
}

impl<A, B> Pair<A, B> {
    fn swap(self) -> Pair<B, A> {
        return Pair { first: self.second, second: self.first };
    }
}

let pair = Pair { first: 1, second: "one" };
print(pair.swap());
```

```text
Pair { first: "one", second: 1 }
```

### Closures

A closure copies the local variables it uses. Functions are values too.

```rust bq
fn adder(n: Int) -> fn(Int) -> Int {
    return |x| x + n;
}

let prices = [12, 40, 7];

print(map(prices, adder(5)));
print(filter(prices, |p| p > 10));
print(fold(prices, 0, |total, p| total + p));
```

```text
[17, 45, 12]
[12, 40]
59
```

### Errors as values

`Result` and `Option` replace exceptions and null. `?` returns early on failure.

```rust bq
fn sum(a: String, b: String) -> Result<Int, String> {
    return Ok(parse_int(a)? + parse_int(b)?);
}

print(sum("40", "2"));
print(sum("40", "two"));
```

```text
Ok(42)
Err("cannot parse \"two\" as Int")
```

### Asynchronous tasks

`async fn`, `await` and `yield_now()`: cooperative, on one thread. To compute in
parallel, `start_worker` runs a function on a thread of its own, and texts pass
between them.

```rust bq
async fn double(n: Int) -> Int {
    return n * 2;
}

let task = double(21);
print("started");
print(await task);
```

```text
started
42
```

### Files, programs and time

```rust bq
let path = path_join("docs", "report.txt");
print("{path_name(path)}, {path_extension(path)}");

let day = unwrap(parse_date("2026-12-31"));
print(format_date(day + 24 * 3600 * 1000));

let start = clock();
sleep(10);
print(clock() - start >= 10);
```

```text
report.txt, txt
2027-01-01T00:00:00Z
true
```

Programs also read and change files and folders, take arguments, and run other
programs; whoever runs them grants the permission. [`examples/notes.bq`](examples/notes.bq)
is a complete one:

```sh
brique run --allow-fs examples/notes.bq add buy bricks
brique run --allow-fs examples/notes.bq list
```

### Network

```rust bq
let page = "http://brique.example/hello?name=Ada+Lovelace";
match url_parse(page) {
    Ok((scheme, host, port, path, query)) => {
        print("{host}, {port}, {path}");
        print(url_query(query)["name"]);
    }
    Err(why) => { print(why); }
}
```

```text
brique.example, 80, /hello
Ada Lovelace
```

`http_get` and `http_request` ask other servers; `tcp_listen`, `http_read` and
`http_reply` make one, and `await http_read(visitor)` lets it answer the others
meanwhile. `https` works to ask other servers, not to be one. [`examples/server.bq`](examples/server.bq) is a small web site:

```sh
brique run --allow-net examples/server.bq    # then open http://127.0.0.1:8080
```

### JSON

Most online services answer in JSON. It is an `enum` like any other: `match` works on
it, and some functions go straight to a value.

```rust bq
fn temperature(answer: String) -> Result<Float, String> {
    let weather = json_parse(answer)?;
    return json_float(weather, "now.temperature");
}

print(temperature("{{\"now\": {{\"temperature\": 27.5}}}}"));
print(temperature("{{\"now\": {{}}}}"));

let order = Json::Object({"item": Json::Text("brick"), "count": Json::Int(200)});
print(json_text(order));
```

```text
Ok(27.5)
Err("`now` has no `temperature`")
{"count":200,"item":"brick"}
```

[`examples/weather.bq`](examples/weather.bq) asks a real service for the weather:

```sh
brique run --allow-net examples/weather.bq Kinshasa
```

### Databases

SQLite is inside BRIQUE: nothing to install, and a database is one file. Each `?` takes
the next value, so nobody can slip SQL of their own into a value. Run it with
`--allow-fs`.

```rust bq
fn shop() -> Result<Int, String> {
    let db = sqlite_open(":memory:")?;
    sqlite_run(db, "CREATE TABLE fruits (name TEXT, price INTEGER)", [])?;
    let add = "INSERT INTO fruits VALUES (?, ?)";
    sqlite_run(db, add, [Json::Text("mangue"), Json::Int(500)])?;
    sqlite_run(db, add, [Json::Text("avocat"), Json::Int(300)])?;
    for row in sqlite_query(db, "SELECT name FROM fruits WHERE price < ?", [Json::Int(400)])? {
        print(json_string(row["name"], "")?);
    }
    return Ok(0);
}

print(shop());
```

```text
avocat
Ok(0)
```

[`examples/contacts.bq`](examples/contacts.bq) keeps people in a file:

```sh
brique run --allow-fs examples/contacts.bq add Alice 0991234567
brique run --allow-fs examples/contacts.bq find ali
```

### Calling C

`extern fn` declares a C function on `Int`, `Int32`, `Float` or `Unit`.

```rust
extern fn cbrt(x: Float) -> Float;

print(cbrt(27.0));
```

It only runs with `--allow-ffi`, and has been tested on Linux only.

The [language reference](docs/specification/language.md) describes everything.

## Projects and packages

```sh
stone new my-app
cd my-app
brique run
```

```text
my-app/
├── brique.toml
└── src/
    └── main.bq
```

`import geo::shapes;` loads `src/geo/shapes.bq`; what is declared `pub` can be
used from other files.

<p align="center">
  <img src="assets/stone-banner.svg" alt="Stone, the BRIQUE package manager" width="100%">
</p>

**Stone**, the package manager, finds packages by their name in an
[index](https://github.com/Mudiambat13/stone-index), and also takes them from a local
directory or any git repository:

```sh
# by name
stone search color
stone add colors

# from a directory
stone add geometry --path ../geometry

# from a git repository
stone add colors --git https://example.org/colors.git --tag v1.0.0
```

`brique.lock` pins exact commits and checksums, which are verified at every
compilation. More in [docs/stone.md](docs/stone.md).

## Native executables

```sh
brique build --release
./build/my-app
```

The executable runs without BRIQUE. Add `--allow-fs` if the
program uses files, and likewise `--allow-env`, `--allow-run`, `--allow-net` or
`--allow-ffi`. On Linux and macOS, linking
needs a C compiler (`gcc` or `clang`); Windows needs nothing. More in
[docs/native.md](docs/native.md).

## Command-line interface

| Command | Description |
|---|---|
| `brique run [file]` | Compile and run a program; `--native` uses machine code |
| `brique check [file]` | Type-check without running |
| `brique build [file]` | Make an executable; `--release` optimizes it |
| `brique target add windows` | On Linux and macOS, allow `build --target windows` |
| `brique clean` | Delete the executable of the project |
| `brique compile [file]` | Write verified bytecode (`.bbc`) |
| `brique test [paths]` | Run tests: `test_NAME` functions and expected outputs |
| `brique fmt [paths]` | Format sources; `--check` only reports |
| `brique doc [file]` | Write documentation from `///` comments |
| `brique repl` | Interactive session |
| `brique lsp` | Language server for editors |
| `brique debug` | Debugger for editors |
| `stone new`, `init` | Create a project; `--lib` for a library |
| `stone add`, `remove` | Change the dependencies |
| `stone install`, `update` | Fetch the dependencies |

Options of `run`: `--allow-fs` (files), `--allow-env` (environment variables),
`--allow-run` (other programs), `--allow-net` (network), `--allow-ffi` (C calls), `--max-steps N`,
`--max-depth N`, `--max-memory N` (MiB). What follows the file goes to the program. `brique help` and `stone help` give the
details.

| Exit code | Meaning |
|---|---|
| 0 | Success |
| 1 | Compile error |
| 2 | Usage error |
| 3 | Run-time error |
| 4 | I/O or package error |
| 5 | Invalid bytecode |
| 6 | Not supported natively |

### VS Code

![A BRIQUE program in VS Code, with an error underlined](docs/images/vscode.png)

F9 and F5 stop a program on a line and show its variables:

![A program stopped on a line, with its variables](docs/images/vscode-debug.png)

The extension colors `.bq` files, shows errors while you type, completes names, and
shows types and definitions. To install it,
see [editors/vscode](editors/vscode/README.md).

## Compiler architecture

```mermaid
flowchart TD
    S[Source] --> L[Lexer] --> P[Parser] --> A[AST] --> C[Type checker] --> H[Typed HIR]
    H --> B[Bytecode] --> V[Verifier] --> M[Virtual machine]
    H --> N[Cranelift] --> J[Machine code in memory]
    N --> E[Executable]
```

The virtual machine is the reference: native code must behave the same. Errors
are shown with their file, line and an excerpt, several at a time. More in
[the architecture overview](docs/architecture/overview.md).

## Repository structure

| Path | Contents |
|---|---|
| `crates/brique-lexer`, `-parser`, `-ast`, `-diagnostics` | From text to syntax tree |
| `crates/brique-types`, `-semantics` | Types, name resolution, type checking |
| `crates/brique-compiler`, `-bytecode` | Bytecode, its format and its verifier |
| `crates/brique-vm`, `-values` | Virtual machine, values and built-in functions |
| `crates/brique-native`, `-runtime` | Machine code and executables |
| `crates/brique-ffi` | Calls into C |
| `crates/brique-stone` | Package manager |
| `crates/brique-cli`, `-formatter`, `-doc`, `-lsp` | Commands and tools |
| `docs/`, `examples/`, `tests/` | Documentation, samples, test programs |

## Testing and quality

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Continuous integration runs them on Linux, Windows and macOS. The BRIQUE
examples of this page are run by the tests.

## Roadmap

| Version | Milestone | Status |
|---|---|---|
| 0.1.0 – 0.4.0 | Language foundation and data types | ✅ |
| 0.5.0 | Modules, manifest, lockfile | ✅ |
| 0.6.0 | Optimizer and faster VM | ✅ |
| 0.7.0 | Native code | 🟡 |
| 0.8.0 | Developer tools | ✅ |
| 0.9.0 | Runtime and standard library | 🟡 no `https` server, no parallelism |
| 0.10.0 | Generics, closures, packages, ready-made programs | ✅ |
| 0.11.0 | Folders, processes, time and network in the standard library | ✅ |
| 0.12.0 | Patterns in `let`, strings on several lines, a tutorial in French | ✅ |
| 0.13.0 | Renaming in editors, servers for several visitors, a tutorial in English | ✅ |
| 0.14.0 | `https` to ask other servers, JSON | ✅ |
| 0.15.0 | Debugger for VS Code | ✅ |
| 0.16.0 | Packages by name | ✅ |
| 0.17.0 | Errors that do not stop a program, passwords, answers made of files | ✅ |
| 0.18.0 | SQLite databases, inside BRIQUE | ✅ |
| 0.19.0 | Files and images sent by visitors | ✅ |
| 0.20.0 | Smaller copies of photos | ✅ |
| 0.21.0 | Constants, angles and list algorithms; standard library page | ✅ |
| 0.22.0 | Workers, lazy iterators, running programs, time zones, `https` server | ✅ |
| 0.23.0 | Dead code warnings, cancelling tasks, benchmarks, the philosophy | ✅ |
| 0.24.0 | A memory cap, `--max-memory` | ✅ |
| 0.25.0 | `totp_code`, for two-factor authentication | ✅ |
| 0.26.0 | Windows programs made on Linux and macOS | ✅ |
| 1.0.0 | Stable language | Planned |

Next: more examples.

## Documentation

- **[Learn BRIQUE step by step](docs/tutorial.md)**, for people who have never programmed
- [Language reference](docs/specification/language.md)
- [Standard library](docs/standard-library.md)
- [Grammar (EBNF)](docs/specification/grammar.ebnf)
- [Stone, the package manager](docs/stone.md)
- [Native code](docs/native.md)
- [Philosophy](docs/philosophy.md)
- [Examples](examples/README.md)
- [Architecture](docs/architecture/overview.md)
- [Bytecode and virtual machine](docs/runtime/bytecode.md)
- [Security](SECURITY.md)
- [Documentation in French](docs/fr/README.md)

## Contributing

Bug reports, technical discussions and language-design feedback are welcome.
Before submitting a change, run the three commands above, update the
documentation, and add a test for a bug you fix. See
[CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE-MIT](LICENSE-MIT).

---

<p align="center"><strong>BRIQUE</strong> — Built with Rust. Designed for a new generation of software development.</p>
