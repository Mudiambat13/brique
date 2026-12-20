# Security

BRIQUE 0.1.0 is pre-release software. Please report suspected vulnerabilities
privately to the maintainers rather than in a public issue.

## Threat model (0.1.0)

Untrusted inputs are **source files** and **`.bbc` bytecode files**. The
implementation aims to guarantee that neither can crash the toolchain or
exhaust memory:

* Source: the lexer is total; parser nesting is limited to 256 levels; error
  output is capped.
* Bytecode: the decoder bounds every length by the remaining input; the
  verifier checks structure and stack discipline before execution; only
  verified modules can run.
* Execution: instruction-count and string-size limits stop runaway programs.
* The whole workspace forbids `unsafe` code.

Programs cannot yet access files, the network or the environment, so there is
no sandbox boundary to document yet. Out of scope today: FFI, package
fetching, build scripts (none exist).

The verifier does not prove value types; the VM checks them at run time and
fails with an error instead of misbehaving.
