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
# needs a C compiler, except on Windows, and nothing of Rust
brique build --release
expect ./build/app

# files, arguments, time and the network, in an executable
cat > src/main.bq <<'BQ'
let file = path_join("made", "{args()[0]}.txt");
unwrap(create_dir("made"));
unwrap(write_file(file, format_date(0)));
let listener = unwrap(tcp_listen("127.0.0.1", 0));
let client = unwrap(tcp_connect("127.0.0.1", local_port(listener)));
let server = unwrap(tcp_accept(listener));
unwrap(tcp_write(client, "GET /{unwrap(read_file(file))} HTTP/1.1\r\n\r\n"));
match unwrap(http_read(server)) {
    (method, path, query, headers, body) => { unwrap(http_reply(server, 200, {}, path)); }
}
print(unwrap(tcp_read_line(client)));
print(list_dir("made"));
BQ
brique build --release --allow-fs --allow-net
got=$(./build/app one | tr -d '\r')
if [ "$got" != 'HTTP/1.1 200 OK
Ok(["one.txt"])' ]; then
    echo "the executable printed: $got"
    exit 1
fi
echo "ok: files and network"

# the debugger answers
ask='{"seq":1,"type":"request","command":"disconnect"}'
printf 'Content-Length: %d\r\n\r\n%s' "${#ask}" "$ask" | brique debug | grep -q '"success":true'
echo "ok: debugger"

# JSON, run and in an executable
cat > src/main.bq <<'BQ'
let j = unwrap(json_parse("{{\"bricks\": [1, 2.5]}}"));
print("{json_float(j, "bricks.1")} {json_text(j)}");
BQ
brique build --release
for got in "$(brique run | tr -d '\r')" "$(./build/app | tr -d '\r')"; do
    if [ "$got" != 'Ok(2.5) {"bricks":[1,2.5]}' ]; then
        echo "JSON: $got"
        exit 1
    fi
done
echo "ok: JSON"

# a database, run and in an executable: each adds a line to the same file
cat > src/main.bq <<'BQ'
let db = unwrap(sqlite_open("bricks.db"));
unwrap(sqlite_run(db, "CREATE TABLE IF NOT EXISTS bricks (color TEXT)", []));
unwrap(sqlite_run(db, "INSERT INTO bricks VALUES (?)", [Json::Text("é'")]));
print(unwrap(sqlite_query(db, "SELECT count(*) AS n, upper(max(color)) AS c FROM bricks", []))[0]);
BQ
brique build --release --allow-fs
got=$( (brique run --allow-fs && ./build/app) | tr -d '\r')
if [ "$got" != '{"c": Json::Text("É'"'"'"), "n": Json::Int(1)}
{"c": Json::Text("É'"'"'"), "n": Json::Int(2)}' ]; then
    echo "SQLite: $got"
    exit 1
fi
echo "ok: SQLite"

# the application of the tutorial comes with the programs
if [ -n "${EXAMPLES:-}" ]; then
    brique check "$EXAMPLES/weather.bq"
    brique check "$EXAMPLES/contacts.bq"

    cp -r "$EXAMPLES/boutique" "$dir/boutique"
    cd "$dir/boutique"
    brique test
    brique run --allow-fs -- ajouter Savon 10 500
    brique run --allow-fs -- vendre Savon 3
    brique run --allow-fs -- liste | grep "Savon : 7"
    echo "ok: the shop"

    cp -r "$EXAMPLES/shop" "$dir/shop"
    cd "$dir/shop"
    brique test
    brique build --release --allow-fs --allow-net
    ./build/shop add Soap 10 500
    ./build/shop list | grep "Soap: 10"
    echo "ok: the English shop"
fi

# with the real Internet
if [ -n "${ONLINE:-}" ]; then
    cd "$dir"
    cat > online.bq <<'BQ'
match http_get("https://github.com/Mudiambat13/brique") {
    Ok((status, body)) => { print("{status} {contains(body, "brique")}"); }
    Err(why) => { print(why); }
}
match http_get("https://expired.badssl.com/") {
    Ok(_) => { print("an expired certificate was accepted"); }
    Err(why) => { print("refused"); }
}
BQ
    brique run --allow-net online.bq | tr -d '\r' | tee online.txt
    grep "^200 true" online.txt
    grep "^refused" online.txt
    echo "ok: https"

    stone search | grep "found"
    echo "ok: the index of packages"
fi
