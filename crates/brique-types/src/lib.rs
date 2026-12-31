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
}

impl StrFn {
    pub const ALL: [StrFn; 20] = [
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
            | StrFn::Join => 2,
            StrFn::Substr | StrFn::Replace => 3,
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
}

impl ListFn {
    pub const ALL: [ListFn; 10] = [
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
    ];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<ListFn> {
        ListFn::ALL.get(usize::from(code)).copied()
    }

    pub fn arity(self) -> u32 {
        match self {
            ListFn::Range => 2,
            ListFn::Slice => 3,
            _ => 1,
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
}

impl MathFn {
    pub const ALL: [MathFn; 16] = [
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
    ];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<MathFn> {
        MathFn::ALL.get(usize::from(code)).copied()
    }

    pub fn arity(self) -> u32 {
        match self {
            MathFn::Pow | MathFn::MinInt | MathFn::MaxInt | MathFn::MinFloat | MathFn::MaxFloat => {
                2
            }
            _ => 1,
        }
    }
}

/// Input/output functions, one bytecode family (`IO <code>`). Operations that
/// can fail return a `Result` whose error is a message.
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
}

impl IoFn {
    pub const ALL: [IoFn; 5] = [
        IoFn::ReadLine,
        IoFn::ReadFile,
        IoFn::WriteFile,
        IoFn::AppendFile,
        IoFn::FileExists,
    ];

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Option<IoFn> {
        IoFn::ALL.get(usize::from(code)).copied()
    }

    /// Does the function push a `Result` value?
    pub fn returns_result(self) -> bool {
        self != IoFn::FileExists
    }

    pub fn arity(self) -> u32 {
        match self {
            IoFn::ReadLine => 0,
            IoFn::ReadFile | IoFn::FileExists => 1,
            IoFn::WriteFile | IoFn::AppendFile => 2,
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
        assert_eq!(StrFn::from_code(20), None);
    }

    #[test]
    fn list_fn_codes_round_trip() {
        for (i, f) in ListFn::ALL.iter().enumerate() {
            assert_eq!(usize::from(f.code()), i);
            assert_eq!(ListFn::from_code(f.code()), Some(*f));
        }
        assert_eq!(ListFn::from_code(10), None);
    }

    #[test]
    fn math_fn_codes_round_trip() {
        for (i, f) in MathFn::ALL.iter().enumerate() {
            assert_eq!(usize::from(f.code()), i);
            assert_eq!(MathFn::from_code(f.code()), Some(*f));
        }
        assert_eq!(MathFn::from_code(16), None);
    }

    #[test]
    fn io_fn_codes_round_trip() {
        for (i, f) in IoFn::ALL.iter().enumerate() {
            assert_eq!(usize::from(f.code()), i);
            assert_eq!(IoFn::from_code(f.code()), Some(*f));
        }
        assert_eq!(IoFn::from_code(5), None);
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
