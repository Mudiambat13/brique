# Security

BRIQUE is pre-release software (0.9.x). Please report suspected vulnerabilities
privately to the maintainers rather than in a public issue.

## Running a program is running code you trust

**A BRIQUE program is not sandboxed.** `run`, `test`, the REPL and a compiled
`.bbc` file can read, create and overwrite any file your user account can
(`read_file`, `write_file`, `append_file`, `file_exists`). There is no
permission flag for this yet. Only run programs you trust. `check` and
`compile` do not execute the program.

Foreign calls (`extern fn`) are refused unless `run --allow-ffi` is given. With
that flag the program can do anything, and loading a library runs its
initializers.

There is no built-in access to the network, the environment or other processes.

## Malformed input

Source files and `.bbc` files are treated as untrusted data:

* Source: the lexer is total, nesting is limited to 256 levels and error output
  is capped.
* Bytecode: the decoder bounds every length by the remaining input, and the
  verifier checks structure and stack discipline before anything runs. It does
  not prove value types; the VM checks those at run time.

## Resource limits

Instruction count (`--max-steps`), call depth (`--max-depth`), string size,
list length and task counts are limited, so runaway loops and recursion stop
with an error. **Total memory is not capped**: a program can still exhaust it.

## `unsafe` Rust

The workspace forbids `unsafe` code, with two exceptions: `brique-ffi`
(`call.rs`, calling C functions) and `brique-native` (`ffi.rs`, the interface
between JIT-compiled code and the runtime).

## Not covered yet

Dependencies, package integrity and build scripts: there is no package manager.
