//! Typed HIR: the checker's output. Names are resolved to local slots, every
//! expression carries its type, and `print(..)` is a dedicated statement.
//! Backends consume this and never re-derive typing decisions.

use brique_ast::{BinaryOp, UnaryOp};
use brique_diagnostics::Span;
use brique_types::Type;

/// Set in a variable slot used inside a function when the variable is a
/// top-level one of the entry file; the other bits are its slot in `main`.
pub const GLOBAL_SLOT: u32 = 1 << 31;

/// The name of a variable, for a debugger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarName {
    pub slot: u32,
    pub name: String,
    /// Declared by `let (a, b) = ..`, which is a [`StmtKind::Block`]: the name
    /// stays after this block.
    pub outlives_block: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// Statements of the entry function (`main`, bytecode function 0).
    pub body: Vec<Stmt>,
    /// Number of local slots the entry function needs.
    pub local_count: u32,
    /// The variables of the entry function.
    pub names: Vec<VarName>,
    /// Slots of `main` whose variables functions use, in ascending order.
    /// Backends must give them storage that every function can reach.
    pub globals: Vec<u32>,
    /// Whether the program has an `async fn`.
    pub tasks: bool,
    /// User functions in declaration order. `Call { func }` indexes the
    /// bytecode function table, where `main` is 0, so function `i` of this
    /// vector has index `i + 1`.
    pub functions: Vec<Function>,
    /// Non-fatal diagnostics (`Severity::Warning`) in source order.
    pub warnings: Vec<brique_diagnostics::Diagnostic>,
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

/// The C side of an `extern fn`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternSig {
    pub lib: Option<String>,
    /// Symbol name (the function's name without its module prefix).
    pub symbol: String,
    pub params: Vec<brique_types::CType>,
    pub ret: brique_types::CType,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// `Some` for an `extern fn`: the body is empty and the emitter generates a
    /// wrapper that calls C.
    pub ext: Option<ExternSig>,
    pub name: String,
    /// Parameters occupy local slots `0..arity`.
    pub arity: u32,
    /// Parameter types, in order (`params.len() == arity`).
    pub params: Vec<Type>,
    pub local_count: u32,
    /// The parameters and variables that the source names.
    pub names: Vec<VarName>,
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
    /// `m[k] = v` on a map held in a mutable local (inserts or replaces).
    MapSet {
        slot: u32,
        key: Expr,
        value: Expr,
    },
    /// `insert(s, v)`: adds to the set held in a mutable local.
    SetAdd {
        slot: u32,
        value: Expr,
    },
    /// `remove(c, k)`: removes a key from the map or set held in a mutable
    /// local; absent keys are ignored.
    Remove {
        slot: u32,
        key: Expr,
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
    /// `assert(cond)` / `assert(cond, "message")`: fails at run time when `cond`
    /// is false. `message` is the full text of the error.
    Assert {
        cond: Expr,
        message: String,
    },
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
    /// Also the value of a smaller integer type.
    Int(i64),
    UInt(u64),
    Float(f64),
    Float32(f32),
    Char(char),
    Bool(bool),
    Str(String),
    /// The `Unit` value, as in `Ok()`.
    Unit,
    /// Two or more `String` values joined left to right (or just one).
    Concat(Vec<Expr>),
    /// Any printable value as the text `print` would write.
    Show(Box<Expr>),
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
    /// `{k: v, ..}`; the expression's type is `Map<K, V>`.
    MapLit(Vec<(Expr, Expr)>),
    /// `{a, b}`; the expression's type is `Set<T>`.
    SetLit(Vec<Expr>),
    /// `m[k]` on a map; a missing key is a run-time error.
    MapGet {
        base: Box<Expr>,
        key: Box<Expr>,
    },
    /// `contains(c, k)` on a map or set.
    Has {
        base: Box<Expr>,
        key: Box<Expr>,
    },
    /// `keys(c)` (map or set): a list in ascending key order.
    Keys(Box<Expr>),
    /// `values(m)`: a list in ascending key order.
    Values(Box<Expr>),
    /// `if cond { then } else { otherwise }` as a value (used by `match`).
    If {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    /// Runs `stmts`, which never leave the block (no `return`, `break` or
    /// `continue` out of it), then evaluates `result`.
    Block {
        stmts: Vec<Stmt>,
        result: Box<Expr>,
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
    /// Built-in `len(..)` on a list, map or set.
    Len(Box<Expr>),
    /// A string library function (`trim(s)`, `split(s, ",")`, ...).
    StrCall {
        f: brique_types::StrFn,
        args: Vec<Expr>,
    },
    /// A list library function (`sort(xs)`, `range(0, 10)`, ...).
    ListCall {
        f: brique_types::ListFn,
        args: Vec<Expr>,
    },
    /// A math function (`sqrt(x)`, `abs(n)`, `max(a, b)`, ...).
    /// An input/output function (`read_line()`, `read_file(p)`, ...).
    IoCall {
        f: brique_types::IoFn,
        args: Vec<Expr>,
    },
    /// A function about JSON; `def` is the definition of the enum `Json`.
    JsonCall {
        f: brique_types::JsonFn,
        def: u32,
        args: Vec<Expr>,
    },
    MathCall {
        f: brique_types::MathFn,
        args: Vec<Expr>,
    },
    /// A closure: function `func`, and copies of the variables it uses. The
    /// function takes the closure itself after its other parameters, and reads
    /// the copies as its `TupleField`s.
    Closure {
        func: u32,
        captures: Vec<Expr>,
    },
    /// Call of a closure; `callee` is evaluated first.
    /// `attempt(f)`: call `f`, which takes nothing; its value in an `Ok`, or what
    /// stopped it in an `Err`.
    Attempt(Box<Expr>),
    CallValue {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    /// An operation on the numeric types other than `Int` and `Float`.
    /// Arithmetic on small integers is a `Fit` around an `Int` operation.
    NumCall {
        f: brique_types::NumFn,
        args: Vec<Expr>,
    },
    /// Call of an `async fn`: creates a task and yields its `Task<T>` handle.
    Spawn {
        /// Index in the module's function table.
        func: u32,
        args: Vec<Expr>,
    },
    /// The `Ok` value of a `Result`; a run-time error on `Err`.
    Unwrap(Box<Expr>),
    /// `inner?`: the `Ok` value, or return the whole `Err` result from the
    /// function. `slot` is a hidden local holding the result meanwhile.
    Try {
        inner: Box<Expr>,
        slot: u32,
    },
    /// The function of an `await sleep(1)`: starts it and gives the task that
    /// ends with its result.
    IoStart {
        f: brique_types::IoFn,
        args: Vec<Expr>,
    },
    /// `await t`: suspend until the task finishes, then produce its result.
    Await(Box<Expr>),
    /// `cancel(t)`, `is_done(t)`, `is_cancelled(t)`; produces `Bool`.
    Task {
        f: brique_types::TaskFn,
        task: Box<Expr>,
    },
    /// `yield_now()`: let other tasks run; produces `Unit`.
    Yield,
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
