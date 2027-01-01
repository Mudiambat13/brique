# Security

BRIQUE is pre-release software (0.15.x). Please report suspected vulnerabilities
privately to the maintainers rather than in a public issue.

## Running a program is running code you trust

`check` and `compile` do not execute the program. When a program runs, five
things are refused unless you ask for them:

* **Files and folders** (`read_file`, `list_dir`, `remove_file`...): allowed by
  `--allow-fs`. The permission is all or nothing: the program can then read,
  change and delete any file your user account can.
* **Environment variables** (`env_var`), which often hold passwords and keys:
  allowed by `--allow-env`.
* **Other programs** (`run_command`): allowed by `--allow-run`. They are not
  limited in any way, so this permission is worth all the others. No shell reads
  the arguments.
* **The network** (`tcp_connect`, `tcp_listen`, `udp_open`, `http_get`,
  `http_request`): allowed by `--allow-net`, for every address and port. Only
  `https` addresses are encrypted.
* **Foreign calls** (`extern fn`): allowed by `--allow-ffi`. With that flag
  the program can do anything, and loading a library runs its initializers.

`run`, `test` (except for C) and `build` take these flags; an executable keeps
those it was built with, and the REPL has none. They are not a sandbox: only
grant them to programs you trust.

`random` and `random_int` are
predictable: do not make passwords or keys with them.

## Malformed input

Source files and `.bbc` files are treated as untrusted data:

* Source: the lexer is total, nesting is limited to 256 levels and error output
  is capped.
* Bytecode: the decoder bounds every length by the remaining input, and the
  verifier checks structure and stack discipline before anything runs. It does
  not prove value types; the VM checks those at run time.

## Encrypted connections

`http_get` and `http_request` use [rustls](https://github.com/rustls/rustls) for
`https`: TLS 1.2 or 1.3, and a certificate that must be valid, for the right name and
signed by an authority of this computer or of Mozilla. Nothing turns this off. The
authorities of Mozilla are those known when BRIQUE was built, also in the executables
it makes: build them again from time to time. Withdrawn certificates are not looked
up, and the key exchange does not resist a future quantum computer. `http_get` also
follows a redirection from `https` to `http`, which is not encrypted.

## What arrives from the network

HTTP messages are treated as untrusted data too: headers are limited to 64 KiB and
bodies to the size of a string, malformed or ambiguous messages (two lengths, a
length and chunks) are refused, and a program cannot send a header that contains a
new line. All of this gives an `Err`, which does not stop a server. The server
functions are simple: no total time limit for a request, and no limit on the number
of visitors. Do not expose them to the Internet without a real web server in front.

## Resource limits

Instruction count (`--max-steps`), call depth (`--max-depth`), string size,
list length and task counts are limited, so runaway loops and recursion stop
with an error. **Total memory is not capped**: a program can still exhaust it.

## `unsafe` Rust

The workspace forbids `unsafe` code, with three exceptions: `brique-ffi`
(`call.rs`, calling C functions), `brique-native` (`ffi.rs`, calling the machine
code it made) and `brique-runtime` (the functions that machine code calls).

## Dependencies

* Installing a package runs none of its code; there are no build scripts.
* Packages from git are locked to a commit and a SHA-256 checksum, verified at
  every compilation. This detects a change, not a malicious author.
* `git` is run without hooks or prompts, for `https`, `ssh` and `file` addresses
  only. A downloaded package cannot refer to local directories, and links in it
  are refused.
* Once compiled in, a package has the rights of the program, with every
  `--allow-` flag you give it.
