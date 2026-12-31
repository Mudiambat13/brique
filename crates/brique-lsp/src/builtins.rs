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
    b("pow", "pow(x: Float, y: Float) -> Float", "`x` to the power `y`."),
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
    b("sleep", "sleep(milliseconds: Int) -> Unit", "Waits."),
    b("format_date", "format_date(time: Int) -> String", "A date from `now()`, as in `2026-12-31T21:22:00Z` (universal time)."),
    b("parse_date", "parse_date(text: String) -> Result<Int, String>", "The opposite of `format_date`; the time may be left out."),
    b("date_parts", "date_parts(time: Int) -> (Int, Int, Int, Int, Int, Int)", "Year, month, day, hour, minute and second, in universal time."),
    b("random", "random() -> Float", "A number from 0 up to 1, 1 excluded. Not for secrets."),
    b("random_int", "random_int(start: Int, end: Int) -> Int", "A whole number from `start` up to `end`, `end` excluded."),
    b("Ok", "Ok(value: T) -> Result<T, E>", "A success."),
    b("Err", "Err(error: E) -> Result<T, E>", "A failure."),
    b("Some", "Some(value: T) -> Option<T>", "A value that is there."),
    b("None", "None", "The absence of a value."),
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
