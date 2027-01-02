# Native code

[Français](fr/natif.md)

`brique run --native file.bq` compiles a program to machine code with Cranelift
and runs it at once. `brique build` makes an executable.

## What is supported

The whole language, with one restriction: `async` tasks need an x86-64 or
AArch64 processor, or Windows.

Output and run-time errors (message, function, line) are those of the VM, which
stays the reference; the tests compare both. Differences:

* the step limit of `run --native` counts loop iterations and calls, not
  instructions, and an executable has no step limit;
* at most 10,000 calls can be nested;
* a task has a stack of 64 MB, and stops with `call stack too deep` when it is
  full. That takes thousands of nested calls of functions with hundreds of
  variables. A task that started and waits uses about 12 KB.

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

* On Linux and macOS, linking needs a C compiler: `cc`, or the one named by the
  variable `CC`.
* An executable has the exit codes of `brique run`.
* What it may do is decided when it is built: files with `--allow-fs`,
  environment variables with `--allow-env`, other programs with `--allow-run`,
  the network with `--allow-net`, C functions with `--allow-ffi`.
* One that uses `http_get` or `http_request` also carries what `https` needs, about
  1.5 MB more. The libraries in an executable ask for their licenses to be given along:
  they are in `THIRD-PARTY.txt`, in the archives of BRIQUE. Libraries are looked for when the first
  function of theirs is called.
* `--target` accepts the system `brique` itself was built for, and `windows`
  (see below). There is no debug information.
* On Windows nothing else is needed: `brique` carries a complete program and adds
  the machine code to a copy of it. The `.exe` depends only on Windows itself. As
  it is not signed, Windows may warn about one downloaded from the web.
* Tested on Linux, macOS and Windows.

## Windows programs from Linux or macOS

```text
brique target add windows                 # once for each version of brique
brique build hello.bq --target windows    # hello.exe
```

`target add` downloads, with `curl`, the part of Windows programs that only
Windows can compile, from the release of the same version, and checks its
SHA-256. It is kept in `~/.brique/targets`. Without Internet, copy the file
there, or name it in the variable `BRIQUE_WINDOWS_RUNTIME`.

* The programs are for 64-bit Intel and AMD processors (x86-64).
* No linker or Windows tool is needed.
* A C function (`extern fn`) is looked for when the program runs, on Windows.
* The other directions are not there yet: a Linux or macOS program is made on
  Linux or macOS.

## Building brique without it

The backend needs Rust 1.97 or later. On an older toolchain, build with
`--no-default-features` to leave it out.
