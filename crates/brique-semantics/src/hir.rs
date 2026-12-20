//! Typed HIR: the checker's output. Names are resolved to local slots, every
//! expression carries its type, and `print(..)` is a dedicated statement.
//! Backends consume this and never re-derive typing decisions.

use brique_ast::{BinaryOp, UnaryOp};
use brique_diagnostics::Span;
use brique_types::Type;

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub body: Vec<Stmt>,
    /// Number of local slots the entry function needs.
    pub local_count: u32,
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
    Bool(bool),
    Str(String),
    Local(u32),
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
