# Native code

`brique run --native file.bq` compiles a program to machine code with Cranelift
and runs it at once. `brique build` makes an executable.

## What is supported

The whole language **except `async` tasks and `extern fn`**. A program that uses
them is refused before anything runs, with exit code 6; the VM runs it.

Output and run-time errors (message, function, line) are those of the VM, which
stays the reference; the tests compare both. Differences:

* the step limit of `run --native` counts loop iterations and calls, not
  instructions, and an executable has no step limit;
* at most 10,000 calls can be nested.

Numbers are computed in registers, so code that works on them is tens of times
faster than on the VM. Lists, strings and structs are the same values as the
VM's, reached through function calls: the gain there is smaller. Calling a
closure is slower than calling a named function, as the closure is copied for
each call.

## Executables

```sh
brique build hello.bq            # ./hello, next to the source
brique build --release           # in a project: build/NAME, optimized
brique clean                     # deletes the executable of the project
```

Cranelift writes an object file, which is linked with a small runtime that
`brique` carries. The result needs neither BRIQUE nor the sources.

* Linking needs a C compiler: `cc`, or the one named by the variable `CC`.
* An executable has the exit codes of `brique run`.
* It cannot read or write files unless it was built with `--allow-fs`.
* `--target` accepts only the system `brique` itself was built for: there is no
  cross-compilation. There is no debug information either.
* Tested on Linux and macOS. Windows is refused.

## Building brique without it

The backend needs Rust 1.97 or later. On an older toolchain, build with
`--no-default-features` to leave it out.
