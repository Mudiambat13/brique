//! The built-in functions and types, as shown by an editor.

pub struct Builtin {
    pub name: &'static str,
    /// Several lines when it accepts several kinds of values.
    pub signature: &'static str,
    pub doc: &'static str,
}

const fn b(name: &'static str, signature: &'static str, doc: &'static str) -> Builtin {
    Builtin {
        name,
        signature,
        doc,
    }
}

/// The variants of the built-in enum `Json`.
pub const JSON: &[Builtin] = &[
    b("Null", "Json::Null", "`null` in JSON."),
    b("Bool", "Json::Bool(Bool)", "`true` or `false`."),
    b(
        "Int",
        "Json::Int(Int)",
        "A whole number that fits in an `Int`.",
    ),
    b("Float", "Json::Float(Float)", "Any other number."),
    b("Text", "Json::Text(String)", "A text."),
    b("List", "Json::List(List<Json>)", "A list."),
    b("Object", "Json::Object(Map<String, Json>)", "Named values."),
];

pub fn find(name: &str) -> Option<&'static Builtin> {
    FUNCTIONS.iter().chain(TYPES).find(|f| f.name == name)
}

pub const FUNCTIONS: &[Builtin] = &[
    b("print", "print(value)", "Writes a value and a line feed."),
    b(
        "assert",
        "assert(condition: Bool)\nassert(condition: Bool, \"message\")",
        "Stops the program if the condition is false.",
    ),
    b(
        "len",
        "len(value) -> Int",
        "Number of elements of a list, map or set, or of characters of a text.",
    ),
    b(
        "push",
        "push(list: List<T>, value: T)",
        "Appends a value to a `var` list.",
    ),
    b(
        "insert",
        "insert(set: Set<T>, value: T)",
        "Adds a value to a `var` set.",
    ),
    b(
        "remove",
        "remove(map: Map<K, V>, key: K)\nremove(set: Set<T>, value: T)",
        "Removes a key or an element, if it is there.",
    ),
    b(
        "contains",
        "contains(collection, value) -> Bool\ncontains(text: String, part: String) -> Bool",
        "Is the element, the key or the text there?",
    ),
    b("keys", "keys(map: Map<K, V>) -> List<K>", "The keys, in order."),
    b(
        "values",
        "values(map: Map<K, V>) -> List<V>",
        "The values, in the order of the keys.",
    ),
    b(
        "map",
        "map(list: List<T>, f: fn(T) -> U) -> List<U>",
        "The results of `f` for each element.",
    ),
    b(
        "filter",
        "filter(list: List<T>, f: fn(T) -> Bool) -> List<T>",
        "The elements for which `f` is true.",
    ),
    b(
        "fold",
        "fold(list: List<T>, start: A, f: fn(A, T) -> A) -> A",
        "Combines `start` with each element in turn.",
    ),
    b(
        "any",
        "any(list: List<T>, f: fn(T) -> Bool) -> Bool",
        "Is `f` true for one element? Stops at the first.",
    ),
    b(
        "all",
        "all(list: List<T>, f: fn(T) -> Bool) -> Bool",
        "Is `f` true for every element? Stops at the first that is not.",
    ),
    b(
        "count",
        "count(list: List<T>, f: fn(T) -> Bool) -> Int",
        "How many elements `f` is true for.",
    ),
    b(
        "position",
        "position(list: List<T>, f: fn(T) -> Bool) -> Option<Int>",
        "The index of the first element `f` is true for.",
    ),
    b(
        "first_where",
        "first_where(list: List<T>, f: fn(T) -> Bool) -> Option<T>",
        "The first element `f` is true for.",
    ),
    b(
        "sort_by",
        "sort_by(list: List<T>, key: fn(T) -> K) -> List<T>",
        "A copy sorted by the key of each element; equal keys keep their order.",
    ),
    b(
        "unique",
        "unique(list: List<T>) -> List<T>",
        "A copy without the repetitions; the first of each stays.",
    ),
    b(
        "flatten",
        "flatten(lists: List<List<T>>) -> List<T>",
        "The elements of all the lists, one after the other.",
    ),
    b(
        "zip",
        "zip(first: List<T>, second: List<U>) -> List<(T, U)>",
        "Pairs of elements, as many as the shortest list has.",
    ),
    b(
        "sort",
        "sort(list: List<T>) -> List<T>",
        "A sorted copy of a list of numbers, texts, characters or booleans.",
    ),
    b("reverse", "reverse(list: List<T>) -> List<T>", "A reversed copy."),
    b(
        "sum",
        "sum(list: List<Int>) -> Int\nsum(list: List<Float>) -> Float",
        "The total; 0 when empty.",
    ),
    b(
        "range",
        "range(start: Int, end: Int) -> List<Int>",
        "The integers from `start` up to, but not including, `end`.",
    ),
    b(
        "slice",
        "slice(list: List<T>, start: Int, count: Int) -> List<T>",
        "`count` elements from `start`.",
    ),
    b(
        "min",
        "min(a, b)\nmin(list)",
        "The smallest of two numbers, or of a list of numbers.",
    ),
    b(
        "max",
        "max(a, b)\nmax(list)",
        "The largest of two numbers, or of a list of numbers.",
    ),
    b(
        "abs",
        "abs(x: Int) -> Int\nabs(x: Float) -> Float",
        "The number without its sign.",
    ),
    b("sqrt", "sqrt(x: Float) -> Float", "Square root."),
    b("fixed", "fixed(x: Float, decimals: Int) -> String", "The number with this many decimals, from 0 to 17; an exact half goes to the even digit, as `fixed(2.5, 0)` giving `2`."),
    b("pad_left", "pad_left(text: String, width: Int, fill: String) -> String", "Adds `fill`, one character, before the text up to `width` characters."),
    b("pad_right", "pad_right(text: String, width: Int, fill: String) -> String", "Adds `fill`, one character, after the text up to `width` characters."),
    b("repeat", "repeat(text: String, times: Int) -> String", "The text, this many times."),
    b("tls_listen", "tls_listen(host: String, port: Int, certificate: String, key: String) -> Result<Listener, String>", "As `tcp_listen`, for an `https` server: the certificate and its private key are PEM texts. Needs `--allow-net`."),
    b("run_command_input", "run_command_input(program: String, arguments: List<String>, input: String) -> Result<(Int, String, String), String>", "As `run_command`, giving the program this text to read. Needs `--allow-run`."),
    b("start_command", "start_command(program: String, arguments: List<String>) -> Result<Process, String>", "Starts a program and goes on without waiting for it. Needs `--allow-run`."),
    b("write_input", "write_input(process: Process, text: String) -> Result<Unit, String>", "Gives a running program this text to read."),
    b("close_input", "close_input(process: Process) -> Unit", "Tells a running program that there is nothing more to read."),
    b("read_output", "read_output(process: Process) -> Result<String, String>", "Waits for the next line a running program writes; an `Err` once there is none."),
    b("wait_command", "wait_command(process: Process) -> Result<(Int, String, String), String>", "Closes the input and waits for the end: the exit code, and the output and errors not read yet."),
    b("kill_command", "kill_command(process: Process) -> Unit", "Stops a running program."),
    b("is_running", "is_running(process: Process) -> Bool", "Is the program still running?"),
    b("zone_offset", "zone_offset(zone: String, time: Int) -> Result<Int, String>", "Milliseconds that the clocks of a zone such as `Africa/Lubumbashi` are ahead of universal time at that moment."),
    b("local_zone", "local_zone() -> String", "The time zone of this computer, or `UTC` if it is not known."),
    b("format_date_in", "format_date_in(time: Int, zone: String) -> Result<String, String>", "The date and time on the clocks of a zone, as `2027-01-02T08:26:00+02:00`."),
    b("iter", "iter(list: List<T>) -> Iter<T>", "The elements of a list, one by one, when asked for."),
    b("iter_from", "iter_from(start: Int) -> Iter<Int>", "`start`, `start + 1` and so on without end."),
    b("iter_repeat", "iter_repeat(first: T, then: fn(T) -> T) -> Iter<T>", "`first`, then what the function gives from the value before, without end."),
    b("iter_map", "iter_map(values: Iter<T>, change: fn(T) -> U) -> Iter<U>", "Each value changed, only when it is asked for."),
    b("iter_filter", "iter_filter(values: Iter<T>, keep: fn(T) -> Bool) -> Iter<T>", "The values for which the function is true."),
    b("iter_take", "iter_take(values: Iter<T>, count: Int) -> Iter<T>", "At most `count` values."),
    b("iter_take_while", "iter_take_while(values: Iter<T>, holds: fn(T) -> Bool) -> Iter<T>", "The values until the first for which the function is false."),
    b("iter_skip", "iter_skip(values: Iter<T>, count: Int) -> Iter<T>", "All but the first `count` values."),
    b("iter_next", "iter_next(values: Iter<T>) -> Option<(T, Iter<T>)>", "The first value and what follows it, or `None`."),
    b("iter_list", "iter_list(values: Iter<T>) -> List<T>", "All the values in a list; cut an endless sequence first."),
    b("start_worker", "start_worker(work: fn(Worker) -> Unit) -> Result<Worker, String>", "Runs a function of the program on a thread of its own, with values of its own. `work` is its name, and it is given its end of the link."),
    b("send_message", "send_message(worker: Worker, text: String) -> Result<Unit, String>", "Sends a text to the other side, without waiting."),
    b("receive_message", "receive_message(worker: Worker) -> Result<String, String>", "Waits for the next text from the other side; an `Err` once none can come."),
    b("wait_worker", "wait_worker(worker: Worker) -> Result<Unit, String>", "Says that nothing more will be sent, and waits for the worker to end: an `Err` if it failed."),
    b("pow", "pow(x: Float, y: Float) -> Float", "`x` to the power `y`."),
    b("asin", "asin(x: Float) -> Float", "Angle, in radians, whose sine is `x`."),
    b("acos", "acos(x: Float) -> Float", "Angle, in radians, whose cosine is `x`."),
    b("atan", "atan(x: Float) -> Float", "Angle, in radians, whose tangent is `x`."),
    b("atan2", "atan2(y: Float, x: Float) -> Float", "Angle of the point `(x, y)`, in radians."),
    b("log10", "log10(x: Float) -> Float", "Logarithm in base 10."),
    b("log2", "log2(x: Float) -> Float", "Logarithm in base 2."),
    b("PI", "PI: Float", "The circle constant."),
    b("E", "E: Float", "The base of the natural logarithm."),
    b("INT_MIN", "INT_MIN: Int", "The smallest Int."),
    b("INT_MAX", "INT_MAX: Int", "The largest Int."),
    b("floor", "floor(x: Float) -> Float", "Rounds down."),
    b("ceil", "ceil(x: Float) -> Float", "Rounds up."),
    b(
        "round",
        "round(x: Float) -> Float",
        "Rounds to the nearest integer, halves away from zero.",
    ),
    b("sin", "sin(x: Float) -> Float", "Sine, in radians."),
    b("cos", "cos(x: Float) -> Float", "Cosine, in radians."),
    b("tan", "tan(x: Float) -> Float", "Tangent, in radians."),
    b("ln", "ln(x: Float) -> Float", "Natural logarithm."),
    b("exp", "exp(x: Float) -> Float", "e to the power `x`."),
    b(
        "to_string",
        "to_string(value) -> String",
        "The text of an `Int`, a `Float` or a `Bool`.",
    ),
    b(
        "parse_int",
        "parse_int(text: String) -> Result<Int, String>",
        "Reads a decimal integer.",
    ),
    b(
        "is_int",
        "is_int(text: String) -> Bool",
        "Would `parse_int` succeed?",
    ),
    b(
        "to_int",
        "to_int(value) -> Int",
        "Converts a number, or gives the code of a character. A number that does not fit is a run-time error.",
    ),
    b("to_float", "to_float(value) -> Float", "Converts a number."),
    b("to_float32", "to_float32(value) -> Float32", "Converts a number."),
    b("to_int64", "to_int64(value) -> Int", CONVERTS),
    b("to_float64", "to_float64(value) -> Float", "Converts a number."),
    b("to_uint", "to_uint(value) -> UInt", CONVERTS),
    b("to_uint64", "to_uint64(value) -> UInt", CONVERTS),
    b("to_int8", "to_int8(value) -> Int8", CONVERTS),
    b("to_int16", "to_int16(value) -> Int16", CONVERTS),
    b("to_int32", "to_int32(value) -> Int32", CONVERTS),
    b("to_uint8", "to_uint8(value) -> UInt8", CONVERTS),
    b("to_uint16", "to_uint16(value) -> UInt16", CONVERTS),
    b("to_uint32", "to_uint32(value) -> UInt32", CONVERTS),
    b("to_byte", "to_byte(value) -> UInt8", CONVERTS),
    b(
        "to_char",
        "to_char(code: Int) -> Char",
        "The character with this code, or a run-time error.",
    ),
    b(
        "chars",
        "chars(text: String) -> List<Char>",
        "The characters of a text.",
    ),
    b(
        "from_chars",
        "from_chars(list: List<Char>) -> String",
        "The text made of these characters.",
    ),
    b(
        "bytes",
        "bytes(text: String) -> List<UInt8>",
        "The UTF-8 bytes of a text.",
    ),
    b(
        "starts_with",
        "starts_with(text: String, start: String) -> Bool",
        "Does the text begin with `start`?",
    ),
    b(
        "ends_with",
        "ends_with(text: String, end: String) -> Bool",
        "Does the text end with `end`?",
    ),
    b(
        "find",
        "find(text: String, part: String) -> Int",
        "Position of the first match, or -1.",
    ),
    b(
        "substr",
        "substr(text: String, start: Int, count: Int) -> String",
        "`count` characters from `start`.",
    ),
    b("to_upper", "to_upper(text: String) -> String", "In capitals."),
    b("to_lower", "to_lower(text: String) -> String", "In small letters."),
    b(
        "trim",
        "trim(text: String) -> String",
        "Without the white space at both ends.",
    ),
    b(
        "replace",
        "replace(text: String, from: String, to: String) -> String",
        "Replaces every `from`.",
    ),
    b(
        "split",
        "split(text: String, separator: String) -> List<String>",
        "The parts between separators.",
    ),
    b(
        "join",
        "join(parts: List<String>, separator: String) -> String",
        "The parts with a separator between them.",
    ),
    b(
        "read_line",
        "read_line() -> Result<String, String>",
        "One line of the standard input.",
    ),
    b(
        "read_file",
        "read_file(path: String) -> Result<String, String>",
        "The text of a file. Needs `--allow-fs`.",
    ),
    b(
        "write_file",
        "write_file(path: String, text: String) -> Result<Unit, String>",
        "Creates or replaces a file. Needs `--allow-fs`.",
    ),
    b(
        "append_file",
        "append_file(path: String, text: String) -> Result<Unit, String>",
        "Adds text at the end of a file. Needs `--allow-fs`.",
    ),
    b(
        "file_exists",
        "file_exists(path: String) -> Bool",
        "Is there a file at this path? Needs `--allow-fs`.",
    ),
    b("list_dir", "list_dir(path: String) -> Result<List<String>, String>", "The sorted names of what a folder contains. Needs `--allow-fs`."),
    b("create_dir", "create_dir(path: String) -> Result<Unit, String>", "Makes a folder, and those above it. Needs `--allow-fs`."),
    b("remove_file", "remove_file(path: String) -> Result<Unit, String>", "Deletes a file. Needs `--allow-fs`."),
    b("remove_dir", "remove_dir(path: String) -> Result<Unit, String>", "Deletes an empty folder. Needs `--allow-fs`."),
    b("rename", "rename(from: String, to: String) -> Result<Unit, String>", "Renames or moves a file or folder. Needs `--allow-fs`."),
    b("copy_file", "copy_file(from: String, to: String) -> Result<Unit, String>", "Copies a file. Needs `--allow-fs`."),
    b("is_dir", "is_dir(path: String) -> Bool", "Is there a folder at this path? Needs `--allow-fs`."),
    b("file_size", "file_size(path: String) -> Result<Int, String>", "The size of a file in bytes. Needs `--allow-fs`."),
    b("path_join", "path_join(folder: String, name: String) -> String", "A path inside a folder."),
    b("path_name", "path_name(path: String) -> String", "The last part of a path."),
    b("path_parent", "path_parent(path: String) -> String", "A path without its last part."),
    b("path_extension", "path_extension(path: String) -> String", "What follows the last dot of the name, or `\"\"`."),
    b("args", "args() -> List<String>", "The arguments given to the program."),
    b("env_var", "env_var(name: String) -> Option<String>", "An environment variable. Needs `--allow-env`."),
    b("run_command", "run_command(program: String, arguments: List<String>) -> Result<(Int, String, String), String>", "Runs a program and waits: its exit code, output and errors. Needs `--allow-run`."),
    b("exit", "exit(code: Int) -> Unit", "Ends the program with this exit code, from 0 to 255."),
    b("os_name", "os_name() -> String", "`\"linux\"`, `\"macos\"`, `\"windows\"`..."),
    b("now", "now() -> Int", "The date and time, in milliseconds since 1970."),
    b("clock", "clock() -> Int", "Milliseconds that never go back, to measure a duration."),
    b("sleep", "sleep(milliseconds: Int) -> Unit", "Waits. `await sleep(..)` lets the other tasks run."),
    b("format_date", "format_date(time: Int) -> String", "A date from `now()`, as in `2026-12-31T21:22:00Z` (universal time)."),
    b("parse_date", "parse_date(text: String) -> Result<Int, String>", "The opposite of `format_date`; the time may be left out."),
    b("date_parts", "date_parts(time: Int) -> (Int, Int, Int, Int, Int, Int)", "Year, month, day, hour, minute and second, in universal time."),
    b("random", "random() -> Float", "A number from 0 up to 1, 1 excluded. Not for secrets."),
    b("random_int", "random_int(start: Int, end: Int) -> Int", "A whole number from `start` up to `end`, `end` excluded."),
    b("tcp_connect", "tcp_connect(host: String, port: Int) -> Result<Connection, String>", "Connects to a program that listens. Needs `--allow-net`."),
    b("tcp_listen", "tcp_listen(host: String, port: Int) -> Result<Listener, String>", "Waits for connections on a port; 0 takes a free one. Needs `--allow-net`."),
    b("tcp_accept", "tcp_accept(listener: Listener) -> Result<Connection, String>", "Waits for the next connection."),
    b("tcp_read", "tcp_read(connection: Connection) -> Result<String, String>", "The text that arrived, as soon as there is some."),
    b("tcp_read_line", "tcp_read_line(connection: Connection) -> Result<String, String>", "The next line, without its end."),
    b("tcp_write", "tcp_write(connection: Connection, text: String) -> Result<Unit, String>", "Sends a text."),
    b("udp_open", "udp_open(host: String, port: Int) -> Result<UdpSocket, String>", "A socket for UDP messages; port 0 takes a free one. Needs `--allow-net`."),
    b("udp_send", "udp_send(socket: UdpSocket, host: String, port: Int, text: String) -> Result<Unit, String>", "Sends one UDP message."),
    b("udp_receive", "udp_receive(socket: UdpSocket) -> Result<(String, String, Int), String>", "Waits for a UDP message: its text, and the host and port it comes from."),
    b("close", "close(socket: Socket) -> Unit", "Closes a `Connection`, a `Listener`, a `UdpSocket`, a `Sqlite`, a `Worker` or a `Process`, which is then stopped."),
    b("local_port", "local_port(socket: Socket) -> Int", "The port used on this side; 0 once closed."),
    b("set_timeout", "set_timeout(socket: Socket, milliseconds: Int) -> Unit", "How long to wait for the other side; 0 is without end. It is 30 seconds at first."),
    b("http_get", "http_get(url: String) -> Result<(Int, String), String>", "The status and the body of a page. Follows redirections. Needs `--allow-net`."),
    b("http_request", "http_request(method: String, url: String, headers: Map<String, String>, body: String) -> Result<(Int, Map<String, String>, String), String>", "Sends an HTTP request: status, headers and body of the answer. Needs `--allow-net`."),
    b("http_read", "http_read(connection: Connection) -> Result<(String, String, String, Map<String, String>, String), String>", "Reads an HTTP request: method, path, query, headers and body."),
    b("http_reply", "http_reply(connection: Connection, status: Int, headers: Map<String, String>, body: String) -> Result<Unit, String>", "Answers an HTTP request and closes the connection."),
    b("url_parse", "url_parse(text: String) -> Result<(String, String, Int, String, String), String>", "The scheme, host, port, path and query of a URL."),
    b("url_encode", "url_encode(text: String) -> String", "A text made safe inside a URL: `\"a b\"` gives `\"a%20b\"`."),
    b("url_decode", "url_decode(text: String) -> Result<String, String>", "The opposite of `url_encode`."),
    b("url_query", "url_query(query: String) -> Map<String, String>", "The values in a query or a form, as in `a=1&b=2`."),
    b("http_receive", "http_receive(connection: Connection, folder: String, largest: Int) -> Result<(String, String, String, Map<String, String>, String, List<(String, String, String, Int)>), String>", "As `http_read`, and the files of a form go in `folder`. The last value lists them: field, name given by the visitor, path, size. Needs `--allow-fs`."),
    b("image_clean", "image_clean(from: String, to: String) -> Result<(String, Int, Int), String>", "Copies a JPEG, PNG, GIF or WebP image without what is hidden in it, such as where a photo was taken. Gives its kind, width and height. Needs `--allow-fs`."),
    b("image_resize", "image_resize(from: String, to: String, largest: Int) -> Result<(String, Int, Int), String>", "As `image_clean`, and the copy has at most `largest` points on each side. Gives the kind, width and height of the copy. Needs `--allow-fs`."),
    b("http_send_file", "http_send_file(connection: Connection, status: Int, headers: Map<String, String>, path: String) -> Result<Unit, String>", "Answers with a file of any kind, such as an image, and closes the connection. Needs `--allow-fs`."),
    b("password_hash", "password_hash(password: String) -> Result<String, String>", "What to keep of a password: it cannot be found again from it. Slow on purpose; see `await`."),
    b("password_check", "password_check(password: String, kept: String) -> Result<Bool, String>", "Is it the password for which `password_hash` gave `kept`?"),
    b("totp_code", "totp_code(secret: String, time: Int) -> Result<String, String>", "The six digits of an authentication application at this time (as `now()`), for a key in base 32."),
    b("sha256", "sha256(text: String) -> String", "The SHA-256 of a text, in hexadecimal. Not for passwords: see `password_hash`."),
    b("remote_address", "remote_address(connection: Connection) -> String", "The address of who is at the other end, as `203.0.113.7`; `\"\"` once closed."),
    b("sqlite_open", "sqlite_open(path: String) -> Result<Sqlite, String>", "Opens the SQLite database in a file, or makes it; `:memory:` keeps nothing. Needs `--allow-fs`."),
    b("sqlite_run", "sqlite_run(db: Sqlite, sql: String, values: List<Json>) -> Result<Int, String>", "Runs one SQL statement, and gives how many rows changed. Each `?` takes the next value."),
    b("sqlite_query", "sqlite_query(db: Sqlite, sql: String, values: List<Json>) -> Result<List<Map<String, Json>>, String>", "The rows that one SQL statement gives: `row[\"name\"]` is a column. Each `?` takes the next value."),
    b("secret_token", "secret_token() -> Result<String, String>", "64 letters and digits that nobody can guess, for a session or a key."),
    b("json_parse", "json_parse(text: String) -> Result<Json, String>", "Reads a JSON text, such as the answer of an online service."),
    b("json_text", "json_text(value: Json) -> String", "Writes JSON on one line. `Float` has no infinity in JSON: it becomes `null`."),
    b("json_pretty", "json_pretty(value: Json) -> String", "Writes JSON on several lines, for people."),
    b("json_get", "json_get(value: Json, path: String) -> Result<Json, String>", "What is at a path: `\"list.0.name\"` is the `name` of the first element of `list`."),
    b("json_bool", "json_bool(value: Json, path: String) -> Result<Bool, String>", "The `Bool` at a path."),
    b("json_int", "json_int(value: Json, path: String) -> Result<Int, String>", "The `Int` at a path."),
    b("json_float", "json_float(value: Json, path: String) -> Result<Float, String>", "The `Float` at a path; an `Int` is converted."),
    b("json_string", "json_string(value: Json, path: String) -> Result<String, String>", "The text at a path."),
    b("json_list", "json_list(value: Json, path: String) -> Result<List<Json>, String>", "The list at a path."),
    b("Ok", "Ok(value: T) -> Result<T, E>", "A success."),
    b("Err", "Err(error: E) -> Result<T, E>", "A failure."),
    b("Some", "Some(value: T) -> Option<T>", "A value that is there."),
    b("None", "None", "The absence of a value."),
    b("attempt", "attempt(f: fn() -> T) -> Result<T, String>", "Calls `f`. A run-time error in it, such as an index out of range, gives an `Err` instead of stopping the program."),
    b("is_ok", "is_ok(result: Result<T, E>) -> Bool", "Is it `Ok`?"),
    b("is_err", "is_err(result: Result<T, E>) -> Bool", "Is it `Err`?"),
    b("is_some", "is_some(option: Option<T>) -> Bool", "Is it `Some`?"),
    b("is_none", "is_none(option: Option<T>) -> Bool", "Is it `None`?"),
    b(
        "unwrap",
        "unwrap(result: Result<T, E>) -> T\nunwrap(option: Option<T>) -> T",
        "The value inside; a run-time error when there is none.",
    ),
    b(
        "unwrap_or",
        "unwrap_or(result: Result<T, E>, other: T) -> T\nunwrap_or(option: Option<T>, other: T) -> T",
        "The value inside, or `other` when there is none.",
    ),
    b(
        "cancel",
        "cancel(task: Task<T>) -> Bool",
        "Stops a task: it never runs again. `false` if it had already ended.",
    ),
    b(
        "is_done",
        "is_done(task: Task<T>) -> Bool",
        "Has the task a result?",
    ),
    b(
        "is_cancelled",
        "is_cancelled(task: Task<T>) -> Bool",
        "Was the task cancelled?",
    ),
    b(
        "yield_now",
        "yield_now()",
        "Lets the other tasks that are ready run.",
    ),
];

const CONVERTS: &str = "Converts a number. One that does not fit is a run-time error.";

pub const TYPES: &[Builtin] = &[
    b(
        "Int",
        "Int",
        "Signed 64-bit integer, with checked arithmetic.",
    ),
    b(
        "UInt",
        "UInt",
        "Unsigned 64-bit integer, with checked arithmetic.",
    ),
    b("Int8", "Int8", "Signed 8-bit integer."),
    b("Int16", "Int16", "Signed 16-bit integer."),
    b("Int32", "Int32", "Signed 32-bit integer."),
    b("Int64", "Int64", "Another name of `Int`."),
    b("UInt8", "UInt8", "Unsigned 8-bit integer."),
    b("UInt16", "UInt16", "Unsigned 16-bit integer."),
    b("UInt32", "UInt32", "Unsigned 32-bit integer."),
    b("UInt64", "UInt64", "Another name of `UInt`."),
    b("Byte", "Byte", "Another name of `UInt8`."),
    b("Float", "Float", "IEEE 754 binary64 number."),
    b("Float32", "Float32", "IEEE 754 binary32 number."),
    b("Float64", "Float64", "Another name of `Float`."),
    b("Bool", "Bool", "`true` or `false`."),
    b("Char", "Char", "One Unicode character."),
    b("String", "String", "Immutable UTF-8 text."),
    b("Unit", "Unit", "No value."),
    b("List", "List<T>", "A sequence that can grow."),
    b("Map", "Map<K, V>", "Values by key, ordered by key."),
    b("Set", "Set<T>", "Distinct values, in order."),
    b("Result", "Result<T, E>", "`Ok(T)` or `Err(E)`."),
    b("Option", "Option<T>", "`Some(T)` or `None`."),
    b("Connection", "Connection", "A TCP connection."),
    b("Listener", "Listener", "Waits for TCP connections."),
    b(
        "Json",
        "Json",
        "A JSON value: `Null`, `Bool`, `Int`, `Float`, `Text`, `List` or `Object`.",
    ),
    b("Sqlite", "Sqlite", "An open SQLite database."),
    b("Iter", "Iter<T>", "A lazy sequence: its values are computed when they are asked for. `for x in values` walks through it."),
    b("Worker", "Worker", "The link with a worker: texts go both ways."),
    b("UdpSocket", "UdpSocket", "Sends and receives UDP messages."),
    b(
        "Process",
        "Process",
        "A program started by `start_command`, still running or ended.",
    ),
    b(
        "Task",
        "Task<T>",
        "The handle of an `async` call; `await` gives its `T`.",
    ),
];

pub const KEYWORDS: &[&str] = &[
    "async", "await", "break", "const", "continue", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "import", "in", "let", "loop", "match", "pub", "return", "self", "struct",
    "trait", "true", "var", "while",
];

#[cfg(test)]
mod tests {
    use super::FUNCTIONS;

    /// Every public function has its line in the two library pages.
    #[test]
    fn every_function_is_documented() {
        let pages = [
            include_str!("../../../docs/standard-library.md"),
            include_str!("../../../docs/fr/bibliotheque.md"),
        ];
        for page in pages {
            for f in FUNCTIONS {
                let call = format!("`{}(", f.name);
                let value = format!("`{}:", f.name);
                let variant = ["Ok", "Err", "Some", "None"].contains(&f.name);
                assert!(
                    variant || page.contains(&call) || page.contains(&value),
                    "`{}` is not in the library page",
                    f.name
                );
            }
        }
    }
}
