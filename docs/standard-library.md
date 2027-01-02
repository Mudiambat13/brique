# Standard library

Everything is there without any import. A function of your program with the same name wins.

`--allow-fs`, `--allow-net`, `--allow-env` and `--allow-run` permit what touches the system.

## Core

| Function | What it does |
|---|---|
| `print(value)` | Writes a value and a line feed. |
| `assert(condition: Bool)`<br>`assert(condition: Bool, "message")` | Stops the program if the condition is false. |
| `len(value) -> Int` | Number of elements of a list, map or set, or of characters of a text. |
| `to_string(value) -> String` | The text of an `Int`, a `Float` or a `Bool`. |
| `parse_int(text: String) -> Result<Int, String>` | Reads a decimal integer. |
| `is_int(text: String) -> Bool` | Would `parse_int` succeed? |
| `to_int(value) -> Int` | Converts a number, or gives the code of a character. A number that does not fit is a run-time error. |
| `to_float(value) -> Float` | Converts a number. |
| `to_float32(value) -> Float32` | Converts a number. |
| `to_float64(value) -> Float` | Converts a number. |
| `to_int8(value) -> Int8` | Converts a number. |
| `to_int16(value) -> Int16` | Converts a number. |
| `to_int32(value) -> Int32` | Converts a number. |
| `to_int64(value) -> Int` | Converts a number. |
| `to_uint(value) -> UInt` | Converts a number. |
| `to_uint8(value) -> UInt8` | Converts a number. |
| `to_uint16(value) -> UInt16` | Converts a number. |
| `to_uint32(value) -> UInt32` | Converts a number. |
| `to_uint64(value) -> UInt` | Converts a number. |
| `to_byte(value) -> UInt8` | Converts a number. |
| `to_char(code: Int) -> Char` | The character with this code, or a run-time error. |
| `Ok(value: T) -> Result<T, E>` | A success. |
| `Err(error: E) -> Result<T, E>` | A failure. |
| `Some(value: T) -> Option<T>` | A value that is there. |
| `None` | The absence of a value. |
| `attempt(f: fn() -> T) -> Result<T, String>` | Calls `f`. A run-time error in it, such as an index out of range, gives an `Err` instead of stopping the program. |
| `is_ok(result: Result<T, E>) -> Bool` | Is it `Ok`? |
| `is_err(result: Result<T, E>) -> Bool` | Is it `Err`? |
| `is_some(option: Option<T>) -> Bool` | Is it `Some`? |
| `is_none(option: Option<T>) -> Bool` | Is it `None`? |
| `unwrap(result: Result<T, E>) -> T`<br>`unwrap(option: Option<T>) -> T` | The value inside; a run-time error when there is none. |
| `unwrap_or(result: Result<T, E>, other: T) -> T`<br>`unwrap_or(option: Option<T>, other: T) -> T` | The value inside, or `other` when there is none. |

## Collections

| Function | What it does |
|---|---|
| `push(list: List<T>, value: T)` | Appends a value to a `var` list. |
| `insert(set: Set<T>, value: T)` | Adds a value to a `var` set. |
| `remove(map: Map<K, V>, key: K)`<br>`remove(set: Set<T>, value: T)` | Removes a key or an element, if it is there. |
| `contains(collection, value) -> Bool`<br>`contains(text: String, part: String) -> Bool` | Is the element, the key or the text there? |
| `keys(map: Map<K, V>) -> List<K>` | The keys, in order. |
| `values(map: Map<K, V>) -> List<V>` | The values, in the order of the keys. |
| `map(list: List<T>, f: fn(T) -> U) -> List<U>` | The results of `f` for each element. |
| `filter(list: List<T>, f: fn(T) -> Bool) -> List<T>` | The elements for which `f` is true. |
| `fold(list: List<T>, start: A, f: fn(A, T) -> A) -> A` | Combines `start` with each element in turn. |
| `any(list: List<T>, f: fn(T) -> Bool) -> Bool` | Is `f` true for one element? Stops at the first. |
| `all(list: List<T>, f: fn(T) -> Bool) -> Bool` | Is `f` true for every element? Stops at the first that is not. |
| `count(list: List<T>, f: fn(T) -> Bool) -> Int` | How many elements `f` is true for. |
| `position(list: List<T>, f: fn(T) -> Bool) -> Option<Int>` | The index of the first element `f` is true for. |
| `first_where(list: List<T>, f: fn(T) -> Bool) -> Option<T>` | The first element `f` is true for. |
| `sort(list: List<T>) -> List<T>` | A sorted copy of a list of numbers, texts, characters or booleans. |
| `sort_by(list: List<T>, key: fn(T) -> K) -> List<T>` | A copy sorted by the key of each element; equal keys keep their order. |
| `reverse(list: List<T>) -> List<T>` | A reversed copy. |
| `unique(list: List<T>) -> List<T>` | A copy without the repetitions; the first of each stays. |
| `flatten(lists: List<List<T>>) -> List<T>` | The elements of all the lists, one after the other. |
| `zip(first: List<T>, second: List<U>) -> List<(T, U)>` | Pairs of elements, as many as the shortest list has. |
| `sum(list: List<Int>) -> Int`<br>`sum(list: List<Float>) -> Float` | The total; 0 when empty. |
| `range(start: Int, end: Int) -> List<Int>` | The integers from `start` up to, but not including, `end`. |
| `slice(list: List<T>, start: Int, count: Int) -> List<T>` | `count` elements from `start`. |
| `iter(list: List<T>) -> Iter<T>` | The elements of a list, one by one, when asked for. |
| `iter_from(start: Int) -> Iter<Int>` | `start`, `start + 1` and so on without end. |
| `iter_repeat(first: T, then: fn(T) -> T) -> Iter<T>` | `first`, then what the function gives from the value before, without end. |
| `iter_map(values: Iter<T>, change: fn(T) -> U) -> Iter<U>` | Each value changed, only when it is asked for. |
| `iter_filter(values: Iter<T>, keep: fn(T) -> Bool) -> Iter<T>` | The values for which the function is true. |
| `iter_take(values: Iter<T>, count: Int) -> Iter<T>` | At most `count` values. |
| `iter_take_while(values: Iter<T>, holds: fn(T) -> Bool) -> Iter<T>` | The values until the first for which the function is false. |
| `iter_skip(values: Iter<T>, count: Int) -> Iter<T>` | All but the first `count` values. |
| `iter_next(values: Iter<T>) -> Option<(T, Iter<T>)>` | The first value and what follows it, or `None`. |
| `iter_list(values: Iter<T>) -> List<T>` | All the values in a list; cut an endless sequence first. |

## Math

| Function | What it does |
|---|---|
| `PI: Float` | The circle constant. |
| `E: Float` | The base of the natural logarithm. |
| `INT_MIN: Int` | The smallest Int. |
| `INT_MAX: Int` | The largest Int. |
| `abs(x: Int) -> Int`<br>`abs(x: Float) -> Float` | The number without its sign. |
| `min(a, b)`<br>`min(list)` | The smallest of two numbers, or of a list of numbers. |
| `max(a, b)`<br>`max(list)` | The largest of two numbers, or of a list of numbers. |
| `sqrt(x: Float) -> Float` | Square root. |
| `pow(x: Float, y: Float) -> Float` | `x` to the power `y`. |
| `floor(x: Float) -> Float` | Rounds down. |
| `ceil(x: Float) -> Float` | Rounds up. |
| `round(x: Float) -> Float` | Rounds to the nearest integer, halves away from zero. |
| `sin(x: Float) -> Float` | Sine, in radians. |
| `cos(x: Float) -> Float` | Cosine, in radians. |
| `tan(x: Float) -> Float` | Tangent, in radians. |
| `asin(x: Float) -> Float` | Angle, in radians, whose sine is `x`. |
| `acos(x: Float) -> Float` | Angle, in radians, whose cosine is `x`. |
| `atan(x: Float) -> Float` | Angle, in radians, whose tangent is `x`. |
| `atan2(y: Float, x: Float) -> Float` | Angle of the point `(x, y)`, in radians. |
| `ln(x: Float) -> Float` | Natural logarithm. |
| `log10(x: Float) -> Float` | Logarithm in base 10. |
| `log2(x: Float) -> Float` | Logarithm in base 2. |
| `exp(x: Float) -> Float` | e to the power `x`. |
| `random() -> Float` | A number from 0 up to 1, 1 excluded. Not for secrets. |
| `random_int(start: Int, end: Int) -> Int` | A whole number from `start` up to `end`, `end` excluded. |

## Strings

| Function | What it does |
|---|---|
| `chars(text: String) -> List<Char>` | The characters of a text. |
| `from_chars(list: List<Char>) -> String` | The text made of these characters. |
| `bytes(text: String) -> List<UInt8>` | The UTF-8 bytes of a text. |
| `starts_with(text: String, start: String) -> Bool` | Does the text begin with `start`? |
| `ends_with(text: String, end: String) -> Bool` | Does the text end with `end`? |
| `find(text: String, part: String) -> Int` | Position of the first match, or -1. |
| `substr(text: String, start: Int, count: Int) -> String` | `count` characters from `start`. |
| `to_upper(text: String) -> String` | In capitals. |
| `to_lower(text: String) -> String` | In small letters. |
| `trim(text: String) -> String` | Without the white space at both ends. |
| `replace(text: String, from: String, to: String) -> String` | Replaces every `from`. |
| `split(text: String, separator: String) -> List<String>` | The parts between separators. |
| `join(parts: List<String>, separator: String) -> String` | The parts with a separator between them. |
| `fixed(x: Float, decimals: Int) -> String` | The number with this many decimals, from 0 to 17; an exact half goes to the even digit, as `fixed(2.5, 0)` giving `2`. |
| `pad_left(text: String, width: Int, fill: String) -> String` | Adds `fill`, one character, before the text up to `width` characters. |
| `pad_right(text: String, width: Int, fill: String) -> String` | Adds `fill`, one character, after the text up to `width` characters. |
| `repeat(text: String, times: Int) -> String` | The text, this many times. |
| `sha256(text: String) -> String` | The SHA-256 of a text, in hexadecimal. Not for passwords: see `password_hash`. |
| `totp_code(secret: String, time: Int) -> Result<String, String>` | The six digits that an authentication application shows at this time (as `now()`), for a key in base 32 (RFC 6238). |

## Input and output

| Function | What it does |
|---|---|
| `read_line() -> Result<String, String>` | One line of the standard input. |

## Filesystem

| Function | What it does |
|---|---|
| `read_file(path: String) -> Result<String, String>` | The text of a file. Needs `--allow-fs`. |
| `write_file(path: String, text: String) -> Result<Unit, String>` | Creates or replaces a file. Needs `--allow-fs`. |
| `append_file(path: String, text: String) -> Result<Unit, String>` | Adds text at the end of a file. Needs `--allow-fs`. |
| `file_exists(path: String) -> Bool` | Is there a file at this path? Needs `--allow-fs`. |
| `list_dir(path: String) -> Result<List<String>, String>` | The sorted names of what a folder contains. Needs `--allow-fs`. |
| `create_dir(path: String) -> Result<Unit, String>` | Makes a folder, and those above it. Needs `--allow-fs`. |
| `remove_file(path: String) -> Result<Unit, String>` | Deletes a file. Needs `--allow-fs`. |
| `remove_dir(path: String) -> Result<Unit, String>` | Deletes an empty folder. Needs `--allow-fs`. |
| `rename(from: String, to: String) -> Result<Unit, String>` | Renames or moves a file or folder. Needs `--allow-fs`. |
| `copy_file(from: String, to: String) -> Result<Unit, String>` | Copies a file. Needs `--allow-fs`. |
| `is_dir(path: String) -> Bool` | Is there a folder at this path? Needs `--allow-fs`. |
| `file_size(path: String) -> Result<Int, String>` | The size of a file in bytes. Needs `--allow-fs`. |
| `path_join(folder: String, name: String) -> String` | A path inside a folder. |
| `path_name(path: String) -> String` | The last part of a path. |
| `path_parent(path: String) -> String` | A path without its last part. |
| `path_extension(path: String) -> String` | What follows the last dot of the name, or `""`. |
| `image_clean(from: String, to: String) -> Result<(String, Int, Int), String>` | Copies a JPEG, PNG, GIF or WebP image without what is hidden in it, such as where a photo was taken. Gives its kind, width and height. Needs `--allow-fs`. |
| `image_resize(from: String, to: String, largest: Int) -> Result<(String, Int, Int), String>` | As `image_clean`, and the copy has at most `largest` points on each side. Gives the kind, width and height of the copy. Needs `--allow-fs`. |

## Networking

| Function | What it does |
|---|---|
| `tcp_connect(host: String, port: Int) -> Result<Connection, String>` | Connects to a program that listens. Needs `--allow-net`. |
| `tcp_listen(host: String, port: Int) -> Result<Listener, String>` | Waits for connections on a port; 0 takes a free one. Needs `--allow-net`. |
| `tls_listen(host: String, port: Int, certificate: String, key: String) -> Result<Listener, String>` | As `tcp_listen`, for an `https` server: the certificate and its private key are PEM texts. Needs `--allow-net`. |
| `tcp_accept(listener: Listener) -> Result<Connection, String>` | Waits for the next connection. |
| `tcp_read(connection: Connection) -> Result<String, String>` | The text that arrived, as soon as there is some. |
| `tcp_read_line(connection: Connection) -> Result<String, String>` | The next line, without its end. |
| `tcp_write(connection: Connection, text: String) -> Result<Unit, String>` | Sends a text. |
| `udp_open(host: String, port: Int) -> Result<UdpSocket, String>` | A socket for UDP messages; port 0 takes a free one. Needs `--allow-net`. |
| `udp_send(socket: UdpSocket, host: String, port: Int, text: String) -> Result<Unit, String>` | Sends one UDP message. |
| `udp_receive(socket: UdpSocket) -> Result<(String, String, Int), String>` | Waits for a UDP message: its text, and the host and port it comes from. |
| `close(socket: Socket) -> Unit` | Closes a `Connection`, a `Listener`, a `UdpSocket`, a `Sqlite`, a `Worker` or a `Process`, which is then stopped. |
| `local_port(socket: Socket) -> Int` | The port used on this side; 0 once closed. |
| `set_timeout(socket: Socket, milliseconds: Int) -> Unit` | How long to wait for the other side; 0 is without end. It is 30 seconds at first. |
| `remote_address(connection: Connection) -> String` | The address of who is at the other end, as `203.0.113.7`; `""` once closed. |
| `http_get(url: String) -> Result<(Int, String), String>` | The status and the body of a page. Follows redirections. Needs `--allow-net`. |
| `http_request(method: String, url: String, headers: Map<String, String>, body: String) -> Result<(Int, Map<String, String>, String), String>` | Sends an HTTP request: status, headers and body of the answer. Needs `--allow-net`. |
| `http_read(connection: Connection) -> Result<(String, String, String, Map<String, String>, String), String>` | Reads an HTTP request: method, path, query, headers and body. |
| `http_receive(connection: Connection, folder: String, largest: Int) -> Result<(String, String, String, Map<String, String>, String, List<(String, String, String, Int)>), String>` | As `http_read`, and the files of a form go in `folder`. The last value lists them: field, name given by the visitor, path, size. Needs `--allow-fs`. |
| `http_reply(connection: Connection, status: Int, headers: Map<String, String>, body: String) -> Result<Unit, String>` | Answers an HTTP request and closes the connection. |
| `http_send_file(connection: Connection, status: Int, headers: Map<String, String>, path: String) -> Result<Unit, String>` | Answers with a file of any kind, such as an image, and closes the connection. Needs `--allow-fs`. |
| `url_parse(text: String) -> Result<(String, String, Int, String, String), String>` | The scheme, host, port, path and query of a URL. |
| `url_encode(text: String) -> String` | A text made safe inside a URL: `"a b"` gives `"a%20b"`. |
| `url_decode(text: String) -> Result<String, String>` | The opposite of `url_encode`. |
| `url_query(query: String) -> Map<String, String>` | The values in a query or a form, as in `a=1&b=2`. |

## Concurrency

`start_worker` runs a function on another thread. A worker has values of its own: there is no shared memory and there are no locks, only texts go from one to another. Its function can use no top-level variable (constants, yes) and no C function. A program waits for its workers to end, even after `exit`; one that waits for a message then gets an `Err`. With `brique test`, what they print is not compared.

| Function | What it does |
|---|---|
| `sleep(milliseconds: Int) -> Unit` | Waits. `await sleep(..)` lets the other tasks run. |
| `cancel(task: Task<T>) -> Bool` | Stops a task: it never runs again. `false` if it had already ended. |
| `is_done(task: Task<T>) -> Bool` | Has the task a result? |
| `is_cancelled(task: Task<T>) -> Bool` | Was the task cancelled? |
| `yield_now()` | Lets the other tasks that are ready run. |
| `start_worker(work: fn(Worker) -> Unit) -> Result<Worker, String>` | Runs a function of the program on a thread of its own, with values of its own. `work` is its name, and it is given its end of the link. |
| `send_message(worker: Worker, text: String) -> Result<Unit, String>` | Sends a text to the other side, without waiting. |
| `receive_message(worker: Worker) -> Result<String, String>` | Waits for the next text from the other side; an `Err` once none can come. |
| `wait_worker(worker: Worker) -> Result<Unit, String>` | Says that nothing more will be sent, and waits for the worker to end: an `Err` if it failed. |

## System

| Function | What it does |
|---|---|
| `args() -> List<String>` | The arguments given to the program. |
| `env_var(name: String) -> Option<String>` | An environment variable. Needs `--allow-env`. |
| `run_command(program: String, arguments: List<String>) -> Result<(Int, String, String), String>` | Runs a program and waits: its exit code, output and errors. Needs `--allow-run`. |
| `run_command_input(program: String, arguments: List<String>, input: String) -> Result<(Int, String, String), String>` | As `run_command`, giving the program this text to read. Needs `--allow-run`. |
| `start_command(program: String, arguments: List<String>) -> Result<Process, String>` | Starts a program and goes on without waiting for it. Needs `--allow-run`. |
| `write_input(process: Process, text: String) -> Result<Unit, String>` | Gives a running program this text to read. |
| `close_input(process: Process) -> Unit` | Tells a running program that there is nothing more to read. |
| `read_output(process: Process) -> Result<String, String>` | Waits for the next line a running program writes; an `Err` once there is none. |
| `wait_command(process: Process) -> Result<(Int, String, String), String>` | Closes the input and waits for the end: the exit code, and the output and errors not read yet. |
| `kill_command(process: Process) -> Unit` | Stops a running program. |
| `is_running(process: Process) -> Bool` | Is the program still running? |
| `exit(code: Int) -> Unit` | Ends the program with this exit code, from 0 to 255. |
| `os_name() -> String` | `"linux"`, `"macos"`, `"windows"`... |
| `now() -> Int` | The date and time, in milliseconds since 1970. |
| `clock() -> Int` | Milliseconds that never go back, to measure a duration. |
| `format_date(time: Int) -> String` | A date from `now()`, as in `2026-12-31T21:22:00Z` (universal time). |
| `parse_date(text: String) -> Result<Int, String>` | The opposite of `format_date`; the time may be left out. |
| `date_parts(time: Int) -> (Int, Int, Int, Int, Int, Int)` | Year, month, day, hour, minute and second, in universal time. |
| `zone_offset(zone: String, time: Int) -> Result<Int, String>` | Milliseconds that the clocks of a zone such as `Africa/Lubumbashi` are ahead of universal time at that moment. |
| `local_zone() -> String` | The time zone of this computer, or `UTC` if it is not known. |
| `format_date_in(time: Int, zone: String) -> Result<String, String>` | The date and time on the clocks of a zone, as `2027-01-02T08:26:00+02:00`. |

## Data: JSON, SQLite, secrets

| Function | What it does |
|---|---|
| `json_parse(text: String) -> Result<Json, String>` | Reads a JSON text, such as the answer of an online service. |
| `json_text(value: Json) -> String` | Writes JSON on one line. `Float` has no infinity in JSON: it becomes `null`. |
| `json_pretty(value: Json) -> String` | Writes JSON on several lines, for people. |
| `json_get(value: Json, path: String) -> Result<Json, String>` | What is at a path: `"list.0.name"` is the `name` of the first element of `list`. |
| `json_bool(value: Json, path: String) -> Result<Bool, String>` | The `Bool` at a path. |
| `json_int(value: Json, path: String) -> Result<Int, String>` | The `Int` at a path. |
| `json_float(value: Json, path: String) -> Result<Float, String>` | The `Float` at a path; an `Int` is converted. |
| `json_string(value: Json, path: String) -> Result<String, String>` | The text at a path. |
| `json_list(value: Json, path: String) -> Result<List<Json>, String>` | The list at a path. |
| `sqlite_open(path: String) -> Result<Sqlite, String>` | Opens the SQLite database in a file, or makes it; `:memory:` keeps nothing. Needs `--allow-fs`. |
| `sqlite_run(db: Sqlite, sql: String, values: List<Json>) -> Result<Int, String>` | Runs one SQL statement, and gives how many rows changed. Each `?` takes the next value. |
| `sqlite_query(db: Sqlite, sql: String, values: List<Json>) -> Result<List<Map<String, Json>>, String>` | The rows that one SQL statement gives: `row["name"]` is a column. Each `?` takes the next value. |
| `password_hash(password: String) -> Result<String, String>` | What to keep of a password: it cannot be found again from it. Slow on purpose; see `await`. |
| `password_check(password: String, kept: String) -> Result<Bool, String>` | Is it the password for which `password_hash` gave `kept`? |
| `secret_token() -> Result<String, String>` | 64 letters and digits that nobody can guess, for a session or a key. |

