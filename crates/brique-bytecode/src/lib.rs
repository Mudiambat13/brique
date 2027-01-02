//! BRIQUE bytecode: instruction set, module model, `.bbc` binary format and
//! verifier. Independent of the AST and the VM.
//!
//! Only a [`VerifiedModule`] can be executed; the only way to obtain one is
//! [`verify`]. Bytes read from disk are untrusted: [`Module::decode`] bounds
//! every length against the remaining input, and [`verify`] checks structure
//! and stack discipline before any instruction runs.

mod format;
mod op;
mod verify;

pub use brique_types::{CType, IoFn, JsonFn, ListFn, MathFn, NumFn, StrFn, TaskFn};
pub use format::{DecodeError, FORMAT_VERSION, MAGIC};
pub use op::{CodeBuilder, DecodeOpError, Op};
pub use verify::{verify, VerifiedModule, VerifyError, MAX_GLOBALS, MAX_LOCALS, MAX_STACK_DEPTH};

/// Constant-pool entry. Integers and booleans are encoded inline in
/// instructions, so only strings live in the pool in this version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Const {
    Str(String),
}

/// Maps a code offset to a source line (for runtime error messages).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineEntry {
    pub offset: u32,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub arity: u32,
    pub local_count: u32,
    pub code: Vec<u8>,
    /// Sorted by `offset`; an entry applies until the next one.
    pub lines: Vec<LineEntry>,
}

impl Function {
    /// Source line of the instruction at `offset`, if known.
    pub fn line_for(&self, offset: usize) -> Option<u32> {
        let offset = u32::try_from(offset).ok()?;
        let idx = self.lines.partition_point(|e| e.offset <= offset);
        idx.checked_sub(1).map(|i| self.lines[i].line)
    }
}

/// A user-declared struct: its name and field names (1..=255 fields). The VM
/// needs the names only to print values; field access is by position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<String>,
}

/// A user-declared enum: its name and variants (name and payload arity).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumDef {
    pub name: String,
    pub variants: Vec<VariantDef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantDef {
    pub name: String,
    /// Number of payload values (0..=255).
    pub arity: u8,
}

/// Most fields a struct (or members a tuple) may have.
pub const MAX_FIELDS: usize = 255;

/// A foreign (C) function declared with `extern fn`. Called with `CALL_EXTERN`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternDef {
    /// Library to load (`None`: the running process, which covers libc).
    pub lib: Option<String>,
    pub name: String,
    pub params: Vec<CType>,
    pub ret: CType,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Module {
    /// Number of global slots (top-level variables that functions use).
    pub global_count: u32,
    pub constants: Vec<Const>,
    pub externs: Vec<ExternDef>,
    pub structs: Vec<StructDef>,
    pub enums: Vec<EnumDef>,
    /// Function 0 is the entry point (`main`, arity 0).
    pub functions: Vec<Function>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_lookup() {
        let f = Function {
            name: "main".into(),
            arity: 0,
            local_count: 0,
            code: vec![],
            lines: vec![
                LineEntry { offset: 0, line: 1 },
                LineEntry {
                    offset: 10,
                    line: 3,
                },
            ],
        };
        assert_eq!(f.line_for(0), Some(1));
        assert_eq!(f.line_for(9), Some(1));
        assert_eq!(f.line_for(10), Some(3));
        assert_eq!(f.line_for(500), Some(3));
        let empty = Function { lines: vec![], ..f };
        assert_eq!(empty.line_for(0), None);
    }
}
