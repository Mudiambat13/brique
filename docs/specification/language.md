# BRIQUE 0.3.0 language reference

This document specifies exactly what version 0.3.0 accepts. Anything from the
design that is absent here is not implemented.

## Source text

UTF-8. A leading byte-order mark is ignored. Line endings may be `\n` or
`\r\n`. Comments: `// ...` to end of line, `/* ... */` (not nested).

## Types

| Type | Values |
|---|---|
| `Int` | 64-bit signed integers |
| `Float` (alias `Float64`) | IEEE 754 binary64 numbers |
| `Bool` | `true`, `false` |
| `String` | immutable UTF-8 text |
| `Unit` | no value (the type of statements; cannot be bound or printed) |

There are **no implicit conversions**. `Int` and `String` never mix; `1 + "a"`
is a compile error.

### Float semantics

`Float` is an IEEE 754 binary64 value. Literals need a fractional part or an
exponent: `1.5`, `0.25`, `1e3`, `2.5e-3` (`1.` and `.5` are not literals; a
literal that overflows to infinity is a compile error).

Float arithmetic never raises a runtime error: overflow gives `inf`/`-inf`,
`x / 0.0` gives `inf`, `-inf` or `NaN`, and `%` is the C `fmod` (the result
takes the sign of the dividend). `NaN` is unequal to everything including
itself, and every ordering comparison involving `NaN` is false. `-0.0 == 0.0`
is true. Printing uses the shortest decimal text that reads back as the same
value, always with a `.0` or an exponent for whole numbers: `3.0`,
`0.30000000000000004`, `1e21`, `-0.0`, `inf`, `-inf`, `NaN`.

**There is no implicit conversion between `Int` and `Float`**: `1 + 2.5` and
`let x: Float = 1;` are compile errors. Use the built-in functions:

* `to_float(i)` — `Int` to `Float`; values above 2^53 in magnitude are rounded
  to the nearest representable float.
* `to_int(f)` — `Float` to `Int`, truncating toward zero (`to_int(-2.9)` is
  `-2`). `NaN`, infinities and values outside the `Int` range are a runtime
  error ("cannot convert ... to Int").

`to_float`, `to_int` and `print` are built in and cannot be redefined.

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

## Functions

```bq
fn add(a: Int, b: Int) -> Int {
    return a + b;
}

fn greet(name: String) {      // no `->`: returns Unit
    print("Hello, " + name);
}
```

* Functions are declared at the **top level** only (no nesting, no closures)
  and can be called before their declaration, so mutual recursion works.
* Parameters need a type, are immutable, and live in the same scope as the
  function body's top-level names. At most 255 parameters. A parameter cannot
  have type `Unit`.
* `-> Type` gives the return type; without it the function returns `Unit`.
  `return expr;` must have exactly that type. `return;` is allowed only in
  `Unit` functions, where reaching the closing `}` also returns.
* A function with a non-`Unit` result must `return` on **every path**; otherwise
  it is a compile error ("may finish without returning a value"). The analysis
  is conservative: `if`/`else` where both branches return and an endless `loop`
  (one with no `break`) count; a `while` loop never does, even `while true`.
* Function bodies cannot see top-level variables of the program, only their
  parameters, their own locals and other functions. Pass values as arguments.
* Arguments are evaluated left to right and passed by value. A call has the
  function's result type; calls returning `Unit` can only be used as
  statements. A non-`Unit` result may be discarded: `f(1);`.
* A function cannot be named `print`, and two functions cannot share a name.
  There is no overloading.
* Recursion is allowed. Nesting deeper than 10,000 active calls is a runtime
  error ("call stack too deep"), configurable with `brique run --max-depth N`.
* `return` at the top level is a compile error.

## Expressions

Operators and typing:

| Operators | Operands | Result |
|---|---|---|
| `+` | `Int`,`Int` | `Int` |
| `+` | `Float`,`Float` | `Float` |
| `+` | `String`,`String` | `String` (concatenation) |
| `- * / %` | `Int`,`Int` | `Int` |
| `- * / %` | `Float`,`Float` | `Float` |
| `< <= > >=` | `Int`,`Int` or `Float`,`Float` | `Bool` |
| `== !=` | two equal types (`Int`, `Float`, `Bool` or `String`) | `Bool` |
| `&& \|\|` | `Bool`,`Bool` | `Bool`, short-circuit |
| unary `-` | `Int` or `Float` | same type |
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
* `return;` / `return expr;` — see Functions.
* `print(expr);` — writes the value and a newline. Takes exactly one argument
  of type `Int`, `Float`, `Bool` or `String`. `print` is a statement, not a value.
* An expression followed by `;` is allowed; its value is discarded.

## Strings

Escapes: `\n \t \r \0 \\ \"`. A string literal cannot span lines. In 0.3.0 `{`
and `}` are ordinary characters (no interpolation).

## Limits

Nesting of blocks, loops, functions, parentheses and operator chains is limited
to 256 levels (a diagnostic is reported beyond that). At run time: 1,000,000,000
instructions (`--max-steps N`), 10,000 nested calls (`--max-depth N`) and 16 MiB per
string. Expressions that would need more than 1024 operand-stack slots and
functions with more than 65,536 locals are rejected at compile time. A non-terminating loop therefore ends with a runtime error rather than
hanging forever.

## Diagnostics and exit codes

Compile errors are reported with file, line, column and a source excerpt, and
the compiler reports as many independent errors as it can (parser recovery; the
checker suppresses follow-on errors from an already-failed expression).
See the README for process exit codes.
