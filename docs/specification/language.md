# BRIQUE language reference

[Français](../fr/langage.md)

This document specifies exactly what the current development version accepts. Anything from the
design that is absent here is not implemented.

## Source text

UTF-8. A leading byte-order mark is ignored. Line endings may be `\n` or
`\r\n`. Comments: `// ...` to end of line, `/* ... */` (not nested).

## Types

| Type | Values |
|---|---|
| `Int` | 64-bit signed integers |
| `Float` (alias `Float64`) | IEEE 754 binary64 numbers |
| `Bool` | `true`, `false` |
| `String` | immutable UTF-8 text |
| `Unit` | no value (the type of statements; cannot be bound or printed) |
| `UInt`, `Int8` to `Int32`, `UInt8` to `UInt32`, `Float32` | see [Other numeric types](#other-numeric-types) |
| `Char` | one character; see [Characters](#characters) |
| `List<T>` | growable sequence of `T` (`T` is any type except `Unit`) |
| `(T1, T2, ...)` | tuple of 2 to 255 members of any types except `Unit` |
| `Map<K, V>` | ordered map from keys `K` to values `V` (`V` is any type except `Unit`) |
| `Set<T>` | ordered set of elements `T` |
| `Result<T, E>` | `Ok(T)` or `Err(E)`; see [Results](#results) |
| `Option<T>` | `Some(T)` or `None`; see [Options](#options) |
| `Name` | a struct declared with `struct Name { ... }` or an enum declared with `enum Name { ... }` |
| `fn(A, B) -> R` | a function that can be stored and passed; see [Closures](#closures) |
| trait name | a value of any type that implements the trait; see [Traits](#traits) |

There are **no implicit conversions**, with one exception stated under
[Traits](#traits): a value can be used where a trait it implements is expected.
`Int` and `String` never mix; `1 + "a"` is a compile error.

### Lists and tuples

```
let xs = [1, 2, 3];              // List<Int>
let empty: List<String> = [];    // an empty list needs a type annotation
let t = (1, "one", 2.5);         // (Int, String, Float)
print(xs[0]);                    // indexing: Int index, bounds-checked
print(t.1);                      // tuple fields are numbered from 0: t.0, t.1, ...
var ys = xs;                     // lists are values: ys is an independent copy
push(ys, 4);                     // appends in place; xs is unchanged
ys[0] = 10;                      // replaces an element in place
print(len(ys));                  // number of elements
```

* All elements of a list have the same type. `[1, "a"]` is a compile error.
* Lists have **value semantics**: assigning, passing or returning a list never
  aliases it (the VM shares storage until the first write, then copies).
* `[]` takes its element type from the context: a `let` annotation, a
  parameter, a return type, an assignment target, or the other side of `==`.
  Without one it is an error.
* `push(xs, v);` and `xs[i] = v;` require `xs` to be a plain `var` variable
  holding a list. They cannot target a `let` or a parameter. Element
  assignment also works through nesting and fields (`g[0][1] = v`,
  `p.items[0] = v`), but `push` takes a list variable only. `xs[i] += 1` also works, on lists and
  maps: the index is computed once, then the value, then the element is read.
* Indexing outside `0..len` (including negative indexes) is a runtime error.
  A list may hold at most 10,000,000 elements. Tuple field numbers are checked
  at compile time.
* `==` / `!=` compare lists and tuples structurally (floats per IEEE 754, so
  a list containing `NaN` is never equal to itself). Ordering comparisons do
  not apply to lists or tuples.
* `print` shows lists as `[1, 2]` and tuples as `(1, "a")`; strings nested in
  a collection are quoted and escaped, a top-level string is printed raw.
* `len` accepts lists only in this version (not strings).

### Results

`Result<T, E>` is a built-in type for operations that can fail: it holds either
`Ok(value)` with a `T`, or `Err(error)` with an `E`. `T` and `E` are any types,
including `Unit`.

```
fn half(n: Int) -> Result<Int, String> {
    if n % 2 != 0 {
        return Err("odd: " + to_string(n));
    }
    return Ok(n / 2);
}

fn quarter(n: Int) -> Result<Int, String> {
    return Ok(half(half(n)?)?);       // the first `Err` is returned at once
}

match quarter(6) {
    Ok(v) => { print(v); }
    Err(why) => { print(why); }       // odd: 3
}
```

* **Constructing.** `Ok(x)` and `Err(e)` (also written `Result::Ok(x)`). One
  argument gives only one of the two types, so the whole type must be known
  from the context: a `let` annotation, a parameter, a return type, a field, an
  element of an annotated list. `let r = Ok(1);` and `print(Ok(1));` are
  errors. Write `Ok()` / `Err()` when that side is `Unit`.
* **Matching.** `Ok(p)` and `Err(p)` take any pattern, and `match` must cover
  both. A `Unit` side is matched by `Ok()` or `Ok(_)`.
* **`?`.** `r?` is the value inside `Ok`; on `Err` the enclosing function
  returns that error immediately. The function must return a `Result` with the
  *same* error type (there is no automatic conversion), so `?` cannot be used in
  top-level code. It binds tighter than any operator: `-x?` is `-(x?)`.
  `await t?` means `(await t)?`.
* `==` / `!=` compare results structurally; `print` shows `Ok(3)`,
  `Err("why")`, `Ok()`.
* **Tests.** `brique test` also runs `test_*` functions that return a `Result`;
  an `Err` fails the test.
* **Unused results.** A statement whose value is a `Result` gets a warning,
  because an error in it would go unnoticed.

| Function | Type | Notes |
|---|---|---|
| `is_ok(r)`, `is_err(r)` | Result<T, E> → Bool | |
| `unwrap(r)` | Result<T, E> → T | on `Err`, stops the program with a run-time error that shows the error value |
| `unwrap_or(r, other)` | Result<T, E>, T → T | `other` is evaluated in both cases, like any argument |

A user function with one of these names (or `Ok`, `Err`) takes precedence;
`Result::Ok` always constructs. `Result` cannot be used as the name of a struct
or enum.

#### `attempt`: going on after a run-time error

A run-time error, such as an index out of range, stops the program. `attempt(f)` calls `f`,
which takes nothing, and gives `Ok` of its value, or an `Err` that says what would have
stopped the program, and where:

```
match attempt(|| prices[place]) {
    Ok(price) => { print(price); }
    Err(why) => { print("no price: {why}"); }
}
```

* Its type is `Result<T, String>` for a function that gives a `T`. What `f` already did
  stays done.
* It suits a program that must go on whatever happens, such as a server that answers other
  visitors. For a failure that is expected, prefer functions that give a `Result`.
* `exit` still ends the program, and so does the instruction limit. An error in another
  task stops the program as before: write `attempt` inside the task.
* In an executable and with `--native`, the memory that `f` used when it failed is only
  freed at the end of the program.

### Options

`Option<T>` is a built-in type for a value that may be missing: it holds either
`Some(value)` with a `T`, or `None`. `T` is any type except `Unit`.

```bq
fn first_even(xs: List<Int>) -> Option<Int> {
    for x in xs {
        if x % 2 == 0 {
            return Some(x);
        }
    }
    return None;
}

match first_even([1, 3, 4]) {
    Some(n) => print(n),        // 4
    None => print("none"),
}
```

* **Constructing.** `Some(x)` takes its type from `x`. `None` needs the context
  to give the type, like `[]`: a `let` annotation, a parameter, a return type, a
  field, the other side of `==`. `let x = None;` is an error. `Option::Some(x)`
  and `Option::None` also work.
* **Matching.** `Some(p)` and `None`; `match` must cover both. In a pattern,
  `None` is always the variant, never a new name.
* **`?`.** `o?` is the value inside `Some`; on `None` the enclosing function
  returns `None`. The function must return an `Option` (of any type). `?` does
  not convert between `Option` and `Result`.
* `==` / `!=` compare structurally; `print` shows `Some(3)` and `None`.
* There is no null: a `T` always holds a value, and only an `Option<T>` can be
  empty. A struct may refer to itself through `Option`, as in
  `struct Node { value: Int, next: Option<Node> }`.

| Function | Type | Notes |
|---|---|---|
| `is_some(o)`, `is_none(o)` | Option<T> → Bool | |
| `unwrap(o)` | Option<T> → T | on `None`, stops the program with a run-time error |
| `unwrap_or(o, other)` | Option<T>, T → T | `other` is evaluated in both cases, like any argument |

A user function with one of these names (or `Some`) takes precedence;
`Option::Some` always constructs. `Option` cannot be used as the name of a
struct or enum.

### List library

| Call | Result |
|---|---|
| `sort(xs)` | a new sorted list; elements must be `Int`, `Float`, `String` or `Bool` (strings by code point; floats by the IEEE total order, so NaN sorts last) |
| `reverse(xs)` | a new list in reverse order (any element type) |
| `sum(xs)` | total of a `List<Int>` (overflow is the run-time error `integer overflow in addition`) or of a `List<Float>`; `0` / `0.0` when empty |
| `min(xs)`, `max(xs)` | smallest / largest of a `List<Int>` or `List<Float>`; an empty list is the run-time error `` `min` of an empty list `` |
| `range(a, b)` | `[a, a+1, .., b-1]`, empty when `b <= a`; longer than the collection limit is the usual `list exceeds the limit` error |
| `slice(xs, start, count)` | `count` elements from `start`; a range outside the list is a run-time error |

Lists are values, so `sort`, `reverse` and `slice` return new lists and leave
their argument unchanged. As with the string library, a function you define
with one of these names takes precedence.

### Math library

| Function | Types | Notes |
|---|---|---|
| `abs(x)` | Int → Int, Float → Float | `abs` of the smallest Int is a runtime error |
| `min(a, b)`, `max(a, b)` | both Int or both Float | with one list argument they are the list functions |
| `sqrt`, `floor`, `ceil`, `round`, `sin`, `cos`, `tan`, `ln`, `exp` | Float → Float | `round` rounds halves away from zero; `sqrt` of a negative is NaN |
| `pow(x, y)` | Float, Float → Float | |

There is no implicit Int/Float conversion: `sqrt(4)` is a type error. A user
function with one of these names takes precedence.

### Input/output library

| Function | Type | Notes |
|---|---|---|
| `read_line()` | → Result<String, String> | a line of standard input without `\n`/`\r\n`; `Err("end of input")` when there is none |
| `read_file(path)` | String → Result<String, String> | UTF-8 text |
| `write_file(path, text)` | String, String → Result<Unit, String> | creates or truncates |
| `append_file(path, text)` | String, String → Result<Unit, String> | creates if missing |
| `file_exists(path)` | String → Bool | |

The four file functions are refused (a run-time error) unless the program is
run with `--allow-fs`; see [Permissions](#permissions).

Standard output is flushed before `read_line` waits, so prompts appear first.
A failure (missing file, no permission, text that is not UTF-8, ...) is an `Err`
holding a message; the message comes partly from the operating system, so do not
depend on its exact text. Exceeding the string size limit is still a run-time
error, except for `read_line`. A user function with one of these names takes precedence.

```
match read_file("notes.txt") {
    Ok(text) => { print(text); }
    Err(why) => { print("no notes: " + why); }
}
```

### Folders and paths

| Function | Type | Notes |
|---|---|---|
| `list_dir(path)` | String → Result<List<String>, String> | the names in a folder, sorted |
| `create_dir(path)` | String → Result<Unit, String> | also makes the folders above it; one that exists is not an error |
| `remove_file(path)` | String → Result<Unit, String> | |
| `remove_dir(path)` | String → Result<Unit, String> | only an empty folder |
| `rename(from, to)` | String, String → Result<Unit, String> | replaces a file already there |
| `copy_file(from, to)` | String, String → Result<Unit, String> | replaces a file already there |
| `is_dir(path)` | String → Bool | |
| `file_size(path)` | String → Result<Int, String> | in bytes |
| `path_join(folder, name)` | String, String → String | with the separator of the system |
| `path_name(path)` | String → String | the last part: `"a.txt"` for `"docs/a.txt"` |
| `path_parent(path)` | String → String | the rest: `"docs"` |
| `path_extension(path)` | String → String | `"txt"`; `""` if there is none |

The first eight need `--allow-fs`. The `path_` functions only work on text and
need no permission. On Windows, both `/` and `\` separate the parts of a path.

### System

| Function | Type | Notes |
|---|---|---|
| `args()` | → List<String> | the arguments of the program, without its name |
| `env_var(name)` | String → Option<String> | needs `--allow-env` |
| `run_command(program, arguments)` | String, List<String> → Result<(Int, String, String), String> | needs `--allow-run` |
| `exit(code)` | Int → Unit | ends the program; `code` is between 0 and 255 |
| `os_name()` | → String | `"linux"`, `"macos"`, `"windows"` |

`brique run tool.bq one two` gives the program `["one", "two"]`. Write `--`
before the arguments if one starts with `-`, or if there is no file name:
`brique run -- --fast`.

`run_command` waits for the program to end, and gives its exit code (-1 if a
signal ended it), what it wrote and its errors. There is no shell: the arguments
arrive as they are, so `*` or `|` mean nothing special. `Err` means that it could
not be started; a program that fails is an `Ok` with a code other than 0.

```
match run_command("git", ["status", "--short"]) {
    Ok((code, text, errors)) => { if code == 0 { print(text); } else { print(errors); } }
    Err(why) => { print(why); }
}
```

What was printed is shown before `exit`, `run_command` and `sleep`. The checker
does not know that `exit` never returns: a function that must return a value
still needs a `return` after it.

### Date, time and chance

| Function | Type | Notes |
|---|---|---|
| `now()` | → Int | milliseconds since 1970-01-01, universal time |
| `clock()` | → Int | milliseconds from an unspecified start; never goes back |
| `sleep(milliseconds)` | Int → Unit | `await sleep(..)` lets the other tasks run |
| `format_date(time)` | Int → String | `"2026-12-31T21:22:00Z"` |
| `parse_date(text)` | String → Result<Int, String> | `"2026-12-31"`, alone or with `T` or a space and `21:22` or `21:22:00` |
| `date_parts(time)` | Int → (Int, Int, Int, Int, Int, Int) | year, month, day, hour, minute, second |
| `random()` | → Float | from 0 up to 1, 1 excluded |
| `random_int(start, end)` | Int, Int → Int | from `start` up to `end`, `end` excluded; an error if there is none |

Dates are in universal time; there are no time zones yet. For another time, add
its offset: `now() + 2 * 3600000`. The random numbers suit games and samples,
**not** passwords or keys.

### Network

Three types stand for what is open: `Connection` (TCP), `Listener` (waits for
TCP connections) and `UdpSocket`.

| Function | Type | Notes |
|---|---|---|
| `tcp_connect(host, port)` | String, Int → Result<Connection, String> | |
| `tcp_listen(host, port)` | String, Int → Result<Listener, String> | port 0 takes a free one |
| `tcp_accept(listener)` | Listener → Result<Connection, String> | waits for the next connection, without limit |
| `tcp_read(c)` | Connection → Result<String, String> | the text that arrived, as soon as there is some |
| `tcp_read_line(c)` | Connection → Result<String, String> | the next line, without `\n`/`\r\n` |
| `tcp_write(c, text)` | Connection, String → Result<Unit, String> | |
| `udp_open(host, port)` | String, Int → Result<UdpSocket, String> | port 0 takes a free one |
| `udp_send(u, host, port, text)` | UdpSocket, String, Int, String → Result<Unit, String> | one message |
| `udp_receive(u)` | UdpSocket → Result<(String, String, Int), String> | one message: text, host and port of the sender |
| `close(x)` | any of the three → Unit | closing twice does nothing |
| `local_port(x)` | any of the three → Int | 0 once closed |
| `remote_address(c)` | Connection → String | who is at the other end, as `"203.0.113.7"`; `""` once closed |
| `set_timeout(x, milliseconds)` | Connection or UdpSocket → Unit | 30 seconds at first; 0 waits without end |

The functions that open something need `--allow-net`. Both reading functions give
`Err("end of connection")` when the other side has finished. What is exchanged is
UTF-8 text; anything else is an `Err`.

Call `close` when you have finished. What you forget is closed once no variable
holds it, at the latest when the function that holds it returns.

Listening on `"127.0.0.1"` accepts only this computer; `"0.0.0.0"` accepts the
whole network.

With `await` before them, the functions that wait let the other tasks run, so a
server can answer several clients at once: see [Waiting](#waiting-without-stopping-the-others).

#### HTTP

| Function | Type |
|---|---|
| `http_get(url)` | String → Result<(Int, String), String> |
| `http_request(method, url, headers, body)` | String, String, Map<String, String>, String → Result<(Int, Map<String, String>, String), String> |
| `http_read(c)` | Connection → Result<(String, String, String, Map<String, String>, String), String> |
| `http_reply(c, status, headers, body)` | Connection, Int, Map<String, String>, String → Result<Unit, String> |
| `http_receive(c, folder, largest)` | Connection, String, Int → Result<(String, String, String, Map<String, String>, String, List<(String, String, String, Int)>), String> |
| `http_send_file(c, status, headers, path)` | Connection, Int, Map<String, String>, String → Result<Unit, String> |

`http_get` gives the status and the body, and follows up to 10 redirections.
`http_request` gives the status, headers and body, and follows none. A status such
as 404 is an `Ok`: `Err` means that there was no correct answer.

For a server, `http_read` reads a request from an accepted connection: method,
path, query, headers and body. `http_reply` answers it and closes the connection.
The path and the query are as they were sent: see `url_decode` and `url_query`.

Names of received headers are in lower case; a repeated one has its values joined
by `, `. BRIQUE writes `Content-Length` and `Connection` itself, and refuses a
header that contains a new line. A body is at most as large as a string.

**`https`** works with `http_get` and `http_request`, with TLS 1.2 and 1.3. The
certificate of the server is always checked, against the authorities this computer
trusts and those of Mozilla; an `Err` says what is wrong with it. The variable
`SSL_CERT_FILE` can name a file with other authorities. What you write with
`tcp_write` or `http_reply` is not encrypted: **a BRIQUE server cannot speak `https`**,
and needs another server in front of it on the Internet.

```
let listener = unwrap(tcp_listen("127.0.0.1", 8080));
loop {
    let visitor = unwrap(tcp_accept(listener));
    match http_read(visitor) {
        Ok((method, path, query, headers, body)) => {
            print(http_reply(visitor, 200, {}, "You asked for {path}"));
        }
        Err(why) => { print(why); close(visitor); }
    }
}
```

`http_send_file` answers with a file as it is, such as an image, and needs `--allow-fs`
too. Give its `Content-Type`. An `Err` because of the file leaves the connection open, to
answer something else.

`http_receive` is `http_read` for a form with files (`enctype="multipart/form-data"`), and
needs `--allow-fs` too. The files go in `folder` under names that nobody can guess. The
last value lists them: the field, the name the visitor gives to the file, its path and its
size. The other fields are in the body, for `url_query`. Such a request has at most
`largest` bytes, all in memory for a moment; the files of a larger one are not kept. Never
use the name given by the visitor as a path. Removing the files is the work of the program.

`image_clean(from, to)`, String, String → Result<(String, Int, Int), String>, copies an
image and gives its kind (`"jpeg"`, `"png"`, `"gif"` or `"webp"`), its width and its height.
Anything else is an `Err`, whatever its name. The copy looks the same, but does not have
what phones and applications hide in a JPEG, PNG or WebP file, such as the place where a
photo was taken. It checks how the file is built, not its colors. It needs `--allow-fs`.

`image_resize(from, to, largest)`, String, String, Int → Result<(String, Int, Int),
String>, does the same, and the copy has at most `largest` points on each side (1 to
20000). It never makes an image larger. A photo becomes a JPEG, turned the right way up; one
that can be seen through, or a drawing, a PNG: the kind it gives is that of the copy. An
image that moves keeps its size. An image has at most 64 million points; such a one takes
400 MB of memory for a moment, and only one is resized at a time. With `await`, the other
tasks run meanwhile.

`examples/server.bq` is a complete site.

#### URLs

These need no permission.

| Function | Type | Notes |
|---|---|---|
| `url_parse(text)` | String → Result<(String, String, Int, String, String), String> | scheme, host, port, path, query; port 0 if it is not given and the scheme has no usual one |
| `url_encode(text)` | String → String | `"a b"` gives `"a%20b"` |
| `url_decode(text)` | String → Result<String, String> | |
| `url_query(query)` | String → Map<String, String> | `"a=1&b=x+y"`, as in an address or a form; the first value of a repeated name |

### JSON

JSON is the format in which most online services answer. A JSON value is a `Json`, a
built-in `enum`:

| Variant | In JSON |
|---|---|
| `Json::Null` | `null` |
| `Json::Bool(Bool)` | `true`, `false` |
| `Json::Int(Int)` | a whole number that fits in an `Int` |
| `Json::Float(Float)` | any other number |
| `Json::Text(String)` | `"text"` |
| `Json::List(List<Json>)` | `[1, 2]` |
| `Json::Object(Map<String, Json>)` | `{"name": 1}` |

`match` works on it as on any `enum`. These functions need no permission:

| Function | Type | Notes |
|---|---|---|
| `json_parse(text)` | String → Result<Json, String> | the `Err` says where the text is wrong |
| `json_text(j)` | Json → String | on one line, names in alphabetical order |
| `json_pretty(j)` | Json → String | on several lines |
| `json_get(j, path)` | Json, String → Result<Json, String> | |
| `json_bool`, `json_int`, `json_string` | Json, String → Result<Bool, String>, … | an `Err` if it is something else |
| `json_float(j, path)` | Json, String → Result<Float, String> | also accepts an `Int` |
| `json_list(j, path)` | Json, String → Result<List<Json>, String> | |

A path is made of names and positions separated by dots: `"results.0.name"`. An empty
path is the value itself. A name that contains a dot is reached with `match`.

In a string of BRIQUE, a brace is written twice: `"{{\"a\": 1}}"`. A name given twice
keeps its last value. Lists and objects can be 200 deep: beyond, `json_parse` gives an
`Err` and `json_text` stops the program. JSON has no infinity: `json_text` writes `null`.

A program that declares its own type `Json` keeps it, and cannot use these functions.

`examples/weather.bq` asks an online service for the weather.

### Databases

SQLite is inside `brique` and inside the programs that use it: there is nothing to
install. A database is one file.

| Function | Type | Notes |
|---|---|---|
| `sqlite_open(path)` | String → Result<Sqlite, String> | makes the file if needed; `":memory:"` keeps nothing; needs `--allow-fs` |
| `sqlite_run(db, sql, values)` | Sqlite, String, List<Json> → Result<Int, String> | how many rows changed |
| `sqlite_query(db, sql, values)` | Sqlite, String, List<Json> → Result<List<Map<String, Json>>, String> | the rows; each gives its columns by name |
| `close(db)` | Sqlite → Unit | also done when nothing uses it any more |

```brique
let db = sqlite_open("shop.db")?;
sqlite_run(db, "INSERT INTO fruits (name, price) VALUES (?, ?)", [Json::Text(name), Json::Int(500)])?;
for row in sqlite_query(db, "SELECT name FROM fruits WHERE price < ?", [Json::Int(1000)])? {
    print(json_string(row["name"], "")?);
}
```

Each `?` in the SQL text takes the next value of the list. Never put a value in the text
with `{..}`: whoever chose it could write SQL of their own. SQLite has no Bool: `true` is
kept as 1. A list or an object is refused: `json_text` makes a text of it. Bytes that are
not text cannot be read.

One call runs one statement. `REFERENCES` is checked, and `lower` and
`upper` know all the letters, as `to_lower` does. For changes that belong together,
run `BEGIN`, then `COMMIT`, or `ROLLBACK` to cancel them. If another program is writing
in the file, a call waits up to 5 seconds. The other tasks do not run during a call.

`examples/contacts.bq` keeps a list of people.

### Passwords and secrets

| Function | Type | Notes |
|---|---|---|
| `password_hash(password)` | String → Result<String, String> | the text to keep instead of the password |
| `password_check(password, kept)` | String, String → Result<Bool, String> | `Err` if `kept` does not come from `password_hash` |
| `secret_token()` | → Result<String, String> | 64 letters and digits that nobody can guess, from the system |
| `sha256(text)` | String → String | the SHA-256 of a text, in hexadecimal; fast, so not for passwords |
| `totp_code(key, time)` | String, Int → Result | the six digits of an authentication application |

Never keep a password itself. `password_hash` uses PBKDF2-HMAC-SHA256 with 600,000 rounds
and a random salt: two hashes of one password are different, and finding it again takes
years. Both functions are slow on purpose, a fraction of a second: with `await`, the other
tasks run meanwhile.

### Permissions

| Option | Allows |
|---|---|
| `--allow-fs` | reading and changing files and folders |
| `--allow-env` | `env_var` |
| `--allow-run` | `run_command`: the programs it runs can do anything |
| `--allow-net` | using the network, in both directions |
| `--allow-ffi` | calling C |

`brique run`, `test` (except `--allow-ffi`) and `build` accept them. Without the
option, the call is a run-time error. An executable keeps those it was built
with. The REPL allows none.

### Foreign functions (`extern`)

```
extern fn labs(x: Int) -> Int;                       // symbol from the C library
extern "libm.so.6" fn hypot(a: Float, b: Float) -> Float;
```

An `extern fn` declares a function implemented in C. It is called like any
other function (and can be `pub`, and imported from a module). The optional
string names the library to load (anything `dlopen` accepts); without it the
symbol is looked up in the running process, which includes the C library but
not necessarily libm (name it explicitly).

Only scalars cross the boundary:

| Declared | C type | Seen from Brique as |
|---|---|---|
| `Int` | `int64_t`; `long` on Linux and macOS, `long long` on Windows | `Int` |
| `Int32` | `int` | `Int32` |
| `Float` | `double` | `Float` |
| `Unit` (return only) | `void` | `Unit` |

At most 4 parameters; no strings, pointers, `Bool`, structs or variadic
functions (`printf`).

**Safety.** Brique cannot check that a C function really has the declared
signature, and foreign code can do anything. `extern` is therefore your
promise, and calls are refused at run time (error kind `Ffi`) unless the
program runs with `brique run --allow-ffi`. A call with a wrong declaration is
undefined behaviour. An executable needs `brique build --allow-ffi`.
`extern` is not a keyword: it starts a declaration only before `fn` or a
string.

### Tasks (`async`, `await`)

```
async fn worker(name: String, n: Int) -> Int { ... yield_now(); ... }

let a = worker("a", 3);        // creates a task, returns a `Task<Int>`
print(await a);                // waits for it, produces the `Int`
```

Tasks are cooperative and run on one thread: there is no parallelism and no
preemption. Calling an `async fn` creates a task but does not run it. A task
runs only while the running task is blocked in `await` or calls `yield_now()`.
Runnable tasks then run in the order they became runnable (first in, first
out), so the output order is deterministic. The main program is itself a task,
so `await` is allowed anywhere, not only in `async fn`. `await` on a finished
task returns its (copied) result, so a task can be awaited more than once.

- `Task<T>` is a type like any other (`List<Task<Int>>`, parameters, ...). It
  prints as `<task>`. `==` and `!=` are rejected on a task and on any value
  that holds one.
- A task that is never awaited may never finish: when the main program ends,
  unfinished tasks are dropped.
- A run-time error in any task stops the whole program.
- Limits: 100,000 unfinished tasks, 10,000,000 tasks in total (results are kept
  until the program ends) and 1,000,000 call frames across all tasks.
- A task can only await tasks it created or was handed, so tasks cannot wait
  for each other in a circle. The VM still reports a deadlock as a run-time
  error (only reachable with hand-made bytecode).
- A function that waits stops every task, unless `await` is written before it; see
  below.
- `brique test` awaits `async fn test_*` functions.
- In native code each task has a stack of 64 MB, of which only the part used
  takes memory; see [native code](../native.md).

#### Cancelling a task

```
let page = download();          // a task
await sleep(2000);
if !is_done(page) { cancel(page); }
```

* `cancel(task)` stops a task that has not ended and gives `true`; on a task
  that has its result, or that is cancelled already, it does nothing and gives
  `false`. `is_done(task)` and `is_cancelled(task)` tell which it is.
* A cancelled task never runs again: nothing after the `await` or the
  `yield_now()` where it stands is done, and an `attempt` around it does not
  see it. What it holds is freed.
* It has no result: `await` on it, before or after, is a run-time error, which
  `attempt` can take.
* The tasks it created go on: cancel them too if they must stop.
* What it was waiting for may still happen: a connection that arrives for a
  cancelled `tcp_accept` is closed, and what a cancelled read receives is lost.
* A task cannot cancel itself: it returns.

#### Waiting without stopping the others

`await` also goes before the built-in functions that wait for something outside the
program. It gives the same result, and the other tasks run meanwhile:

```
async fn welcome(visitor: Connection) {
    match await http_read(visitor) {
        Ok((method, path, query, headers, body)) => {
            await http_reply(visitor, 200, {}, "You asked for {path}");
        }
        Err(why) => { close(visitor); }
    }
}
loop {
    welcome(unwrap(await tcp_accept(listener)));    // not awaited: on to the next one
}
```

* These functions are `sleep`, `read_line`, `run_command`, `tcp_connect`,
  `tcp_accept`, `tcp_read`, `tcp_read_line`, `tcp_write`, `udp_send`,
  `udp_receive`, `http_get`, `http_request`, `http_read`, `http_reply`, `http_send_file`,
  `http_receive`, `image_resize`,
  `password_hash` and `password_check`.
* `await http_read(c)?` means `(await http_read(c))?`.
* Your code is still run by one thread, and another task only takes over at an
  `await` or a `yield_now()`: between two of them, nobody changes your variables.
* The tasks go on in the order in which their waits end, which is not always the
  same.
* A connection can be read by one task while another writes. `close` ends what
  other tasks wait for on it.
* Each of these calls counts as a task in the limits above, and uses a thread of the
  system while it waits (`sleep` does not).

### Maps and sets

Keys (and set elements) must be integers, `String`, `Char` or `Bool`. Both collections are
ordered by key, so printing, `keys` and `for` are deterministic, and both have
value semantics like lists.

```
var ages: Map<String, Int> = {"bob": 30, "alice": 25};
ages["carol"] = 41;          // insert or replace (var only)
print(ages["alice"]);        // 25; a missing key is a run-time error
print(contains(ages, "x"));  // false
print(keys(ages));           // ["alice", "bob", "carol"]
print(values(ages));         // [25, 30, 41]
remove(ages, "bob");         // absent keys are ignored
var s: Set<Int> = {};        // `{}` needs a type annotation (map or set)
insert(s, 3);
for x in s { print(x); }     // ascending; use `keys(m)` for maps
print(len(s));
```

A literal `{...}` is not recognised directly in `if`/`while`/`for` headers;
wrap it in parentheses. `m[k] += v` needs the key to be there.

### `match` as an expression

Written where a value is expected, `match` has one expression per arm, arms
are separated by commas, and all arms must have the same (non-`Unit`) type.
It must be exhaustive, like the statement form. At the start of a statement
`match` is always the statement form (arms are statements or blocks).

```
let kind = match n { 0 => "zero", 1 | 2 => "small", _ => "big" };
```

### Struct patterns

A struct pattern names the struct and matches its fields: `Point { x: 0, y }`.
`f` alone binds a variable named `f`; `..` ignores the remaining fields.
Without `..` every field must be listed. Struct patterns nest inside tuple,
variant and other struct patterns, and take part in the exhaustiveness check.

## Modules

A program is an entry file plus the modules it imports. `import a::b;` (or
`import a.b;`) loads
`a/b.bq`, found relative to the **entry file's directory** (not the importing
file), and makes the module available under its last segment, `b`:

```
// main.bq
import geo::shapes;
let p = shapes::Point { x: 1, y: 2 };
print(shapes::area(shapes::Shape::Circle(2.0)));
match p { shapes::Point { x, .. } => { print(x); } }
```

* The standard library is always in scope, without a prefix. These imports are
  accepted to state what a file uses and change nothing: `math`, `strings`,
  `collections` (also `collections.List`, `.Map`, `.Set`), `io`, `filesystem`,
  `system.files`, `system`, `paths`, `time`,
  `random`, `networking` and `json`. A module of yours with the same name takes precedence
  (a script, with statements at top level, does not count).
* Qualified names work wherever a name does: functions (`b::f(x)`), struct
  literals and types (`b::P { .. }`, `x: b::P`), enums (`b::E::V(..)`) and
  patterns. Items of the module itself are used unqualified.
* Only items declared `pub` (`pub const`, `pub fn`, `pub struct`, `pub enum`,
  `pub trait`, and `pub fn` inside `impl`) can be used from other modules; fields of a public struct are all accessible.
* A module file contains only declarations and `import`s; statements belong in
  the entry file. Imports must come before the code that uses them.
* Imports may be circular. Two imports with the same last segment in one file
  are an error. A module path has at most 8 segments and a program at most 256
  modules.
* Diagnostics name the file and line of the module they occur in. `print` shows
  a type by its short name (`Point { .. }`), diagnostics by its full one
  (`geo::shapes::Point`).

### Packages

When the first segment of an import is a dependency of the package the file
belongs to, the import leads to that dependency:

| Import | File |
|---|---|
| `import geo;` | `lib.bq` of the package `geo` |
| `import geo::shapes;` | `shapes.bq` of the package `geo` |

* A package named `geo-shapes` is imported as `geo_shapes`.
* Inside a package, imports are relative to its own source directory and to its
  own dependencies. It sees neither the modules of the program that uses it nor
  packages it does not declare. `import lib;` is the package's own `lib.bq`.
* A dependency and a module file that answer to the same import are an error.
* A file outside the project's source directory, such as a test, can import the
  project itself by its name: `import my_app::util;`.
* In diagnostics, a leading `@` (`@util::Point`) marks an item of a package the
  project does not depend on directly.

See [Stone, the package manager](../stone.md), for `brique.toml` and `brique.lock`.

### Warnings

The compiler prints warnings to standard error and still compiles. It warns
about:

* a variable that is never read, even if it is assigned;
* a private function that nothing reaches from the top-level code, a `pub`
  function, a method, `main` or a `test_` function;
* the statement that follows a `return`, a `break` or a `continue`;
* a `match` arm that can never run because earlier arms already cover every
  value (for example any arm after `_`);
* a `Result` that is not used.

A variable or a function whose name starts with `_` is not reported. Parameters
are never reported, and nothing is said about the files of packages.

### Structs

```
struct Point { x: Int, y: Int }          // top level only; 1 to 255 fields

let p = Point { x: 1, y: 2 };            // every field exactly once, any order
print(p.x);                              // field access
var q = p;                               // a copy: structs are values
q.x = 10;                                // assign a field of a `var` struct
q.y += 1;                                // compound assignment works on fields
print(p == q);                           // structural ==, !=
```

* Struct names start the literal `Name { ... }`; to keep `if x == Name { ... }`
  unambiguous, a literal is not recognised directly inside the header of
  `if`, `while` or `for` — wrap it in parentheses there.
* Field initializers are evaluated in *declaration* order, not the order
  written in the literal.
* `p.f = v` needs the root `p` to be a `var`; nested places like `a.b.c = v`
  work too.
* Structs may be recursive (directly or through other types) as long as the
  type still has finite values, for example by holding itself in a `List`; a
  field type may nest at most 64 levels; a program may declare at most 1000 structs. Struct names cannot reuse
  built-in type names.
* `print` shows `Point { x: 1, y: 2 }`; strings inside are quoted.

### Methods

`impl` adds functions to a struct or an enum:

```bq
struct Circle { radius: Float }

impl Circle {
    fn new(radius: Float) -> Circle {      // associated function
        return Circle { radius: radius };
    }

    fn area(self) -> Float {               // method
        return 3.14159 * self.radius * self.radius;
    }

    fn scaled(self, k: Float) -> Circle {
        var copy = self;
        copy.radius *= k;
        return copy;
    }
}

let c = Circle::new(2.0);
print(c.area());
print(c.scaled(2.0).radius);               // 4.0
```

* A method takes `self` as its first parameter, written without a type, and is
  called with `value.name(..)`. A function without `self` is called with
  `Type::name(..)`; a method can also be called that way, passing the value
  first (`Circle::area(c)`).
* `self` cannot be assigned to: values are copied, so a method that "changes"
  its value works on a `var copy = self;` and returns it.
* `impl` is written at the top level of the module that declares the type. A
  type may have several `impl` blocks, but each name only once, and an enum
  cannot have a function named like one of its variants.
* A field and a method may share a name: `p.x` reads the field, `p.x()` calls
  the method.
* Methods may be `async`. Like other items they are private to their module
  unless written `pub fn`.
* Built-in types have no methods: write `len(xs)`, not `xs.len()`.

### Traits

A trait lists methods that several types provide. A method with a body is a
default, which a type keeps unless it writes its own:

```bq
trait Shape {
    fn area(self) -> Int;                       // required
    fn describe(self) -> String {               // default
        return "shape of area {self.area()}";
    }
}

struct Square { side: Int }

impl Shape for Square {
    fn area(self) -> Int { return self.side * self.side; }
}

fn total(shapes: List<Shape>) -> Int {
    var sum = 0;
    for s in shapes { sum += s.area(); }
    return sum;
}

print(Square { side: 3 }.describe());           // shape of area 9
print(total([Square { side: 1 }, Square { side: 2 }]));   // 5
```

* `impl Trait for Type` needs a struct or enum declared in the same module (the
  trait may come from another one, written `module::Trait`). It provides every
  required method, with the same parameter and return types, and nothing that
  the trait does not declare.
* Every method of a trait takes `self` first. A trait method cannot be `async`
  yet, and a trait has no associated functions, constants or types.
* A type has one method of each name: two traits, or a trait and an `impl` of
  the type itself, cannot both give it `area`.
* A trait name is also a type. Where that type is expected (a parameter, a
  return value, a field, an annotated variable, an element of a `List<Shape>`,
  a `Some(..)`), a value of an implementing type is accepted. This is the only
  conversion that is not written out. It applies to a value, not to what holds
  it: a `List<Square>` is not a `List<Shape>`, and `[square, circle]` needs the
  annotation `List<Shape>`.
* There is no way back: a value seen through a trait offers the trait's methods
  only, and cannot be matched to find which type it holds.
* A default body is checked once, and sees `self` as the trait: it can call the
  trait's methods, not read the fields of a particular type.
* `print` shows the value itself. `==` is true for the same type and equal
  contents.
* Trait methods are as visible as the trait: with `pub trait` they can be used
  from other modules.
* A trait declares at most 255 methods, at most 255 types may implement it, and
  a program has at most 10000 methods across all its trait implementations. A
  call through a trait tests the implementing types one after another.

### Generic functions

A function may take types as parameters, written between `<` and `>` after its
name. A bound, `T: Shape`, asks for a trait; several are joined with `+`.

```
fn largest<T: Shape>(items: List<T>) -> Option<T> { .. }
fn pair<A, B>(a: A, b: B) -> (A, B) { return (a, b); }

largest([Circle { r: 1.0 }])      // T is Circle
pair(1, "one")                    // A is Int, B is String
```

* **Type arguments are never written.** They are learnt from the arguments,
  from left to right, then from the type the context expects
  (`let x: List<Int> = empty();`). If neither says, the call is an error.
  Every type parameter must appear in a parameter or in the return type.
* **The body is checked once, on its own.** A value of type `T` can be stored,
  passed, returned, compared with `==` and `!=`, printed and interpolated.
  Nothing else is known about it, except the methods of its bounds (called
  `x.area()`), and that it is accepted where one of those traits is expected.
* **Each set of types gets its own copy**, fully typed, so a method call on
  `T` is direct and no type parameter exists at run time.
* A trait name can be the type given to `T`: `largest(shapes)` with a
  `List<Shape>` chooses each method at run time.
* `T` can be `Unit` only if it stands in a `Result`, or as what a function gives:
  `fn twice<T>(f: fn() -> Result<T, String>) -> Result<T, String>`. It cannot be
  a type that holds task handles; `List<Task<T>>`
  is fine as a parameter, since `T` is then the result.
* Methods of `impl Type` may be generic. Methods of a trait, and `extern`
  functions, may not.
* Limits: 1000 copies and 4 MiB of copied source per program, and 64 types
  inside one type argument. A function that calls itself with an ever bigger
  type is rejected by the last one.

### Generic structs and enums

A struct or an enum may take types as parameters too.

```
struct Pair<A, B> { first: A, second: B }
enum Tree<T> { Leaf, Node(Tree<T>, T, Tree<T>) }

impl<A, B> Pair<A, B> {
    fn swap(self) -> Pair<B, A> {
        return Pair { first: self.second, second: self.first };
    }
}

let p = Pair { first: 1, second: "one" };   // Pair<Int, String>
let t: Tree<Int> = Tree::Leaf;
print(p.swap());                            // Pair { first: "one", second: 1 }
```

* **Each set of types is a type of its own:** a `Pair<Int, Int>` is not accepted
  where a `Pair<String, Int>` is expected. It is compiled like any other struct
  or enum, and `print` shows its name without the type arguments.
* **Type arguments are written in types** (`Pair<Int, String>`), and never at a
  construction or a call: they are learnt from the values, then from the type
  the context expects. If neither says, the call or construction is an error.
* **Bounds are written on `impl` blocks and functions**, not on the
  declaration: `impl<T: Shape> Holder<T> { .. }` gives its methods to the
  `Holder<T>` whose `T` implements `Shape`.
* `impl<..>` repeats all the parameters of the type, in order. There are no
  methods for one particular set of types, and **a trait cannot be implemented
  for a generic type yet**.
* Patterns name the type alone: `Tree::Node(l, v, r)`, `Pair { first, .. }`.
* Every parameter is used by a field or a variant. A type argument cannot be
  `Unit`, nor hold task handles.
* Limits: each set of types counts as one of the 1000 structs, enums and traits
  of a program, their fields and variant values add up to at most 10000, and a
  type whose name keeps growing (`Bad<Bad<..>>`) is rejected.

### Enums and `match`

```
enum Shape { Circle(Float), Rect(Float, Float), Empty }   // 1 to 255 variants

let s = Shape::Rect(2.0, 3.0);          // unit variants: Shape::Empty (no parentheses)
match s {
    Shape::Circle(r) => { print(r); }   // r is bound to the payload
    Shape::Rect(_, _) | Shape::Empty => { }   // alternatives cannot bind names
}                                        // exhaustive: every variant is covered
```

* A variant carries 0 to 255 values. `print` shows `Shape::Rect(2.0, 3.0)`;
  `==`/`!=` compare enums structurally.
* `match value { pattern => body ... }` is a **statement**. A body is a block
  `{ ... }` or one statement written without its `;`, ended by `,` (which may
  be omitted before the closing `}`, and after `if`, `match` or a loop).
  `let` and `var` need a block. Assign to a `var` or `return` to get a value
  out. The scrutinee is evaluated once, and the first arm whose pattern matches
  runs.

  ```
  match result {
      Ok(value) => print(value),
      Err(error) => print(error)
  }
  ```
* Patterns: `_` (anything), a name (binds the value; immutable), integer,
  boolean and string literals (integers may be negative; floats are not
  allowed), tuples `(p1, p2)`, enum variants `E::V` / `E::V(p1, ...)` (patterns
  nest), `Ok(p)` / `Err(p)`, struct patterns (see [Struct
  patterns](#struct-patterns)), and `p1 | p2` alternatives (which must not bind
  names).
* A `match` must be **exhaustive**: every possible value has to be covered, or
  the program is rejected (`Int`, `String` need a `_`/name arm; `Bool` needs
  both values; enums need every variant). A function whose arms all `return`
  therefore needs no return after the `match`. An arm that can never run
  after a catch-all gets a warning. For very large matches the checker gives up with an error
  instead of spending unbounded time.
* Enums may be recursive: `enum Chain { Nil, Cons(Int, Chain) }`. Some variant
  must be able to stop the recursion, otherwise the type has no finite values
  and is rejected. Printing shows at most 200 levels of nesting (deeper parts
  print as `...`). Very deep values can be built, matched and compared without
  overflowing the host stack, but deep recursion in the *program* is still
  limited by the call depth.
* `break`/`continue` inside an arm apply to the enclosing loop.

### Float semantics

`Float` is an IEEE 754 binary64 value. Literals need a fractional part or an
exponent: `1.5`, `0.25`, `1e3`, `2.5e-3` (`1.` and `.5` are not literals; a
literal that overflows to infinity is a compile error).

Float arithmetic never raises a runtime error: overflow gives `inf`/`-inf`,
`x / 0.0` gives `inf`, `-inf` or `NaN`, and `%` is the C `fmod` (the result
takes the sign of the dividend). `NaN` is unequal to everything including
itself, and every ordering comparison involving `NaN` is false. `-0.0 == 0.0`
is true. Printing uses the shortest decimal text that reads back as the same
value, always with a `.0` or an exponent for whole numbers: `3.0`,
`0.30000000000000004`, `1e21`, `-0.0`, `inf`, `-inf`, `NaN`.

**There is no implicit conversion between `Int` and `Float`**: `1 + 2.5` and
`let x: Float = 1;` are compile errors. Use the built-in functions:

* `to_float(i)` — `Int` to `Float`; values above 2^53 in magnitude are rounded
  to the nearest representable float.
* `to_int(f)` — `Float` to `Int`, truncating toward zero (`to_int(-2.9)` is
  `-2`). `NaN`, infinities and values outside the `Int` range are a runtime
  error ("cannot convert ... to Int").

`to_float`, `to_int` and `print` are built in and cannot be redefined.

### Other numeric types

| Type | Values |
|---|---|
| `Int8`, `Int16`, `Int32` | signed integers of 8, 16 and 32 bits |
| `UInt8`, `UInt16`, `UInt32` | unsigned integers of 8, 16 and 32 bits |
| `UInt` | unsigned integers of 64 bits, up to 18446744073709551615 |
| `Float32` | IEEE 754 binary32 |

`Int64`, `UInt64`, `Float64` and `Byte` are other names of `Int`, `UInt`,
`Float` and `UInt8`: the same types.

```
let level: UInt8 = 200;
let next = level + 1;            // UInt8
let ratio: Float32 = 0.1;
let n = to_int(level) * 1000;    // Int
```

* **A number literal takes the type the context wants**: an annotation, a
  parameter, a field, or the other side of an operator. Alone, it is an `Int` or
  a `Float`. A literal that does not fit is a compile error (`let b: Byte =
  300;`). An integer literal is never a float. One `_` may stand between two digits:
  `1_000_000`.
* **Two different types never mix**, even `Int8` and `Int16`. Convert with
  `to_` and the name of the type in lower case: `to_int`, `to_int8`, `to_uint`,
  `to_uint32`, `to_byte`, `to_float`, `to_float32`... They take a value of any
  other numeric type. Floats are truncated toward zero.
* **Arithmetic is checked**, as for `Int`: a result out of range is a run-time
  error, and so is a conversion of a value that does not fit. `-` before a value
  needs a signed type. `Float32` follows IEEE 754 and never fails.
* All of them can be map keys and set elements, except floats. `sort` accepts
  lists of all of them. `sum`, `min`, `max`, `abs`, the math functions, list
  indexes and `for i in a..b` only take `Int` (or `Float`).
* A function of your program with the name of a conversion wins over it, except
  `to_int` and `to_float`, which cannot be redefined.

### Characters

`Char` is one Unicode scalar value, written between single quotes: `'a'`, `'é'`,
`'\n'`, `'\''`, `'\u{1F600}'`.

* Characters are compared and ordered by their code. There is no arithmetic:
  `to_int(c)` gives the code, and `to_char(n)` the character, or a run-time
  error if there is none.
* `chars(s)` gives the `List<Char>` of a string, `from_chars(cs)` the string of a
  list, and `bytes(s)` its UTF-8 bytes as a `List<UInt8>`.
* `match` accepts character patterns.

### Integer semantics

Arithmetic is *checked*. `+ - * / %` and unary `-` raise a runtime error on
overflow (e.g. `9223372036854775807 + 1`, `i64::MIN / -1`, `-(i64::MIN)`);
they never wrap. Division and remainder by zero are runtime errors. Division
truncates toward zero; the remainder takes the sign of the dividend. The
smallest `Int` has no literal (`9223372036854775808` is too large); write
`-9223372036854775807 - 1`.

Nested places can be assigned too: `o.inner.n = 1`, `grid[i][j] = v`,
`m["k"].n += 1`. Index expressions are evaluated once. Because values are
copy-on-write, changing a nested element copies the container one level up.
`push`, `insert` and `remove` still need a plain variable name.

## Declarations and scope

`let name [: Type] = expr;` creates an immutable binding; `var name [: Type] = expr;`
creates a mutable one. An initializer is
mandatory. Without an annotation the type is inferred from the initializer; with
one, the initializer must have exactly that type.

A binding is visible from the end of its declaration to the end of the
enclosing block (loop bodies are blocks; each iteration gets fresh bindings for
names declared inside the body). Redeclaring a name in the *same* block is an error; an inner
block may shadow an outer name. The initializer cannot refer to the name being
declared.

A pattern takes a value apart:

```
let (quotient, rest) = divide(17, 5);
let (_, (name, _)) = (1, ("Ada", true));     // `_` ignores a part
let Point { x, y: height } = p;              // x, and y under another name
var (a, b) = (1, 2);                         // both can change
let (names, ages): (List<String>, Map<String, Int>) = ([], {});
```

The patterns are those of [`match`](#enums-and-match), but they must match every
value of the type: `let Some(x) = o;` is an error, for which there is `match`.

### Top-level variables

A function of the entry file can read a variable declared directly at the top
level (not inside a block), and change it if it is a `var`:

```bq
var total = 0;

fn add(n: Int) {
    total += n;
}

add(2);
print(total);   // 2
```

* There is one variable, shared by the top-level code, every function and every
  task.
* A parameter or a local of the same name hides it.
* It must be initialized first. A call written in the top-level code before the
  declaration (or inside its initializer) is a compile error when the function,
  directly or through other functions, uses the variable.
* Functions of an imported module cannot see it.
* In an assignment through several levels, such as `grid[0][0] = f();`, `f` runs
  before `grid[0]` is copied, so changes `f` makes to `grid` are kept.

### Constants

`const NAME [: Type] = expr;` names a value the compiler computes:

```bq
const DAY: Int = 24 * 60;
const WEEK = 7 * DAY;
const TITLE = "BRI" + "QUE";
```

* The expression may use literals, other constants, operators and parentheses;
  no variables and no calls. Its type is `Int`, `Float`, `Bool` or `String`.
* What would fail at run time fails at compile time: `Int` overflow and
  division by zero. As at run time, `&&` and `||` skip the right side when the
  left one decides. A constant string is at most 64 KiB.
* At the top level a constant is visible everywhere in its module, including
  before its declaration and inside functions, and `pub const` exports it.
  Constants may not depend on each other in a circle. Inside a block it follows
  the same scope rules as `let`.
* A constant cannot be assigned to, and cannot be used as a `match` pattern.
* Naming conventions are free; `UPPER_CASE` is customary.

## Assignment

`x = expr;` stores a new value in a `var`. The value must have exactly the
variable's type. `x += e`, `-=`, `*=`, `/=` and `%=` mean `x = x op e` (and
follow the operator's typing and checked-arithmetic rules, so `s += "b"` works
for a `String` variable). Assigning to a `let` binding or an undeclared name is a
compile error. Assignment is a statement, not an expression, so `a = b = 1` is
not valid.

## Functions

```bq
fn add(a: Int, b: Int) -> Int {
    return a + b;
}

fn greet(name: String) {      // no `->`: returns Unit
    print("Hello, " + name);
}
```

* Named functions are declared at the **top level** only (a
  [closure](#closures) can be written anywhere) and can be called before their declaration, so mutual recursion works.
* Parameters need a type, are immutable, and live in the same scope as the
  function body's top-level names. At most 255 parameters. A parameter cannot
  have type `Unit`.
* `-> Type` gives the return type; without it the function returns `Unit`.
  `return expr;` must have exactly that type. `return;` is allowed only in
  `Unit` functions, where reaching the closing `}` also returns.
* A function with a non-`Unit` result must `return` on **every path**; otherwise
  it is a compile error ("may finish without returning a value"). The analysis
  is conservative: `if`/`else` where both branches return and an endless `loop`
  (one with no `break`) count; a `while` loop never does, even `while true`.
* A function body sees its parameters, its own locals, other functions and the
  variables declared at the top level of the entry file (see below).
* Arguments are evaluated left to right and passed by value. A call has the
  function's result type; calls returning `Unit` can only be used as
  statements. A non-`Unit` result may be discarded: `f(1);`.
* A function cannot be named `print`, and two functions cannot share a name.
  There is no overloading.
* Recursion is allowed. Nesting deeper than 10,000 active calls is a runtime
  error ("call stack too deep"), configurable with `brique run --max-depth N`.
* `return` at the top level is a compile error.

### Closures

```bq
let double = |x: Int| x * 2;
print(double(21));                      // 42

fn adder(n: Int) -> fn(Int) -> Int {    // returns a function
    return |x| x + n;
}
print(adder(5)(1));                     // 6

let sign = |n: Int| -> String {
    if n < 0 {
        return "negative";
    }
    return "positive";
};
print(map([-1, 1], sign));              // ["negative", "positive"]
```

* `|a, b| expression` or `|a, b| { statements }`; `||` when there is no
  parameter. A `{` right after the parameters is **always a block**, which gives
  its result with `return`; a map or a set needs parentheses: `|n| ({n})`.
* The type is `fn(A, B) -> R`; without `->` the function returns `Unit`. Types
  must be equal: a `fn(Circle) -> Int` is not a `fn(Shape) -> Int`.
* A parameter needs a type (`|x: Int|`) unless the context gives it: a variable,
  parameter, field or element of a function type, or a call to a generic
  function. Arguments that are closures are checked last, so
  `twice(3, |x| x + 1)` works with `fn twice<T>(x: T, f: fn(T) -> T)`.
* The return type comes from the expression, from the context, from
  `-> Type` before a block, or from the first `return` of the block. `?` does
  not tell it: a block that uses `?` before its first `return` needs `-> Type`.
* **Local variables around a closure are copied** when it is created, only those
  it uses. They are immutable inside it, and later changes outside do not reach
  it. The [top-level variables](#top-level-variables) of the entry file are
  shared instead, exactly as in named functions.
* A closure has no name of its own, so it cannot call itself: use a named
  function.
* A **named function** can be used as a value: `map(xs, double)`,
  `tools::double`. Generic functions, `async` functions and built-in functions
  cannot; call them in a closure.
* Any expression can be called: `f(x)`, `fs[0](x)`, `adder(1)(2)`. The function
  held by a field needs parentheses, since `p.f(x)` is a method call:
  `(p.f)(x)`. A variable of a function type wins over a function of the same
  name.
* `print` shows `<fn>`. Functions cannot be compared with `==`, nor be map keys
  or constants. Inside other values, two of them are equal when they come from
  the same place in the source and hold equal copies.
* A closure may `await`, but cannot take, copy or return a task handle.
* At most 254 parameters and 255 copied variables. In run-time errors the
  function is called `closure`.

| Call | Result |
|---|---|
| `map(xs, f)` | the list of `f(x)` for each element |
| `filter(xs, f)` | the elements for which `f(x)` is `true` |
| `fold(xs, start, f)` | `start` combined with each element in turn: `total = f(total, x)` |
| `any(xs, f)` | is `f(x)` `true` for one element? stops at the first; `false` when empty |
| `all(xs, f)` | is `f(x)` `true` for every element? stops at the first `false`; `true` when empty |

They work on lists, and a function you define with one of these names takes
precedence. There is no sort with a function yet.

## Expressions

Operators and typing:

| Operators | Operands | Result |
|---|---|---|
| `+` | `Int`,`Int` | `Int` |
| `+` | `Float`,`Float` | `Float` |
| `+` | `String`,`String` | `String` (concatenation) |
| `- * / %` | `Int`,`Int` | `Int` |
| `- * / %` | `Float`,`Float` | `Float` |
| `< <= > >=` | `Int`,`Int` or `Float`,`Float` | `Bool` |
| `== !=` | two equal types (any type except `Unit` and function types) | `Bool` |
| `xs[i]` | `List<T>`, `Int` | `T` |
| `t.N` | tuple | type of member `N` |
| `p.name` | struct | type of the field |
| `&& \|\|` | `Bool`,`Bool` | `Bool`, short-circuit |
| unary `-` | `Int` or `Float` | same type |
| `!` | `Bool` | `Bool` |

Evaluation order is left to right; `&&`/`||` do not evaluate the right operand
when the left decides the result. Precedence is in `grammar.ebnf`.

## Statements

* `if cond { ... } [else if cond { ... }]* [else { ... }]` — `cond` must be `Bool`.
* `while cond { ... }` — repeats while `cond` (a `Bool`) is true; `cond` is
  re-evaluated before every iteration.
* `loop { ... }` — repeats until a `break`.
* `for x in xs { ... }` — runs the body once per element of the list `xs`;
  `for i in a..b { ... }` — once per `Int` `i` with `a <= i < b` (empty when
  `a >= b`). `x`/`i` is a fresh immutable variable per iteration. The list or
  bounds are evaluated once, left to right, and a list is iterated as a
  snapshot: pushing to the variable it came from inside the loop does not
  extend the iteration. `break` and `continue` work as in other loops.
* `break;` leaves and `continue;` skips to the next iteration of the innermost
  enclosing loop (`while`, `loop` or `for`). Using either outside a loop is a compile error. There are no
  labels yet.
* `{ ... }` — a bare block; it only introduces a scope.
* `return;` / `return expr;` — see Functions.
* `print(expr);` — writes the value and a newline. Takes exactly one argument
  of any type except `Unit`. `print` is a statement, not a value.
* `assert(cond);` / `assert(cond, "message");` — `cond` must be `Bool`. When it is
  false the program stops with the run-time error `assertion failed` (or
  `assertion failed: message`), reported with the line of the `assert`. The
  message must be a string literal. `assert` is a statement, not a value.
* `push(xs, v);` — see Lists and tuples.
* An expression followed by `;` is allowed; its value is discarded.

## Strings

Escapes: `\n \t \r \0 \\ \"`. `+` concatenates and `==`/`!=` compare by content.

### Strings on several lines

A string between `"` stays on one line. Between `"""` it has several:

```
let page = """
    <h1 class="title">{title}</h1>
      <p>Hello</p>
    """;
```

* The text starts on the line after the first `"""`, and the last one is alone
  before its own line. The ends of line next to them are not part of the text.
* The spaces before the last `"""` are taken off every line: here the first line
  starts with `<h1`, and the second with two spaces. A line with less space is an
  error, except an empty one. `brique fmt` moves the whole text with the code.
* `"` needs no escape; the other escapes and `{..}` work as usual.

### Interpolation

`{expression}` inside a string literal is replaced by the value of the
expression, written the way `print` writes it. `{{` and `}}` stand for one
literal brace.

```
let name = "Ann";
let n = 2;
print("Hello, {name}: {n} + 1 = {n + 1}");   // Hello, Ann: 2 + 1 = 3
print("{{n}} is {n}");                       // {n} is 2
```

* The expression can be any expression with a value, including one that
  contains its own strings (`"{m["key"]}"`), up to 16 strings deep. Holes are
  evaluated left to right.
* An empty `{}`, a lone `}` or an unclosed `{` is a compile error. A `Unit`
  value cannot be interpolated.
* `match` patterns and the message of `assert` must be plain strings.

### String library

All of these work on characters (Unicode scalar values), not bytes. Strings are
immutable; every function returns a new value.

| Call | Result |
|---|---|
| `len(s)` | number of characters (`Int`) |
| `contains(s, part)` | `Bool` |
| `starts_with(s, p)`, `ends_with(s, p)` | `Bool` |
| `find(s, part)` | character index of the first match, `-1` if none (`0` for an empty `part`) |
| `substr(s, start, count)` | `count` characters from `start`; a range outside the string is the run-time error `substring of N characters at S is out of bounds for a string of L characters` |
| `to_upper(s)`, `to_lower(s)`, `trim(s)` | `String` (`trim` removes Unicode whitespace at both ends) |
| `replace(s, from, to)` | every non-overlapping `from`, left to right; an empty `from` leaves `s` unchanged |
| `split(s, sep)` | `List<String>`; an empty `sep` splits into characters; consecutive separators give empty strings |
| `join(parts, sep)` | `String` from a `List<String>` |
| `to_string(x)` | text of an `Int`, `Float` (printed like `print`) or `Bool` |
| `parse_int(s)` | `Result<Int, String>`; `Ok` when `s` is an optionally signed decimal number that fits, otherwise `Err("cannot parse \"...\" as Int")` |
| `is_int(s)` | `Bool`: whether `parse_int(s)` would be `Ok` |

`len` and `contains` are built in like their list versions. The other names are
ordinary library names: a function you define with the same name takes
precedence, so existing programs keep working. Results longer than the string
limit fail with the usual `string exceeds the limit` error.

## Limits

Nesting of blocks, loops, functions, parentheses and operator chains is limited
to 256 levels (a diagnostic is reported beyond that). At run time: 1,000,000,000
instructions (`--max-steps N`), 10,000 nested calls (`--max-depth N`), 16 MiB per
string and 10,000,000 elements per list. Expressions that would need more than 1024 operand-stack slots and
functions with more than 65,536 locals are rejected at compile time. A non-terminating loop therefore ends with a runtime error rather than
hanging forever.

### The memory cap

A program that asks for more than 2048 MiB stops with `runtime error: out of
memory`, on the VM, compiled and in executables. What it had printed stays
printed, and `attempt` cannot take this error.

* `brique run --max-memory 500` changes the limit (in MiB); `0` removes it.
  `brique test` takes the same option.
* The environment variable `BRIQUE_MAX_MEMORY` does the same, and is the way to
  do it for an executable made by `brique build`.
* Memory taken by C code (SQLite, `extern fn`) and the stacks of tasks are not
  counted. The limit is checked to within a few tens of KiB.

## Diagnostics and exit codes

Compile errors are reported with file, line, column and a source excerpt, and
the compiler reports as many independent errors as it can (parser recovery; the
checker suppresses follow-on errors from an already-failed expression).
See the README for process exit codes.
