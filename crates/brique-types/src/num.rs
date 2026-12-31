//! The numeric types other than `Int` and `Float`, and `Char`: what their
//! operations give. The VM, compiled programs and the computation of constants
//! all use [`NumFn::apply`], so they cannot disagree.

use crate::Type;

/// Integer types smaller than `Int`. Their values are held as an `Int`; each
/// operation is done on `Int`, then its result is checked with [`NumFn::Fit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Small {
    I8,
    I16,
    I32,
    U8,
    U16,
    U32,
}

impl Small {
    pub const ALL: [Small; 6] = [
        Small::I8,
        Small::I16,
        Small::I32,
        Small::U8,
        Small::U16,
        Small::U32,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Small::I8 => "Int8",
            Small::I16 => "Int16",
            Small::I32 => "Int32",
            Small::U8 => "UInt8",
            Small::U16 => "UInt16",
            Small::U32 => "UInt32",
        }
    }

    /// The smallest and the largest value.
    pub fn range(self) -> (i64, i64) {
        match self {
            Small::I8 => (i8::MIN.into(), i8::MAX.into()),
            Small::I16 => (i16::MIN.into(), i16::MAX.into()),
            Small::I32 => (i32::MIN.into(), i32::MAX.into()),
            Small::U8 => (0, u8::MAX.into()),
            Small::U16 => (0, u16::MAX.into()),
            Small::U32 => (0, u32::MAX.into()),
        }
    }

    pub fn holds(self, n: i64) -> bool {
        let (low, high) = self.range();
        (low..=high).contains(&n)
    }

    pub fn is_signed(self) -> bool {
        self.range().0 < 0
    }
}

/// The operators that these types share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operator {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Operator {
    const ALL: [Operator; 9] = [
        Operator::Add,
        Operator::Sub,
        Operator::Mul,
        Operator::Div,
        Operator::Rem,
        Operator::Lt,
        Operator::Le,
        Operator::Gt,
        Operator::Ge,
    ];

    pub fn is_comparison(self) -> bool {
        self as u8 >= Operator::Lt as u8
    }

    fn compare<T: PartialOrd>(self, a: T, b: T) -> Num {
        Num::Bool(match self {
            Operator::Lt => a < b,
            Operator::Le => a <= b,
            Operator::Gt => a > b,
            _ => a >= b,
        })
    }
}

/// A function of one bytecode family (`NUM <code>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NumFn {
    /// Check that an `Int` is in the range of a smaller type.
    Fit(Small),
    IntToUInt,
    UIntToInt,
    UIntToFloat,
    /// Truncates toward zero.
    FloatToUInt,
    /// Rounds to the nearest.
    FloatToFloat32,
    Float32ToFloat,
    CharToInt,
    IntToChar,
    NegFloat32,
    UInt(Operator),
    Float32(Operator),
    /// Only comparisons.
    Char(Operator),
}

/// A value these functions work on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Num {
    Int(i64),
    UInt(u64),
    Float(f64),
    Float32(f32),
    Bool(bool),
    Char(char),
}

/// Why there is no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NumError {
    /// The result is out of range.
    Overflow(String),
    DivisionByZero(&'static str),
    /// A conversion of a value that has no equivalent.
    Conversion(String),
    /// Arguments of other types: impossible in checked programs.
    Mismatch,
}

impl NumError {
    pub fn message(&self) -> String {
        match self {
            NumError::Overflow(m) | NumError::Conversion(m) => m.clone(),
            NumError::DivisionByZero(what) => format!("{what} by zero"),
            NumError::Mismatch => "operands of the wrong type".to_string(),
        }
    }
}

impl NumFn {
    pub fn all() -> impl Iterator<Item = NumFn> {
        let plain = [
            NumFn::IntToUInt,
            NumFn::UIntToInt,
            NumFn::UIntToFloat,
            NumFn::FloatToUInt,
            NumFn::FloatToFloat32,
            NumFn::Float32ToFloat,
            NumFn::CharToInt,
            NumFn::IntToChar,
            NumFn::NegFloat32,
        ];
        Small::ALL
            .into_iter()
            .map(NumFn::Fit)
            .chain(plain)
            .chain(Operator::ALL.into_iter().map(NumFn::UInt))
            .chain(Operator::ALL.into_iter().map(NumFn::Float32))
            .chain(
                Operator::ALL
                    .into_iter()
                    .filter(|o| o.is_comparison())
                    .map(NumFn::Char),
            )
    }

    /// The position in [`NumFn::all`], fixed by the bytecode format.
    pub fn code(self) -> u8 {
        NumFn::all().position(|f| f == self).unwrap_or(0) as u8
    }

    pub fn from_code(code: u8) -> Option<NumFn> {
        NumFn::all().nth(usize::from(code))
    }

    pub fn arity(self) -> u32 {
        match self {
            NumFn::UInt(_) | NumFn::Float32(_) | NumFn::Char(_) => 2,
            _ => 1,
        }
    }

    pub fn apply(self, args: &[Num]) -> Result<Num, NumError> {
        let unfit = |n: String, ty: &str| NumError::Overflow(format!("{n} does not fit in `{ty}`"));
        Ok(match (self, args) {
            (NumFn::Fit(s), [Num::Int(n)]) => {
                if !s.holds(*n) {
                    return Err(unfit(n.to_string(), s.name()));
                }
                Num::Int(*n)
            }
            (NumFn::IntToUInt, [Num::Int(n)]) => {
                Num::UInt(u64::try_from(*n).map_err(|_| unfit(n.to_string(), "UInt"))?)
            }
            (NumFn::UIntToInt, [Num::UInt(n)]) => {
                Num::Int(i64::try_from(*n).map_err(|_| unfit(n.to_string(), "Int"))?)
            }
            (NumFn::UIntToFloat, [Num::UInt(n)]) => Num::Float(*n as f64),
            (NumFn::FloatToUInt, [Num::Float(x)]) => {
                // 2^64 is exactly representable; `-0.9` truncates to 0
                if !(*x > -1.0 && *x < 18_446_744_073_709_551_616.0) {
                    return Err(NumError::Conversion(format!(
                        "cannot convert {x:?} to UInt: not a finite value in range"
                    )));
                }
                Num::UInt(*x as u64)
            }
            (NumFn::FloatToFloat32, [Num::Float(x)]) => Num::Float32(*x as f32),
            (NumFn::Float32ToFloat, [Num::Float32(x)]) => Num::Float(f64::from(*x)),
            (NumFn::CharToInt, [Num::Char(c)]) => Num::Int(i64::from(u32::from(*c))),
            (NumFn::IntToChar, [Num::Int(n)]) => Num::Char(
                u32::try_from(*n)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| {
                        NumError::Conversion(format!("{n} is not the code of a character"))
                    })?,
            ),
            (NumFn::NegFloat32, [Num::Float32(x)]) => Num::Float32(-x),
            (NumFn::UInt(o), [Num::UInt(a), Num::UInt(b)]) => {
                let (result, what) = match o {
                    Operator::Add => (a.checked_add(*b), "addition"),
                    Operator::Sub => (a.checked_sub(*b), "subtraction"),
                    Operator::Mul => (a.checked_mul(*b), "multiplication"),
                    Operator::Div if *b == 0 => return Err(NumError::DivisionByZero("division")),
                    Operator::Rem if *b == 0 => return Err(NumError::DivisionByZero("remainder")),
                    Operator::Div => (Some(a / b), ""),
                    Operator::Rem => (Some(a % b), ""),
                    o => return Ok(o.compare(a, b)),
                };
                Num::UInt(result.ok_or_else(|| {
                    NumError::Overflow(format!("unsigned integer overflow in {what}"))
                })?)
            }
            (NumFn::Float32(o), [Num::Float32(a), Num::Float32(b)]) => Num::Float32(match o {
                Operator::Add => a + b,
                Operator::Sub => a - b,
                Operator::Mul => a * b,
                Operator::Div => a / b,
                Operator::Rem => a % b,
                o => return Ok(o.compare(a, b)),
            }),
            (NumFn::Char(o), [Num::Char(a), Num::Char(b)]) => o.compare(a, b),
            _ => return Err(NumError::Mismatch),
        })
    }
}

impl Type {
    /// `Int`, and the integers that are held as one.
    pub fn is_int_like(&self) -> bool {
        matches!(self, Type::Int | Type::Small(_))
    }

    /// The name after `to_` in the function that converts to this type, or
    /// back: `to_uint8` gives a `UInt8`.
    pub fn from_conversion(function: &str) -> Option<Type> {
        Some(match function.strip_prefix("to_")? {
            "int" | "int64" => Type::Int,
            "uint" | "uint64" => Type::UInt,
            "float" | "float64" => Type::Float,
            "float32" => Type::Float32,
            "char" => Type::Char,
            "byte" => Type::Small(Small::U8),
            name => Type::Small(
                Small::ALL
                    .into_iter()
                    .find(|s| s.name().to_lowercase() == name)?,
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip() {
        let all: Vec<NumFn> = NumFn::all().collect();
        assert_eq!(all.len(), 37);
        for (i, f) in all.iter().enumerate() {
            assert_eq!(usize::from(f.code()), i);
            assert_eq!(NumFn::from_code(f.code()), Some(*f));
        }
        assert_eq!(NumFn::from_code(37), None);
        // the format fixes them
        assert_eq!(NumFn::IntToUInt.code(), 6);
        assert_eq!(NumFn::UInt(Operator::Add).code(), 15);
        assert_eq!(NumFn::Char(Operator::Ge).code(), 36);
    }

    #[test]
    fn limits() {
        use Num::*;
        let fit = |s, n| NumFn::Fit(s).apply(&[Int(n)]).is_ok();
        assert!(fit(Small::I8, -128) && !fit(Small::I8, 128) && !fit(Small::I8, -129));
        assert!(fit(Small::U32, 4_294_967_295) && !fit(Small::U32, -1));
        let u = |o, a, b| NumFn::UInt(o).apply(&[UInt(a), UInt(b)]);
        assert_eq!(u(Operator::Add, u64::MAX - 1, 1), Ok(UInt(u64::MAX)));
        assert!(u(Operator::Add, u64::MAX, 1).is_err());
        assert!(u(Operator::Sub, 0, 1).is_err());
        assert_eq!(u(Operator::Gt, u64::MAX, 1), Ok(Bool(true)));
        assert_eq!(
            u(Operator::Rem, 5, 0),
            Err(NumError::DivisionByZero("remainder"))
        );
        let to = |x| NumFn::FloatToUInt.apply(&[Float(x)]);
        assert_eq!(to(-0.9), Ok(UInt(0)));
        assert_eq!(
            to(18_446_744_073_709_549_568.0),
            Ok(UInt(18_446_744_073_709_549_568))
        );
        for bad in [-1.0, 18_446_744_073_709_551_616.0, f64::NAN, f64::INFINITY] {
            assert!(to(bad).is_err(), "{bad}");
        }
        let c = |n| NumFn::IntToChar.apply(&[Int(n)]);
        assert_eq!(c(233), Ok(Char('é')));
        for bad in [-1, 0xD800, 0x11_0000, i64::MAX] {
            assert!(c(bad).is_err(), "{bad}");
        }
        assert_eq!(NumFn::CharToInt.apply(&[Int(1)]), Err(NumError::Mismatch));
    }

    #[test]
    fn conversion_names() {
        assert_eq!(
            Type::from_conversion("to_uint16"),
            Some(Type::Small(Small::U16))
        );
        assert_eq!(
            Type::from_conversion("to_byte"),
            Some(Type::Small(Small::U8))
        );
        assert_eq!(Type::from_conversion("to_string"), None);
        assert_eq!(Type::from_conversion("int"), None);
    }
}
