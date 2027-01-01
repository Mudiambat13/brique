//! Abstract syntax tree. Pure data; depends only on spans.

use brique_diagnostics::Span;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Program {
    /// Top-level function declarations, in source order.
    pub funcs: Vec<FnDecl>,
    /// Top-level struct declarations, in source order.
    pub structs: Vec<StructDecl>,
    /// Top-level enum declarations, in source order.
    pub enums: Vec<EnumDecl>,
    /// Top-level statements: the program's entry code (`main`).
    pub stmts: Vec<Stmt>,
    /// `import` declarations of every module.
    pub imports: Vec<ImportDecl>,
    /// Top-level `const` declarations, in source order.
    pub consts: Vec<ConstDecl>,
    /// `trait` declarations, in source order.
    pub traits: Vec<TraitDecl>,
    /// `impl Trait for Type` blocks, in source order.
    pub impls: Vec<TraitImpl>,
}

/// `trait Name { fn method(self, ..) .. }`
#[derive(Debug, Clone, PartialEq)]
pub struct TraitDecl {
    pub public: bool,
    pub name: Ident,
    pub methods: Vec<TraitMethod>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraitMethod {
    /// Named `Trait.method`; `owner` is the trait, and so is the type of
    /// `self`. The body is empty when `has_body` is false.
    pub decl: FnDecl,
    /// `true` for a default method.
    pub has_body: bool,
}

/// `impl Trait for Type { .. }`
#[derive(Debug, Clone, PartialEq)]
pub struct TraitImpl {
    /// The trait as written, possibly `alias::Name`.
    pub trait_name: Ident,
    pub owner: Ident,
    /// Named `Type.method`, with `owner` set, like the functions of an
    /// inherent `impl` block.
    pub methods: Vec<FnDecl>,
    /// The module the block is in (`""` for the entry file).
    pub module: String,
    pub span: Span,
}

/// `const NAME: Type = expression;` — a value computed by the compiler.
#[derive(Debug, Clone, PartialEq)]
pub struct ConstDecl {
    pub public: bool,
    pub name: Ident,
    pub ty: Option<TypeRef>,
    pub value: Expr,
    pub span: Span,
}

/// `import a::b;` — module `a::b` is loaded from `a/b.bq` and used as `b::name`.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportDecl {
    /// The module containing the import (`""` for the entry file).
    pub module: String,
    pub path: Vec<Ident>,
    /// The module it leads to, when that is not the written path (a package).
    pub resolved: Option<String>,
    pub span: Span,
}

impl ImportDecl {
    /// Dotted-by-`::` module name, e.g. `a::b`.
    pub fn target(&self) -> String {
        self.resolved.clone().unwrap_or_else(|| self.written())
    }

    /// The path as it is written.
    pub fn written(&self) -> String {
        self.path
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>()
            .join("::")
    }

    /// The name used to refer to the module: its last segment.
    pub fn alias(&self) -> &str {
        self.path.last().map_or("", |i| i.name.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: Ident,
    pub ty: TypeRef,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDecl {
    pub public: bool,
    pub name: Ident,
    /// `<A, B>`; empty for an ordinary struct.
    pub type_params: Vec<TypeParam>,
    pub fields: Vec<Param>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    pub public: bool,
    pub name: Ident,
    /// `<T>`; empty for an ordinary enum.
    pub type_params: Vec<TypeParam>,
    pub variants: Vec<VariantDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VariantDecl {
    pub name: Ident,
    /// Payload types; empty for a unit variant.
    pub payload: Vec<TypeRef>,
}

/// An arm of a `match` expression: `p1 | p2 => value`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExprArm {
    pub pats: Vec<Pattern>,
    pub body: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    /// Alternatives `p1 | p2`; one entry when there is no `|`.
    pub pats: Vec<Pattern>,
    pub body: Block,
    pub span: Span,
}

/// `Enum::Variant`, boxed inside nodes to keep them small.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantPath {
    pub enum_name: Ident,
    pub variant: Ident,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub kind: PatKind,
    pub span: Span,
}

/// A struct pattern; `fields` holds `(name, Some(pattern))` for `f: p` and
/// `(name, None)` for the shorthand `f` (which binds a variable `f`).
#[derive(Debug, Clone, PartialEq)]
pub struct StructPat {
    pub name: Ident,
    pub fields: Vec<(Ident, Option<Pattern>)>,
    /// `..` was written: unmentioned fields are ignored.
    pub rest: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatKind {
    /// `_`
    Wild,
    /// A name that binds the matched value.
    Bind(String),
    Int(i64),
    Char(char),
    Bool(bool),
    Str(String),
    /// `(p1, p2, ...)`
    Tuple(Vec<Pattern>),
    /// `Name { f: p, g, .. }`
    Struct(Box<StructPat>),
    /// `Enum::Variant` or `Enum::Variant(p1, ...)`. The parser also produces
    /// it for `Ok(p)` and `Err(p)`, with `Result` as the enum name.
    Variant {
        path: Box<VariantPath>,
        args: Vec<Pattern>,
    },
}

/// `extern "lib" fn name(a: Float) -> Float;` — a function implemented in C.
/// Parameter and return types are the C types as written (`Int`, `Int32`,
/// `Float`, `Unit`); the matching `FnDecl::params` use `Int` for `Int32`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternDecl {
    /// Library name or path; `None` means the running process.
    pub lib: Option<String>,
    /// C type names of the parameters, as written.
    pub param_types: Vec<Ident>,
    /// C return type name as written; `None` means `Unit`.
    pub ret: Option<Ident>,
}

/// One `T` or `T: Trait + Other` between `<` and `>`.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeParam {
    pub name: Ident,
    /// Traits the type given for `T` must implement.
    pub bounds: Vec<Ident>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    pub public: bool,
    /// `Some` for an `extern` declaration; then `body` is empty.
    pub ext: Option<ExternDecl>,
    /// `async fn`: calling it starts a task and returns a `Task<T>`.
    pub is_async: bool,
    /// The type named by the enclosing `impl` block. The function's name is
    /// then `Type.name`, and a first parameter `self` has that type.
    pub owner: Option<Ident>,
    pub name: Ident,
    /// `<T, U: Trait>`; empty for an ordinary function. For a method of
    /// `impl<..>`, the parameters of the block come first.
    pub type_params: Vec<TypeParam>,
    /// How many of them belong to the `impl` block.
    pub owner_arity: usize,
    pub params: Vec<Param>,
    /// `None` means the function returns `Unit`.
    pub ret: Option<TypeRef>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// A written type, e.g. `Int`. Resolved to a real type by the semantic phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeRef {
    /// Base name (`Int`, `List`); empty for a tuple type.
    pub name: String,
    /// Type arguments (`List<Int>`) or tuple members.
    pub args: Vec<TypeRef>,
    /// `true` for `(T1, T2, ...)`.
    pub is_tuple: bool,
    /// `true` for `fn(T1, T2) -> R`; the last argument is then `R`.
    pub is_fn: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    /// A `const` declared inside a block (top-level ones are in
    /// [`Program::consts`]).
    Const(Box<ConstDecl>),
    Let {
        name: Ident,
        /// `true` for `var`, `false` for `let`.
        mutable: bool,
        ty: Option<TypeRef>,
        init: Expr,
    },
    /// `let (a, b) = e;`: a pattern that takes a value apart.
    LetPattern {
        pattern: Pattern,
        /// `true` for `var`, `false` for `let`.
        mutable: bool,
        ty: Option<TypeRef>,
        init: Expr,
    },
    /// `x = e;` (`op: None`) or `x += e;` (`op: Some(Add)`), etc.
    Assign {
        target: Ident,
        /// `Some(i)` for `target[i] = value`.
        index: Option<Expr>,
        /// `Some(f)` for `target.f = value` (never together with `index`).
        field: Option<Ident>,
        op: Option<BinaryOp>,
        value: Expr,
    },
    /// Assignment to a nested place such as `a.b.c = v` or `xs[i][j] += v`:
    /// `target` is a chain of field/index accesses of at least two links
    /// rooted at a variable.
    AssignPath {
        target: Expr,
        op: Option<BinaryOp>,
        value: Expr,
    },
    While {
        cond: Expr,
        body: Block,
    },
    Loop {
        body: Block,
    },
    /// `match scrutinee { pattern => { ... } ... }`
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
    },
    /// `for var in iter { }` over a list, or `for var in iter..end { }` over
    /// the integers `iter <= i < end`.
    For {
        var: Ident,
        iter: Expr,
        end: Option<Expr>,
        body: Block,
    },
    Break,
    Continue,
    /// `return;` or `return expr;`
    Return(Option<Expr>),
    /// A bare `{ ... }` block introducing a lexical scope.
    Block(Block),
    Expr(Expr),
    If {
        cond: Expr,
        then_block: Block,
        else_branch: Option<Else>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Else {
    Block(Block),
    /// `else if ...`; always holds a `StmtKind::If`.
    If(Box<Stmt>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InterpPart {
    Lit(String),
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    /// `await task`: wait for a `Task<T>` and produce its `T`.
    Await(Box<Expr>),
    /// `result?`: the `Ok` value, or return the `Err` from the function.
    Try(Box<Expr>),
    Int(i64),
    /// A literal above the largest `Int`.
    LargeInt(u64),
    Char(char),
    Float(f64),
    Bool(bool),
    Str(String),
    /// `"a {x} b"`: literal text and embedded expressions, in order.
    Interp(Vec<InterpPart>),
    Ident(String),
    /// `[a, b, c]`
    List(Vec<Expr>),
    /// `{k: v, ...}`; `{}` is an empty map (or set, if the context says so).
    MapLit(Vec<(Expr, Expr)>),
    /// `{a, b, ...}` (at least one element)
    SetLit(Vec<Expr>),
    /// `match scrutinee { pattern => expr, ... }` used as a value.
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<ExprArm>,
    },
    /// `(a, b)`: two or more elements.
    Tuple(Vec<Expr>),
    /// `base[index]`
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    /// `Enum::Variant` or `Enum::Variant(a, b)`; also the call of an
    /// associated function, `Type::name(a, b)`.
    Variant {
        path: Box<VariantPath>,
        args: Vec<Expr>,
        /// Whether `(..)` was written.
        parens: bool,
    },
    /// `base.method(args)`
    MethodCall {
        base: Box<Expr>,
        method: Ident,
        args: Vec<Expr>,
    },
    /// `Name { field: value, ... }`
    StructLit {
        name: Ident,
        fields: Vec<(Ident, Expr)>,
    },
    /// `base.name`
    Field {
        base: Box<Expr>,
        name: Ident,
    },
    /// `base.0`
    TupleField {
        base: Box<Expr>,
        field: u32,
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
    Call {
        callee: Ident,
        args: Vec<Expr>,
    },
    /// `(f)(args)`, `fs[0](args)`: the function is any expression.
    CallValue {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Closure(Box<Closure>),
}

/// `|a, b: Int| a + b`, or with a block: `|a| -> Int { .. }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Closure {
    pub params: Vec<ClosureParam>,
    pub ret: Option<TypeRef>,
    pub body: ClosureBody,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClosureParam {
    pub name: Ident,
    pub ty: Option<TypeRef>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClosureBody {
    Expr(Box<Expr>),
    Block(Block),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

impl UnaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "!",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
        }
    }
}
