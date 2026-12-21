# Changelog

Format follows [Keep a Changelog](https://keepachangelog.com/); versions follow
[Semantic Versioning](https://semver.org/). While the major version is 0, any
release may change the language.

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
