# The philosophy of BRIQUE

[Français](fr/philosophie.md)

BRIQUE wants to read as easily as a script and to catch mistakes before the
program runs. When the two pull apart, these choices decide.

## Mistakes should be found early

Every value has a type, known before execution. You rarely write it inside a
function, and you always write it in the signature of a function, where a reader
needs it. There is no null: a value that may be missing is an `Option`, and an
operation that may fail returns a `Result`. `match` must cover every case.

## Nothing happens behind your back

A number never becomes a text, and an `Int` never becomes a `Float`, unless you
ask. An integer overflow or a wrong index stops the program with a message
instead of giving a wrong answer. `let` does not change; you write `var` for
what does. Lists, maps and structs are values: a function that receives one
cannot change yours.

## A program only does what you allow

Reading a file, opening a connection, reading the environment or starting
another program or calling C code each need a permission, given by the person who runs the
program, not by the person who wrote it. Bytecode is checked before it runs.

## Waiting and working are different things

`async` tasks share one thread: they wait together, in an order that is always
the same. Computing on several cores is the work of workers, which share no
memory and send each other texts. So there are no locks to forget.

## One way in, from the first day

The formatter, the tests, the language server and the package manager, Stone,
come with the language. There is one style, and nothing to assemble before
writing the first program.

## What we say is what exists

A feature is documented once it is written and tested. What is missing is listed
as missing, in the [compliance report](conformite.md).

## What BRIQUE does not try to be

It is young: the language can still change before 1.0. It does not manage memory
by hand, and it does not offer Rust's guarantees about borrowing. For the
innermost loop of a heavy computation, a systems language remains faster; see
the [measured times](../benchmarks/README.md).
