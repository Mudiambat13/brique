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
