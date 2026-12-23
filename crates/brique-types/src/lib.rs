//! Semantic types. Shared by the checker and every backend so that no backend
//! can have its own idea of what a type is.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    /// 64-bit signed integer with checked arithmetic.
    Int,
    /// IEEE 754 binary64 (`f64`). Written `Float` or `Float64`.
    Float,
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
    /// `Map<K, V>`: ordered by key; `K` is `Int`, `String` or `Bool`.
    Map(Box<Type>, Box<Type>),
    /// `Set<T>`: ordered; `T` is `Int`, `String` or `Bool`.
    Set(Box<Type>),
}

impl Type {
    /// Resolve a written type name. `None` means the name is not a type
    /// available in this version.
    pub fn from_name(name: &str) -> Option<Type> {
        match name {
            "Int" => Some(Type::Int),
            "Float" | "Float64" => Some(Type::Float),
            "Bool" => Some(Type::Bool),
            "String" => Some(Type::String),
            "Unit" => Some(Type::Unit),
            _ => None,
        }
    }

    /// Names that the language design defines but this version lacks.
    pub fn is_planned(name: &str) -> bool {
        matches!(
            name,
            "UInt"
                | "Int8"
                | "Int16"
                | "Int32"
                | "Int64"
                | "UInt8"
                | "UInt16"
                | "UInt32"
                | "UInt64"
                | "Float32"
                | "Char"
                | "Byte"
                | "Array"
                | "Option"
                | "Result"
        )
    }
}

impl Type {
    /// Can a value of this type be stored in a variable, list or tuple?
    /// (`Unit` is the absence of a value.)
    /// Can this type be a map key or set element?
    pub fn is_key(&self) -> bool {
        matches!(self, Type::Int | Type::String | Type::Bool)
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
            Type::Bool => f.write_str("Bool"),
            Type::String => f.write_str("String"),
            Type::Unit => f.write_str("Unit"),
            Type::List(t) => write!(f, "List<{t}>"),
            Type::Struct(name) | Type::Enum(name) => f.write_str(name),
            Type::Map(k, v) => write!(f, "Map<{k}, {v}>"),
            Type::Set(t) => write!(f, "Set<{t}>"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for t in [Type::Int, Type::Float, Type::Bool, Type::String, Type::Unit] {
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
        assert_eq!(Type::from_name("Float32"), None);
        assert!(Type::is_planned("Float32"));
        assert_eq!(Type::from_name("Float64"), Some(Type::Float));
        assert!(!Type::is_planned("Banana"));
    }
}
