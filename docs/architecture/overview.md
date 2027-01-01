# Architecture

[Français](../fr/architecture.md)

```
source ─lex─▶ tokens ─parse─▶ AST ─check─▶ typed HIR ─emit─▶ Module
                                                              │
                                              encode ◀─┐      ▼
                                          .bbc bytes ──┴▶ decode ─▶ verify ─▶ VerifiedModule ─▶ VM
```

| Crate | Responsibility | Depends on |
|---|---|---|
| `brique-diagnostics` | `Span`, `Diagnostic`, `SourceFile`, rendering | — |
| `brique-ast` | syntax tree data types | diagnostics |
| `brique-lexer` | total tokenizer | diagnostics |
| `brique-parser` | Pratt parser, error recovery, nesting/error limits | ast, lexer |
| `brique-types` | the `Type` enum | — |
| `brique-semantics` | scopes, inference, type checking, typed HIR | ast, types |
| `brique-bytecode` | `Op`, `Module`, `.bbc` codec, verifier | — |
| `brique-vm` | reference interpreter, runtime limits | bytecode, values |
| `brique-stone` | manifest, version constraints, lockfile, package resolution and download | lexer |
| `brique-compiler` | HIR → bytecode emitter, phase orchestration | all of the above |
| `brique-ffi` | binds and calls scalar C functions (`libloading`); the other crate with `unsafe` (`call.rs`) | types |
| `brique-tls` | encrypted connections, with rustls | nothing |
| `brique-sqlite` | SQLite databases, with rusqlite | values |
| `brique-image` | smaller copies of images, with image | nothing |
| `brique-values` | run-time values, printing, comparison and the built-in functions, shared by the VM and compiled programs | types |
| `brique-runtime` | what compiled programs call; also built as a static library that executables are linked with; `unsafe` | types, values, tls |
| `brique-native` | HIR → machine code with Cranelift: JIT, and object files linked into executables; `unsafe` confined to `ffi.rs` | semantics, runtime, vm (limits) |
| `brique-cli` | `brique` executable | compiler, vm, bytecode, native (optional feature) |

Rules enforced by the graph: the AST and bytecode crates know nothing about the
VM; the lexer knows nothing about the driver; backends consume typed HIR and
make no typing decisions of their own (e.g. the emitter picks `CONCAT` vs `ADD`
from the type the checker recorded). `VerifiedModule` can only be built by
`verify`, and `vm::run` accepts nothing else, so unverified bytecode cannot be
executed by construction.

The native backend (`brique-native`) compiles the typed HIR directly, not
bytecode. It must
produce the same observable behavior as the VM, which stays the reference for conformance (the end-to-end fixtures under
`tests/` are the seed of that suite).

In compiled code a number is held in a register and any other value in a box
with exactly one owner: a variable, or a temporary of the expression being
evaluated. Passing a value on gives the box away or makes another one, which only
copies a reference count; changing a value first copies it if it is shared, as
in the VM. Boxes are freed when their variable is replaced and when the function
returns. After a run-time error nothing is freed, since the program ends.
