# Architecture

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
| `brique-vm` | reference interpreter, runtime limits | bytecode |
| `brique-stone` | manifest, version constraints, lockfile, package resolution and download | lexer |
| `brique-compiler` | HIR → bytecode emitter, phase orchestration | all of the above |
| `brique-ffi` | binds and calls scalar C functions (`libloading`); the other crate with `unsafe` (`call.rs`) | types |
| `brique-runtime` | what compiled programs call (printing, strings, errors); also built as a static library that executables are linked with; `unsafe` | — |
| `brique-native` | HIR → machine code with Cranelift, scalar subset: JIT, and object files linked into executables; `unsafe` confined to `ffi.rs` | semantics, runtime, vm (error type, limits) |
| `brique-cli` | `brique` executable | compiler, vm, bytecode, native (optional feature) |

Rules enforced by the graph: the AST and bytecode crates know nothing about the
VM; the lexer knows nothing about the driver; backends consume typed HIR and
make no typing decisions of their own (e.g. the emitter picks `CONCAT` vs `ADD`
from the type the checker recorded). `VerifiedModule` can only be built by
`verify`, and `vm::run` accepts nothing else, so unverified bytecode cannot be
executed by construction.

The native backend (`brique-native`) compiles the typed HIR directly, not
bytecode, and refuses what it does not support before running anything. It must
produce the same observable behavior as the VM, which stays the reference for conformance (the end-to-end fixtures under
`tests/` are the seed of that suite).
