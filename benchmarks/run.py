#!/usr/bin/env python3
"""Times the programs of this folder, on the VM and compiled.

    cargo build --release
    python3 benchmarks/run.py

Each one must print what its `.expected` file says. The time shown is the best
of five runs, which is the one the rest of the machine disturbed least."""

import pathlib
import platform
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
EXE = ".exe" if platform.system() == "Windows" else ""
BRIQUE = HERE.parent / "target" / "release" / f"brique{EXE}"


def best(command, expected):
    times = []
    for _ in range(5):
        start = time.perf_counter()
        done = subprocess.run(command, capture_output=True, text=True)
        times.append(time.perf_counter() - start)
        if done.returncode != 0 or done.stdout != expected:
            sys.exit(f"wrong result from {command}:\n{done.stdout}{done.stderr}")
    return min(times)


def main():
    if not BRIQUE.exists():
        sys.exit("build first: cargo build --release")
    print(f"{'program':<10}{'VM':>10}{'compiled':>10}")
    with tempfile.TemporaryDirectory() as work:
        for source in sorted(HERE.glob("*.bq")):
            expected = source.with_suffix(".expected").read_text()
            # `build` writes next to the source
            copy = pathlib.Path(work) / source.name
            copy.write_bytes(source.read_bytes())
            subprocess.run(
                [BRIQUE, "build", "--release", copy], check=True, capture_output=True
            )
            vm = best([BRIQUE, "run", source], expected)
            compiled = best([copy.with_suffix(EXE)], expected)
            print(f"{source.stem:<10}{vm:>8.2f} s{compiled:>8.2f} s")


if __name__ == "__main__":
    main()
