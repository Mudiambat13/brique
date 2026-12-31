#!/usr/bin/env bash
# Do the `brique` and `stone` of a folder work? Used on what will be released.
set -euo pipefail
bin=$(cd "$1" && pwd)
export PATH="$bin:$PATH"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$dir"

brique --version
stone --version

stone new app
cd app
cat > src/main.bq <<'BQ'
async fn twice(n: Int) -> Int {
    yield_now();
    return n * 2;
}
let xs = map([1, 2, 3], |x| x + 1);
print("{xs} {await twice(21)}");
BQ
expect() {
    # Windows ends lines with \r\n in some shells
    local got
    got=$("$@" | tr -d '\r')
    if [ "$got" != "[2, 3, 4] 42" ]; then
        echo "\`$*\` printed: $got"
        exit 1
    fi
    echo "ok: $*"
}
expect brique run
expect brique run --native
brique fmt --check
if [ "${OS:-}" != Windows_NT ]; then
    # needs a C compiler, and nothing of Rust
    brique build --release
    expect ./build/app
fi
