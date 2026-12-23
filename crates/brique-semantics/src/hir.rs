//! Typed HIR: the checker's output. Names are resolved to local slots, every
//! expression carries its type, and `print(..)` is a dedicated statement.
//! Backends consume this and never re-derive typing decisions.

use brique_ast::{BinaryOp, UnaryOp};
use brique_diagnostics::Span;
use brique_types::Type;

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// Statements of the entry function (`main`, bytecode function 0).
    pub body: Vec<Stmt>,
    /// Number of local slots the entry function needs.
    pub local_count: u32,
    /// User functions in declaration order. `Call { func }` indexes the
    /// bytecode function table, where `main` is 0, so function `i` of this
    /// vector has index `i + 1`.
    pub functions: Vec<Function>,
    /// Struct definitions; `StructNew { def }` indexes this vector.
    pub structs: Vec<StructDef>,
    /// Enum definitions; `EnumNew { def }` indexes this vector.
    pub enums: Vec<EnumDef>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDef {
    pub name: String,
    /// Variant names with their payload sizes.
    pub variants: Vec<(String, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: String,
    /// Parameters occupy local slots `0..arity`.
    pub arity: u32,
    pub local_count: u32,
    pub ret: Type,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Let {
        slot: u32,
        init: Expr,
    },
    /// Assignment to a mutable local. Compound forms (`x += e`) are already
    /// lowered to `x = x + e` by the checker.
    Assign {
        slot: u32,
        value: Expr,
    },
    /// `push(xs, v)`: appends to the list held in a mutable local.
    Push {
        slot: u32,
        value: Expr,
    },
    /// `p.f = v`: replaces field `field` of the struct held in a mutable local.
    SetField {
        slot: u32,
        field: u32,
        value: Expr,
    },
    /// `xs[i] = v`: replaces one element of the list held in a mutable local
    /// (the index is evaluated before the value; out of range is a run-time error).
    SetIndex {
        slot: u32,
        index: Expr,
        value: Expr,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    Loop {
        body: Vec<Stmt>,
    },
    /// Leaves the innermost enclosing loop (checker guarantees one exists).
    Break,
    /// Returns from the enclosing function. `None` only in `Unit` functions.
    Return(Option<Expr>),
    /// Jumps to the next iteration of the innermost enclosing loop.
    Continue,
    /// A nested scope; names are already resolved so it only groups statements.
    Block(Vec<Stmt>),
    Print(Expr),
    /// An expression evaluated for its effects; its value is discarded.
    Expr(Expr),
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Local(u32),
    /// `[a, b]`; the expression's type is `List<T>`.
    List(Vec<Expr>),
    /// `Name { .. }`: one expression per field, in declaration order.
    StructNew {
        def: u32,
        fields: Vec<Expr>,
    },
    /// `Enum::Variant(..)`: payload expressions in order.
    EnumNew {
        def: u32,
        variant: u32,
        fields: Vec<Expr>,
    },
    /// Is the enum value `base` the variant `variant`? (type `Bool`)
    IsVariant {
        base: Box<Expr>,
        variant: u32,
    },
    /// `(a, b)`; two to 255 members.
    Tuple(Vec<Expr>),
    /// `base[index]` on a list; bounds-checked at run time.
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    /// `base.N` on a tuple, or `base.name` on a struct (by position);
    /// `field` is statically in range.
    TupleField {
        base: Box<Expr>,
        field: u32,
    },
    /// Built-in `len(List<T>)`.
    Len(Box<Expr>),
    Call {
        /// Index in the module's function table.
        func: u32,
        args: Vec<Expr>,
    },
    /// Built-in `to_float(Int)` / `to_int(Float)`.
    Convert {
        kind: Conversion,
        operand: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conversion {
    IntToFloat,
    /// Truncates toward zero; fails at run time on NaN or out-of-range values.
    FloatToInt,
}
