# Benchmarks

Seven short programs, to see what costs time and to notice when something gets
slower.

```console
cargo build --release
python3 benchmarks/run.py
```

Measured on 2 January 2027 on Linux, x86-64, a virtual machine with two
processors (Intel Xeon, 2.10 GHz), best of five runs:

| Program | What it does | VM | Compiled |
|---|---|---|---|
| `calls` | 7 million function calls (Fibonacci of 32) | 0.82 s | 0.03 s |
| `loops` | 20 million turns of arithmetic | 1.44 s | 0.08 s |
| `structs` | 3 million method calls on a structure | 0.88 s | 0.25 s |
| `tasks` | 100,000 `async` tasks, 4 million turns | 0.61 s | 0.67 s |
| `maps` | 1 million lookups in a map | 0.54 s | 0.47 s |
| `texts` | 200,000 lines built, cut and upper-cased | 0.22 s | 0.19 s |
| `lists` | 20 lists of 20,000 numbers, filled and sorted | 0.13 s | 0.06 s |

Compiled code is much faster for calls and arithmetic. It gains little where the
time goes into maps and texts, which both backends leave to the same library,
and nothing for tasks, whose switches cost more than the work between them.

These numbers are only worth comparing with others taken on the same machine.
