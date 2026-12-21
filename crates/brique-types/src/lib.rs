//! Semantic types. Shared by the checker and every backend so that no backend
//! can have its own idea of what a type is.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
                | "List"
                | "Map"
                | "Set"
                | "Tuple"
                | "Array"
                | "Option"
                | "Result"
        )
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Type::Int => "Int",
            Type::Float => "Float",
            Type::Bool => "Bool",
            Type::String => "String",
            Type::Unit => "Unit",
        })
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
    fn planned_types_are_not_available_yet() {
        assert_eq!(Type::from_name("Float32"), None);
        assert!(Type::is_planned("Float32"));
        assert_eq!(Type::from_name("Float64"), Some(Type::Float));
        assert!(!Type::is_planned("Banana"));
    }
}
