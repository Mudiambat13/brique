//! Semantic types. Shared by the checker and every backend so that no backend
//! can have its own idea of what a type is.

mod num;

pub use num::{Num, NumError, NumFn, Operator, Small};

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    /// 64-bit signed integer with checked arithmetic.
    Int,
    /// IEEE 754 binary64 (`f64`). Written `Float` or `Float64`.
    Float,
    /// 64-bit unsigned integer with checked arithmetic. Written `UInt` or
    /// `UInt64`.
    UInt,
    /// `fn(A, B) -> R`: a closure, or a function used as a value.
    Fn(Vec<Type>, Box<Type>),
    /// `Int8` to `Int32`, `UInt8` to `UInt32`. `Byte` is `UInt8`.
    Small(Small),
    /// IEEE 754 binary32 (`f32`).
    Float32,
    /// A Unicode scalar value.
    Char,
    Bool,
    /// Immutable UTF-8 text.
    String,
    /// The type of statements that produce no value.
    Unit,
    /// `List<T>`: a growable sequence of `T`.
    List(Box<Type>),
    /// `(T1, T2, ...)`: a fixed-size group of two or more values.
    Tuple(Vec<Type>),
    /// A user-declared struct, identified by its (unique) name.
    Struct(String),
    /// A user-declared enum, identified by its (unique) name.
    Enum(String),
    /// A type parameter of a generic declaration, seen while its body is
    /// checked on its own. No backend ever receives one.
    Param(String),
    /// `Map<K, V>`: ordered by key; `K` is `Int`, `String` or `Bool`.
    Map(Box<Type>, Box<Type>),
    /// `Set<T>`: ordered; `T` is `Int`, `String` or `Bool`.
    Set(Box<Type>),
    /// `Task<T>`: a handle to an `async fn` call that will produce a `T`.
    Task(Box<Type>),
    /// `Result<T, E>`: the built-in enum `Ok(T) | Err(E)`.
    Result(Box<Type>, Box<Type>),
    /// `Option<T>`: the built-in enum `Some(T) | None`.
    Option(Box<Type>),
    /// A user-declared trait used as a type: a value of any type that
    /// implements it, identified by the trait's (unique) name.
    Trait(String),
    /// Something open on the network, which only library functions give.
    Socket(SocketKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SocketKind {
    Connection,
    Listener,
    Udp,
    /// Not on the network, but open as the others.
    Sqlite,
    /// A running program.
    Process,
    /// A link with a worker.
    Worker,
}

impl SocketKind {
    pub const ALL: [SocketKind; 6] = [
        SocketKind::Connection,
        SocketKind::Listener,
        SocketKind::Udp,
        SocketKind::Sqlite,
        SocketKind::Process,
        SocketKind::Worker,
    ];

    /// The name of its type in source code.
    pub fn name(self) -> &'static str {
        match self {
            SocketKind::Connection => "Connection",
            SocketKind::Listener => "Listener",
            SocketKind::Udp => "UdpSocket",
            SocketKind::Sqlite => "Sqlite",
            SocketKind::Process => "Process",
            SocketKind::Worker => "Worker",
        }
    }

    /// A type of yours with the same name comes first, so this is asked last.
    pub fn from_name(name: &str) -> Option<SocketKind> {
        SocketKind::ALL.into_iter().find(|k| k.name() == name)
    }
}

impl Type {
    /// Resolve a written type name. `None` means the name is not a type
    /// available in this version.
    pub fn from_name(name: &str) -> Option<Type> {
        match name {
            "Int" | "Int64" => Some(Type::Int),
            "UInt" | "UInt64" => Some(Type::UInt),
            "Float32" => Some(Type::Float32),
            "Char" => Some(Type::Char),
            "Byte" => Some(Type::Small(Small::U8)),
            "Float" | "Float64" => Some(Type::Float),
            "Bool" => Some(Type::Bool),
            "String" => Some(Type::String),
            "Unit" => Some(Type::Unit),
            _ => Small::ALL
                .into_iter()
                .find(|s| s.name() == name)
                .map(Type::Small),
        }
    }

    /// Names that the language design defines but this version lacks.
    pub fn is_planned(name: &str) -> bool {
        name == "Array"
    }
}

impl Type {
    /// Can a value of this type be stored in a variable, list or tuple?
    /// (`Unit` is the absence of a value.)
    /// Can this type be a map key or set element?
    pub fn is_key(&self) -> bool {
        matches!(
            self,
            Type::Int | Type::Small(_) | Type::UInt | Type::Char | Type::String | Type::Bool
        )
    }

    pub fn is_value(&self) -> bool {
        *self != Type::Unit
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Int => f.write_str("Int"),
            Type::Float => f.write_str("Float"),
            Type::UInt => f.write_str("UInt"),
            Type::Small(s) => f.write_str(s.name()),
            Type::Socket(k) => f.write_str(k.name()),
            Type::Float32 => f.write_str("Float32"),
            Type::Char => f.write_str("Char"),
            Type::Bool => f.write_str("Bool"),
            Type::String => f.write_str("String"),
            Type::Unit => f.write_str("Unit"),
            Type::List(t) => write!(f, "List<{t}>"),
            Type::Struct(name) | Type::Enum(name) | Type::Trait(name) | Type::Param(name) => {
                f.write_str(name)
            }
            Type::Map(k, v) => write!(f, "Map<{k}, {v}>"),
            Type::Set(t) => write!(f, "Set<{t}>"),
            Type::Task(t) => write!(f, "Task<{t}>"),
            Type::Result(t, e) => write!(f, "Result<{t}, {e}>"),
            Type::Option(t) => write!(f, "Option<{t}>"),
            Type::Fn(params, ret) => {
                f.write_str("fn(")?;
                for (i, t) in params.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{t}")?;
                }
                f.write_str(")")?;
                if **ret != Type::Unit {
                    write!(f, " -> {ret}")?;
                }
                Ok(())
            }
            Type::Tuple(ts) => {
                f.write_str("(")?;
                for (i, t) in ts.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{t}")?;
                }
                f.write_str(")")
            }
        }
    }
}

/// Library functions on strings. They are one family in the bytecode: a single
/// instruction `STR <code>` takes the arguments from the stack and pushes the
/// result. Characters are Unicode scalar values (`char`s), not bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrFn {
    /// `len(String) -> Int`
    Len = 0,
    /// `contains(String, String) -> Bool`
    Contains = 1,
    /// `starts_with(String, String) -> Bool`
    StartsWith = 2,
    /// `ends_with(String, String) -> Bool`
    EndsWith = 3,
    /// `find(String, String) -> Int`: character index of the first match or -1
    Find = 4,
    /// `substr(String, Int, Int) -> String`: start and character count
    Substr = 5,
    /// `to_upper(String) -> String`
    ToUpper = 6,
    /// `to_lower(String) -> String`
    ToLower = 7,
    /// `trim(String) -> String`
    Trim = 8,
    /// `replace(String, String, String) -> String`
    Replace = 9,
    /// `split(String, String) -> List<String>`
    Split = 10,
    /// `join(List<String>, String) -> String`
    Join = 11,
    /// `to_string(Int) -> String`
    IntToStr = 12,
    /// `to_string(Float) -> String`
    FloatToStr = 13,
    /// `to_string(Bool) -> String`
    BoolToStr = 14,
    /// `parse_int(String) -> Result<Int, String>`
    ParseInt = 15,
    /// `is_int(String) -> Bool`
    IsInt = 16,
    /// `chars(String) -> List<Char>`
    Chars = 17,
    /// `bytes(String) -> List<UInt8>` (UTF-8)
    Bytes = 18,
    /// `from_chars(List<Char>) -> String`
    FromChars = 19,
    /// `fixed(Float, Int) -> String`: with this number of decimals
    Fixed = 20,
    /// `pad_left(String, Int, String) -> String`: filled before, up to a width
    PadLeft = 21,
    /// `pad_right(String, Int, String) -> String`: filled after, up to a width
    PadRight = 22,
    /// `repeat(String, Int) -> String`
    Repeat = 23,
}

impl StrFn {
    pub const ALL: [StrFn; 24] = [
        StrFn::Len,
        StrFn::Contains,
        StrFn::StartsWith,
        StrFn::EndsWith,
        StrFn::Find,
        StrFn::Substr,
        StrFn::ToUpper,
        StrFn::ToLower,
        StrFn::Trim,
        StrFn::Replace,
        StrFn::Split,
        StrFn::Join,
        StrFn::IntToStr,
        StrFn::FloatToStr,
        StrFn::BoolToStr,
        StrFn::ParseInt,
        StrFn::IsInt,
        StrFn::Chars,
        StrFn::Bytes,
        StrFn::FromChars,
        StrFn::Fixed,
        StrFn::PadLeft,
        StrFn::PadRight,
        StrFn::Repeat,
    ];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<StrFn> {
        StrFn::ALL.get(usize::from(code)).copied()
    }

    /// Does the function push a `Result` value?
    pub fn returns_result(self) -> bool {
        self == StrFn::ParseInt
    }

    /// Number of operands taken from the stack.
    pub fn arity(self) -> u32 {
        match self {
            StrFn::Len
            | StrFn::ToUpper
            | StrFn::ToLower
            | StrFn::Trim
            | StrFn::IntToStr
            | StrFn::FloatToStr
            | StrFn::BoolToStr
            | StrFn::ParseInt
            | StrFn::IsInt
            | StrFn::Chars
            | StrFn::Bytes
            | StrFn::FromChars => 1,
            StrFn::Contains
            | StrFn::StartsWith
            | StrFn::EndsWith
            | StrFn::Find
            | StrFn::Split
            | StrFn::Join
            | StrFn::Fixed
            | StrFn::Repeat => 2,
            StrFn::Substr | StrFn::Replace | StrFn::PadLeft | StrFn::PadRight => 3,
        }
    }
}

/// Library functions on lists, one bytecode family like [`StrFn`]
/// (`LIST <code>`). Float comparisons use the IEEE total order, so sorting and
/// `min`/`max` are well defined even with NaN.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListFn {
    /// `sort(List<T>) -> List<T>` for `T` = Int, Float, String or Bool
    Sort = 0,
    /// `reverse(List<T>) -> List<T>`
    Reverse = 1,
    /// `sum(List<Int>) -> Int` (overflow is an error)
    SumInt = 2,
    /// `sum(List<Float>) -> Float`
    SumFloat = 3,
    /// `min(List<Int>) -> Int` (empty list is an error)
    MinInt = 4,
    /// `max(List<Int>) -> Int`
    MaxInt = 5,
    /// `min(List<Float>) -> Float`
    MinFloat = 6,
    /// `max(List<Float>) -> Float`
    MaxFloat = 7,
    /// `range(Int, Int) -> List<Int>`: `a..b`, empty when `b <= a`
    Range = 8,
    /// `slice(List<T>, Int, Int) -> List<T>`: start and element count
    Slice = 9,
    /// `sort_by`: a list and the key of each element, in the same order
    SortBy = 10,
    /// `unique(List<T>) -> List<T>`: without the repetitions
    Unique = 11,
    /// `flatten(List<List<T>>) -> List<T>`
    Flatten = 12,
    /// `zip(List<T>, List<U>) -> List<(T, U)>`, as long as the shortest
    Zip = 13,
}

impl ListFn {
    pub const ALL: [ListFn; 14] = [
        ListFn::Sort,
        ListFn::Reverse,
        ListFn::SumInt,
        ListFn::SumFloat,
        ListFn::MinInt,
        ListFn::MaxInt,
        ListFn::MinFloat,
        ListFn::MaxFloat,
        ListFn::Range,
        ListFn::Slice,
        ListFn::SortBy,
        ListFn::Unique,
        ListFn::Flatten,
        ListFn::Zip,
    ];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<ListFn> {
        ListFn::ALL.get(usize::from(code)).copied()
    }

    pub fn arity(self) -> u32 {
        match self {
            ListFn::Range | ListFn::SortBy | ListFn::Zip => 2,
            ListFn::Slice => 3,
            _ => 1,
        }
    }
}

/// The variants of the built-in enum `Json`, with how many values each holds.
pub const JSON_VARIANTS: [(&str, u8); 7] = [
    ("Null", 0),
    ("Bool", 1),
    ("Int", 1),
    ("Float", 1),
    ("Text", 1),
    ("List", 1),
    ("Object", 1),
];

/// Functions about JSON, one bytecode family (`JSON <code> <enum>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum JsonFn {
    /// `json_parse(String) -> Result<Json, String>`
    Parse = 0,
    /// `json_text(Json) -> String`
    Text = 1,
    /// `json_pretty(Json) -> String`, on several lines
    Pretty = 2,
    /// `json_get(Json, String) -> Result<Json, String>`: what is at a path
    Get = 3,
    /// `json_bool(Json, String) -> Result<Bool, String>`
    Bool = 4,
    /// `json_int(Json, String) -> Result<Int, String>`
    Int = 5,
    /// `json_float(Json, String) -> Result<Float, String>`, also from an `Int`
    Float = 6,
    /// `json_string(Json, String) -> Result<String, String>`
    String = 7,
    /// `json_list(Json, String) -> Result<List<Json>, String>`
    List = 8,
    /// `sqlite_query(Sqlite, String, List<Json>) ->
    /// Result<List<Map<String, Json>>, String>`: here because its rows hold `Json`
    SqliteQuery = 9,
    /// `sqlite_run(Sqlite, String, List<Json>) -> Result<Int, String>`: how many
    /// rows changed
    SqliteRun = 10,
}

impl JsonFn {
    pub const ALL: [JsonFn; 11] = [
        JsonFn::Parse,
        JsonFn::Text,
        JsonFn::Pretty,
        JsonFn::Get,
        JsonFn::Bool,
        JsonFn::Int,
        JsonFn::Float,
        JsonFn::String,
        JsonFn::List,
        JsonFn::SqliteQuery,
        JsonFn::SqliteRun,
    ];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<JsonFn> {
        JsonFn::ALL.get(usize::from(code)).copied()
    }

    pub fn arity(self) -> u32 {
        match self {
            JsonFn::Parse | JsonFn::Text | JsonFn::Pretty => 1,
            JsonFn::SqliteQuery | JsonFn::SqliteRun => 3,
            _ => 2,
        }
    }

    /// Does the function push a `Result` value?
    pub fn returns_result(self) -> bool {
        !matches!(self, JsonFn::Text | JsonFn::Pretty)
    }
}

/// What a program asks about a task, one bytecode family (`TASK <code>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskFn {
    /// `cancel(task) -> Bool`: stop it; `false` if it had already ended.
    Cancel = 0,
    /// `is_done(task) -> Bool`: has it a result?
    IsDone = 1,
    /// `is_cancelled(task) -> Bool`
    IsCancelled = 2,
}

impl TaskFn {
    pub const ALL: [TaskFn; 3] = [TaskFn::Cancel, TaskFn::IsDone, TaskFn::IsCancelled];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<TaskFn> {
        TaskFn::ALL.into_iter().find(|f| f.code() == code)
    }

    pub fn name(self) -> &'static str {
        match self {
            TaskFn::Cancel => "cancel",
            TaskFn::IsDone => "is_done",
            TaskFn::IsCancelled => "is_cancelled",
        }
    }
}

/// Math functions, one bytecode family (`MATH <code>`). Floats follow IEEE 754;
/// two-argument `min`/`max` on floats use the IEEE total order like the list
/// versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathFn {
    /// `abs(Int) -> Int` (`abs` of the smallest `Int` is an overflow error)
    AbsInt = 0,
    /// `abs(Float) -> Float`
    AbsFloat = 1,
    /// `sqrt(Float) -> Float` (NaN for negative input)
    Sqrt = 2,
    /// `pow(Float, Float) -> Float`
    Pow = 3,
    /// `floor(Float) -> Float`
    Floor = 4,
    /// `ceil(Float) -> Float`
    Ceil = 5,
    /// `round(Float) -> Float`, halves away from zero
    Round = 6,
    /// `min(Int, Int) -> Int`
    MinInt = 7,
    /// `max(Int, Int) -> Int`
    MaxInt = 8,
    /// `min(Float, Float) -> Float`
    MinFloat = 9,
    /// `max(Float, Float) -> Float`
    MaxFloat = 10,
    /// `sin(Float) -> Float` (radians)
    Sin = 11,
    /// `cos(Float) -> Float`
    Cos = 12,
    /// `tan(Float) -> Float`
    Tan = 13,
    /// `ln(Float) -> Float` (natural logarithm)
    Ln = 14,
    /// `exp(Float) -> Float`
    Exp = 15,
    /// `asin(Float) -> Float`
    Asin = 16,
    /// `acos(Float) -> Float`
    Acos = 17,
    /// `atan(Float) -> Float`
    Atan = 18,
    /// `atan2(Float, Float) -> Float`: the angle of the point `(x, y)`, given as `(y, x)`
    Atan2 = 19,
    /// `log10(Float) -> Float`
    Log10 = 20,
    /// `log2(Float) -> Float`
    Log2 = 21,
}

impl MathFn {
    pub const ALL: [MathFn; 22] = [
        MathFn::AbsInt,
        MathFn::AbsFloat,
        MathFn::Sqrt,
        MathFn::Pow,
        MathFn::Floor,
        MathFn::Ceil,
        MathFn::Round,
        MathFn::MinInt,
        MathFn::MaxInt,
        MathFn::MinFloat,
        MathFn::MaxFloat,
        MathFn::Sin,
        MathFn::Cos,
        MathFn::Tan,
        MathFn::Ln,
        MathFn::Exp,
        MathFn::Asin,
        MathFn::Acos,
        MathFn::Atan,
        MathFn::Atan2,
        MathFn::Log10,
        MathFn::Log2,
    ];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<MathFn> {
        MathFn::ALL.get(usize::from(code)).copied()
    }

    pub fn arity(self) -> u32 {
        match self {
            MathFn::Pow
            | MathFn::Atan2
            | MathFn::MinInt
            | MathFn::MaxInt
            | MathFn::MinFloat
            | MathFn::MaxFloat => 2,
            _ => 1,
        }
    }
}

/// Functions that deal with the system, one bytecode family (`IO <code>`).
/// Operations that can fail return a `Result` whose error is a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IoFn {
    /// `read_line() -> Result<String, String>`: one line of standard input
    /// without its line terminator; `Err` at end of input
    ReadLine = 0,
    /// `read_file(String) -> Result<String, String>` (UTF-8)
    ReadFile = 1,
    /// `write_file(String, String) -> Result<Unit, String>`: creates or
    /// truncates
    WriteFile = 2,
    /// `append_file(String, String) -> Result<Unit, String>`: creates if
    /// missing
    AppendFile = 3,
    /// `file_exists(String) -> Bool`
    FileExists = 4,
    /// `list_dir(String) -> Result<List<String>, String>`: names in a folder, sorted
    ListDir = 5,
    /// `create_dir(String) -> Result<Unit, String>`: a folder, and those above it
    CreateDir = 6,
    /// `remove_file(String) -> Result<Unit, String>`
    RemoveFile = 7,
    /// `remove_dir(String) -> Result<Unit, String>`: an empty folder
    RemoveDir = 8,
    /// `rename(String, String) -> Result<Unit, String>`
    Rename = 9,
    /// `copy_file(String, String) -> Result<Unit, String>`
    CopyFile = 10,
    /// `is_dir(String) -> Bool`
    IsDir = 11,
    /// `file_size(String) -> Result<Int, String>`: in bytes
    FileSize = 12,
    /// `path_join(String, String) -> String`
    PathJoin = 13,
    /// `path_name(String) -> String`: the last part
    PathName = 14,
    /// `path_parent(String) -> String`: all but the last part
    PathParent = 15,
    /// `path_extension(String) -> String`: without the dot
    PathExtension = 16,
    /// `args() -> List<String>`: what follows the program on the command line
    Args = 17,
    /// `env_var(String) -> Option<String>`
    EnvVar = 18,
    /// `run_command(String, List<String>) -> Result<(Int, String, String), String>`: exit code, output, errors
    RunCommand = 19,
    /// `exit(Int)`: ends the program
    Exit = 20,
    /// `os_name() -> String`
    OsName = 21,
    /// `now() -> Int`: milliseconds since 1970
    Now = 22,
    /// `clock() -> Int`: milliseconds, only to measure durations
    Clock = 23,
    /// `sleep(Int)`: milliseconds
    Sleep = 24,
    /// `format_date(Int) -> String`
    FormatDate = 25,
    /// `parse_date(String) -> Result<Int, String>`
    ParseDate = 26,
    /// `date_parts(Int) -> (Int, Int, Int, Int, Int, Int)`
    DateParts = 27,
    /// `random() -> Float`: from 0 up to 1
    Random = 28,
    /// `random_int(Int, Int) -> Int`: from the first up to the second, excluded
    RandomInt = 29,
    /// `tcp_connect(host: String, port: Int) -> Result<Connection, String>`
    TcpConnect = 30,
    /// `tcp_listen(host: String, port: Int) -> Result<Listener, String>`
    TcpListen = 31,
    /// `tcp_accept(listener: Listener) -> Result<Connection, String>`
    TcpAccept = 32,
    /// `tcp_read(connection: Connection) -> Result<String, String>`
    TcpRead = 33,
    /// `tcp_read_line(connection: Connection) -> Result<String, String>`
    TcpReadLine = 34,
    /// `tcp_write(connection: Connection, text: String) -> Result<Unit, String>`
    TcpWrite = 35,
    /// `udp_open(host: String, port: Int) -> Result<UdpSocket, String>`
    UdpOpen = 36,
    /// `udp_send(socket: UdpSocket, host: String, port: Int, text: String) -> Result<Unit, String>`
    UdpSend = 37,
    /// `udp_receive(socket: UdpSocket) -> Result<(String, String, Int), String>`
    UdpReceive = 38,
    /// `close(socket: Socket) -> Unit`
    Close = 39,
    /// `local_port(socket: Socket) -> Int`
    LocalPort = 40,
    /// `set_timeout(socket: Socket, milliseconds: Int) -> Unit`
    SetTimeout = 41,
    /// `http_get(url: String) -> Result<(Int, String), String>`
    HttpGet = 42,
    /// `http_request(method: String, url: String, headers: Map<String, String>, body: String) -> Result<(Int, Map<String, String>, String), String>`
    HttpRequest = 43,
    /// `http_read(connection: Connection) -> Result<(String, String, String, Map<String, String>, String), String>`
    HttpRead = 44,
    /// `http_reply(connection: Connection, status: Int, headers: Map<String, String>, body: String) -> Result<Unit, String>`
    HttpReply = 45,
    /// `url_parse(text: String) -> Result<(String, String, Int, String, String), String>`
    UrlParse = 46,
    /// `url_encode(text: String) -> String`
    UrlEncode = 47,
    /// `url_decode(text: String) -> Result<String, String>`
    UrlDecode = 48,
    /// `url_query(query: String) -> Map<String, String>`
    UrlQuery = 49,
    /// `password_hash(String) -> Result<String, String>`: what to keep of it
    PasswordHash = 50,
    /// `password_check(String, String) -> Result<Bool, String>`
    PasswordCheck = 51,
    /// `secret_token() -> Result<String, String>`: what nobody can guess
    SecretToken = 52,
    /// `http_send_file(Connection, Int, Map<String, String>, String) ->
    /// Result<Unit, String>`
    HttpSendFile = 53,
    /// `sha256(String) -> String`, in hexadecimal
    Sha256 = 54,
    /// `remote_address(Connection) -> String`: who is at the other end
    RemoteAddress = 55,
    /// `sqlite_open(String) -> Result<Sqlite, String>`
    SqliteOpen = 56,
    /// `http_receive(Connection, String, Int) -> Result<(String, String, String,
    /// Map<String, String>, String, List<(String, String, String, Int)>), String>`:
    /// as `http_read`, with the files of a form kept in a folder
    HttpReceive = 57,
    /// `image_clean(String, String) -> Result<(String, Int, Int), String>`
    ImageClean = 58,
    /// `image_resize(String, String, Int) -> Result<(String, Int, Int), String>`
    ImageResize = 59,
    /// `tls_listen(String, Int, String, String) -> Result<Listener, String>`: as
    /// `tcp_listen`, encrypted with this certificate and key (PEM texts)
    TlsListen = 60,
    RunCommandInput = 61,
    StartCommand = 62,
    WriteInput = 63,
    CloseInput = 64,
    ReadOutput = 65,
    WaitCommand = 66,
    KillCommand = 67,
    IsRunning = 68,
    ZoneOffset = 69,
    LocalZone = 70,
    FormatDateIn = 71,
    StartWorker = 72,
    SendMessage = 73,
    ReceiveMessage = 74,
    WaitWorker = 75,
    /// `totp_code(String, Int) -> Result<String, String>`: the six digits of an
    /// authentication application (RFC 6238)
    TotpCode = 76,
}

/// What a program may do only if the person who runs it agrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// `--allow-fs`
    Files,
    /// `--allow-env`
    Env,
    /// `--allow-run`
    Run,
    /// `--allow-net`
    Net,
}

impl IoFn {
    pub const ALL: [IoFn; 77] = [
        IoFn::ReadLine,
        IoFn::ReadFile,
        IoFn::WriteFile,
        IoFn::AppendFile,
        IoFn::FileExists,
        IoFn::ListDir,
        IoFn::CreateDir,
        IoFn::RemoveFile,
        IoFn::RemoveDir,
        IoFn::Rename,
        IoFn::CopyFile,
        IoFn::IsDir,
        IoFn::FileSize,
        IoFn::PathJoin,
        IoFn::PathName,
        IoFn::PathParent,
        IoFn::PathExtension,
        IoFn::Args,
        IoFn::EnvVar,
        IoFn::RunCommand,
        IoFn::Exit,
        IoFn::OsName,
        IoFn::Now,
        IoFn::Clock,
        IoFn::Sleep,
        IoFn::FormatDate,
        IoFn::ParseDate,
        IoFn::DateParts,
        IoFn::Random,
        IoFn::RandomInt,
        IoFn::TcpConnect,
        IoFn::TcpListen,
        IoFn::TcpAccept,
        IoFn::TcpRead,
        IoFn::TcpReadLine,
        IoFn::TcpWrite,
        IoFn::UdpOpen,
        IoFn::UdpSend,
        IoFn::UdpReceive,
        IoFn::Close,
        IoFn::LocalPort,
        IoFn::SetTimeout,
        IoFn::HttpGet,
        IoFn::HttpRequest,
        IoFn::HttpRead,
        IoFn::HttpReply,
        IoFn::UrlParse,
        IoFn::UrlEncode,
        IoFn::UrlDecode,
        IoFn::UrlQuery,
        IoFn::PasswordHash,
        IoFn::PasswordCheck,
        IoFn::SecretToken,
        IoFn::HttpSendFile,
        IoFn::Sha256,
        IoFn::RemoteAddress,
        IoFn::SqliteOpen,
        IoFn::HttpReceive,
        IoFn::ImageClean,
        IoFn::ImageResize,
        IoFn::TlsListen,
        IoFn::RunCommandInput,
        IoFn::StartCommand,
        IoFn::WriteInput,
        IoFn::CloseInput,
        IoFn::ReadOutput,
        IoFn::WaitCommand,
        IoFn::KillCommand,
        IoFn::IsRunning,
        IoFn::ZoneOffset,
        IoFn::LocalZone,
        IoFn::FormatDateIn,
        IoFn::StartWorker,
        IoFn::SendMessage,
        IoFn::ReceiveMessage,
        IoFn::WaitWorker,
        IoFn::TotpCode,
    ];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<IoFn> {
        IoFn::ALL.get(usize::from(code)).copied()
    }

    /// Does the function push a `Result` value?
    pub fn returns_result(self) -> bool {
        matches!(
            self,
            IoFn::ReadLine
                | IoFn::ReadFile
                | IoFn::WriteFile
                | IoFn::AppendFile
                | IoFn::ListDir
                | IoFn::CreateDir
                | IoFn::RemoveFile
                | IoFn::RemoveDir
                | IoFn::Rename
                | IoFn::CopyFile
                | IoFn::FileSize
                | IoFn::RunCommand
                | IoFn::RunCommandInput
                | IoFn::StartWorker
                | IoFn::SendMessage
                | IoFn::ReceiveMessage
                | IoFn::WaitWorker
                | IoFn::StartCommand
                | IoFn::WriteInput
                | IoFn::ReadOutput
                | IoFn::WaitCommand
                | IoFn::ZoneOffset
                | IoFn::FormatDateIn
                | IoFn::TcpConnect
                | IoFn::TcpListen
                | IoFn::TlsListen
                | IoFn::TcpAccept
                | IoFn::TcpRead
                | IoFn::TcpReadLine
                | IoFn::TcpWrite
                | IoFn::UdpOpen
                | IoFn::UdpSend
                | IoFn::UdpReceive
                | IoFn::HttpGet
                | IoFn::HttpRequest
                | IoFn::HttpRead
                | IoFn::HttpReply
                | IoFn::UrlParse
                | IoFn::UrlDecode
                | IoFn::PasswordHash
                | IoFn::PasswordCheck
                | IoFn::SecretToken
                | IoFn::HttpSendFile
                | IoFn::ParseDate
                | IoFn::SqliteOpen
                | IoFn::HttpReceive
                | IoFn::ImageClean
                | IoFn::ImageResize
                | IoFn::TotpCode
        )
    }

    /// Does the function push an `Option` value?
    pub fn returns_option(self) -> bool {
        self == IoFn::EnvVar
    }

    pub fn arity(self) -> u32 {
        match self {
            IoFn::ReadLine
            | IoFn::Args
            | IoFn::OsName
            | IoFn::Now
            | IoFn::Clock
            | IoFn::Random
            | IoFn::SecretToken
            | IoFn::LocalZone => 0,
            IoFn::WriteFile
            | IoFn::AppendFile
            | IoFn::Rename
            | IoFn::CopyFile
            | IoFn::PathJoin
            | IoFn::RunCommand
            | IoFn::RandomInt
            | IoFn::StartCommand
            | IoFn::WriteInput
            | IoFn::SendMessage
            | IoFn::ZoneOffset
            | IoFn::FormatDateIn
            | IoFn::TcpConnect
            | IoFn::TcpListen
            | IoFn::TcpWrite
            | IoFn::UdpOpen
            | IoFn::SetTimeout
            | IoFn::ImageClean
            | IoFn::PasswordCheck
            | IoFn::TotpCode => 2,
            IoFn::HttpReceive | IoFn::ImageResize | IoFn::RunCommandInput => 3,
            IoFn::UdpSend
            | IoFn::HttpRequest
            | IoFn::HttpReply
            | IoFn::HttpSendFile
            | IoFn::TlsListen => 4,
            _ => 1,
        }
    }

    /// Can `await` be written before it, to let the other tasks run meanwhile?
    pub fn can_wait(self) -> bool {
        matches!(
            self,
            IoFn::ReadLine
                | IoFn::RunCommand
                | IoFn::RunCommandInput
                | IoFn::WriteInput
                | IoFn::ReadOutput
                | IoFn::WaitCommand
                | IoFn::SendMessage
                | IoFn::ReceiveMessage
                | IoFn::WaitWorker
                | IoFn::Sleep
                | IoFn::TcpConnect
                | IoFn::TcpAccept
                | IoFn::TcpRead
                | IoFn::TcpReadLine
                | IoFn::TcpWrite
                | IoFn::UdpSend
                | IoFn::UdpReceive
                | IoFn::HttpGet
                | IoFn::HttpRequest
                | IoFn::HttpRead
                | IoFn::HttpReply
                | IoFn::HttpSendFile
                | IoFn::HttpReceive
                | IoFn::ImageResize
                | IoFn::PasswordHash
                | IoFn::PasswordCheck
        )
    }

    /// The name in source code.
    pub fn name(self) -> &'static str {
        match self {
            IoFn::ReadLine => "read_line",
            IoFn::ReadFile => "read_file",
            IoFn::WriteFile => "write_file",
            IoFn::AppendFile => "append_file",
            IoFn::FileExists => "file_exists",
            IoFn::ListDir => "list_dir",
            IoFn::CreateDir => "create_dir",
            IoFn::RemoveFile => "remove_file",
            IoFn::RemoveDir => "remove_dir",
            IoFn::Rename => "rename",
            IoFn::CopyFile => "copy_file",
            IoFn::IsDir => "is_dir",
            IoFn::FileSize => "file_size",
            IoFn::PathJoin => "path_join",
            IoFn::PathName => "path_name",
            IoFn::PathParent => "path_parent",
            IoFn::PathExtension => "path_extension",
            IoFn::Args => "args",
            IoFn::EnvVar => "env_var",
            IoFn::RunCommand => "run_command",
            IoFn::Exit => "exit",
            IoFn::OsName => "os_name",
            IoFn::Now => "now",
            IoFn::Clock => "clock",
            IoFn::Sleep => "sleep",
            IoFn::FormatDate => "format_date",
            IoFn::ParseDate => "parse_date",
            IoFn::DateParts => "date_parts",
            IoFn::Random => "random",
            IoFn::RandomInt => "random_int",
            IoFn::TcpConnect => "tcp_connect",
            IoFn::TcpListen => "tcp_listen",
            IoFn::TlsListen => "tls_listen",
            IoFn::StartWorker => "start_worker",
            IoFn::SendMessage => "send_message",
            IoFn::ReceiveMessage => "receive_message",
            IoFn::WaitWorker => "wait_worker",

            IoFn::RunCommandInput => "run_command_input",
            IoFn::StartCommand => "start_command",
            IoFn::WriteInput => "write_input",
            IoFn::CloseInput => "close_input",
            IoFn::ReadOutput => "read_output",
            IoFn::WaitCommand => "wait_command",
            IoFn::KillCommand => "kill_command",
            IoFn::IsRunning => "is_running",
            IoFn::ZoneOffset => "zone_offset",
            IoFn::LocalZone => "local_zone",
            IoFn::FormatDateIn => "format_date_in",

            IoFn::TcpAccept => "tcp_accept",
            IoFn::TcpRead => "tcp_read",
            IoFn::TcpReadLine => "tcp_read_line",
            IoFn::TcpWrite => "tcp_write",
            IoFn::UdpOpen => "udp_open",
            IoFn::UdpSend => "udp_send",
            IoFn::UdpReceive => "udp_receive",
            IoFn::Close => "close",
            IoFn::LocalPort => "local_port",
            IoFn::SetTimeout => "set_timeout",
            IoFn::HttpGet => "http_get",
            IoFn::HttpRequest => "http_request",
            IoFn::HttpRead => "http_read",
            IoFn::HttpReply => "http_reply",
            IoFn::UrlParse => "url_parse",
            IoFn::UrlEncode => "url_encode",
            IoFn::UrlDecode => "url_decode",
            IoFn::UrlQuery => "url_query",
            IoFn::PasswordHash => "password_hash",
            IoFn::PasswordCheck => "password_check",
            IoFn::SecretToken => "secret_token",
            IoFn::HttpSendFile => "http_send_file",
            IoFn::Sha256 => "sha256",
            IoFn::TotpCode => "totp_code",
            IoFn::RemoteAddress => "remote_address",
            IoFn::SqliteOpen => "sqlite_open",
            IoFn::HttpReceive => "http_receive",
            IoFn::ImageClean => "image_clean",
            IoFn::ImageResize => "image_resize",
        }
    }

    pub fn permission(self) -> Option<Permission> {
        match self {
            IoFn::ReadFile
            | IoFn::WriteFile
            | IoFn::AppendFile
            | IoFn::FileExists
            | IoFn::ListDir
            | IoFn::CreateDir
            | IoFn::RemoveFile
            | IoFn::RemoveDir
            | IoFn::Rename
            | IoFn::CopyFile
            | IoFn::IsDir
            | IoFn::FileSize
            // its connection is already a permission for the network
            | IoFn::HttpSendFile
            | IoFn::HttpReceive
            | IoFn::ImageClean
            | IoFn::ImageResize
            // its functions need a database, which only this gives
            | IoFn::SqliteOpen => Some(Permission::Files),
            IoFn::EnvVar => Some(Permission::Env),
            IoFn::RunCommand | IoFn::RunCommandInput | IoFn::StartCommand => Some(Permission::Run),
            // the others need a socket, which only these give
            IoFn::TcpConnect
            | IoFn::TcpListen
            | IoFn::TlsListen
            | IoFn::UdpOpen
            | IoFn::HttpGet
            | IoFn::HttpRequest => Some(Permission::Net),
            _ => None,
        }
    }
}

/// A C type allowed in an `extern fn` declaration. Only scalars: there are no
/// pointers or strings at the FFI boundary yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CType {
    /// 64-bit signed integer (`int64_t`, `long` on 64-bit Unix); Brique `Int`
    Int = 0,
    /// 32-bit signed integer (C `int`), Brique `Int32`
    Int32 = 1,
    /// 64-bit float (`double`); Brique `Float`
    Float = 2,
    /// `void`, only as a return type; Brique `Unit`
    Unit = 3,
}

impl CType {
    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<CType> {
        [CType::Int, CType::Int32, CType::Float, CType::Unit]
            .get(usize::from(code))
            .copied()
    }

    /// The name used in source code.
    pub fn name(self) -> &'static str {
        match self {
            CType::Int => "Int",
            CType::Int32 => "Int32",
            CType::Float => "Float",
            CType::Unit => "Unit",
        }
    }

    pub fn from_name(name: &str) -> Option<CType> {
        [CType::Int, CType::Int32, CType::Float, CType::Unit]
            .into_iter()
            .find(|t| t.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        let small = Small::ALL.map(Type::Small);
        let others = [
            Type::Int,
            Type::Float,
            Type::UInt,
            Type::Float32,
            Type::Char,
            Type::Bool,
            Type::String,
            Type::Unit,
        ];
        for t in small.into_iter().chain(others) {
            assert_eq!(Type::from_name(&t.to_string()), Some(t));
        }
    }

    #[test]
    fn composite_types_display_and_compare() {
        let l = Type::List(Box::new(Type::List(Box::new(Type::Int))));
        assert_eq!(l.to_string(), "List<List<Int>>");
        let t = Type::Tuple(vec![
            Type::Int,
            Type::String,
            Type::List(Box::new(Type::Float)),
        ]);
        assert_eq!(t.to_string(), "(Int, String, List<Float>)");
        assert_ne!(
            Type::List(Box::new(Type::Int)),
            Type::List(Box::new(Type::Float))
        );
        assert_eq!(t.clone(), t);
        assert!(t.is_value());
        assert!(!Type::Unit.is_value());
    }

    #[test]
    fn planned_types_are_not_available_yet() {
        assert_eq!(Type::from_name("Array"), None);
        assert!(Type::is_planned("Array"));
        assert_eq!(Type::from_name("Int64"), Some(Type::Int));
        assert_eq!(Type::from_name("Byte"), Type::from_name("UInt8"));
        assert_eq!(Type::from_name("Float64"), Some(Type::Float));
        assert!(!Type::is_planned("Banana"));
    }

    #[test]
    fn str_fn_codes_round_trip() {
        for (i, f) in StrFn::ALL.iter().enumerate() {
            assert_eq!(usize::from(f.code()), i);
            assert_eq!(StrFn::from_code(f.code()), Some(*f));
            assert!((1..=3).contains(&f.arity()));
        }
        assert_eq!(StrFn::from_code(24), None);
    }

    #[test]
    fn list_fn_codes_round_trip() {
        for (i, f) in ListFn::ALL.iter().enumerate() {
            assert_eq!(usize::from(f.code()), i);
            assert_eq!(ListFn::from_code(f.code()), Some(*f));
        }
        assert_eq!(ListFn::from_code(14), None);
    }

    #[test]
    fn math_fn_codes_round_trip() {
        for (i, f) in MathFn::ALL.iter().enumerate() {
            assert_eq!(usize::from(f.code()), i);
            assert_eq!(MathFn::from_code(f.code()), Some(*f));
        }
        assert_eq!(MathFn::from_code(22), None);
        for (i, f) in JsonFn::ALL.iter().enumerate() {
            assert_eq!(f.code() as usize, i);
            assert_eq!(JsonFn::from_code(f.code()), Some(*f));
        }
        assert_eq!(JsonFn::from_code(11), None);
    }

    #[test]
    fn io_fn_codes_round_trip() {
        for (i, f) in IoFn::ALL.iter().enumerate() {
            assert_eq!(usize::from(f.code()), i);
            assert_eq!(IoFn::from_code(f.code()), Some(*f));
        }
        assert_eq!(IoFn::from_code(77), None);
    }

    #[test]
    fn ctype_codes_and_names_round_trip() {
        for c in 0..4 {
            let t = CType::from_code(c).unwrap();
            assert_eq!(t.code(), c);
            assert_eq!(CType::from_name(t.name()), Some(t));
        }
        assert_eq!(CType::from_code(4), None);
        assert_eq!(CType::from_name("Bool"), None);
    }
}
