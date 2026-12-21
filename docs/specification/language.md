# BRIQUE 0.2.0 language reference

This document specifies exactly what version 0.2.0 accepts. Anything from the
design that is absent here is not implemented.

## Source text

UTF-8. A leading byte-order mark is ignored. Line endings may be `\n` or
`\r\n`. Comments: `// ...` to end of line, `/* ... */` (not nested).

## Types

| Type | Values |
|---|---|
| `Int` | 64-bit signed integers |
| `Bool` | `true`, `false` |
| `String` | immutable UTF-8 text |
| `Unit` | no value (the type of statements; cannot be bound or printed) |

There are **no implicit conversions**. `Int` and `String` never mix; `1 + "a"`
is a compile error.

### Integer semantics

Arithmetic is *checked*. `+ - * / %` and unary `-` raise a runtime error on
overflow (e.g. `9223372036854775807 + 1`, `i64::MIN / -1`, `-(i64::MIN)`);
they never wrap. Division and remainder by zero are runtime errors. Division
truncates toward zero; the remainder takes the sign of the dividend. The
smallest `Int` has no literal (`9223372036854775808` is too large); write
`-9223372036854775807 - 1`.

## Declarations and scope

`let name [: Type] = expr;` creates an immutable binding; `var name [: Type] = expr;`
creates a mutable one. An initializer is
mandatory. Without an annotation the type is inferred from the initializer; with
one, the initializer must have exactly that type.

A binding is visible from the end of its declaration to the end of the
enclosing block (loop bodies are blocks; each iteration gets fresh bindings for
names declared inside the body). Redeclaring a name in the *same* block is an error; an inner
block may shadow an outer name. The initializer cannot refer to the name being
declared.

## Assignment

`x = expr;` stores a new value in a `var`. The value must have exactly the
variable's type. `x += e`, `-=`, `*=`, `/=` and `%=` mean `x = x op e` (and
follow the operator's typing and checked-arithmetic rules, so `s += "b"` works
for a `String` variable). Assigning to a `let` binding or an undeclared name is a
compile error. Assignment is a statement, not an expression, so `a = b = 1` is
not valid.

## Expressions

Operators and typing:

| Operators | Operands | Result |
|---|---|---|
| `+` | `Int`,`Int` | `Int` |
| `+` | `String`,`String` | `String` (concatenation) |
| `- * / %` | `Int`,`Int` | `Int` |
| `< <= > >=` | `Int`,`Int` | `Bool` |
| `== !=` | two equal types (`Int`, `Bool` or `String`) | `Bool` |
| `&& \|\|` | `Bool`,`Bool` | `Bool`, short-circuit |
| unary `-` | `Int` | `Int` |
| `!` | `Bool` | `Bool` |

Evaluation order is left to right; `&&`/`||` do not evaluate the right operand
when the left decides the result. Precedence is in `grammar.ebnf`.

## Statements

* `if cond { ... } [else if cond { ... }]* [else { ... }]` — `cond` must be `Bool`.
* `while cond { ... }` — repeats while `cond` (a `Bool`) is true; `cond` is
  re-evaluated before every iteration.
* `loop { ... }` — repeats until a `break`.
* `break;` leaves and `continue;` skips to the next iteration of the innermost
  enclosing loop. Using either outside a loop is a compile error. There are no
  labels yet.
* `{ ... }` — a bare block; it only introduces a scope.
* `print(expr);` — writes the value and a newline. Takes exactly one argument
  of type `Int`, `Bool` or `String`. `print` is a statement, not a value.
* An expression followed by `;` is allowed; its value is discarded.

## Strings

Escapes: `\n \t \r \0 \\ \"`. A string literal cannot span lines. In 0.2.0 `{`
and `}` are ordinary characters (no interpolation).

## Limits

Nesting of blocks, loops, parentheses and operator chains is limited to 256
levels (a diagnostic is reported beyond that). At run time: 1,000,000,000
instructions (changeable with `brique run --max-steps N`) and 16 MiB per
string. A non-terminating loop therefore ends with a runtime error rather than
hanging forever.

## Diagnostics and exit codes

Compile errors are reported with file, line, column and a source excerpt, and
the compiler reports as many independent errors as it can (parser recovery; the
checker suppresses follow-on errors from an already-failed expression).
See the README for process exit codes.
