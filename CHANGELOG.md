# Changelog

Format follows [Keep a Changelog](https://keepachangelog.com/); versions follow
[Semantic Versioning](https://semver.org/). While the major version is 0, any
release may change the language.

## [Unreleased]

## [0.26.0] - 2027-01-02

A Windows program can now be made on Linux or macOS. The bytecode format does not
change.

### Added
- Windows programs made on Linux and macOS: `brique target add windows`, then
  `brique build --target windows`.

## [0.25.0] - 2027-01-02

The codes of authentication applications. The bytecode format is now version 29: `.bbc`
files from 0.24.0 must be recompiled.

### Added
- `totp_code`, the six digits of RFC 6238, for two-factor authentication.

## [0.24.0] - 2027-01-02

A program that takes too much memory now stops instead of filling the computer.
The bytecode format does not change.

### Added
- A memory cap: a program that needs more than 2048 MiB stops with a run-time error.
  `--max-memory` and `BRIQUE_MAX_MEMORY` change it; 0 removes it.

## [0.23.0] - 2027-01-02

Tasks can be cancelled, the compiler points at code that does nothing, and compiled
programs no longer keep memory after an error.

The bytecode format is now version 28: `.bbc` files from 0.22.0 must be recompiled.

### Added
- The philosophy of the language, in English and French, and four new examples:
  `bank.bq`, `library.bq`, `deadline.bq` and `workers.bq`.
- Seven benchmarks in `benchmarks/`, and tests that try random programs against a plain
  interpreter, on the VM and compiled.
- `cancel`, `is_done` and `is_cancelled` for `async` tasks. A cancelled task never runs
  again and `await` on it is a run-time error.
- Warnings for a variable that is never read, a private function that nothing reaches and
  code after `return`, `break` or `continue`. Name a variable `_name` to keep it silently.

### Fixed
- Compiled programs kept the variables of a function that an error left, so a program
  that goes on after `attempt` used more and more memory.

## [0.22.0] - 2027-01-02

The rest of the standard library: work in parallel, lazy sequences, running programs,
time zones, formatting and an `https` server.

The bytecode format is now version 27: `.bbc` files from 0.21.0 must be recompiled.

### Added
- Workers: `start_worker` runs a function of the program on a thread of its own, with values
  of its own; `send_message`, `receive_message` and `wait_worker` pass texts between them.
  There is no shared memory and there are no locks.
- Lazy sequences, `Iter<T>`: `iter`, `iter_from`, `iter_repeat`, `iter_map`, `iter_filter`,
  `iter_take`, `iter_take_while`, `iter_skip`, `iter_next`, `iter_list`, and `for x in values`.
- Running programs: `start_command` with `write_input`, `close_input`, `read_output`,
  `wait_command`, `kill_command` and `is_running`, and `run_command_input` (`--allow-run`).
- Time zones: `zone_offset`, `local_zone` and `format_date_in`.
- `tls_listen`, for an `https` server: `http_read`, `http_reply` and the others work with
  its visitors.
- `fixed`, `pad_left`, `pad_right` and `repeat`, to lay out prices and tables.

### Fixed
- Editor: renaming a library constant such as `PI` is refused as it should be when a
  program also has a variable of that name.
- Compiled programs: writing to a pipe that nobody reads is an error and no longer ends the
  program, as with `brique run`.

## [0.21.0] - 2027-01-02

More of the standard library, and a page that lists it.

The bytecode format is now version 26: `.bbc` files from 0.20.0 must be recompiled.

### Added
- The constants `PI`, `E`, `INT_MIN` and `INT_MAX`.
- `asin`, `acos`, `atan`, `atan2`, `log10` and `log2`.
- `count`, `position`, `first_where`, `sort_by`, `unique`, `flatten` and `zip` for lists.
- A page for the [standard library](docs/standard-library.md), in English and in French.

## [0.20.0] - 2027-01-01

Photos that open fast on a phone.

The bytecode format is now version 25: `.bbc` files from 0.19.0 must be recompiled.

### Added
- `image_resize` makes a smaller copy of an image, the right way up.

## [0.19.0] - 2027-01-01

A site can receive photos from its visitors.

The bytecode format is now version 24: `.bbc` files from 0.18.0 must be recompiled.

### Added
- `http_receive` reads a request with the files of a form, such as photos.
- `image_clean` recognizes a JPEG, PNG, GIF or WebP image, and copies it without what is
  hidden in it, such as the place where a photo was taken.

## [0.18.0] - 2027-01-01

A program can keep its data in a real database, with nothing to install.

The bytecode format is now version 23: `.bbc` files from 0.17.0 must be recompiled.

### Added
- SQLite databases: `sqlite_open`, `sqlite_run` and `sqlite_query`, with nothing to
  install. Values are given beside the SQL text, never inside it.
- A generic function can give `Unit`, as in `fn twice<T>(f: fn() -> Result<T, String>)`.
- `sha256(text)`, and `remote_address(connection)` to know who is at the other end.

## [0.17.0] - 2027-01-01

What a web framework needs: an error does not stop a server, passwords are safe, and
images can be sent.

The bytecode format is now version 22: `.bbc` files from 0.16.0 must be recompiled.

### Added
- `attempt(|| ..)` gives a run-time error as an `Err`, and the program goes on: a server
  can answer "error 500" and serve the others.
- `password_hash` and `password_check` to keep passwords safely, and `secret_token` for
  sessions and keys.
- `http_send_file` answers with a file of any kind, such as an image.

### Fixed
- `brique check` and `stone publish` accept a library whose modules import its `lib.bq`.

## [0.16.0] - 2027-01-01

Packages have a name that everybody can use: `stone add couleurs`.

### Added
- Packages by their name: `stone add colors` finds the address in an
  [index](https://github.com/Mudiambat13/stone-index), and `stone search` looks there.
- `stone publish` checks a library and says what to add to the index.

### Changed
- A package cannot be called `paths`, `time`, `random`, `networking` or `json`, which are
  standard modules.

## [0.15.0] - 2027-01-01

Programs can be debugged in VS Code: stop on a line, see the variables, go on step by step.

### Added
- A debugger in VS Code: breakpoints, with a condition if wanted, steps, calls in
  progress, variables, and a stop where a run-time error happens. F5 starts it. `brique debug` offers the same to other editors,
  through the Debug Adapter Protocol. Conditions and the debug console calculate with
  variables, operators, `len` and `contains`.

## [0.14.0] - 2027-01-01

A program can use an online service: it asks over `https` and reads the answer in JSON.

The bytecode format is now version 21: `.bbc` files from 0.13.0 must be recompiled.

### Added
- `https` addresses for `http_get` and `http_request`, in `brique run` and in
  executables, with certificates always checked. Executables that do not use these
  functions stay as small as before, except on Windows.
- JSON: the built-in `enum` `Json`, `json_parse`, `json_text`, `json_pretty`, and
  `json_get`, `json_int`, `json_string`… to go straight to a value such as
  `"results.0.name"`.
- `examples/weather.bq`, which asks an online service for the weather.
- `THIRD-PARTY.txt` in the archives: the licenses of the libraries inside BRIQUE.

### Changed
- Building BRIQUE from source always needs a C compiler.

## [0.13.0] - 2027-01-01

Names can be renamed across a project from the editor, servers answer several
visitors at once, and the tutorial exists in English.

The bytecode format is now version 20: `.bbc` files from 0.12.0 must be recompiled.

### Added
- `await` before the functions that wait, such as `sleep`, `tcp_accept` or
  `http_read`, lets the other tasks run: a server can answer several visitors at
  once. Without `await`, they work as before.
- The tutorial in English, `docs/tutorial.md`, with its application, `examples/shop`.
- Language server: all the uses of a name (Shift+F12 in VS Code) and renaming (F2),
  across the files of a project. The new name is tried first, and refused if the
  program would be wrong or would mean something else.
- An error caused by a file that is open and not saved shows at once in the others.

### Changed
- `examples/server.bq` and `examples/boutique` answer several visitors at once.
- A line too long for `read_line`, or a program that writes too much for
  `run_command`, gives an `Err` instead of stopping the program.
- The instruction limit of `brique run` starts again after a wait with `await`.

## [0.12.0] - 2027-01-01

A tutorial in French, from nothing to an application with a web page, and what
was missing from the language to write it. `.bbc` files from 0.11.0 still work.

### Added
- `let (a, b) = pair;` and other patterns that take a value apart, with `let` and
  `var`.
- Strings on several lines, between `"""`.
- `xs[i] += v` and the other compound forms on elements of lists and maps.
- `1_000_000`: a `_` between digits.
- A tutorial in French, `docs/fr/tutoriel.md`, and the application it builds,
  `examples/boutique`: the stock of a shop, in the terminal and in a browser.

### Changed
- When a test imports a module of its project without the name of the project, the
  message says what to write.

## [0.11.0] - 2027-01-01

Programs can now use the computer and the network: folders, other programs, the
date, TCP, UDP and HTTP. Each needs a permission from whoever runs the program.

The bytecode format is now version 19: `.bbc` files from 0.10.0 must be
recompiled.

### Added
- Folders and paths: `list_dir`, `create_dir`, `remove_file`, `remove_dir`,
  `rename`, `copy_file`, `is_dir`, `file_size`, `path_join`, `path_name`,
  `path_parent`, `path_extension`.
- System: `args`, `env_var`, `run_command`, `exit`, `os_name`.
- Date, time and chance: `now`, `clock`, `sleep`, `format_date`, `parse_date`,
  `date_parts`, `random`, `random_int`.
- Network: `tcp_connect`, `tcp_listen`, `tcp_accept`, `tcp_read`,
  `tcp_read_line`, `tcp_write`, `udp_open`, `udp_send`, `udp_receive`, `close`,
  `local_port`, `set_timeout`, and the types `Connection`, `Listener` and
  `UdpSocket`. HTTP without encryption: `http_get`, `http_request`, `http_read`,
  `http_reply`. URLs: `url_parse`, `url_encode`, `url_decode`, `url_query`.
- `--allow-net`, which the network needs.
- `--allow-env` and `--allow-run`, for `run`, `test` and `build`: without them,
  reading an environment variable or running a program is refused.
- `brique run FILE ARGUMENTS...` gives arguments to the program.
- `examples/notes.bq`, a complete command-line program, and `examples/server.bq`, a
  small web site.

### Changed
- `brique run a.bq b.bq` no longer refuses `b.bq`: it is an argument.

### Fixed
- `read_line` in `brique repl` blocked the session for good.

## [0.10.0] - 2026-12-31

Ready-made programs for Linux, macOS and Windows, a language server that completes
names, and a much larger language.

The bytecode format is now version 18: `.bbc` files from 0.9.0 must be
recompiled.

### Added
- `brique` and `stone` ready to download for Linux and macOS (x86-64 and ARM) and
  Windows (x86-64), with installers, checksums and the VS Code extension.
- Language server: completion, hover, go to definition, outline and formatting. A
  module opened from a subfolder finds the imports of its program.
- Documentation in French (`README.fr.md`, `docs/fr`), and a logo for Stone.
- VS Code extension: an icon, a clear message when `brique` is not found, and
  `npm run package` to build the `.vsix`.
- Closures: `|x| x * 2`, `|x: Int| -> Int { .. }`, and function types
  `fn(Int) -> Int`. Local variables are copied into the closure; top-level ones
  are shared. Named functions can be used as values, and any expression can be
  called: `fs[0](x)`, `(p.f)(x)`. They work on the VM and in native code.
- `map`, `filter`, `fold`, `any` and `all` on lists.
- Numeric types `UInt`, `Int8`, `Int16`, `Int32`, `UInt8`, `UInt16`, `UInt32` and
  `Float32`, with checked arithmetic and conversions (`to_uint8(x)`, ..).
  `Int64`, `UInt64`, `Float64` and `Byte` are other names of `Int`, `UInt`,
  `Float` and `UInt8`. A number literal takes the type the context wants.
- `Char`: `'a'`, `'\u{E9}'`, `to_char`, character patterns, and the functions
  `chars`, `bytes` and `from_chars`.
- `-9223372036854775808` can be written.
- **Breaking:** `Int32` in an `extern fn` is now the type `Int32`, not `Int`:
  convert with `to_int32` and `to_int` (literals need nothing).
- `brique build` makes executables. On Linux and macOS, object files from Cranelift
  are linked by the system's C compiler with a runtime `brique` carries; on Windows
  no other tool is needed. `--release` optimizes; `--allow-fs` lets the program use
  files. Only for the system `brique` runs on. `brique clean` deletes the project's
  executable.
- The native backend (`run --native` and `build`) supports lists, tuples,
  structs, enums, `match`, traits, `Result`, `Option`, maps, sets, global
  variables, closures, `async` tasks, `extern fn` and the standard library: it
  now accepts the whole language. `build --allow-ffi` lets an executable call
  C. Strings are freed when they are no longer used.
- Stone, the package manager: `[dependencies]` in `brique.toml` accepts local
  directories (`path`) and git repositories (`git`, with `tag`, `branch` or
  `rev`), each with an optional version constraint. `brique.lock` records the
  exact commits and SHA-256 checksums, and a package that differs is refused.
  Commands: `add`, `remove`, `install`, `update`. There is no registry and no
  publishing.
- The `stone` command, for all of the above; `brique add`, etc. do the same.
- `stone new`, and `--lib` for `new` and `init`. New projects get a
  `.gitignore`.
- A test outside the source directory can import the project by its name.
- Generic functions: `fn largest<T: Shape>(items: List<T>) -> Option<T>`.
  Type arguments are inferred, the body is checked once where it is written,
  and each set of types gets its own typed copy (at most 1000 per program).
- Generic structs and enums: `struct Pair<A, B>`, `enum Tree<T>`, and their
  methods in `impl<A, B> Pair<A, B>`, with bounds if needed. Each set of types
  is a type of its own, inferred from the values or the context. A trait cannot
  be implemented for a generic type yet.
- Traits: `trait Shape { fn area(self) -> Int; .. }` with default methods, and
  `impl Shape for Type`. A trait name is a type: a value of an implementing type
  is accepted where it is expected, and its methods are chosen at run time.
  `trait` is no longer a reserved word; no word is reserved any more. A trait
  declares at most 255 methods, and a program at most 10000 methods across
  all its trait implementations.
- `Option<T>` with `Some(..)` / `None`, `match` patterns, the `?` operator and
  `is_some`, `is_none`, `unwrap`, `unwrap_or`. **Breaking:** `Option` can no
  longer be the name of a struct or enum.
- Methods and associated functions: `impl Type { fn area(self) .. }`, called
  with `value.area()` and `Type::new(..)`. `impl` is no longer a reserved word.
- `const NAME [: Type] = expr;`, at the top level (with `pub`) or in a block:
  `Int`, `Float`, `Bool` and `String` values computed by the compiler.
  `const` is no longer a reserved word.
- Functions can use the variables declared at the top level of the entry file
  (`var` ones can be changed). Calling a function before a variable it needs is
  initialized is a compile error.
- `brique.toml` accepts `edition = "2027"` and an empty `[dependencies]`
  section, and `brique init` writes both.
- `Result<T, E>` with `Ok(..)` / `Err(..)`, `match` patterns, the `?` operator
  and `is_ok`, `is_err`, `unwrap`, `unwrap_or`.
- A warning for a statement that ignores a `Result`.
- String interpolation: `"Hello, {name}"`, with any expression in the braces.
- `import` accepts `a.b` as well as `a::b`, and the standard modules `math`,
  `strings`, `collections`, `io`, `filesystem` and `system.files`.
- A `match` statement arm may be a single statement without braces:
  `Ok(v) => print(v),`.
- `brique test` runs `test_*` functions that return a `Result` and fails them
  on `Err`.

### Changed
- **Breaking:** `read_file`, `write_file`, `append_file` and `file_exists` are
  refused unless the program is run with `--allow-fs` (`brique run` or
  `brique test`). The REPL never allows them, since it replays the session at
  every input.
- **Breaking:** input/output failures no longer stop the program.
  `read_line` and `read_file` return `Result<String, String>`; `write_file` and
  `append_file` return `Result<Unit, String>`. To keep the previous behaviour
  for files, wrap the call in `unwrap(..)`.
- **Breaking:** at end of input `read_line` returns `Err` instead of `""`.
- **Breaking:** `parse_int` returns `Result<Int, String>` instead of stopping
  the program on invalid text; `unwrap(parse_int(s))` keeps the old behaviour.
- **Breaking:** `Result` is now a built-in type name.
- **Breaking:** `{` and `}` in string literals are now interpolation; write
  `{{` and `}}` for literal braces.

### Fixed
- `brique` crashed on Windows on deeply nested code instead of reporting it.
- `run --native` crashed on deep recursion of functions with hundreds of
  variables; compiled code now has a stack sized for the call-depth limit.
- The `brique` command no longer panics (exit code 101) when its output pipe is
  closed, as in `brique help | head -1`.
- `brique fmt` no longer reports an internal error on input such as `: :`.
- `grid[0][0] = f();` no longer drops changes made to `grid` while `f` ran.
- An unknown field in `a.b[i] = v` is reported once, not twice.
- After syntax errors, later valid code could be rejected as "nested too
  deeply".
- `SECURITY.md` still described 0.1.0 (no file access, no FFI, no `unsafe`); it
  now states that programs are not sandboxed. Other stale statements in the
  docs and in `brique help` are corrected.

## [0.9.0] - 2026-12-27

Runtime and standard library. The bytecode format is now version 15: `.bbc`
files from 0.8.0 (format 9) must be recompiled. Everything in this release runs
on the VM only; `--native` still covers the same scalar subset. FFI is tested
on Linux only.

### Added
- Cooperative async tasks (single thread, no parallelism): `async fn f(..) -> T`
  makes a call create a task and return a `Task<T>`; `await t` suspends the
  running task until `t` is done and produces its `T` (awaiting again returns
  the same result); `yield_now()` lets the other tasks run. `async` and `await`
  become keywords (they were reserved). Tasks run only while another task is
  blocked in `await` or yields, first in first out, so output order is
  deterministic; tasks still unfinished when the program ends are dropped, and a
  run-time error in any task stops the program. Task handles cannot be compared
  with `==`. Limits: 100,000 unfinished tasks, 1,000,000 call frames across
  tasks. `brique test` awaits async tests, and `brique doc` shows `async fn` and
  `extern fn` declarations. New instructions `SPAWN`, `AWAIT`, `YIELD` and a task
  scheduler in the VM: bytecode format version 15. `await` works anywhere (the
  main program is a task too). VM only; the native backend refuses. Not done:
  timers/`sleep`, channels, I/O that does not block the whole program, real
  threads.
- Foreign function interface, scalar only: `extern "lib" fn name(a: Float) ->
  Float;` binds a C function (`Int` = `int64_t`, `Int32` = `int`, `Float` =
  `double`, `Unit` = `void`; at most 4 parameters; no strings or pointers).
  New crate `brique-ffi` (`libloading`) holds the `unsafe`; the bytecode gets a
  module-level extern table and one instruction `CALL_EXTERN`: format version
  14. Foreign code can do anything, so calls are refused unless the program is
  run with `--allow-ffi`. The VM only; the native backend refuses. Not done:
  strings, pointers, callbacks, variadic functions, `Bool`.
- Input/output library: `read_line()` (standard input without the line
  terminator, `""` at end of input), `read_file(path)`, `write_file(path,
  text)`, `append_file(path, text)`, `file_exists(path)`. One new instruction
  `IO <function>`: bytecode format version 13 (`.bbc` files of version 12 are
  rejected). Failures are run-time errors of kind `Io` (there is no `Result`
  type yet), files are UTF-8 text only, and a file larger than the string limit
  is refused. Not supported by the native backend.
- Math library: `abs`, `sqrt`, `pow`, `floor`, `ceil`, `round` (halves away
  from zero), `sin`, `cos`, `tan`, `ln`, `exp`, and two-argument `min`/`max`
  (`abs`, `min`, `max` accept Int or Float, both arguments of the same type;
  the others need Float, with no implicit conversion). One new instruction
  `MATH <function>`: bytecode format version 12 (`.bbc` files of version 11
  are rejected). `abs` of the smallest Int is a runtime overflow error. User
  definitions with the same name win. Not supported by the native backend.
- List library: `sort`, `reverse`, `sum`, `min`, `max`, `range`, `slice` (see
  `docs/specification/language.md`), through one new instruction `LIST
  <function>`: bytecode format version 11 (`.bbc` files of version 10 are
  rejected). Names can be redefined by the user, whose function wins. Not
  supported by the native backend. Not done: sorting lists of other element
  types or with a custom order.
- String library: `len`, `contains`, `starts_with`, `ends_with`, `find`,
  `substr`, `to_upper`, `to_lower`, `trim`, `replace`, `split`, `join`,
  `to_string`, `parse_int`, `is_int` (see `docs/specification/language.md`).
  One new instruction `STR <function>` carries the whole family, so bytecode
  format version 10 (`.bbc` files of version 9 are rejected). All names except
  `len` and `contains` can still be defined by the user, and the user's
  function wins. Characters are Unicode scalar values. Not supported by the
  native backend yet (refused with exit code 6).

### Fixed
- `brique fmt` wrote `{ x, .. }` as `{ x,..}` and `pair.1[0]` as `pair.1 [0]`.

## [0.8.0] - 2026-12-26

"Tools". Scope: `brique fmt`, `brique test` (with `assert` and `test_*`
discovery), `brique repl`, `brique doc`, `brique lsp` (diagnostics only) and a
VS Code extension in `editors/vscode` (highlighting and diagnostics; checked for
valid JSON/JS and keyword consistency with the lexer, **not run inside VS Code
here**). Not in this version: LSP hover, go to definition and completion, REPL
history and line editing, `brique build`/`new`/`clean`/`add`/`remove`.

### Added
- `editors/vscode`: a VS Code extension (TextMate grammar, language
  configuration, and a client that starts `brique lsp`). Tests check that its
  keyword lists agree with the lexer.
- `brique lsp` and the `brique-lsp` crate: a Language Server Protocol server
  over stdio, with a small hand-written JSON reader/writer (no new
  dependencies). Supports `initialize`, full-text sync (`didOpen`, `didChange`,
  `didClose`), `publishDiagnostics` (errors and warnings from the same checker
  as `brique check`, UTF-16 positions), `shutdown` and `exit`. Not done: hover,
  go to definition, completion, document symbols, formatting, incremental sync;
  diagnostics of imported modules are not shown for the importing file.
  `brique-compiler` gained `load_project_text` (entry text from an editor
  buffer).
- `brique doc [file.bq] [-o out.md]` and the `brique-doc` crate: Markdown
  documentation from `///` comments (top-level `fn`, `struct`, `enum`; the run
  of `///` lines ending on the line above the item) and `//!` module comments.
  Token based, so it does not need the program to type-check. Not done: links
  between items, doc tests, documenting methods (the language has none).
- `brique repl`: interactive session on the VM. The session keeps the accepted
  source and re-runs it for every input, showing only the new output (programs
  are deterministic); a failing input is rejected and changes nothing; a bare
  expression is printed and not kept. It is O(n) per input in the session
  length, and the only state is the source text (no `:load`, history or line
  editing yet).
- `assert(cond) and `assert(cond, "message")` statements, in the VM and the
  native backend (new instruction `ASSERT_FAIL`, bytecode format version 9, so
  `.bbc` files of version 8 are rejected; new error kind `AssertionFailed`).
  Fixtures under `tests/`.
- `brique test [files or dirs]`: runs `.bq` programs as tests with the
  repository's fixture conventions (`NAME.expected`, `// error:`,
  `// runtime-error:`). A test
  fails by a run-time error or a differing output. A file that declares
  `fn test_NAME()` functions (no parameters, no return type) is run once per
  function, with a call to it appended; top-level statements of such a file run
  before every test, so test files should only hold declarations. Tests in
  imported modules are not discovered.
- `brique fmt [--check] [files or dirs]` and the `brique-formatter` crate. The
  formatter only changes whitespace and comment placement: tokens are copied
  from the source, line breaks chosen by the author are kept (at most one blank
  line), and `format` lexes its own output and returns an error rather than text
  if a token or comment would differ. Tested for idempotence on all 141
  fixtures that lex. Style is fixed (4 spaces, no options). It does not re-wrap
  long lines or break one-line blocks.

## [0.7.0] - 2026-12-25

"Native backend (scalar subset)". Scope: `Int`, `Float`, `Bool`, `String` and
functions only. Lists, tuples, structs, enums, maps and sets are **not**
supported natively (they need reference counting in generated code, not done);
the VM remains the reference and runs everything.


### Added
- `brique-native`: Cranelift JIT backend for the typed HIR, and
  `brique run --native`. Supported: `Int`, `Float`, `Bool`, locals, `if`,
  `while`, `loop`, `break`, `continue`, functions, recursion, and `String`
  (literals, `+`, `==`, `!=`, `print`). Everything else is refused before running (exit code 6).
- Same run-time errors as the VM (overflow, division by zero, `to_int`, call
  depth), checked by tests that run both backends on the corpus and on targeted
  programs. `fib(32)`: 0.6 s on the VM, 0.017 s native.
- `hir::Function.params` (parameter types).

### Known differences and limits
- The step limit counts loop iterations and calls, not instructions.
- The call-depth limit is capped at 10,000 (native frames use the real stack).
- Requires Rust 1.97 (Cranelift); the CLI feature `native` is on by default,
  use `--no-default-features` to build without it.
- Strings live in an arena freed at the end of the run: at most 256 MiB of
  string data per run (the VM frees strings as they die).
- Not supported yet: lists, tuples, structs, enums, maps,
  sets, and `.bbc` input.

## [0.6.0] - 2026-12-25

"Faster VM". Scope: bytecode optimizer and VM speed. A typed IR was planned for
this version and is **not** included.

### Added
- Bytecode optimizer (`opt.rs`) with fused instructions (format version 8);
  `compile_unoptimized` is kept as the reference, and a test checks that both
  give identical output and errors on every program in `tests/programs` and
  `tests/runtime`.
- Predecoded VM with integer fast paths.
- Constant folding in the optimizer (`1 + 2 * 3`, `-5`, `!true`, int comparisons).
  Operations that would fail at run time (overflow, division by zero) are not
  folded, so the error is still reported when the code runs.

### Changed
- Release-build timings on this machine (noise about ±10%): fib(32) 1.40 s →
  ~0.6 s, 50M-iteration loop 12.5 s → ~2.4 s, 2M list pushes 0.92 s → ~0.23 s.
- `.bbc` version 7 files are rejected. `max_steps` now counts executed
  instructions, so optimized programs use fewer steps.
- Not done yet: a real typed IR (still planned for 0.6.0).

## [0.5.0] - 2026-12-24

"Modules and projects". Not included: a lockfile and dependencies (nothing
exists yet to lock).

### Added
- Modules: `import a::b;` (file `a/b.bq` next to the entry file), `pub`
  visibility, qualified names `b::f`, `b::Type`, `b::Enum::V`, circular imports,
  diagnostics with the right file and line. `brique_compiler::load_project`.
- `brique.toml` manifest (`[package]` with `name`, `version`, `entry`) and
  `brique init`; `run`, `check` and `compile` use the manifest's entry when no
  file is given. There is no lockfile yet: it will come with dependencies.

## [0.4.0] - 2026-12-24

"Advanced data types": `Float`, lists, tuples, structs, enums, maps, sets,
`match`, recursive types, nested assignment and warnings.

### Added
- `Float` type (alias `Float64`): IEEE 754 binary64, literals such as `1.5`,
  `1e3`, `2.5e-3`, arithmetic, comparisons, unary minus, compound assignment.
  Overflow and division by zero follow IEEE 754 (`inf`, `NaN`), not runtime
  errors.
- Built-in `to_float(Int)` and `to_int(Float)`; there is no implicit
  `Int`/`Float` conversion. `to_int` truncates and fails at run time on NaN,
  infinities and out-of-range values.
- Bytecode: `PUSH_FLOAT`, `FADD FSUB FMUL FDIV FREM FNEG`, `FLT FLE FGT FGE`,
  `INT_TO_FLOAT`, `FLOAT_TO_INT`.

- `List<T>`: literals `[a, b]`, indexing `xs[i]` (bounds-checked), `len(xs)`,
  `push(xs, v)`, `xs[i] = v`, structural `==`/`!=`, value semantics via
  copy-on-write, `[]` typed from context, 10,000,000-element runtime limit.
- Tuples `(a, b, ...)` of 2–255 members, type syntax `(A, B)`, field access `t.0`.
- Type annotations accept `List<T>` and tuple types; `print` shows collections.
- Bytecode: `NEW_LIST LIST_APPEND MAKE_TUPLE LIST_GET TUPLE_GET LIST_LEN
  LIST_PUSH LIST_SET`; new runtime errors `IndexOutOfBounds` and
  `CollectionTooLarge`.

- `for x in list { }` and `for i in a..b { }` loops (lowered to `while` by the
  checker; no new bytecode). `for`, `in` are keywords, `..` a token.

- Structs: `struct Name { f: T }`, literals `Name { f: v }`, field access
  `p.f`, field assignment `p.f = v` / `p.f += v`, structural `==`, value
  semantics. Recursive structs are rejected (and depth/count limits apply).
- Bytecode: `MAKE_STRUCT`, `FIELD_SET`, and a struct table in the container.
  `struct` is now a keyword (no longer merely reserved).

- `Map<K, V>` and `Set<T>` (keys `Int`/`String`/`Bool`, ordered): literals
  `{k: v}` / `{a, b}`, `m[k]`, `m[k] = v`, `len`, `contains`, `keys`, `values`,
  `insert`, `remove`, `for x in set`; run-time error `KeyNotFound`. Bytecode
  format version 7.
- Nested assignment targets: `a.b.c = v`, `xs[i][j] = v`, `m[k].f += v`
  (lowered by the checker; no new bytecode).
- `match` as an expression (`let k = match n { 0 => "zero", _ => "other" };`),
  lowered to nested conditional expressions; no new bytecode.
- Struct patterns (`Point { x: 0, y, .. }`) in `match`, nestable and exhaustiveness-checked.
- Warnings: unreachable `match` arms (arms after a catch-all). Warnings are
  shown by `run`, `check` and `compile` and never change the exit code.
- Recursive structs and enums (linked lists, trees). A type must have at least
  one finite value. VM: iterative drop and equality, printing capped at 200
  levels.
- Enums with payloads (`enum Shape { Circle(Float), Empty }`, `Shape::Circle(1.0)`)
  and `match` statements with literal, tuple, variant, binding, wildcard and
  alternative patterns. `match` must be exhaustive (checked, with a work budget).
  `enum`/`match` are now keywords; `::`, `=>` and `|` are tokens.
- Bytecode: `MAKE_VARIANT`, `IS_VARIANT` and an enum table in the container.

### Changed
- `.bbc` format version is now 6; older files are rejected.
- `Float` and `Float64` are no longer reported as "planned" types; `Float32`
  still is.
- The project is licensed under the MIT license only (previously declared as
  `MIT OR Apache-2.0`).

## [0.3.0] - 2026-12-21

### Added
- Functions: `fn name(p: T, ...) -> R { ... }`, `return`, calls (also before
  the declaration), recursion and mutual recursion, `Unit` functions.
- Checks: argument count and types, return types, missing `return` on some
  path, duplicate functions/parameters, `return` outside a function; function
  bodies cannot read top-level variables.
- Bytecode: `CALL`, `RETURN`, `PUSH_UNIT`, `TRAP`; per-function call frames in
  the VM with a configurable depth limit (`brique run --max-depth N`, default
  10,000). Runtime errors name the function and line.
- Verifier: call targets and arities, `RETURN` stack discipline.
- Compile-time limits that used to surface as internal errors: more than 1024
  operand-stack slots in one expression, more than 65,536 locals, more than 255
  parameters.

### Changed
- `.bbc` format version is now 2; version 1 files are rejected.
- `fn` and `return` are keywords instead of reserved words.

## [0.2.0] - 2026-12-21

### Added
- `var` mutable bindings; assignment and compound assignment
  (`+= -= *= /= %=`); immutable `let` bindings now reject assignment.
- `while`, `loop`, `break`, `continue`; bare `{ }` blocks.
- Compile errors for `break`/`continue` outside a loop, non-`Bool` loop
  conditions, assignment type mismatches and assignment to `let`.
- `brique run --max-steps N` to bound execution.
- Verifier accepts unreachable code after non-terminating loops.

### Changed
- `var`, `while`, `loop`, `break`, `continue` are now keywords instead of
  reserved words; `for` remains reserved.

## [0.1.0] - 2026-12-20

### Added
- Lexer, Pratt parser with error recovery, AST.
- Static type checker with local inference; typed HIR.
- Types `Int`, `Bool`, `String`, `Unit`; `let`; operators; `if`/`else`; `print`.
- Bytecode instruction set, `.bbc` container, verifier (decoding, operand
  ranges, jump targets, stack-depth dataflow).
- Reference VM with checked integer arithmetic and resource limits.
- `brique run`, `check`, `compile`, `version`, `help` with stable exit codes.
- Unit, integration and fixture-based end-to-end tests; CI for Linux, Windows
  and macOS.

### Security
- Parser nesting limit (256) and error cap (100); CLI diagnostic cap (50);
  long source lines are windowed when rendered.
- Bytecode is verified before execution; decoder bounds all lengths.
