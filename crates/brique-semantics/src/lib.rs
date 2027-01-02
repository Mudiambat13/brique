//! Name resolution and static type checking.
//!
//! Rules (version 0.4.0):
//! * No implicit conversions: operand and initializer types must match exactly.
//! * `let` bindings are immutable, `var` bindings are mutable; both are lexically scoped; a name may be shadowed
//!   in an inner scope but not redeclared in the same scope.
//! * A variable is in scope only *after* its initializer.
//! * Functions are declared at the top level and may be called before their
//!   declaration (signatures are collected first). A function body sees only its
//!   parameters, its own locals, other functions and the variables declared at
//!   the top level of the entry file. A call written before such a variable is
//!   initialized is an error if the function can reach a use of it.
//! * A function with a non-`Unit` return type must `return` on every path.
//! * Errors are collected; an expression that failed to type-check is
//!   "poisoned" and silently propagates so one mistake yields one diagnostic.

mod closures;
mod generic_types;
mod generics;
pub mod hir;

use std::collections::{HashMap, HashSet};

use brique_ast::{self as ast, BinaryOp, ExprKind as AE, StmtKind as AS, UnaryOp};
use brique_diagnostics::{Diagnostic, Span};
use brique_types::{Num, NumError, NumFn, Operator, Small, Type};

/// Names the language defines itself; user functions cannot reuse them.
const BUILTINS: &[&str] = &[
    "print", "to_float", "to_int", "len", "push", "contains", "keys", "values", "insert", "remove",
];

/// Table index of the built-in `Option`, and how many built-in enums there are.
const OPTION_ENUM: u32 = 1;
const BUILTIN_ENUMS: u32 = 2;

/// Most members a tuple may have; tuple members live on the VM operand stack.
const MAX_TUPLE: usize = 255;

/// Check a parsed program. Returns the typed HIR or every diagnostic found.
pub fn check(program: &ast::Program) -> Result<hir::Program, Vec<Diagnostic>> {
    check_with(program, None).0
}

/// The declaration of the built-in enum `Json`. The compiler adds it to the
/// programs that name it and have no type `Json` of their own.
pub fn json_type() -> ast::EnumDecl {
    let nowhere = Span::new(0, 0);
    let ident = |name: &str| ast::Ident {
        name: name.to_string(),
        span: nowhere,
    };
    let ty = |name: &str, args: Vec<ast::TypeRef>| ast::TypeRef {
        name: name.to_string(),
        args,
        is_tuple: false,
        is_fn: false,
        span: nowhere,
    };
    let json = || ty(JSON, Vec::new());
    let holds = |variant: &str| match variant {
        "Null" => Vec::new(),
        "Text" => vec![ty("String", Vec::new())],
        "List" => vec![ty("List", vec![json()])],
        "Object" => vec![ty("Map", vec![ty("String", Vec::new()), json()])],
        // `Bool`, `Int` and `Float` hold the type of the same name
        other => vec![ty(other, Vec::new())],
    };
    ast::EnumDecl {
        public: true,
        name: ident(JSON),
        type_params: Vec::new(),
        variants: brique_types::JSON_VARIANTS
            .iter()
            .map(|(v, _)| ast::VariantDecl {
                name: ident(v),
                payload: holds(v),
            })
            .collect(),
        span: nowhere,
    }
}

const JSON: &str = "Json";

/// What the lazy sequences declare, for the entry file and its modules alike.
const ITERATOR_NAMES: [&str; 13] = [
    "Iter",
    "iter",
    "iter_from",
    "iter_repeat",
    "iter_next",
    "iter_map",
    "iter_filter",
    "iter_take",
    "iter_take_while",
    "iter_skip",
    "iter_list",
    "iter__next",
    "iter__at",
];

/// Is this the declaration of [`json_type`], not one of the program?
pub fn is_json_type(e: &ast::EnumDecl) -> bool {
    e.name.name == JSON && e.span == Span::new(0, 0)
}

/// The type of each expression, and of each variable at its declaration, by
/// source range. In a generic function they are written with its parameters.
pub type TypeTable = HashMap<(usize, usize), Type>;

/// Like [`check`], and says what was learned about types, for editors. The
/// program may come from a source with syntax errors.
pub fn check_and_note(
    program: &ast::Program,
) -> (Result<hir::Program, Vec<Diagnostic>>, TypeTable) {
    let (result, types) = check_with(program, Some(TypeTable::new()));
    (result, types.unwrap_or_default())
}

/// The names of all built-in functions.
pub fn builtin_functions() -> Vec<&'static str> {
    let mut all = BUILTINS.to_vec();
    all.extend(closures::LIBRARY);
    all.extend(closures::HIGHER_ORDER);
    all
}

fn check_with(
    program: &ast::Program,
    noted: Option<TypeTable>,
) -> (Result<hir::Program, Vec<Diagnostic>>, Option<TypeTable>) {
    /// Most parameters a function may declare; call arguments live on the VM
    /// operand stack, which is bounded.
    const MAX_PARAMS: usize = 255;

    let mut c = Checker {
        scopes: vec![HashMap::new()],
        next_slot: 0,
        names: Names::default(),
        loop_depth: 0,
        ret: None,
        fn_name: String::new(),
        fns: HashMap::new(),
        decl_sigs: Vec::new(),
        main_vars: HashMap::new(),
        main_decl_end: HashMap::new(),
        cur_fn: 0,
        global_uses: Vec::new(),
        workers: Vec::new(),
        calls: Vec::new(),
        structs: HashMap::new(),
        struct_list: Vec::new(),
        enums: HashMap::new(),
        enum_list: Vec::new(),
        diags: Vec::new(),
        warnings: Vec::new(),
        cur_mod: String::new(),
        imports: HashMap::new(),
        public: HashSet::new(),
        consts: HashMap::new(),
        const_text: 0,
        outer: Vec::new(),
        captures: Vec::new(),
        closure_span: Span::new(0, 0),
        infer_ret: false,
        function_values: HashMap::new(),
        methods: HashSet::new(),
        traits: HashMap::new(),
        trait_list: Vec::new(),
        synthetic: Vec::new(),
        synthetic_names: HashMap::new(),
        generics: generics::Generics::default(),
        types: generic_types::Types::default(),
        type_params: HashMap::new(),
        bounds: HashMap::new(),
        decl_names: Vec::new(),
        decl_sizes: Vec::new(),
        json: false,
        noted,
    };
    c.json = program.enums.iter().any(is_json_type);
    c.collect_imports(program);
    let linked = c.collect_types(program);
    let funcs = c.all_functions(program, &linked);
    c.decl_names = funcs.iter().map(|f| f.name.name.clone()).collect();
    c.decl_sizes = funcs.iter().map(|f| f.span.end - f.span.start).collect();
    // Table index 0 is the top-level code, then every ordinary function.
    c.generics.first_synthetic = concrete(&funcs) + 1;
    c.collect_signatures(&funcs, MAX_PARAMS);
    c.link_traits(program, &linked, &funcs, MAX_PARAMS);
    c.collect_consts(&program.consts);
    c.cur_mod = String::new();

    // Entry code first: function bodies can use its top-level variables.
    let body = c.stmts(&program.stmts);
    let local_count = c.next_slot;
    let names = std::mem::take(&mut c.names).list();
    c.main_vars = c.scopes[0].clone();

    let mut functions = Vec::new();
    for (i, f) in funcs.iter().enumerate().take(concrete(&funcs) as usize) {
        if let Some(func) = c.function(f, i) {
            functions.push(func);
        }
    }
    c.check_generics(&funcs);
    let copies = c.new_copies();
    c.check_shapes(copies);
    // Their table indices follow those of the functions above, in order.
    functions.append(&mut c.synthetic);

    c.check_initialization(&funcs);
    c.check_workers(&funcs);
    let mut globals: Vec<u32> = c.global_uses.iter().map(|&(_, slot)| slot).collect();
    globals.sort_unstable();
    globals.dedup();

    let noted = c.noted.take();
    let result = if c.diags.is_empty() {
        c.warnings.sort_by_key(|d| d.span.start);
        Ok(hir::Program {
            warnings: std::mem::take(&mut c.warnings),
            body,
            local_count,
            names,
            globals,
            tasks: c.fns.values().any(|f| f.is_async),
            functions,
            // `Result` is always enum 0 and `Option` enum 1; user enums follow.
            enums: [
                hir::EnumDef {
                    name: "Result".to_string(),
                    variants: vec![("Ok".to_string(), 1), ("Err".to_string(), 1)],
                },
                hir::EnumDef {
                    name: "Option".to_string(),
                    variants: vec![("Some".to_string(), 1), ("None".to_string(), 0)],
                },
            ]
            .into_iter()
            .chain(c.enum_list.iter().map(|n| c.enum_def(n)))
            .chain(c.trait_list.iter().map(|n| c.trait_enum(n)))
            .chain(c.types.enums.iter().map(|n| c.enum_def(n)))
            .collect(),
            structs: c
                .struct_list
                .iter()
                .map(|n| hir::StructDef {
                    name: short_name(n).to_string(),
                    fields: c.structs[n].fields.iter().map(|(f, _)| f.clone()).collect(),
                })
                .collect(),
        })
    } else {
        // Functions are checked after `main`; report in source order.
        c.diags.sort_by_key(|d| d.span.start);
        // `a.b[i] = v` looks `b` up twice; say what is wrong with it once.
        c.diags.dedup();
        Err(c.diags)
    };
    (result, noted)
}

/// A function's resolved signature.
#[derive(Clone)]
struct Sig {
    /// Index in the bytecode function table (`main` is 0).
    index: u32,
    params: Vec<Type>,
    ret: Type,
    /// `async fn`: a call creates a task and has type `Task<ret>`.
    is_async: bool,
    /// `false` when a written type was invalid; calls are then accepted
    /// silently because the error was already reported.
    ok: bool,
    /// For a generic function, its number; `params` and `ret` then hold type
    /// parameters and `index` means nothing.
    generic: Option<usize>,
}

#[derive(Clone)]
struct Var {
    slot: u32,
    /// `None`: the declaration had an error; uses are accepted silently.
    ty: Option<Type>,
    mutable: bool,
    /// `Some` for a `const`: the literal every use is replaced with. A
    /// constant occupies no slot.
    value: Option<hir::ExprKind>,
}

/// The names of the variables of a function, by slot.
#[derive(Default)]
struct Names(std::collections::BTreeMap<u32, (String, bool)>);

impl Names {
    fn add(&mut self, slot: u32, name: &str) {
        // `$v` is a name of the checker
        if !name.starts_with('$') {
            self.0.insert(slot, (name.to_string(), false));
        }
    }

    /// See [`hir::VarName::outlives_block`].
    fn outlives_block(&mut self, slot: u32) {
        if let Some((_, outlives)) = self.0.get_mut(&slot) {
            *outlives = true;
        }
    }

    /// Forget the slots from `slot`, which will be used for something else.
    fn truncate(&mut self, slot: u32) {
        self.0.split_off(&slot);
    }

    fn list(self) -> Vec<hir::VarName> {
        let named = |(slot, (name, outlives_block))| hir::VarName {
            slot,
            name,
            outlives_block,
        };
        self.0.into_iter().map(named).collect()
    }
}

impl Var {
    /// A constant; `known` is `None` when its declaration had an error.
    fn constant(known: Option<(Type, hir::ExprKind)>) -> Var {
        let (ty, value) = match known {
            Some((ty, value)) => (Some(ty), value),
            None => (None, hir::ExprKind::Unit),
        };
        Var {
            slot: 0,
            ty,
            mutable: false,
            value: Some(value),
        }
    }
}

struct Checker {
    scopes: Vec<HashMap<String, Var>>,
    next_slot: u32,
    names: Names,
    /// How many loops enclose the statement being checked.
    loop_depth: u32,
    /// `None` while checking `main`; `Some(None)` inside a function whose
    /// return type was invalid; `Some(Some(t))` normally.
    ret: Option<Option<Type>>,
    fn_name: String,
    fns: HashMap<String, Sig>,
    /// One entry per declaration; `None` if the declaration was rejected.
    decl_sigs: Vec<Option<Sig>>,
    /// Names declared at the top level of `main`.
    /// Top-level variables of the entry file, visible inside its functions.
    main_vars: HashMap<String, Var>,
    /// Where the declaration of each top-level variable ends, by slot.
    main_decl_end: HashMap<u32, usize>,
    /// Table index of the function being checked (0: the top-level code).
    cur_fn: u32,
    /// `(function, slot in main)` for each use of a top-level variable.
    global_uses: Vec<(u32, u32)>,
    /// The functions given to `start_worker`, and where.
    workers: Vec<(u32, Span)>,
    /// `(caller, callee, where)` for each call of a user function.
    calls: Vec<(u32, u32, Span)>,
    structs: HashMap<String, StructInfo>,
    /// Struct names by definition index.
    struct_list: Vec<String>,
    enums: HashMap<String, EnumInfo>,
    /// Enum names by definition index.
    enum_list: Vec<String>,
    diags: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    /// Module being checked (`""` for the entry file) and the imports of each module.
    cur_mod: String,
    imports: HashMap<String, HashMap<String, String>>,
    /// Keys of items declared `pub`.
    public: HashSet<String>,
    /// Keys (`Type.name`) of the functions that take `self`.
    methods: HashSet<String>,
    /// Top-level constants of every module, by key.
    consts: HashMap<String, Var>,
    traits: HashMap<String, TraitInfo>,
    /// Trait names in declaration order.
    trait_list: Vec<String>,
    /// Functions the checker writes itself for traits, in table order.
    synthetic: Vec<hir::Function>,
    /// Their names, by table index.
    synthetic_names: HashMap<u32, String>,
    generics: generics::Generics,
    types: generic_types::Types,
    /// What each type parameter in scope stands for.
    type_params: HashMap<String, Type>,
    /// Traits of each opaque type parameter; only filled while a generic body
    /// is checked on its own.
    bounds: HashMap<String, Vec<String>>,
    /// Name and source length of each function declaration.
    decl_names: Vec<String>,
    decl_sizes: Vec<usize>,
    /// Was the built-in enum `Json` added to the program?
    json: bool,
    /// Types found, if someone wants them.
    noted: Option<TypeTable>,
    /// Bytes of constant strings copied into their uses so far.
    const_text: usize,
    /// The functions around the closure being checked, outermost first.
    outer: Vec<closures::Enclosing>,
    /// The variables that closure copies.
    captures: Vec<closures::Capture>,
    closure_span: Span,
    /// The return type of that closure is not known yet: its first `return`
    /// tells. `ret` is then `Some(None)`.
    infer_ret: bool,
    /// The closure made for each function used as a value, by table index.
    function_values: HashMap<u32, u32>,
}

/// A trait used as a type is stored as a hidden enum with one variant per
/// implementing type, so a method call picks the function from the variant.
struct TraitInfo {
    /// Index of that enum in the module's enum table.
    def: u32,
    /// Index of the declaration in `Program::traits`.
    decl: usize,
    /// Keys of the implementing types: variant `i` holds a `impls[i]`.
    impls: Vec<String>,
}

/// What a trait asks of one method. `self` is not listed in `params`.
struct WantedMethod {
    name: String,
    params: Vec<Type>,
    ret: Type,
    /// `false` when a written type was invalid; the error is reported.
    ok: bool,
    /// Table index of the default body, if the trait gives one.
    default: Option<u32>,
}

/// An `impl Trait for Type` whose trait and type both exist.
struct Linked {
    /// Index in `Program::impls`.
    imp: usize,
    trait_key: String,
    type_key: String,
}

/// Ends the key of the function that holds a trait's default body.
const DEFAULT_SUFFIX: &str = "#default";

struct StructInfo {
    index: u32,
    fields: Vec<(String, Type)>,
    /// `false` if the declaration had errors; uses stay silent then.
    ok: bool,
}

/// A checked pattern: names are resolved to slots, variants to indices.
enum CPat {
    Wild,
    Bind(u32),
    /// Also a character, as its code.
    Int(i64),
    Bool(bool),
    Str(String),
    Tuple(Vec<CPat>),
    Variant {
        variant: u32,
        args: Vec<CPat>,
    },
}

/// Work allowed for one exhaustiveness check before giving up, so a hostile
/// `match` cannot make the compiler run forever.
const EXHAUSTIVENESS_BUDGET: usize = 200_000;

/// The constants of the library. A name of the program wins over them.
fn library_constant(name: &str) -> Option<Var> {
    let (ty, value) = match name {
        "PI" => (Type::Float, hir::ExprKind::Float(std::f64::consts::PI)),
        "E" => (Type::Float, hir::ExprKind::Float(std::f64::consts::E)),
        "INT_MIN" => (Type::Int, hir::ExprKind::Int(i64::MIN)),
        "INT_MAX" => (Type::Int, hir::ExprKind::Int(i64::MAX)),
        _ => return None,
    };
    Some(Var::constant(Some((ty, value))))
}

fn constant_change(name: &str, span: Span) -> Diagnostic {
    Diagnostic::error(format!("cannot change the constant `{name}`"), span)
        .with_note("a `const` never changes; use `var` for a value that does")
}

/// Longest `String` one constant may hold, and the most constant text a
/// program may copy into its uses. Constants can be built from constants, so
/// without bounds a few lines could ask the compiler for gigabytes.
const MAX_CONST_STRING: usize = 64 * 1024;
const MAX_CONST_TEXT: usize = 16 * 1024 * 1024;

/// The names a constant expression mentions.
fn mentioned<'a>(e: &'a ast::Expr, out: &mut Vec<&'a str>) {
    match &e.kind {
        AE::Ident(n) => out.push(n),
        AE::Unary { operand, .. } => mentioned(operand, out),
        AE::Binary { lhs, rhs, .. } => {
            mentioned(lhs, out);
            mentioned(rhs, out);
        }
        _ => {}
    }
}

/// Compute a constant expression with the rules of run time: `Int` overflow
/// and division by zero are errors, reported here by the compiler.
fn fold_const(e: &hir::Expr) -> Result<hir::ExprKind, Diagnostic> {
    use hir::ExprKind as H;
    let fail = |what: &str| Diagnostic::error(what.to_string(), e.span);
    let overflow = || fail("this constant overflows `Int`");
    let by_zero = || fail("division by zero in a constant");
    Ok(match &e.kind {
        H::Int(_)
        | H::UInt(_)
        | H::Float(_)
        | H::Float32(_)
        | H::Char(_)
        | H::Bool(_)
        | H::Str(_) => e.kind.clone(),
        H::NumCall { f, args } => {
            let mut values = Vec::new();
            for a in args {
                values.push(match fold_const(a)? {
                    H::Int(n) => Num::Int(n),
                    H::UInt(n) => Num::UInt(n),
                    H::Float(x) => Num::Float(x),
                    H::Float32(x) => Num::Float32(x),
                    H::Char(c) => Num::Char(c),
                    H::Bool(b) => Num::Bool(b),
                    _ => return Err(fail("this expression cannot be computed by the compiler")),
                });
            }
            match f.apply(&values) {
                Ok(Num::Int(n)) => H::Int(n),
                Ok(Num::UInt(n)) => H::UInt(n),
                Ok(Num::Float(x)) => H::Float(x),
                Ok(Num::Float32(x)) => H::Float32(x),
                Ok(Num::Char(c)) => H::Char(c),
                Ok(Num::Bool(b)) => H::Bool(b),
                Err(NumError::DivisionByZero(_)) => return Err(by_zero()),
                Err(e) => return Err(fail(&format!("in a constant: {}", e.message()))),
            }
        }
        H::Unary { op, operand } => match (op, fold_const(operand)?) {
            (UnaryOp::Neg, H::Int(n)) => H::Int(n.checked_neg().ok_or_else(overflow)?),
            (UnaryOp::Neg, H::Float(n)) => H::Float(-n),
            (UnaryOp::Not, H::Bool(b)) => H::Bool(!b),
            _ => return Err(fail("this expression cannot be computed by the compiler")),
        },
        H::Binary { op, lhs, rhs } => {
            use BinaryOp::*;
            let l = fold_const(lhs)?;
            // As at run time, the right side is skipped when the left decides.
            match (op, &l) {
                (And, H::Bool(false)) => return Ok(H::Bool(false)),
                (Or, H::Bool(true)) => return Ok(H::Bool(true)),
                _ => {}
            }
            match (op, l, fold_const(rhs)?) {
                (Add, H::Int(a), H::Int(b)) => H::Int(a.checked_add(b).ok_or_else(overflow)?),
                (Sub, H::Int(a), H::Int(b)) => H::Int(a.checked_sub(b).ok_or_else(overflow)?),
                (Mul, H::Int(a), H::Int(b)) => H::Int(a.checked_mul(b).ok_or_else(overflow)?),
                (Div | Rem, H::Int(_), H::Int(0)) => return Err(by_zero()),
                (Div, H::Int(a), H::Int(b)) => H::Int(a.checked_div(b).ok_or_else(overflow)?),
                (Rem, H::Int(a), H::Int(b)) => H::Int(a.checked_rem(b).ok_or_else(overflow)?),
                (Add, H::Float(a), H::Float(b)) => H::Float(a + b),
                (Sub, H::Float(a), H::Float(b)) => H::Float(a - b),
                (Mul, H::Float(a), H::Float(b)) => H::Float(a * b),
                (Div, H::Float(a), H::Float(b)) => H::Float(a / b),
                (Rem, H::Float(a), H::Float(b)) => H::Float(a % b),
                (Add, H::Str(a), H::Str(b)) => {
                    if a.len() + b.len() > MAX_CONST_STRING {
                        return Err(fail("this constant string is too long"));
                    }
                    H::Str(a + &b)
                }
                (Lt, H::Int(a), H::Int(b)) => H::Bool(a < b),
                (Le, H::Int(a), H::Int(b)) => H::Bool(a <= b),
                (Gt, H::Int(a), H::Int(b)) => H::Bool(a > b),
                (Ge, H::Int(a), H::Int(b)) => H::Bool(a >= b),
                (Lt, H::Float(a), H::Float(b)) => H::Bool(a < b),
                (Le, H::Float(a), H::Float(b)) => H::Bool(a <= b),
                (Gt, H::Float(a), H::Float(b)) => H::Bool(a > b),
                (Ge, H::Float(a), H::Float(b)) => H::Bool(a >= b),
                (Eq, a, b) => H::Bool(a == b),
                (Ne, a, b) => H::Bool(a != b),
                (And | Or, H::Bool(_), H::Bool(b)) => H::Bool(b),
                _ => return Err(fail("this expression cannot be computed by the compiler")),
            }
        }
        _ => return Err(fail("this expression cannot be computed by the compiler")),
    })
}

/// How many of the declarations are not generic; they come first.
fn concrete(funcs: &[ast::FnDecl]) -> u32 {
    funcs.iter().filter(|f| f.type_params.is_empty()).count() as u32
}

/// A function key as written in a program: `Type.method` is `Type::method`.
fn display_fn(key: &str) -> String {
    let key = key.strip_suffix(DEFAULT_SUFFIX).unwrap_or(key);
    key.replace('.', "::")
}

/// `area` in `shapes::Circle.area`.
fn method_name(key: &str) -> &str {
    key.rsplit('.').next().unwrap_or(key)
}

fn and_all(mut conds: Vec<hir::Expr>, span: Span) -> hir::Expr {
    if conds.is_empty() {
        return hir::Expr {
            kind: hir::ExprKind::Bool(true),
            ty: Type::Bool,
            span,
        };
    }
    let first = conds.remove(0);
    conds.into_iter().fold(first, |a, b| {
        let span = a.span.merge(b.span);
        hir::Expr {
            kind: hir::ExprKind::Binary {
                op: BinaryOp::And,
                lhs: Box::new(a),
                rhs: Box::new(b),
            },
            ty: Type::Bool,
            span,
        }
    })
}

static WILD: CPat = CPat::Wild;

/// Is there a value that no row of `rows` matches? (Maranget's usefulness of
/// the all-wildcard vector.) `Err` means the work budget ran out.
struct Checked {
    conds: hir::Expr,
    body: Vec<hir::Stmt>,
    value: Option<hir::Expr>,
}

enum ArmBody<'a> {
    Block(&'a ast::Block),
    Expr(&'a ast::Expr),
}

struct ArmView<'a> {
    span: Span,
    pats: &'a [ast::Pattern],
    body: ArmBody<'a>,
}

/// The names a pattern binds, as written.
fn pattern_names(p: &ast::Pattern) -> Vec<(String, Span)> {
    use ast::PatKind as P;
    let mut found = Vec::new();
    let mut todo = vec![p];
    while let Some(p) = todo.pop() {
        match &p.kind {
            P::Bind(n) => found.push((n.clone(), p.span)),
            P::Tuple(ps) | P::Variant { args: ps, .. } => todo.extend(ps),
            P::Struct(s) => {
                for (name, sub) in &s.fields {
                    match sub {
                        Some(p) => todo.push(p),
                        None => found.push((name.name.clone(), name.span)),
                    }
                }
            }
            P::Wild | P::Int(_) | P::Char(_) | P::Bool(_) | P::Str(_) => {}
        }
    }
    found
}

fn wildcard_is_useful(
    rows: &[Vec<&CPat>],
    tys: &[Type],
    env: &TypeEnv<'_>,
    budget: &mut usize,
) -> Result<bool, ()> {
    if *budget < rows.len() + 1 {
        return Err(());
    }
    *budget -= rows.len() + 1;
    let Some((ty, rest_tys)) = tys.split_first() else {
        return Ok(rows.is_empty());
    };
    // The constructors of `ty` when it has a finite set: (ids, payload types).
    let signature: Option<Vec<Vec<Type>>> = match ty {
        Type::Bool => Some(vec![vec![], vec![]]),
        Type::Tuple(ts) => Some(vec![ts.clone()]),
        Type::Struct(n) => env
            .structs
            .get(n)
            .map(|i| vec![i.fields.iter().map(|(_, t)| t.clone()).collect()]),
        Type::Enum(n) => env
            .enums
            .get(n)
            .map(|i| i.variants.iter().map(|(_, p)| p.clone()).collect()),
        Type::Result(ok, err) => Some(vec![vec![(**ok).clone()], vec![(**err).clone()]]),
        Type::Option(some) => Some(vec![vec![(**some).clone()], vec![]]),
        _ => None,
    };
    let ctor_id = |p: &CPat| -> Option<usize> {
        match p {
            CPat::Bool(b) => Some(usize::from(*b)),
            CPat::Tuple(_) => Some(0),
            CPat::Variant { variant, .. } => Some(*variant as usize),
            _ => None,
        }
    };
    if let Some(sig) = signature {
        let present: HashSet<usize> = rows.iter().filter_map(|r| ctor_id(r[0])).collect();
        let complete = matches!(ty, Type::Tuple(_) | Type::Struct(_))
            || (0..sig.len()).all(|c| present.contains(&c));
        if complete {
            for (c, payload) in sig.iter().enumerate() {
                let mut spec: Vec<Vec<&CPat>> = Vec::new();
                for r in rows {
                    let subs: Vec<&CPat> = match r[0] {
                        CPat::Wild | CPat::Bind(_) => vec![&WILD; payload.len()],
                        CPat::Tuple(ps) => ps.iter().collect(),
                        CPat::Variant { variant, args } if *variant as usize == c => {
                            args.iter().collect()
                        }
                        CPat::Bool(b) if usize::from(*b) == c => Vec::new(),
                        _ => continue,
                    };
                    let mut row = subs;
                    row.extend_from_slice(&r[1..]);
                    spec.push(row);
                }
                let mut new_tys = payload.clone();
                new_tys.extend_from_slice(rest_tys);
                if wildcard_is_useful(&spec, &new_tys, env, budget)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
    }
    // Some constructor (or any literal, for infinite types) is not mentioned:
    // only rows starting with a wildcard can cover it.
    let default: Vec<Vec<&CPat>> = rows
        .iter()
        .filter(|r| matches!(r[0], CPat::Wild | CPat::Bind(_)))
        .map(|r| r[1..].to_vec())
        .collect();
    wildcard_is_useful(&default, rest_tys, env, budget)
}

struct EnumInfo {
    index: u32,
    variants: Vec<(String, Vec<Type>)>,
    ok: bool,
}

/// Most structs a program may declare, and the deepest nesting of types a
/// struct field may have. Together they bound the recursion of the VM's
/// drop/compare/print code on hostile programs.
const MAX_STRUCTS: usize = 1000;

/// The module part of an item key: `a::b::f` -> `a::b`, `f` -> `""`.
fn module_of(key: &str) -> &str {
    plain(key).rsplit_once("::").map_or("", |(m, _)| m)
}

/// The last segment of an item key.
fn short_name(key: &str) -> &str {
    plain(key).rsplit("::").next().unwrap_or(key)
}

/// A key without the type arguments of a copy of a generic type.
fn plain(key: &str) -> &str {
    key.split('<').next().unwrap_or(key)
}
const MAX_TYPE_DEPTH: usize = 64;

/// Most types that may implement one trait, and most methods it may declare.
const MAX_IMPLEMENTORS: usize = 255;
const MAX_TRAIT_METHODS: usize = 255;

/// Most (implementation, method) pairs in a program. The checker writes code
/// for each, so without a bound a short source could ask for millions.
const MAX_TRAIT_SLOTS: usize = 10_000;

/// The parameters of a function the checker writes, read in order.
fn locals(params: &[Type], span: Span) -> Vec<hir::Expr> {
    params
        .iter()
        .enumerate()
        .map(|(slot, ty)| hir::Expr {
            kind: hir::ExprKind::Local(slot as u32),
            ty: ty.clone(),
            span,
        })
        .collect()
}

/// `return f(args);`, for a function returning `ret`.
fn return_call(func: u32, args: Vec<hir::Expr>, ret: &Type, span: Span) -> Vec<hir::Stmt> {
    let call = hir::Expr {
        kind: hir::ExprKind::Call { func, args },
        ty: ret.clone(),
        span,
    };
    let stmt = |kind| hir::Stmt { kind, span };
    if *ret == Type::Unit {
        vec![
            stmt(hir::StmtKind::Expr(call)),
            stmt(hir::StmtKind::Return(None)),
        ]
    } else {
        vec![stmt(hir::StmtKind::Return(Some(call)))]
    }
}

impl Checker {
    /// Register a user type name. Returns `false` (after reporting) if the name
    /// is unusable.
    fn register_type_name(&mut self, kind: &str, name: &ast::Ident) -> bool {
        let short = name.name.rsplit("::").next().unwrap_or(&name.name);
        let reserved = Type::from_name(short).is_some()
            || matches!(short, "List" | "Result" | "Option")
            || Type::is_planned(short);
        if reserved {
            self.error(Diagnostic::error(
                format!(
                    "`{}` is a built-in type name and cannot be used for {kind}",
                    name.name
                ),
                name.span,
            ));
            false
        } else if self.structs.contains_key(&name.name)
            || self.enums.contains_key(&name.name)
            || self.traits.contains_key(&name.name)
            || self.types.templates.contains_key(&name.name)
        {
            self.error(Diagnostic::error(
                format!("type `{}` is already defined", name.name),
                name.span,
            ));
            false
        } else if self.struct_list.len()
            + self.enum_list.len()
            + self.trait_list.len()
            + self.types.templates.len()
            >= MAX_STRUCTS
        {
            self.error(Diagnostic::error(
                format!("too many structs, enums and traits (limit is {MAX_STRUCTS})"),
                name.span,
            ));
            false
        } else {
            true
        }
    }

    fn collect_types(&mut self, program: &ast::Program) -> Vec<Linked> {
        let (structs, enums) = (&program.structs, &program.enums);
        // Pass 1: register every name so fields and payloads may refer to any
        // struct, enum or trait, whatever the declaration order.
        let mut struct_ok = Vec::new();
        for d in structs {
            let ok = self.register_type_name("a struct", &d.name);
            if ok && !d.type_params.is_empty() {
                self.declare_template(generic_types::TypeDecl::Struct(d.clone()));
                struct_ok.push(false); // only its copies are types
                continue;
            }
            if ok {
                self.structs.insert(
                    d.name.name.clone(),
                    StructInfo {
                        index: self.struct_list.len() as u32,
                        fields: Vec::new(),
                        ok: false,
                    },
                );
                self.struct_list.push(d.name.name.clone());
            }
            struct_ok.push(ok);
        }
        let mut enum_ok = Vec::new();
        for d in enums {
            let ok = self.register_type_name("an enum", &d.name);
            if ok && !d.type_params.is_empty() {
                self.declare_template(generic_types::TypeDecl::Enum(d.clone()));
                enum_ok.push(false);
                continue;
            }
            if ok {
                self.enums.insert(
                    d.name.name.clone(),
                    EnumInfo {
                        // after the built-in `Result` and `Option`
                        index: self.enum_list.len() as u32 + BUILTIN_ENUMS,
                        variants: Vec::new(),
                        ok: false,
                    },
                );
                self.enum_list.push(d.name.name.clone());
            }
            enum_ok.push(ok);
        }
        for (decl, d) in program.traits.iter().enumerate() {
            if self.register_type_name("a trait", &d.name) {
                // after the user's enums, which are all known by now
                let def = BUILTIN_ENUMS + (self.enum_list.len() + self.trait_list.len()) as u32;
                let info = TraitInfo {
                    def,
                    decl,
                    impls: Vec::new(),
                };
                self.traits.insert(d.name.name.clone(), info);
                self.trait_list.push(d.name.name.clone());
            }
        }
        let linked = self.collect_impls(&program.impls);
        self.check_templates();
        // Pass 2: resolve field and payload types.
        for (d, _) in structs.iter().zip(&struct_ok).filter(|(_, r)| **r) {
            self.cur_mod = module_of(&d.name.name).to_string();
            let (fields, ok) = self.struct_fields(d);
            let info = self.structs.get_mut(&d.name.name).expect("registered");
            info.fields = fields;
            info.ok = ok;
        }
        for (d, _) in enums.iter().zip(&enum_ok).filter(|(_, r)| **r) {
            self.cur_mod = module_of(&d.name.name).to_string();
            let (variants, ok) = self.enum_variants(d);
            let info = self.enums.get_mut(&d.name.name).expect("registered");
            info.variants = variants;
            info.ok = ok;
        }
        self.cur_mod = String::new();
        // Pass 3: no type may contain itself (a value of it could never be
        // built, and unbounded nesting would be unbounded recursion at run
        // time), and nesting stays shallow.
        let mut names: Vec<(String, Span, bool)> = structs
            .iter()
            .zip(&struct_ok)
            .filter(|(_, r)| **r)
            .map(|(d, _)| (d.name.name.clone(), d.name.span, true))
            .chain(
                enums
                    .iter()
                    .zip(&enum_ok)
                    .filter(|(_, r)| **r)
                    .map(|(d, _)| (d.name.name.clone(), d.name.span, false)),
            )
            .collect();
        names.extend(self.new_copies());
        self.check_shapes(names);
        linked
    }

    /// The fields of a struct, and whether they were all valid.
    fn struct_fields(&mut self, d: &ast::StructDecl) -> (Vec<(String, Type)>, bool) {
        let mut fields: Vec<(String, Type)> = Vec::new();
        let mut ok = true;
        if d.fields.is_empty() || d.fields.len() > 255 {
            self.error(Diagnostic::error(
                format!(
                    "struct `{}` must have between 1 and 255 fields",
                    d.name.name
                ),
                d.name.span,
            ));
            ok = false;
        }
        for f in &d.fields {
            if fields.iter().any(|(n, _)| *n == f.name.name) {
                self.error(Diagnostic::error(
                    format!("field `{}` is declared more than once", f.name.name),
                    f.name.span,
                ));
                ok = false;
                continue;
            }
            match self.resolve_type(&f.ty) {
                Some(t) if t.is_value() => fields.push((f.name.name.clone(), t)),
                Some(_) => {
                    self.error(Diagnostic::error(
                        "a field cannot have type `Unit`",
                        f.ty.span,
                    ));
                    ok = false;
                }
                None => ok = false,
            }
        }
        (fields, ok)
    }

    /// The variants of an enum with their payloads, and whether all were valid.
    fn enum_variants(&mut self, d: &ast::EnumDecl) -> (Vec<(String, Vec<Type>)>, bool) {
        let mut variants: Vec<(String, Vec<Type>)> = Vec::new();
        let mut ok = true;
        if d.variants.is_empty() || d.variants.len() > 255 {
            self.error(Diagnostic::error(
                format!(
                    "enum `{}` must have between 1 and 255 variants",
                    d.name.name
                ),
                d.name.span,
            ));
            ok = false;
        }
        for v in &d.variants {
            if variants.iter().any(|(n, _)| *n == v.name.name) {
                self.error(Diagnostic::error(
                    format!("variant `{}` is declared more than once", v.name.name),
                    v.name.span,
                ));
                ok = false;
                continue;
            }
            if v.payload.len() > 255 {
                self.error(Diagnostic::error(
                    "a variant can carry at most 255 values",
                    v.name.span,
                ));
                ok = false;
                continue;
            }
            let mut payload = Vec::new();
            for t in &v.payload {
                match self.resolve_type(t) {
                    Some(t) if t.is_value() => payload.push(t),
                    Some(_) => {
                        self.error(Diagnostic::error(
                            "a variant payload cannot have type `Unit`",
                            t.span,
                        ));
                        ok = false;
                    }
                    None => ok = false,
                }
            }
            variants.push((v.name.name.clone(), payload));
        }
        (variants, ok)
    }

    /// Depth and inhabitedness of the types in `names`.
    fn check_shapes(&mut self, names: Vec<(String, Span, bool)>) {
        let mut memo: HashMap<String, Option<usize>> = HashMap::new();
        let spans: Vec<(String, Span)> = names.iter().map(|(n, s, _)| (n.clone(), *s)).collect();
        for (name, span, is_struct) in names {
            let usable = if is_struct {
                self.structs[&name].ok
            } else {
                self.enums[&name].ok
            };
            if !usable {
                continue;
            }
            let env = TypeEnv {
                structs: &self.structs,
                enums: &self.enums,
            };
            let mut visiting = HashSet::new();
            let depth = named_depth(&name, &env, &mut memo, &mut visiting);
            let problem = match depth {
                Some(d) if d > MAX_TYPE_DEPTH => Some(Diagnostic::error(
                    format!(
                        "type `{}` nests types too deeply (limit is {MAX_TYPE_DEPTH})",
                        generics::cut(&name)
                    ),
                    span,
                )),
                _ => None,
            };
            if let Some(d) = problem {
                if self.first_shape_error(&name) {
                    self.error(d);
                }
                if is_struct {
                    self.structs.get_mut(&name).expect("registered").ok = false;
                } else {
                    self.enums.get_mut(&name).expect("registered").ok = false;
                }
            }
        }
        self.check_inhabited(&spans);
    }

    /// Which types implement which traits.
    fn collect_impls(&mut self, impls: &[ast::TraitImpl]) -> Vec<Linked> {
        let mut linked = Vec::new();
        for (imp, d) in impls.iter().enumerate() {
            self.cur_mod = d.module.clone();
            let (tname, owner) = (&d.trait_name, &d.owner);
            let trait_key = self.resolve_item(&tname.name, tname.span);
            if !self.traits.contains_key(&trait_key) {
                let mut problem = Diagnostic::error(
                    format!("there is no trait named `{}` here", tname.name),
                    tname.span,
                );
                if self.structs.contains_key(&trait_key) || self.enums.contains_key(&trait_key) {
                    problem = problem.with_note(format!(
                        "`{0}` is a type: its own methods go in `impl {0} {{ .. }}`",
                        tname.name
                    ));
                }
                self.error(problem);
                continue;
            }
            let type_key = if d.module.is_empty() {
                owner.name.clone()
            } else {
                format!("{}::{}", d.module, owner.name)
            };
            if self.types.templates.contains_key(&type_key) {
                self.error(Diagnostic::error(
                    "a trait cannot be implemented for a generic type yet",
                    owner.span,
                ));
                continue;
            }
            if !self.structs.contains_key(&type_key) && !self.enums.contains_key(&type_key) {
                self.error(
                    Diagnostic::error(
                        format!("there is no struct or enum named `{}` here", owner.name),
                        owner.span,
                    )
                    .with_note("`impl` adds methods to a type declared in the same module"),
                );
                continue;
            }
            let implementors = &mut self
                .traits
                .get_mut(&trait_key)
                .expect("checked above")
                .impls;
            if implementors.contains(&type_key) {
                self.error(Diagnostic::error(
                    format!(
                        "`{}` is already implemented for `{}`",
                        tname.name, owner.name
                    ),
                    d.owner.span,
                ));
                continue;
            }
            if implementors.len() >= MAX_IMPLEMENTORS {
                self.error(Diagnostic::error(
                    format!(
                        "too many types implement `{}` (limit is {MAX_IMPLEMENTORS})",
                        tname.name
                    ),
                    d.owner.span,
                ));
                continue;
            }
            implementors.push(type_key.clone());
            linked.push(Linked {
                imp,
                trait_key,
                type_key,
            });
        }
        self.cur_mod = String::new();
        linked
    }

    /// The functions to check: the declared ones, the methods of trait
    /// implementations, and each default body once, with a `self` of the
    /// trait's type.
    fn all_functions(&self, program: &ast::Program, linked: &[Linked]) -> Vec<ast::FnDecl> {
        let mut funcs = program.funcs.clone();
        for l in linked {
            funcs.extend(program.impls[l.imp].methods.iter().cloned());
        }
        for key in &self.trait_list {
            let mut seen = HashSet::new();
            for m in &program.traits[self.traits[key].decl].methods {
                if seen.insert(&m.decl.name.name) && m.has_body {
                    let mut f = m.decl.clone();
                    f.owner = None;
                    f.name.name.push_str(DEFAULT_SUFFIX);
                    funcs.push(f);
                }
            }
        }
        // Generic functions last: they take no place in the function table.
        funcs.sort_by_key(|f| !f.type_params.is_empty());
        funcs
    }

    /// The signatures each trait asks for.
    fn wanted_methods(
        &mut self,
        program: &ast::Program,
        funcs: &[ast::FnDecl],
        max_params: usize,
    ) -> HashMap<String, Vec<WantedMethod>> {
        let index: HashMap<&str, u32> = funcs
            .iter()
            .enumerate()
            .filter(|(_, f)| f.name.name.ends_with(DEFAULT_SUFFIX))
            .map(|(i, f)| (f.name.name.as_str(), i as u32 + 1))
            .collect();
        let mut wanted = HashMap::new();
        for key in self.trait_list.clone() {
            self.cur_mod = module_of(&key).to_string();
            let mut methods: Vec<WantedMethod> = Vec::new();
            let mut seen = HashSet::new();
            let decl = &program.traits[self.traits[&key].decl];
            if decl.methods.len() > MAX_TRAIT_METHODS {
                self.error(Diagnostic::error(
                    format!("a trait can declare at most {MAX_TRAIT_METHODS} methods"),
                    decl.name.span,
                ));
            }
            for m in decl.methods.iter().take(MAX_TRAIT_METHODS) {
                let name = method_name(&m.decl.name.name);
                if !seen.insert(name) {
                    self.error(Diagnostic::error(
                        format!("trait `{key}` declares `{name}` more than once"),
                        m.decl.name.span,
                    ));
                    continue;
                }
                let mut ok = true;
                if m.decl.params.len() > max_params {
                    self.error(Diagnostic::error(
                        format!("too many parameters (limit is {max_params})"),
                        m.decl.name.span,
                    ));
                    ok = false;
                }
                let mut names = HashSet::new();
                let mut params = Vec::new();
                for p in &m.decl.params {
                    if !names.insert(&p.name.name) {
                        self.error(Diagnostic::error(
                            format!("parameter `{}` is declared more than once", p.name.name),
                            p.name.span,
                        ));
                        ok = false;
                    }
                }
                for p in m.decl.params.iter().skip(1) {
                    match self.resolve_type(&p.ty) {
                        Some(Type::Unit) => {
                            self.error(Diagnostic::error(
                                "a parameter cannot have type `Unit`",
                                p.ty.span,
                            ));
                            ok = false;
                        }
                        Some(t) => params.push(t),
                        None => ok = false,
                    }
                }
                let ret = match &m.decl.ret {
                    None => Type::Unit,
                    Some(t) => self.resolve_type(t).unwrap_or_else(|| {
                        ok = false;
                        Type::Unit
                    }),
                };
                let body = format!("{}{DEFAULT_SUFFIX}", m.decl.name.name);
                methods.push(WantedMethod {
                    name: name.to_string(),
                    params,
                    ret,
                    ok,
                    default: index.get(body.as_str()).copied(),
                });
            }
            wanted.insert(key, methods);
        }
        self.cur_mod = String::new();
        wanted
    }

    /// Check every implementation against its trait, and write the functions
    /// a trait needs: `Type::method` for each default a type does not
    /// replace, and `Trait::method`, which calls the right one at run time.
    fn link_traits(
        &mut self,
        program: &ast::Program,
        linked: &[Linked],
        funcs: &[ast::FnDecl],
        max_params: usize,
    ) {
        let wanted = self.wanted_methods(program, funcs, max_params);
        // Where each declaration starts identifies it.
        let mut declarations: HashMap<usize, usize> = HashMap::new();
        for (i, f) in funcs.iter().enumerate() {
            declarations.entry(f.name.span.start).or_insert(i);
        }
        // each trait's methods by name
        let by_name: HashMap<&str, HashMap<&str, &WantedMethod>> = wanted
            .iter()
            .map(|(key, methods)| {
                let named = methods.iter().map(|m| (m.name.as_str(), m)).collect();
                (key.as_str(), named)
            })
            .collect();
        let mut slots = 0;
        let mut too_large = false;
        let mut next = self.generics.first_synthetic;
        for l in linked {
            let imp = &program.impls[l.imp];
            self.cur_mod = imp.module.clone();
            let public = self.public.contains(&l.trait_key);
            let methods = &wanted[&l.trait_key];
            slots += methods.len();
            if slots > MAX_TRAIT_SLOTS {
                self.error(Diagnostic::error(
                    format!(
                        "too many methods across trait implementations (limit is {MAX_TRAIT_SLOTS})"
                    ),
                    imp.owner.span,
                ));
                // The program is rejected: stop writing code, but still
                // declare the trait methods so their calls are not reported.
                too_large = true;
                break;
            }
            let (tname, owner) = (&imp.trait_name.name, &imp.owner.name);
            let mut declared = HashSet::new();
            for f in &imp.methods {
                let name = method_name(&f.name.name);
                let Some(&want) = by_name[l.trait_key.as_str()].get(name) else {
                    self.error(
                        Diagnostic::error(
                            format!("trait `{tname}` has no method `{name}`"),
                            f.name.span,
                        )
                        .with_note(format!("put other methods in `impl {owner} {{ .. }}`")),
                    );
                    continue;
                };
                declared.insert(name);
                if public {
                    self.public.insert(f.name.name.clone());
                }
                if let Some(p) = f.type_params.first() {
                    self.error(Diagnostic::error(
                        "a method of a trait cannot be generic",
                        p.name.span,
                    ));
                    continue;
                }
                let sig = declarations
                    .get(&f.name.span.start)
                    .and_then(|&i| self.decl_sigs[i].clone());
                let Some(sig) = sig.filter(|s| s.ok && want.ok) else {
                    continue;
                };
                let problem = if f.is_async {
                    Some("a method of a trait cannot be `async` yet".to_string())
                } else if f.params.first().is_none_or(|p| p.name.name != "self") {
                    Some(format!(
                        "`{name}` must take `self`, as trait `{tname}` declares it"
                    ))
                } else if sig.params[1..] != want.params[..] || sig.ret != want.ret {
                    Some(format!("`{owner}::{name}` does not match trait `{tname}`"))
                } else {
                    None
                };
                if let Some(message) = problem {
                    let params: String = want.params.iter().map(|t| format!(", {t}")).collect();
                    let ret = match &want.ret {
                        Type::Unit => String::new(),
                        t => format!(" -> {t}"),
                    };
                    self.error(
                        Diagnostic::error(message, f.name.span).with_note(format!(
                            "the trait declares `fn {name}(self{params}){ret}`"
                        )),
                    );
                }
            }
            let mut missing = Vec::new();
            for want in methods {
                if declared.contains(want.name.as_str()) {
                    continue;
                }
                match want.default {
                    Some(default) => {
                        if self.default_method(l, want, default, next, imp.owner.span) {
                            next += 1;
                        }
                    }
                    None => missing.push(format!("`{}`", want.name)),
                }
            }
            if !missing.is_empty() {
                self.error(Diagnostic::error(
                    format!(
                        "`impl {tname} for {owner}` is missing {}",
                        missing.join(", ")
                    ),
                    imp.owner.span,
                ));
            }
        }
        for key in self.trait_list.clone() {
            let span = program.traits[self.traits[&key].decl].name.span;
            for want in &wanted[&key] {
                self.dispatcher(&key, want, next, span, !too_large);
                next += 1;
            }
        }
        self.cur_mod = String::new();
    }

    /// `Type::method` for a default the type keeps: it calls the trait's body
    /// with `self` seen as the trait.
    fn default_method(
        &mut self,
        l: &Linked,
        want: &WantedMethod,
        default: u32,
        index: u32,
        span: Span,
    ) -> bool {
        let key = format!("{}.{}", l.type_key, want.name);
        let shown = short_name(&l.type_key).to_string();
        let clash = self.fns.contains_key(&key)
            || self
                .enums
                .get(&l.type_key)
                .is_some_and(|e| e.variants.iter().any(|(v, _)| *v == want.name));
        if clash {
            self.error(Diagnostic::error(
                format!(
                    "`{shown}` already has something named `{}`, which trait `{}` also provides",
                    want.name,
                    short_name(&l.trait_key)
                ),
                span,
            ));
            return false;
        }
        let self_ty = if self.structs.contains_key(&l.type_key) {
            Type::Struct(l.type_key.clone())
        } else {
            Type::Enum(l.type_key.clone())
        };
        let info = &self.traits[&l.trait_key];
        let variant = info.impls.iter().position(|t| *t == l.type_key);
        let variant = variant.expect("linked implementations are listed") as u32;
        let mut params = vec![self_ty.clone()];
        params.extend(want.params.iter().cloned());
        let mut args = locals(&params, span);
        args[0] = hir::Expr {
            kind: hir::ExprKind::EnumNew {
                def: info.def,
                variant,
                fields: vec![args[0].clone()],
            },
            ty: Type::Trait(l.trait_key.clone()),
            span,
        };
        let body = return_call(default, args, &want.ret, span);
        self.calls.push((index, default, span));
        let public = self.public.contains(&l.trait_key);
        self.add_synthetic(key, index, params, want, public, body);
        true
    }

    /// `Trait::method`: one branch per implementing type.
    fn dispatcher(
        &mut self,
        trait_key: &str,
        want: &WantedMethod,
        index: u32,
        span: Span,
        branches: bool,
    ) {
        let mut params = vec![Type::Trait(trait_key.to_string())];
        params.extend(want.params.iter().cloned());
        let mut body = Vec::new();
        let implementors = if branches {
            &self.traits[trait_key].impls[..]
        } else {
            &[]
        };
        for (variant, type_key) in implementors.iter().enumerate() {
            // A missing function has been reported already.
            let Some(target) = self.fns.get(&format!("{type_key}.{}", want.name)) else {
                continue;
            };
            let target = target.index;
            let mut args = locals(&params, span);
            let holder = args[0].clone();
            args[0] = hir::Expr {
                kind: hir::ExprKind::TupleField {
                    base: Box::new(holder.clone()),
                    field: 0,
                },
                ty: if self.structs.contains_key(type_key) {
                    Type::Struct(type_key.clone())
                } else {
                    Type::Enum(type_key.clone())
                },
                span,
            };
            body.push(hir::Stmt {
                kind: hir::StmtKind::If {
                    cond: hir::Expr {
                        kind: hir::ExprKind::IsVariant {
                            base: Box::new(holder),
                            variant: variant as u32,
                        },
                        ty: Type::Bool,
                        span,
                    },
                    then_body: return_call(target, args, &want.ret, span),
                    else_body: Vec::new(),
                },
                span,
            });
            self.calls.push((index, target, span));
        }
        let key = format!("{trait_key}.{}", want.name);
        let public = self.public.contains(trait_key);
        self.add_synthetic(key, index, params, want, public, body);
    }

    fn add_synthetic(
        &mut self,
        key: String,
        index: u32,
        params: Vec<Type>,
        want: &WantedMethod,
        public: bool,
        body: Vec<hir::Stmt>,
    ) {
        self.fns.insert(
            key.clone(),
            Sig {
                index,
                params: params.clone(),
                ret: want.ret.clone(),
                is_async: false,
                ok: want.ok,
                generic: None,
            },
        );
        self.methods.insert(key.clone());
        if public {
            self.public.insert(key.clone());
        }
        let name = display_fn(&key);
        self.synthetic_names.insert(index, name.clone());
        let arity = params.len() as u32;
        self.synthetic.push(hir::Function {
            ext: None,
            name,
            arity,
            params,
            local_count: arity,
            names: Vec::new(),
            ret: want.ret.clone(),
            body,
        });
    }

    /// The hidden enum of a trait, for the module's enum table.
    fn enum_def(&self, key: &str) -> hir::EnumDef {
        hir::EnumDef {
            name: short_name(key).to_string(),
            variants: self.enums[key]
                .variants
                .iter()
                .map(|(v, p)| (v.clone(), p.len() as u32))
                .collect(),
        }
    }

    fn trait_enum(&self, key: &str) -> hir::EnumDef {
        let mut variants: Vec<(String, u32)> = self.traits[key]
            .impls
            .iter()
            .map(|t| (short_name(t).to_string(), 1))
            .collect();
        if variants.is_empty() {
            // the format wants one; no value of it is ever built
            variants.push(("-".to_string(), 0));
        }
        hir::EnumDef {
            // no user type can contain a space; the VM shows the value inside
            name: format!("dyn {}", short_name(key)),
            variants,
        }
    }

    /// Recursive types are allowed, but every type needs at least one finite
    /// value: a struct needs all fields inhabited, an enum needs one variant
    /// whose payload is. Lists, maps and sets can always be empty. Computed
    /// as a least fixed point.
    fn check_inhabited(&mut self, spans: &[(String, Span)]) {
        fn has_values(
            t: &Type,
            done: &HashSet<String>,
            traits: &HashMap<String, TraitInfo>,
        ) -> bool {
            match t {
                Type::Tuple(ts) => ts.iter().all(|t| has_values(t, done, traits)),
                Type::Struct(n) | Type::Enum(n) => done.contains(n),
                Type::Result(ok, err) => {
                    has_values(ok, done, traits) || has_values(err, done, traits)
                }
                // A trait nobody implements yet is left alone: only a cycle
                // through its implementations makes a type impossible.
                Type::Trait(n) => traits.get(n).is_none_or(|info| {
                    info.impls.is_empty() || info.impls.iter().any(|t| done.contains(t))
                }),
                // `None` needs nothing
                Type::Option(_) => true,
                _ => true,
            }
        }
        let mut done: HashSet<String> = HashSet::new();
        loop {
            let mut changed = false;
            for (n, info) in &self.structs {
                if info.ok
                    && !done.contains(n)
                    && info
                        .fields
                        .iter()
                        .all(|(_, t)| has_values(t, &done, &self.traits))
                {
                    done.insert(n.clone());
                    changed = true;
                }
            }
            for (n, info) in &self.enums {
                if info.ok
                    && !done.contains(n)
                    && info
                        .variants
                        .iter()
                        .any(|(_, p)| p.iter().all(|t| has_values(t, &done, &self.traits)))
                {
                    done.insert(n.clone());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (name, span) in spans {
            let usable = self.structs.get(name).is_some_and(|i| i.ok)
                || self.enums.get(name).is_some_and(|i| i.ok);
            if usable && !done.contains(name) {
                if self.first_shape_error(name) {
                    self.error(
                        Diagnostic::error(
                            format!("type `{}` has no finite values", generics::cut(name)),
                            *span,
                        )
                        .with_note(
                            "it contains itself with no way to stop; add an enum variant without the recursive part (like `Nil`), or hold it in a `List`",
                        ),
                    );
                }
                if let Some(i) = self.structs.get_mut(name) {
                    i.ok = false;
                }
                if let Some(i) = self.enums.get_mut(name) {
                    i.ok = false;
                }
            }
        }
    }

    /// Record each module's imports and which items are `pub`.
    fn collect_imports(&mut self, program: &ast::Program) {
        for f in &program.funcs {
            if f.public {
                self.public.insert(f.name.name.clone());
            }
        }
        for d in &program.structs {
            if d.public {
                self.public.insert(d.name.name.clone());
            }
        }
        for d in &program.enums {
            if d.public {
                self.public.insert(d.name.name.clone());
            }
        }
        for d in &program.traits {
            if d.public {
                self.public.insert(d.name.name.clone());
            }
        }
        for imp in &program.imports {
            let (alias, target) = (imp.alias().to_string(), imp.target());
            let map = self.imports.entry(imp.module.clone()).or_default();
            match map.entry(alias) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    self.diags.push(Diagnostic::error(
                        format!("a module named `{}` is already imported here", e.key()),
                        imp.span,
                    ));
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(target);
                }
            }
        }
    }

    /// The registry key for a name written in the current module: unqualified
    /// names belong to the module itself, `alias::name` to an imported one.
    /// Reports use of a private item from another module.
    fn resolve_item(&mut self, name: &str, span: Span) -> String {
        let key = match name.split_once("::") {
            Some((alias, rest)) => match self.imports.get(&self.cur_mod).and_then(|m| m.get(alias))
            {
                Some(target) => format!("{target}::{rest}"),
                None => return name.to_string(),
            },
            None if self.cur_mod.is_empty() => return name.to_string(),
            None => format!("{}::{name}", self.cur_mod),
        };
        let known = self.fns.contains_key(&key)
            || self.structs.contains_key(&key)
            || self.enums.contains_key(&key)
            || self.traits.contains_key(&key)
            || self.types.templates.contains_key(&key)
            || self.consts.contains_key(&key);
        // the same in every module
        if !known && name == JSON && self.json {
            return name.to_string();
        }
        if !known
            && ITERATOR_NAMES.contains(&name)
            && (self.fns.contains_key(name) || self.types.templates.contains_key(name))
        {
            return name.to_string();
        }
        if known && module_of(&key) != self.cur_mod && !self.public.contains(&key) {
            self.error(
                Diagnostic::error(
                    format!("`{name}` is private to module `{}`", module_of(&key)),
                    span,
                )
                .with_note("declare it with `pub` to use it from other modules"),
            );
        }
        key
    }

    fn collect_signatures(&mut self, funcs: &[ast::FnDecl], max_params: usize) {
        for (i, f) in funcs.iter().enumerate() {
            let name = &f.name.name;
            self.cur_mod = module_of(name).to_string();
            if let Some(owner) = &f.owner {
                if !self.check_owner(owner, name, f.owner_arity) {
                    self.decl_sigs.push(None);
                    continue;
                }
            }
            if BUILTINS.contains(&short_name(name)) {
                self.error(
                    Diagnostic::error(
                        format!("`{name}` is built in and cannot be redefined"),
                        f.name.span,
                    )
                    .with_note("choose another name for this function"),
                );
                self.decl_sigs.push(None);
                continue;
            }
            if self.fns.contains_key(name) {
                let mut problem = Diagnostic::error(
                    format!("function `{}` is already defined", display_fn(name)),
                    f.name.span,
                );
                if f.owner.is_some() {
                    problem = problem.with_note(
                        "a type has one method of each name, whether from its own `impl` or a trait",
                    );
                }
                self.error(problem);
                self.decl_sigs.push(None);
                continue;
            }
            let mut ok = true;
            let mut generic = None;
            if !f.type_params.is_empty() {
                let (number, valid) = self.declare_generic(i, f);
                generic = Some(number);
                ok = valid;
            }
            if f.params.len() > max_params {
                self.error(Diagnostic::error(
                    format!("too many parameters (limit is {max_params})"),
                    f.name.span,
                ));
                ok = false;
            }
            let mut params = Vec::new();
            for p in &f.params {
                match self.resolve_type(&p.ty) {
                    Some(Type::Unit) => {
                        self.error(Diagnostic::error(
                            "a parameter cannot have type `Unit`",
                            p.ty.span,
                        ));
                        ok = false;
                        params.push(Type::Unit);
                    }
                    Some(t) => params.push(t),
                    None => {
                        ok = false;
                        params.push(Type::Unit);
                    }
                }
            }
            let ret = match &f.ret {
                None => Type::Unit,
                Some(t) => self.resolve_type(t).unwrap_or_else(|| {
                    ok = false;
                    Type::Unit
                }),
            };
            if generic.is_some() {
                ok = ok && self.check_params_used(f, &params, &ret);
                self.type_params.clear();
            }
            let sig = Sig {
                index: if generic.is_some() {
                    u32::MAX
                } else {
                    i as u32 + 1
                },
                params,
                ret,
                is_async: f.is_async,
                ok,
                generic,
            };
            if f.owner.is_some() && f.params.first().is_some_and(|p| p.name.name == "self") {
                self.methods.insert(name.clone());
            }
            self.fns.insert(name.clone(), sig.clone());
            self.decl_sigs.push(Some(sig));
        }
    }

    /// Evaluate the top-level constants. A constant may use one declared
    /// later, or in another module, so they are computed in dependency order
    /// (without recursion: a long chain must not overflow the stack).
    fn collect_consts(&mut self, decls: &[ast::ConstDecl]) {
        let mut index: HashMap<&str, usize> = HashMap::new();
        for (i, d) in decls.iter().enumerate() {
            let name = d.name.name.as_str();
            if self.fns.contains_key(name) || self.consts.contains_key(name) {
                let what = if self.consts.contains_key(name) {
                    "constant"
                } else {
                    "function"
                };
                self.error(Diagnostic::error(
                    format!("a {what} named `{name}` is already defined"),
                    d.name.span,
                ));
                continue;
            }
            index.insert(name, i);
            // A placeholder, so that uses stay silent if the value fails.
            self.consts.insert(name.to_string(), Var::constant(None));
            if d.public {
                self.public.insert(name.to_string());
            }
        }

        const NEW: u8 = 0;
        const OPEN: u8 = 1;
        const DONE: u8 = 2;
        let mut state = vec![NEW; decls.len()];
        for root in 0..decls.len() {
            if index.get(decls[root].name.name.as_str()) != Some(&root) {
                continue;
            }
            let mut stack = vec![root];
            while let Some(&i) = stack.last() {
                let d = &decls[i];
                self.cur_mod = module_of(&d.name.name).to_string();
                match state[i] {
                    NEW => {
                        state[i] = OPEN;
                        let mut names = Vec::new();
                        mentioned(&d.value, &mut names);
                        for name in names {
                            let Some(key) = self.const_key(name) else {
                                continue;
                            };
                            let Some(&j) = index.get(key.as_str()) else {
                                continue;
                            };
                            if state[j] == NEW {
                                stack.push(j);
                            } else if state[j] == OPEN {
                                self.error(Diagnostic::error(
                                    format!(
                                        "the constant `{}` depends on itself",
                                        decls[j].name.name
                                    ),
                                    d.value.span,
                                ));
                            }
                        }
                    }
                    OPEN => {
                        let known = self.const_value(d);
                        self.consts
                            .insert(d.name.name.clone(), Var::constant(known));
                        state[i] = DONE;
                        stack.pop();
                    }
                    _ => {
                        stack.pop();
                    }
                }
            }
        }
    }

    /// The type and value of one `const`, or `None` after reporting why it has
    /// none.
    fn const_value(&mut self, d: &ast::ConstDecl) -> Option<(Type, hir::ExprKind)> {
        let declared = match &d.ty {
            Some(t) => Some(self.resolve_type(t)?),
            None => None,
        };
        if let Some((span, what)) = self.not_constant(&d.value) {
            self.error(Diagnostic::error(what, span).with_note(
                "a `const` is computed by the compiler from literals and other constants",
            ));
            return None;
        }
        let e = self.expr_with(&d.value, declared.as_ref())?;
        if let Some(t) = declared {
            if e.ty != t {
                self.error(Diagnostic::error(
                    format!("mismatched types: expected `{t}`, found `{}`", e.ty),
                    e.span,
                ));
                return None;
            }
        }
        match fold_const(&e) {
            Ok(value) => Some((e.ty, value)),
            Err(problem) => {
                self.error(problem);
                None
            }
        }
    }

    /// The first part of `e` that the compiler cannot compute.
    fn not_constant(&mut self, e: &ast::Expr) -> Option<(Span, String)> {
        match &e.kind {
            AE::Closure(_) | AE::CallValue { .. } => Some((
                e.span,
                "functions are not computed by the compiler".to_string(),
            )),
            AE::Int(_)
            | AE::LargeInt(_)
            | AE::Float(_)
            | AE::Char(_)
            | AE::Bool(_)
            | AE::Str(_) => None,
            AE::Ident(n) if self.is_constant(n) => None,
            AE::Ident(n) => Some((e.span, format!("`{n}` is not a constant"))),
            AE::Unary { operand, .. } => self.not_constant(operand),
            AE::Binary { lhs, rhs, .. } => {
                self.not_constant(lhs).or_else(|| self.not_constant(rhs))
            }
            _ => Some((
                e.span,
                "this expression cannot be computed by the compiler".to_string(),
            )),
        }
    }

    /// `impl Type` needs a struct or enum of the same module, and a method of
    /// an enum cannot be named like one of its variants.
    fn check_owner(&mut self, owner: &ast::Ident, function: &str, arity: usize) -> bool {
        let key = if self.cur_mod.is_empty() {
            owner.name.clone()
        } else {
            format!("{}::{}", self.cur_mod, owner.name)
        };
        let generic = self.types.templates.contains_key(&key);
        if !generic && !self.structs.contains_key(&key) && !self.enums.contains_key(&key) {
            self.error(
                Diagnostic::error(
                    format!("there is no struct or enum named `{}` here", owner.name),
                    owner.span,
                )
                .with_note("`impl` adds methods to a type declared in the same module"),
            );
            return false;
        }
        let params = self.template_params(&key);
        if params.len() != arity {
            let problem = if generic {
                let params = params.join(", ");
                Diagnostic::error(
                    format!(
                        "`impl` must name the type parameters of `{}`: write `impl<{params}> {}<{params}>`",
                        owner.name, owner.name
                    ),
                    owner.span,
                )
            } else {
                Diagnostic::error(
                    format!("type `{}` takes no type arguments", owner.name),
                    owner.span,
                )
            };
            self.error(problem);
            return false;
        }
        let method = function.rsplit('.').next().unwrap_or(function);
        let layout = if generic { self.opaque_key(&key) } else { key };
        let clash = self
            .enums
            .get(&layout)
            .is_some_and(|e| e.variants.iter().any(|(v, _)| v == method));
        if clash {
            self.error(Diagnostic::error(
                format!("`{}` already has a variant named `{method}`", owner.name),
                owner.span,
            ));
        }
        !clash
    }

    /// `base.method(args)`.
    fn method_call(
        &mut self,
        base: &ast::Expr,
        method: &ast::Ident,
        args: &[ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let receiver = self.expr(base);
        let found = match receiver.as_ref().map(|r| &r.ty) {
            Some(Type::Struct(key) | Type::Enum(key) | Type::Trait(key)) => {
                let fkey = format!("{}.{}", self.base_key(key), method.name);
                match self.fns.get(&fkey) {
                    Some(sig) => Some((fkey, sig.clone())),
                    None => {
                        let field = self
                            .structs
                            .get(key)
                            .is_some_and(|s| s.fields.iter().any(|(f, _)| *f == method.name));
                        let mut problem = Diagnostic::error(
                            format!("`{key}` has no method `{}`", method.name),
                            method.span,
                        );
                        if field {
                            problem = problem.with_note(format!(
                                "`{}` is a field: read it without `()`, or call the function it holds with `(value.{0})(..)`",
                                method.name
                            ));
                        }
                        self.error(problem);
                        None
                    }
                }
            }
            Some(Type::Param(p)) => self.bound_method(p, method),
            Some(ty) => {
                let mut problem = Diagnostic::error(
                    format!("a value of type `{ty}` has no methods"),
                    method.span,
                );
                let name = method.name.as_str();
                if BUILTINS.contains(&name) || matches!(name, "unwrap" | "unwrap_or") {
                    problem = problem.with_note(format!("write `{name}(value, ..)`"));
                }
                self.error(problem);
                None
            }
            None => None,
        };
        let found = found.filter(|(fkey, _)| {
            let is_method = self.methods.contains(fkey);
            if !is_method {
                self.error(Diagnostic::error(
                    format!(
                        "`{0}` takes no `self`: call it as `{0}(..)`",
                        display_fn(fkey)
                    ),
                    method.span,
                ));
            }
            is_method
        });
        let Some((fkey, sig)) = found else {
            for a in args {
                self.expr(a);
            }
            return None;
        };
        self.check_visible(&fkey, method.span);
        if sig.generic.is_some() {
            let name = display_fn(&fkey);
            return self.generic_call(&name, &sig, receiver, args, expected, span);
        }
        let checked = self.arguments(&sig, 1, args);
        self.user_call(&display_fn(&fkey), sig, receiver, checked, span)
    }

    /// `Type::name(args)`, when it is not a variant of an enum. `None` means
    /// "not an associated function".
    fn associated_call(
        &mut self,
        path: &ast::VariantPath,
        args: &[ast::Expr],
        parens: bool,
        expected: Option<&Type>,
        span: Span,
    ) -> Option<Option<hir::Expr>> {
        let (tname, fname) = (&path.enum_name, &path.variant);
        let key = self.resolve_item(&tname.name, tname.span);
        let is_struct = self.structs.contains_key(&key) || self.is_struct_template(&key);
        let is_enum = self.enums.contains_key(&key) || self.is_enum_template(&key);
        let layout = if self.types.templates.contains_key(&key) {
            self.opaque_key(&key)
        } else {
            key.clone()
        };
        let is_variant = self
            .enums
            .get(&layout)
            .is_some_and(|e| e.variants.iter().any(|(v, _)| *v == fname.name));
        if is_variant || !(is_struct || is_enum) {
            return None;
        }
        let fkey = format!("{key}.{}", fname.name);
        let Some(sig) = self.fns.get(&fkey).cloned() else {
            if !is_struct {
                return None; // reported as a missing variant
            }
            for a in args {
                self.expr(a);
            }
            self.error(Diagnostic::error(
                format!("`{}` has no function `{}`", tname.name, fname.name),
                fname.span,
            ));
            return Some(None);
        };
        self.check_visible(&fkey, fname.span);
        if sig.generic.is_some() && parens {
            let name = display_fn(&fkey);
            return Some(self.generic_call(&name, &sig, None, args, expected, span));
        }
        let checked = self.arguments(&sig, 0, args);
        if !parens {
            self.error(Diagnostic::error(
                format!("`{0}` is a function: write `{0}(..)`", display_fn(&fkey)),
                span,
            ));
            return Some(None);
        }
        Some(self.user_call(&display_fn(&fkey), sig, None, checked, span))
    }

    fn check_visible(&mut self, fkey: &str, span: Span) {
        if module_of(fkey) != self.cur_mod && !self.public.contains(fkey) {
            self.error(
                Diagnostic::error(
                    format!(
                        "`{}` is private to module `{}`",
                        display_fn(fkey),
                        module_of(fkey)
                    ),
                    span,
                )
                .with_note("declare it with `pub` to use it from other modules"),
            );
        }
    }

    /// Check the arguments of a call to `sig`, after `skip` parameters.
    fn arguments(&mut self, sig: &Sig, skip: usize, args: &[ast::Expr]) -> Vec<Option<hir::Expr>> {
        args.iter()
            .enumerate()
            .map(|(i, a)| {
                let expected = sig.params.get(i + skip).filter(|_| sig.ok);
                self.expr_with(a, expected)
            })
            .collect()
    }

    /// The call of a user function once its arguments are checked. `receiver`
    /// is the value before the `.` of a method call.
    fn user_call(
        &mut self,
        name: &str,
        sig: Sig,
        receiver: Option<hir::Expr>,
        checked: Vec<Option<hir::Expr>>,
        span: Span,
    ) -> Option<hir::Expr> {
        if !sig.ok {
            return None; // the signature's own error was reported
        }
        let wanted = &sig.params[usize::from(receiver.is_some())..];
        if checked.len() != wanted.len() {
            let plural = if wanted.len() == 1 { "" } else { "s" };
            self.error(Diagnostic::error(
                format!(
                    "function `{name}` takes {} argument{plural}, but {} {} supplied",
                    wanted.len(),
                    checked.len(),
                    if checked.len() == 1 { "was" } else { "were" }
                ),
                span,
            ));
            return None;
        }
        let mut good = true;
        let mut hir_args: Vec<hir::Expr> = receiver.into_iter().collect();
        for (i, (arg, want)) in checked.into_iter().zip(wanted).enumerate() {
            match arg {
                Some(a) if a.ty == *want => hir_args.push(a),
                Some(a) => {
                    good = false;
                    self.error(
                        Diagnostic::error(
                            format!("mismatched types: expected `{want}`, found `{}`", a.ty),
                            a.span,
                        )
                        .with_note(format!("in argument {} of the call to `{name}`", i + 1)),
                    );
                }
                None => good = false,
            }
        }
        if !good {
            return None;
        }
        let caller = if self.ret.is_some() { self.cur_fn } else { 0 };
        self.calls.push((caller, sig.index, span));
        let (kind, ty) = if sig.is_async {
            (
                hir::ExprKind::Spawn {
                    func: sig.index,
                    args: hir_args,
                },
                Type::Task(Box::new(sig.ret)),
            )
        } else {
            (
                hir::ExprKind::Call {
                    func: sig.index,
                    args: hir_args,
                },
                sig.ret,
            )
        };
        Some(hir::Expr { kind, ty, span })
    }

    /// Check one function body. Returns `None` if the declaration was rejected
    /// or its body has errors.
    fn function(&mut self, f: &ast::FnDecl, decl_index: usize) -> Option<hir::Function> {
        let sig = self.decl_sigs[decl_index].clone()?;
        self.function_body(f, sig)
    }

    /// Check the body of `f` under the signature `sig`.
    fn function_body(&mut self, f: &ast::FnDecl, sig: Sig) -> Option<hir::Function> {
        let errors_before = self.diags.len();
        if let Some(x) = &f.ext {
            return self.extern_function(f, x, &sig, errors_before);
        }
        self.scopes = vec![HashMap::new()];
        self.next_slot = 0;
        self.names = Names::default();
        self.loop_depth = 0;
        self.cur_mod = module_of(&f.name.name).to_string();
        self.fn_name = display_fn(&f.name.name);
        self.ret = Some(sig.ok.then(|| sig.ret.clone()));
        self.cur_fn = sig.index;

        for (p, ty) in f.params.iter().zip(sig.params.iter()) {
            let slot = self.next_slot;
            self.next_slot += 1;
            self.names.add(slot, &p.name.name);
            let scope = self.scopes.last_mut().expect("scope stack is never empty");
            if scope.contains_key(&p.name.name) {
                self.diags.push(Diagnostic::error(
                    format!("parameter `{}` is declared more than once", p.name.name),
                    p.name.span,
                ));
                continue;
            }
            scope.insert(
                p.name.name.clone(),
                Var {
                    slot,
                    ty: sig.ok.then(|| ty.clone()),
                    mutable: false,
                    value: None,
                },
            );
        }

        if sig.ok {
            for (p, ty) in f.params.iter().zip(&sig.params) {
                self.note(p.name.span, ty);
            }
        }
        let body = self.stmts(&f.body.stmts);
        let clean = self.diags.len() == errors_before;
        if clean && sig.ok && sig.ret != Type::Unit && !diverges(&body) {
            self.error(
                Diagnostic::error(
                    format!(
                        "function `{}` may finish without returning a value",
                        display_fn(&f.name.name)
                    ),
                    f.name.span,
                )
                .with_note(format!(
                    "every path must end in `return` of type `{}`; `while` and `for` loops are assumed to be able to end, use `loop` for an endless one",
                    sig.ret
                )),
            );
            return None;
        }
        if !clean {
            return None;
        }
        Some(hir::Function {
            ext: None,
            name: display_fn(&f.name.name),
            arity: f.params.len() as u32,
            params: sig.params.clone(),
            local_count: self.next_slot,
            names: std::mem::take(&mut self.names).list(),
            ret: sig.ret,
            body,
        })
    }

    /// An `extern fn` has no body; only its C types need checking.
    fn extern_function(
        &mut self,
        f: &ast::FnDecl,
        x: &ast::ExternDecl,
        sig: &Sig,
        errors_before: usize,
    ) -> Option<hir::Function> {
        use brique_types::CType;
        let mut params = Vec::new();
        for t in &x.param_types {
            match CType::from_name(&t.name) {
                Some(c) if c != CType::Unit => params.push(c),
                _ => self.error(
                    Diagnostic::error(
                        format!(
                            "`extern` parameters must be `Int`, `Int32` or `Float`, found `{}`",
                            t.name
                        ),
                        t.span,
                    )
                    .with_note(
                        "`Int` is a 64-bit integer, `Int32` a C `int`, `Float` a C `double`",
                    ),
                ),
            }
        }
        let ret = match &x.ret {
            None => CType::Unit,
            Some(t) => CType::from_name(&t.name).unwrap_or_else(|| {
                self.error(Diagnostic::error(
                    format!(
                        "`extern` return types must be `Int`, `Int32`, `Float` or `Unit`, found `{}`",
                        t.name
                    ),
                    t.span,
                ));
                CType::Unit
            }),
        };
        if params.len() > 4 {
            self.error(Diagnostic::error(
                "an `extern` function can have at most 4 parameters",
                f.name.span,
            ));
        }
        if self.diags.len() != errors_before || !sig.ok {
            return None;
        }
        let name = &f.name.name;
        Some(hir::Function {
            ext: Some(hir::ExternSig {
                lib: x.lib.clone(),
                symbol: name.rsplit("::").next().unwrap_or(name).to_string(),
                params,
                ret,
            }),
            name: name.clone(),
            arity: f.params.len() as u32,
            params: sig.params.clone(),
            local_count: f.params.len() as u32,
            names: Vec::new(),
            ret: sig.ret.clone(),
            body: Vec::new(),
        })
    }

    fn unknown_variable(&mut self, name: &str, span: Span) {
        let note = if self.ret.is_some() && self.main_vars.contains_key(name) {
            "a module cannot use the top-level variables of the entry file; pass the value as a parameter"
        } else if BUILTINS.contains(&name)
            || closures::HIGHER_ORDER.contains(&name)
            || closures::LIBRARY.contains(&name)
        {
            "a built-in function is not a value; call it in a closure: `|x| ..`"
        } else {
            "variables must be declared with `let` or `var` before use"
        };
        self.error(Diagnostic::error(format!("unknown variable `{name}`"), span).with_note(note));
    }

    /// A function can use the top-level variables of the entry file, but not
    /// before they exist: report each top-level call that can reach a use of a
    /// variable initialized only later.
    fn check_initialization(&mut self, funcs: &[ast::FnDecl]) {
        // For every function, the variable it needs that is initialized last.
        let mut callers: HashMap<u32, Vec<u32>> = HashMap::new();
        for &(caller, callee, _) in &self.calls {
            if caller != 0 {
                callers.entry(callee).or_default().push(caller);
            }
        }
        let end = |slot: u32| self.main_decl_end.get(&slot).copied().unwrap_or(0);
        let mut uses = self.global_uses.clone();
        uses.sort_by_key(|&(f, slot)| (std::cmp::Reverse(end(slot)), f));
        let mut needs: HashMap<u32, u32> = HashMap::new();
        let mut todo = Vec::new();
        for (f, slot) in uses {
            todo.push(f);
            while let Some(f) = todo.pop() {
                if let std::collections::hash_map::Entry::Vacant(e) = needs.entry(f) {
                    e.insert(slot);
                    todo.extend(callers.get(&f).into_iter().flatten());
                }
            }
        }

        let mut early = Vec::new();
        for &(caller, callee, span) in &self.calls {
            if caller != 0 {
                continue;
            }
            let Some(&slot) = needs.get(&callee) else {
                continue;
            };
            if span.start >= end(slot) {
                continue;
            }
            let var = self.main_vars.iter().find(|(_, v)| v.slot == slot);
            let var = var.map_or("?", |(name, _)| name.as_str());
            // Table index 0 is the top-level code; signatures follow in order.
            let function = self
                .decl_sigs
                .iter()
                .position(|s| s.as_ref().is_some_and(|s| s.index == callee))
                .and_then(|i| funcs.get(i))
                .map(|f| display_fn(&f.name.name))
                .or_else(|| self.synthetic_names.get(&callee).cloned())
                .unwrap_or_else(|| "?".to_string());
            early.push(
                Diagnostic::error(
                    format!(
                        "`{function}` uses the variable `{var}`, which is not initialized yet at this point"
                    ),
                    span,
                )
                .with_note(format!("declare `{var}` before this call")),
            );
        }
        self.diags.extend(early);
    }

    /// A worker has values of its own: its function, and what it calls, can use
    /// no top-level variable, and no function written in C.
    fn check_workers(&mut self, funcs: &[ast::FnDecl]) {
        let foreign: HashSet<u32> = (funcs.iter())
            .zip(&self.decl_sigs)
            .filter(|(f, _)| f.ext.is_some())
            .filter_map(|(_, s)| s.as_ref().map(|s| s.index))
            .collect();
        let mut errors = Vec::new();
        for &(function, span) in &self.workers {
            let mut reached = HashSet::from([function]);
            let mut todo = vec![function];
            while let Some(f) = todo.pop() {
                for &(caller, callee, _) in &self.calls {
                    if caller == f && reached.insert(callee) {
                        todo.push(callee);
                    }
                }
            }
            let variable = (self.global_uses.iter())
                .find(|(f, _)| reached.contains(f))
                .and_then(|(_, slot)| self.main_vars.iter().find(|(_, v)| v.slot == *slot));
            if let Some((name, _)) = variable {
                errors.push(
                    Diagnostic::error(
                        format!("a worker cannot use the top-level variable `{name}`"),
                        span,
                    )
                    .with_note(
                        "it has values of its own: send it what it needs with `send_message`",
                    ),
                );
            }
            if reached.iter().any(|f| foreign.contains(f)) {
                errors.push(Diagnostic::error(
                    "a worker cannot call a function written in C",
                    span,
                ));
            }
        }
        self.diags.extend(errors);
    }

    fn error(&mut self, mut d: Diagnostic) {
        // the usual advice does not apply to the copies a closure works on
        let advice = |n: &String| n.starts_with("declare it with `var`");
        if d.notes.iter().any(advice) {
            let name = d.message.split('`').nth(1).unwrap_or_default().to_string();
            if self.is_captured(&name) {
                d.notes = vec![format!(
                    "a closure works on its own copy of `{name}`, made when the closure is created; return the new value instead"
                )];
            }
        }
        self.diags.push(d);
    }

    /// What `name` stands for: a parameter, local or block constant first,
    /// then, in a function of the entry file, a top-level variable, and
    /// finally a top-level constant.
    fn lookup(&mut self, name: &str) -> Option<Var> {
        if let Some(v) = self.scopes.iter().rev().find_map(|s| s.get(name)) {
            return Some(v.clone());
        }
        if let Some(v) = self.capture(name) {
            return Some(v);
        }
        if self.ret.is_some() && self.cur_mod.is_empty() {
            if let Some(v) = self.main_vars.get(name).filter(|v| v.value.is_none()) {
                let mut v = v.clone();
                self.global_uses.push((self.cur_fn, v.slot));
                v.slot |= hir::GLOBAL_SLOT;
                return Some(v);
            }
        }
        if let Some(key) = self.const_key(name) {
            return self.consts.get(&key).cloned();
        }
        library_constant(name)
    }

    /// The key of the top-level constant `name` refers to from the current
    /// module, if there is one.
    fn const_key(&self, name: &str) -> Option<String> {
        let key = match name.split_once("::") {
            Some((alias, rest)) => {
                let target = self.imports.get(&self.cur_mod)?.get(alias)?;
                format!("{target}::{rest}")
            }
            None if self.cur_mod.is_empty() => name.to_string(),
            None => format!("{}::{name}", self.cur_mod),
        };
        self.consts.contains_key(&key).then_some(key)
    }

    /// Whether `name` currently stands for a constant.
    fn is_constant(&mut self, name: &str) -> bool {
        let found = self.scopes.iter().rev().find_map(|s| s.get(name)).cloned();
        match found.or_else(|| self.capture(name)) {
            Some(v) => v.value.is_some(),
            None => self.const_key(name).is_some() || library_constant(name).is_some(),
        }
    }

    fn stmts(&mut self, stmts: &[ast::Stmt]) -> Vec<hir::Stmt> {
        stmts.iter().filter_map(|s| self.stmt(s)).collect()
    }

    fn scoped(&mut self, stmts: &[ast::Stmt]) -> Vec<hir::Stmt> {
        self.scopes.push(HashMap::new());
        let out = self.stmts(stmts);
        self.scopes.pop();
        out
    }

    /// Check one pattern against the type it must match. Names it binds are
    /// appended to `binds` as `(name, slot, type, span)`.
    fn check_pattern(
        &mut self,
        p: &ast::Pattern,
        ty: &Type,
        binds: &mut Vec<(String, u32, Type, Span)>,
    ) -> Option<CPat> {
        use ast::PatKind as P;
        let mismatch = |this: &mut Self, what: &str| {
            this.error(Diagnostic::error(
                format!("mismatched types: this pattern is {what}, but the matched value has type `{ty}`"),
                p.span,
            ));
            None
        };
        match &p.kind {
            P::Wild => Some(CPat::Wild),
            P::Bind(name) => {
                // `None` is the variant of `Option` without a value, not a name.
                if name == "None" {
                    if !matches!(ty, Type::Option(_)) {
                        return mismatch(self, "`None`, a variant of `Option`");
                    }
                    return Some(CPat::Variant {
                        variant: 1,
                        args: Vec::new(),
                    });
                }
                if matches!(ty, Type::Result(..)) && matches!(name.as_str(), "Ok" | "Err")
                    || matches!(ty, Type::Option(_)) && name == "Some"
                {
                    self.error(Diagnostic::error(
                        format!("`{name}` needs parentheses here: write `{name}(x)`"),
                        p.span,
                    ));
                    return None;
                }
                if self.is_constant(name) {
                    self.error(
                        Diagnostic::error(
                            format!("the constant `{name}` cannot be used as a pattern"),
                            p.span,
                        )
                        .with_note("compare with `==`, or choose another name to bind the value"),
                    );
                    return None;
                }
                if binds.iter().any(|(n, ..)| n == name) {
                    self.error(Diagnostic::error(
                        format!("`{name}` is bound more than once in this pattern"),
                        p.span,
                    ));
                    return None;
                }
                let slot = self.hidden_slot();
                self.names.add(slot, name);
                binds.push((name.clone(), slot, ty.clone(), p.span));
                Some(CPat::Bind(slot))
            }
            P::Int(n) if *ty == Type::Int => Some(CPat::Int(*n)),
            P::Int(n) if matches!(ty, Type::Small(_) | Type::UInt) => {
                let fits = match ty {
                    Type::Small(s) => s.holds(*n),
                    _ => *n >= 0,
                };
                if !fits {
                    self.error(does_not_fit(&n.to_string(), ty, p.span));
                    return None;
                }
                Some(CPat::Int(*n))
            }
            P::Int(_) => mismatch(self, "an integer"),
            P::Char(c) if *ty == Type::Char => Some(CPat::Int(i64::from(u32::from(*c)))),
            P::Char(_) => mismatch(self, "a character"),
            P::Bool(b) if *ty == Type::Bool => Some(CPat::Bool(*b)),
            P::Bool(_) => mismatch(self, "a boolean"),
            P::Str(s) if *ty == Type::String => Some(CPat::Str(s.clone())),
            P::Str(_) => mismatch(self, "a string"),
            P::Tuple(ps) => {
                let Type::Tuple(ts) = ty else {
                    return mismatch(self, "a tuple");
                };
                if ts.len() != ps.len() {
                    self.error(Diagnostic::error(
                        format!(
                            "mismatched types: this tuple pattern has {} elements, but the value has {}",
                            ps.len(),
                            ts.len()
                        ),
                        p.span,
                    ));
                    return None;
                }
                let mut good = true;
                let mut subs = Vec::new();
                for (sp, st) in ps.iter().zip(ts) {
                    match self.check_pattern(sp, st, binds) {
                        Some(c) => subs.push(c),
                        None => good = false,
                    }
                }
                good.then_some(CPat::Tuple(subs))
            }
            P::Struct(sp) => self.check_struct_pattern(sp, ty, p.span, binds),
            P::Variant { path, args } if path.enum_name.name == "Result" => {
                self.check_result_pattern(&path.variant, args, ty, p.span, binds)
            }
            P::Variant { path, args } if path.enum_name.name == "Option" => {
                self.check_option_pattern(&path.variant, args, ty, p.span, binds)
            }
            P::Variant { path, args } => {
                let (ename, vname) = (&path.enum_name, &path.variant);
                let mut ekey = self.resolve_item(&ename.name, ename.span);
                if self.is_enum_template(&ekey) {
                    match ty {
                        Type::Enum(k) if self.base_key(k) == ekey => ekey = k.clone(),
                        _ => return mismatch(self, &format!("a variant of enum `{}`", ename.name)),
                    }
                }
                let Some(info) = self.enums.get(&ekey) else {
                    let problem = if self.traits.contains_key(&ekey) {
                        Diagnostic::error(format!("`{}` is a trait", ename.name), ename.span)
                            .with_note("which type a trait value holds cannot be matched: add a method to the trait instead")
                    } else {
                        Diagnostic::error(format!("unknown enum `{}`", ename.name), ename.span)
                    };
                    self.error(problem);
                    return None;
                };
                if !info.ok {
                    return None;
                }
                if *ty != Type::Enum(ekey.clone()) {
                    return mismatch(self, &format!("a variant of enum `{}`", ename.name));
                }
                let Some(vi) = info.variants.iter().position(|(n, _)| *n == vname.name) else {
                    self.error(Diagnostic::error(
                        format!("enum `{}` has no variant `{}`", ename.name, vname.name),
                        vname.span,
                    ));
                    return None;
                };
                let payload = info.variants[vi].1.clone();
                if payload.len() != args.len() {
                    self.error(Diagnostic::error(
                        format!(
                            "variant `{}::{}` carries {} value{}, but the pattern has {}",
                            ename.name,
                            vname.name,
                            payload.len(),
                            if payload.len() == 1 { "" } else { "s" },
                            args.len()
                        ),
                        p.span,
                    ));
                    return None;
                }
                let mut good = true;
                let mut subs = Vec::new();
                for (sp, st) in args.iter().zip(&payload) {
                    match self.check_pattern(sp, st, binds) {
                        Some(c) => subs.push(c),
                        None => good = false,
                    }
                }
                good.then_some(CPat::Variant {
                    variant: vi as u32,
                    args: subs,
                })
            }
        }
    }

    /// Turn a checked pattern into tests (`conds`, all of which must hold,
    /// in order) and bindings (`lets`, valid once they do). `path` is the
    /// expression for the value being matched.
    fn lower_pattern(
        &self,
        p: &CPat,
        path: &hir::Expr,
        conds: &mut Vec<hir::Expr>,
        lets: &mut Vec<hir::Stmt>,
    ) {
        let span = path.span;
        let lit_eq = |lit: hir::ExprKind| hir::Expr {
            kind: hir::ExprKind::Binary {
                op: BinaryOp::Eq,
                lhs: Box::new(path.clone()),
                rhs: Box::new(hir::Expr {
                    kind: lit,
                    ty: path.ty.clone(),
                    span,
                }),
            },
            ty: Type::Bool,
            span,
        };
        let member = |i: usize, ty: &Type| hir::Expr {
            kind: hir::ExprKind::TupleField {
                base: Box::new(path.clone()),
                field: i as u32,
            },
            ty: ty.clone(),
            span,
        };
        match p {
            CPat::Wild => {}
            CPat::Bind(slot) => lets.push(hir::Stmt {
                kind: hir::StmtKind::Let {
                    slot: *slot,
                    init: path.clone(),
                },
                span,
            }),
            CPat::Int(n) => conds.push(lit_eq(match path.ty {
                Type::UInt => hir::ExprKind::UInt(n.unsigned_abs()),
                Type::Char => hir::ExprKind::Char(
                    u32::try_from(*n)
                        .ok()
                        .and_then(char::from_u32)
                        .unwrap_or_default(),
                ),
                _ => hir::ExprKind::Int(*n),
            })),
            CPat::Bool(b) => conds.push(lit_eq(hir::ExprKind::Bool(*b))),
            CPat::Str(s) => conds.push(lit_eq(hir::ExprKind::Str(s.clone()))),
            CPat::Tuple(subs) => {
                let members: Vec<Type> = match &path.ty {
                    Type::Tuple(ts) => ts.clone(),
                    Type::Struct(n) => self.structs[n]
                        .fields
                        .iter()
                        .map(|(_, t)| t.clone())
                        .collect(),
                    _ => Vec::new(),
                };
                for (i, (sp, t)) in subs.iter().zip(&members).enumerate() {
                    self.lower_pattern(sp, &member(i, t), conds, lets);
                }
            }
            CPat::Variant { variant, args } => {
                conds.push(hir::Expr {
                    kind: hir::ExprKind::IsVariant {
                        base: Box::new(path.clone()),
                        variant: *variant,
                    },
                    ty: Type::Bool,
                    span,
                });
                let payload: Vec<Type> = match &path.ty {
                    Type::Enum(name) => self.enums[name].variants[*variant as usize].1.clone(),
                    Type::Result(ok, err) => {
                        vec![(**if *variant == 0 { ok } else { err }).clone()]
                    }
                    Type::Option(some) if *variant == 0 => vec![(**some).clone()],
                    _ => Vec::new(),
                };
                for (i, (sp, t)) in args.iter().zip(&payload).enumerate() {
                    self.lower_pattern(sp, &member(i, t), conds, lets);
                }
            }
        }
    }

    /// `Ok(p)` / `Err(p)`. A `Unit` payload is matched by `Ok()` or `Ok(_)`.
    fn check_result_pattern(
        &mut self,
        vname: &ast::Ident,
        args: &[ast::Pattern],
        ty: &Type,
        span: Span,
        binds: &mut Vec<(String, u32, Type, Span)>,
    ) -> Option<CPat> {
        let Type::Result(ok, err) = ty else {
            self.error(Diagnostic::error(
                format!(
                    "mismatched types: this pattern is a variant of `Result`, but the matched value has type `{ty}`"
                ),
                span,
            ));
            return None;
        };
        let (variant, payload) = match vname.name.as_str() {
            "Ok" => (0, ok),
            "Err" => (1, err),
            other => {
                self.error(Diagnostic::error(
                    format!("`Result` has no variant `{other}`; it has `Ok` and `Err`"),
                    vname.span,
                ));
                return None;
            }
        };
        let sub = if **payload == Type::Unit {
            match args {
                [] => CPat::Wild,
                [a] if a.kind == ast::PatKind::Wild => CPat::Wild,
                _ => {
                    self.error(Diagnostic::error(
                        format!(
                            "this `{0}` carries `Unit`: write `{0}()` or `{0}(_)`",
                            vname.name
                        ),
                        span,
                    ));
                    return None;
                }
            }
        } else {
            let [arg] = args else {
                self.error(Diagnostic::error(
                    format!(
                        "`{}` carries 1 value, but the pattern has {}",
                        vname.name,
                        args.len()
                    ),
                    span,
                ));
                return None;
            };
            self.check_pattern(arg, payload, binds)?
        };
        Some(CPat::Variant {
            variant,
            args: vec![sub],
        })
    }

    fn check_option_pattern(
        &mut self,
        vname: &ast::Ident,
        args: &[ast::Pattern],
        ty: &Type,
        span: Span,
        binds: &mut Vec<(String, u32, Type, Span)>,
    ) -> Option<CPat> {
        let Type::Option(some) = ty else {
            self.error(Diagnostic::error(
                format!(
                    "mismatched types: this pattern is a variant of `Option`, but the matched value has type `{ty}`"
                ),
                span,
            ));
            return None;
        };
        let (variant, payload) = match vname.name.as_str() {
            "Some" => (0, Some(some)),
            "None" => (1, None),
            other => {
                self.error(Diagnostic::error(
                    format!("`Option` has no variant `{other}`; it has `Some` and `None`"),
                    vname.span,
                ));
                return None;
            }
        };
        if args.len() != usize::from(payload.is_some()) {
            self.error(Diagnostic::error(
                format!(
                    "`{}` carries {} value{}, but the pattern has {}",
                    vname.name,
                    usize::from(payload.is_some()),
                    if payload.is_some() { "" } else { "s" },
                    args.len()
                ),
                span,
            ));
            return None;
        }
        let mut subs = Vec::new();
        if let (Some(payload), [arg]) = (payload, args) {
            subs.push(self.check_pattern(arg, payload, binds)?);
        }
        Some(CPat::Variant {
            variant,
            args: subs,
        })
    }

    /// `Some(x)`: the argument gives the whole type.
    fn option_some(
        &mut self,
        args: &[ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let want = match expected {
            Some(Type::Option(t)) => Some(&**t),
            _ => None,
        };
        let [arg] = args else {
            for a in args {
                self.expr(a);
            }
            self.error(Diagnostic::error(
                format!(
                    "`Some` takes 1 value, but {} {} supplied",
                    args.len(),
                    if args.len() == 1 { "was" } else { "were" }
                ),
                span,
            ));
            return None;
        };
        let value = self.expr_with(arg, want)?;
        if let Some(want) = want.filter(|w| **w != value.ty) {
            self.error(Diagnostic::error(
                format!("mismatched types: expected `{want}`, found `{}`", value.ty),
                value.span,
            ));
            return None;
        }
        if !value.ty.is_value() {
            self.error(Diagnostic::error(
                "an `Option` cannot hold a value of type `Unit`",
                value.span,
            ));
            return None;
        }
        Some(hir::Expr {
            ty: Type::Option(Box::new(value.ty.clone())),
            kind: hir::ExprKind::EnumNew {
                def: OPTION_ENUM,
                variant: 0,
                fields: vec![value],
            },
            span,
        })
    }

    /// `None`: its type comes from the context.
    fn option_none(&mut self, expected: Option<&Type>, span: Span) -> Option<hir::Expr> {
        let Some(ty @ Type::Option(_)) = expected else {
            let message = match expected {
                Some(other) => format!("mismatched types: expected `{other}`, found an `Option`"),
                None => "cannot infer the type of this `None`".to_string(),
            };
            self.error(
                Diagnostic::error(message, span).with_note(
                    "the type comes from the context, e.g. `let x: Option<Int> = None;`",
                ),
            );
            return None;
        };
        Some(hir::Expr {
            kind: hir::ExprKind::EnumNew {
                def: OPTION_ENUM,
                variant: 1,
                fields: Vec::new(),
            },
            ty: ty.clone(),
            span,
        })
    }

    /// `Ok(x)` / `Err(e)`. The argument determines only one of the two type
    /// parameters, so the whole type comes from the context.
    fn result_new(
        &mut self,
        name: &str,
        args: &[ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let Some(ty @ Type::Result(ok, err)) = expected else {
            for a in args {
                self.expr(a);
            }
            let message = match expected {
                Some(other) => format!("mismatched types: expected `{other}`, found a `Result`"),
                None => format!(
                    "cannot infer the {} type of this `{name}`",
                    if name == "Ok" { "error" } else { "success" }
                ),
            };
            self.error(Diagnostic::error(message, span).with_note(
                "the type comes from the context, e.g. `let r: Result<Int, String> = Ok(1);`",
            ));
            return None;
        };
        let variant = u32::from(name == "Err");
        let want = if variant == 0 { ok } else { err };
        let value = if args.is_empty() && **want == Type::Unit {
            hir::Expr {
                kind: hir::ExprKind::Unit,
                ty: Type::Unit,
                span,
            }
        } else {
            let [arg] = args else {
                for a in args {
                    self.expr(a);
                }
                self.error(Diagnostic::error(
                    format!(
                        "`{name}` takes 1 value, but {} {} supplied",
                        args.len(),
                        if args.len() == 1 { "was" } else { "were" }
                    ),
                    span,
                ));
                return None;
            };
            let value = self.expr_with(arg, Some(want))?;
            if value.ty != **want {
                self.error(Diagnostic::error(
                    format!("mismatched types: expected `{want}`, found `{}`", value.ty),
                    value.span,
                ));
                return None;
            }
            value
        };
        Some(hir::Expr {
            kind: hir::ExprKind::EnumNew {
                def: 0,
                variant,
                fields: vec![value],
            },
            ty: ty.clone(),
            span,
        })
    }

    /// `is_ok`, `is_err`, `is_some`, `is_none`, `unwrap` and `unwrap_or`.
    fn result_lib(
        &mut self,
        name: &str,
        checked: &mut Vec<Option<hir::Expr>>,
        span: Span,
    ) -> Option<Option<hir::Expr>> {
        let arity = match name {
            "is_ok" | "is_err" | "is_some" | "is_none" | "unwrap" => 1,
            "unwrap_or" => 2,
            _ => return None,
        };
        if checked.len() != arity {
            self.error(Diagnostic::error(
                format!(
                    "`{name}` takes {arity} argument{}, but {} {} supplied",
                    if arity == 1 { "" } else { "s" },
                    checked.len(),
                    if checked.len() == 1 { "was" } else { "were" }
                ),
                span,
            ));
            return Some(None);
        }
        let Some(mut args) = checked.drain(..).collect::<Option<Vec<_>>>() else {
            return Some(None);
        };
        let fallback = (arity == 2).then(|| args.pop()).flatten();
        let value = args.pop()?;
        let ok = match (name, value.ty.clone()) {
            ("is_ok" | "is_err" | "unwrap" | "unwrap_or", Type::Result(ok, _)) => ok,
            ("is_some" | "is_none" | "unwrap" | "unwrap_or", Type::Option(some)) => some,
            (_, other) => {
                let wants = match name {
                    "is_ok" | "is_err" => "a `Result`",
                    "is_some" | "is_none" => "an `Option`",
                    _ => "a `Result` or an `Option`",
                };
                self.error(Diagnostic::error(
                    format!("mismatched types: `{name}` expects {wants}, found `{other}`"),
                    value.span,
                ));
                return Some(None);
            }
        };
        let (kind, ty) = match (name, fallback) {
            ("is_ok" | "is_err" | "is_some" | "is_none", _) => (
                hir::ExprKind::IsVariant {
                    base: Box::new(value),
                    variant: u32::from(matches!(name, "is_err" | "is_none")),
                },
                Type::Bool,
            ),
            ("unwrap", _) => (hir::ExprKind::Unwrap(Box::new(value)), *ok),
            (_, Some(fallback)) => {
                if fallback.ty != *ok {
                    self.error(Diagnostic::error(
                        format!("mismatched types: expected `{ok}`, found `{}`", fallback.ty),
                        fallback.span,
                    ));
                    return Some(None);
                }
                return Some(Some(self.unwrap_or(value, fallback, *ok, span)));
            }
            (_, None) => return Some(None),
        };
        Some(Some(hir::Expr { kind, ty, span }))
    }

    /// Both arguments are evaluated first, as for any call.
    fn unwrap_or(
        &mut self,
        value: hir::Expr,
        fallback: hir::Expr,
        ok: Type,
        span: Span,
    ) -> hir::Expr {
        let mut lets = Vec::with_capacity(2);
        let mut hold = |this: &mut Self, init: hir::Expr| {
            let slot = this.hidden_slot();
            let local = hir::Expr {
                kind: hir::ExprKind::Local(slot),
                ty: init.ty.clone(),
                span,
            };
            lets.push(hir::Stmt {
                kind: hir::StmtKind::Let { slot, init },
                span,
            });
            local
        };
        let value = hold(self, value);
        let fallback = hold(self, fallback);
        let cond = hir::Expr {
            kind: hir::ExprKind::IsVariant {
                base: Box::new(value.clone()),
                variant: 0,
            },
            ty: Type::Bool,
            span,
        };
        let payload = hir::Expr {
            kind: hir::ExprKind::TupleField {
                base: Box::new(value),
                field: 0,
            },
            ty: ok.clone(),
            span,
        };
        let choice = hir::Expr {
            kind: hir::ExprKind::If {
                cond: Box::new(cond),
                then: Box::new(payload),
                otherwise: Box::new(fallback),
            },
            ty: ok.clone(),
            span,
        };
        hir::Expr {
            kind: hir::ExprKind::Block {
                stmts: lets,
                result: Box::new(choice),
            },
            ty: ok,
            span,
        }
    }

    /// `result?` inside a function returning a `Result` with the same error.
    fn try_expr(&mut self, inner: &ast::Expr, span: Span) -> Option<hir::Expr> {
        let inner = self.expr(inner)?;
        let (ok, err) = match inner.ty.clone() {
            Type::Result(ok, err) => (ok, err),
            Type::Option(some) => return self.try_option(inner, *some, span),
            other => {
                self.error(Diagnostic::error(
                    format!("`?` expects a `Result` or an `Option`, found `{other}`"),
                    span,
                ));
                return None;
            }
        };
        let problem = match &self.ret {
            None => Diagnostic::error("`?` can only be used inside a function", span)
                .with_note("top-level code cannot return; use `match` or `unwrap` here"),
            Some(None) if self.infer_ret => {
                Diagnostic::error("`?` needs to know what this closure returns", span).with_note(
                    "write it, with a block: `|x| -> Result<Int, String> { return ..; }`",
                )
            }
            Some(None) => return None, // bad signature, already reported
            Some(Some(Type::Result(_, e))) if *e == err => {
                let slot = self.hidden_slot();
                return Some(hir::Expr {
                    kind: hir::ExprKind::Try {
                        inner: Box::new(inner),
                        slot,
                    },
                    ty: *ok,
                    span,
                });
            }
            Some(Some(t @ Type::Result(..))) => Diagnostic::error(
                format!(
                    "`?` would return an error of type `{err}`, but `{}` returns `{t}`",
                    self.fn_name
                ),
                span,
            )
            .with_note("the error types must be the same; convert with `match`"),
            Some(Some(t)) => Diagnostic::error(
                format!(
                    "`?` needs a function that returns a `Result`, but `{}` returns `{t}`",
                    self.fn_name
                ),
                span,
            ),
        };
        self.error(problem);
        None
    }

    /// `option?` inside a function returning an `Option`: `None` leaves it.
    fn try_option(&mut self, inner: hir::Expr, some: Type, span: Span) -> Option<hir::Expr> {
        let problem = match &self.ret {
            None => Diagnostic::error("`?` can only be used inside a function", span)
                .with_note("top-level code cannot return; use `match` or `unwrap` here"),
            Some(None) if self.infer_ret => Diagnostic::error(
                "`?` needs to know what this closure returns",
                span,
            )
            .with_note("write it, with a block: `|x| -> Result<Int, String> { return ..; }`"),
            Some(None) => return None, // bad signature, already reported
            Some(Some(Type::Option(_))) => {
                let slot = self.hidden_slot();
                return Some(hir::Expr {
                    kind: hir::ExprKind::Try {
                        inner: Box::new(inner),
                        slot,
                    },
                    ty: some,
                    span,
                });
            }
            Some(Some(t)) => Diagnostic::error(
                format!(
                    "`?` on an `Option` needs a function that returns an `Option`, but `{}` returns `{t}`",
                    self.fn_name
                ),
                span,
            ),
        };
        self.error(problem);
        None
    }

    /// A struct pattern is checked as a tuple pattern over the fields in
    /// declaration order (`_` for fields it does not mention).
    fn check_struct_pattern(
        &mut self,
        sp: &ast::StructPat,
        ty: &Type,
        span: Span,
        binds: &mut Vec<(String, u32, Type, Span)>,
    ) -> Option<CPat> {
        let Type::Struct(tname) = ty else {
            self.error(Diagnostic::error(
                format!(
                    "mismatched types: expected a value of type `{ty}`, found a struct pattern"
                ),
                span,
            ));
            return None;
        };
        // inside a module, `Point` in a pattern is that module's `Point`
        let wanted = self.resolve_item(&sp.name.name, sp.name.span);
        if self.base_key(tname) != wanted {
            self.error(Diagnostic::error(
                format!(
                    "mismatched types: expected a `{tname}`, found a pattern for `{}`",
                    sp.name.name
                ),
                span,
            ));
            return None;
        }
        let fields = self.structs[tname].fields.clone();
        let mut subs: Vec<Option<CPat>> = fields.iter().map(|_| None).collect();
        let mut good = true;
        for (fname, sub) in &sp.fields {
            let Some(i) = fields.iter().position(|(n, _)| *n == fname.name) else {
                self.error(Diagnostic::error(
                    format!("struct `{tname}` has no field `{}`", fname.name),
                    fname.span,
                ));
                good = false;
                continue;
            };
            if subs[i].is_some() {
                self.error(Diagnostic::error(
                    format!("field `{}` is matched twice", fname.name),
                    fname.span,
                ));
                good = false;
                continue;
            }
            let pat = match sub {
                Some(p) => p.clone(),
                None => ast::Pattern {
                    kind: ast::PatKind::Bind(fname.name.clone()),
                    span: fname.span,
                },
            };
            match self.check_pattern(&pat, &fields[i].1, binds) {
                Some(c) => subs[i] = Some(c),
                None => good = false,
            }
        }
        if !good {
            return None;
        }
        let missing: Vec<&str> = fields
            .iter()
            .zip(&subs)
            .filter(|(_, s)| s.is_none())
            .map(|((n, _), _)| n.as_str())
            .collect();
        if !missing.is_empty() && !sp.rest {
            self.error(
                Diagnostic::error(
                    format!("this pattern does not mention field `{}`", missing[0]),
                    span,
                )
                .with_note("list every field, or end the pattern with `..` to ignore the rest"),
            );
            return None;
        }
        Some(CPat::Tuple(
            subs.into_iter().map(|s| s.unwrap_or(CPat::Wild)).collect(),
        ))
    }

    /// `match` is lowered to an `if`/`else if`/`else` chain over a hidden copy
    /// of the scrutinee; exhaustiveness (checked here) lets the last arm be a
    /// plain `else`.
    fn match_core(
        &mut self,
        scrutinee: &ast::Expr,
        arms: &[ArmView<'_>],
        span: Span,
        expected: Option<&Type>,
    ) -> Option<(hir::Stmt, Vec<Checked>, Option<Type>)> {
        let scrut = self.expr(scrutinee);
        if arms.is_empty() {
            self.error(
                Diagnostic::error("a `match` needs at least one arm", span)
                    .with_note("for example `_ => { }` matches anything"),
            );
            return None;
        }
        let scrut = scrut?;
        if !scrut.ty.is_value() {
            self.error(Diagnostic::error(
                "cannot match on a value of type `Unit`",
                scrut.span,
            ));
            return None;
        }
        let ty = scrut.ty.clone();
        let hidden = self.hidden_slot();
        let path = hir::Expr {
            kind: hir::ExprKind::Local(hidden),
            ty: ty.clone(),
            span: scrut.span,
        };

        let mut result_ty: Option<Type> = expected.cloned();
        let mut good = true;
        let mut checked: Vec<Checked> = Vec::new();
        let mut rows: Vec<CPat> = Vec::new();
        let mut arm_ends: Vec<(usize, Span)> = Vec::new();
        for arm in arms {
            self.scopes.push(HashMap::new());
            let mut alt_conds: Vec<hir::Expr> = Vec::new();
            let mut lets: Vec<hir::Stmt> = Vec::new();
            let mut arm_good = true;
            for alt in arm.pats {
                let mut binds = Vec::new();
                let Some(cp) = self.check_pattern(alt, &ty, &mut binds) else {
                    arm_good = false;
                    continue;
                };
                if arm.pats.len() > 1 && !binds.is_empty() {
                    self.error(
                        Diagnostic::error("an alternative pattern cannot bind variables", alt.span)
                            .with_note("use `_` instead, or write separate arms"),
                    );
                    arm_good = false;
                    continue;
                }
                for (name, slot, vty, at) in &binds {
                    self.note(*at, vty);
                    self.scopes.last_mut().expect("pushed").insert(
                        name.clone(),
                        Var {
                            slot: *slot,
                            ty: Some(vty.clone()),
                            mutable: false,
                            value: None,
                        },
                    );
                }
                let mut conds = Vec::new();
                self.lower_pattern(&cp, &path, &mut conds, &mut lets);
                alt_conds.push(and_all(conds, alt.span));
                rows.push(cp);
            }
            let (body, value) = match arm.body {
                ArmBody::Block(b) => (self.scoped(&b.stmts), None),
                ArmBody::Expr(e) => {
                    let v = self.expr_with(e, result_ty.as_ref());
                    let v = match v {
                        Some(v) if !v.ty.is_value() => {
                            self.error(Diagnostic::error(
                                "a `match` arm cannot produce a value of type `Unit`",
                                v.span,
                            ));
                            None
                        }
                        Some(v) => match &result_ty {
                            None => {
                                result_ty = Some(v.ty.clone());
                                Some(v)
                            }
                            Some(t) if *t != v.ty => {
                                self.error(
                                    Diagnostic::error(
                                        format!(
                                            "mismatched types: expected `{t}`, found `{}`",
                                            v.ty
                                        ),
                                        v.span,
                                    )
                                    .with_note("all arms of a `match` must have the same type"),
                                );
                                None
                            }
                            Some(_) => Some(v),
                        },
                        None => None,
                    };
                    if v.is_none() {
                        arm_good = false;
                    }
                    (Vec::new(), v)
                }
            };
            self.scopes.pop();
            arm_ends.push((rows.len(), arm.span));
            if !arm_good {
                good = false;
                continue;
            }
            let cond = alt_conds
                .into_iter()
                .reduce(|a, b| {
                    let span = a.span.merge(b.span);
                    hir::Expr {
                        kind: hir::ExprKind::Binary {
                            op: BinaryOp::Or,
                            lhs: Box::new(a),
                            rhs: Box::new(b),
                        },
                        ty: Type::Bool,
                        span,
                    }
                })
                .expect("an arm has at least one pattern");
            lets.extend(body);
            checked.push(Checked {
                conds: cond,
                body: lets,
                value,
            });
        }
        if !good {
            return None;
        }
        let env = TypeEnv {
            structs: &self.structs,
            enums: &self.enums,
        };
        let mut budget = EXHAUSTIVENESS_BUDGET;
        let table: Vec<Vec<&CPat>> = rows.iter().map(|r| vec![r]).collect();
        match wildcard_is_useful(&table, std::slice::from_ref(&ty), &env, &mut budget) {
            Err(()) => {
                self.error(Diagnostic::error(
                    "this `match` is too complex to check for exhaustiveness",
                    span,
                ));
                return None;
            }
            Ok(true) => {
                self.error(
                    Diagnostic::error("non-exhaustive `match`: some values are not covered", span)
                        .with_note("add the missing patterns, or a final `_ => { ... }` arm"),
                );
                return None;
            }
            Ok(false) => {}
        }
        // Arms after the point where the earlier ones already cover every
        // value can never run. (Only this case is detected; partial overlaps
        // such as a repeated literal are not.)
        let mut warn_budget = EXHAUSTIVENESS_BUDGET;
        for w in arm_ends.windows(2) {
            let ((prev_end, _), (_, span)) = (w[0], w[1]);
            let table: Vec<Vec<&CPat>> = rows[..prev_end].iter().map(|r| vec![r]).collect();
            match wildcard_is_useful(&table, std::slice::from_ref(&ty), &env, &mut warn_budget) {
                Ok(false) => {
                    self.warnings.push(
                        Diagnostic::warning("unreachable `match` arm", span)
                            .with_note("the arms before it already cover every value"),
                    );
                    break; // every later arm is unreachable for the same reason
                }
                Ok(true) => {}
                Err(()) => break,
            }
        }
        let scrut_let = hir::Stmt {
            kind: hir::StmtKind::Let {
                slot: hidden,
                init: scrut,
            },
            span,
        };
        Some((scrut_let, checked, result_ty))
    }

    fn match_stmt(
        &mut self,
        scrutinee: &ast::Expr,
        arms: &[ast::MatchArm],
        span: Span,
    ) -> Option<hir::Stmt> {
        let views: Vec<ArmView<'_>> = arms
            .iter()
            .map(|a| ArmView {
                span: a.span,
                pats: &a.pats,
                body: ArmBody::Block(&a.body),
            })
            .collect();
        let (scrut_let, checked, _) = self.match_core(scrutinee, &views, span, None)?;
        let mut chain: Vec<hir::Stmt> = Vec::new();
        let n = checked.len();
        for (i, arm) in checked.into_iter().enumerate().rev() {
            if i == n - 1 {
                chain = arm.body;
            } else {
                chain = vec![hir::Stmt {
                    kind: hir::StmtKind::If {
                        cond: arm.conds,
                        then_body: arm.body,
                        else_body: chain,
                    },
                    span,
                }];
            }
        }
        let mut block = vec![scrut_let];
        block.extend(chain);
        Some(hir::Stmt {
            kind: hir::StmtKind::Block(block),
            span,
        })
    }

    /// `match` as a value: nested `If` expressions; arm bindings become
    /// `Block` expressions.
    fn match_expr(
        &mut self,
        scrutinee: &ast::Expr,
        arms: &[ast::ExprArm],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let views: Vec<ArmView<'_>> = arms
            .iter()
            .map(|a| ArmView {
                span: a.span,
                pats: &a.pats,
                body: ArmBody::Expr(&a.body),
            })
            .collect();
        let (scrut_let, checked, ty) = self.match_core(scrutinee, &views, span, expected)?;
        let ty = ty?;
        let mut acc: Option<hir::Expr> = None;
        let n = checked.len();
        for (i, arm) in checked.into_iter().enumerate().rev() {
            let value = arm.value.expect("a good expression arm has a value");
            let vspan = value.span;
            let value = if arm.body.is_empty() {
                value
            } else {
                hir::Expr {
                    kind: hir::ExprKind::Block {
                        stmts: arm.body,
                        result: Box::new(value),
                    },
                    ty: ty.clone(),
                    span: vspan,
                }
            };
            acc = Some(if i == n - 1 {
                value
            } else {
                hir::Expr {
                    kind: hir::ExprKind::If {
                        cond: Box::new(arm.conds),
                        then: Box::new(value),
                        otherwise: Box::new(acc.take()?),
                    },
                    ty: ty.clone(),
                    span,
                }
            });
        }
        Some(hir::Expr {
            kind: hir::ExprKind::Block {
                stmts: vec![scrut_let],
                result: Box::new(acc?),
            },
            ty,
            span,
        })
    }

    /// Makes `name` a variable of the current scope; `false`, with an error, if
    /// it is one already.
    fn declare(
        &mut self,
        name: &str,
        span: Span,
        slot: u32,
        ty: Option<Type>,
        mutable: bool,
        end: usize,
    ) -> bool {
        let top_level = self.ret.is_none() && self.scopes.len() == 1;
        let taken = top_level && self.consts.contains_key(name);
        let scope = self.scopes.last_mut().expect("scope stack is never empty");
        if scope.contains_key(name) || taken {
            self.diags.push(
                Diagnostic::error(format!("`{name}` is already declared in this scope"), span)
                    .with_note(
                        "choose a different name, or declare it in an inner block to shadow it",
                    ),
            );
            return false;
        }
        if let (Some(noted), Some(ty)) = (&mut self.noted, &ty) {
            noted.insert((span.start, span.end), ty.clone());
        }
        scope.insert(
            name.to_string(),
            Var {
                slot,
                ty,
                mutable,
                value: None,
            },
        );
        if top_level {
            self.main_decl_end.insert(slot, end);
        }
        true
    }

    /// `let (a, b) = e;`: like a `match` with one arm whose names stay.
    fn let_pattern(
        &mut self,
        pattern: &ast::Pattern,
        mutable: bool,
        ty: Option<&ast::TypeRef>,
        init: &ast::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        let declared = ty.map(|t| self.resolve_type(t));
        let init = self.expr_with(init, declared.as_ref().and_then(|d| d.as_ref()));
        let mut binds = Vec::new();
        let checked = match (&declared, &init) {
            (Some(None), _) | (_, None) => None,
            (Some(Some(d)), Some(e)) if e.ty != *d => {
                self.error(
                    Diagnostic::error(
                        format!("mismatched types: expected `{d}`, found `{}`", e.ty),
                        e.span,
                    )
                    .with_note("there are no implicit conversions"),
                );
                None
            }
            (_, Some(e)) => self.check_pattern(pattern, &e.ty, &mut binds),
        };
        let (Some(init), Some(pat)) = (init, checked) else {
            // the names exist, so that using them is not one more error
            for (name, span) in pattern_names(pattern) {
                let slot = self.hidden_slot();
                let known = self.scopes.last().is_some_and(|s| s.contains_key(&name));
                if !known {
                    self.declare(&name, span, slot, None, mutable, span.end);
                }
            }
            return None;
        };
        let env = TypeEnv {
            structs: &self.structs,
            enums: &self.enums,
        };
        let mut budget = EXHAUSTIVENESS_BUDGET;
        let always = wildcard_is_useful(
            &[vec![&pat]],
            std::slice::from_ref(&init.ty),
            &env,
            &mut budget,
        ) == Ok(false);
        if !always {
            self.error(
                Diagnostic::error(
                    format!("this pattern does not match every `{}`", init.ty),
                    pattern.span,
                )
                .with_note("use `match` to say what happens with the other values"),
            );
        }
        let mut good = always;
        for (name, slot, ty, at) in binds {
            good &= self.declare(&name, at, slot, Some(ty), mutable, span.end);
            self.names.outlives_block(slot);
        }
        if !good {
            return None;
        }
        let whole = hir::Expr {
            kind: hir::ExprKind::Local(self.hidden_slot()),
            ty: init.ty.clone(),
            span: init.span,
        };
        let hir::ExprKind::Local(slot) = whole.kind else {
            return None;
        };
        let mut block = vec![hir::Stmt {
            kind: hir::StmtKind::Let { slot, init },
            span,
        }];
        // no conditions: the pattern always matches
        self.lower_pattern(&pat, &whole, &mut Vec::new(), &mut block);
        Some(hir::Stmt {
            kind: hir::StmtKind::Block(block),
            span,
        })
    }

    fn hidden_slot(&mut self) -> u32 {
        let slot = self.next_slot;
        self.next_slot += 1;
        slot
    }

    /// `for` is lowered to `while` over hidden locals, so later stages need no
    /// new instructions:
    ///
    /// ```text
    /// { let $src = <list or end>; var $i = <0 or start>;
    ///   while $i < len($src) / $end { let x = $src[$i] / $i; $i = $i + 1; body } }
    /// ```
    ///
    /// The index is bumped before the body so `continue` needs no special case.
    /// A list is iterated as a snapshot: changing the variable it came from
    /// inside the loop does not affect the iteration.
    /// `for x in values` over an `Iter`: its values are asked for one by one.
    ///
    /// ```text
    /// var #values = values;
    /// loop {
    ///     match iter__next(#values) {
    ///         Some(#pair) => { let (x, #rest) = #pair; #values = #rest; { body } }
    ///         None => { break; }
    ///     }
    /// }
    /// ```
    fn for_lazy(
        &mut self,
        var: &ast::Ident,
        values: hir::Expr,
        body: &ast::Block,
        span: Span,
    ) -> Option<hir::Stmt> {
        const VALUES: &str = "#values";
        let ident = |name: &str| ast::Ident {
            name: name.to_string(),
            span,
        };
        let expr = |kind| ast::Expr { kind, span };
        let name = |n: &str| expr(ast::ExprKind::Ident(n.to_string()));
        let stmt = |kind| ast::Stmt { kind, span };
        let block = |stmts| ast::Block { stmts, span };
        let pattern = |kind| ast::Pattern { kind, span };
        let bind = |n: &str| pattern(ast::PatKind::Bind(n.to_string()));
        let parts = stmt(ast::StmtKind::LetPattern {
            pattern: pattern(ast::PatKind::Tuple(vec![
                ast::Pattern {
                    kind: ast::PatKind::Bind(var.name.clone()),
                    span: var.span,
                },
                bind("#rest"),
            ])),
            mutable: false,
            ty: None,
            init: name("#pair"),
        });
        let advance = stmt(ast::StmtKind::Assign {
            target: ident(VALUES),
            index: None,
            field: None,
            op: None,
            value: name("#rest"),
        });
        let some = ast::MatchArm {
            pats: vec![pattern(ast::PatKind::Variant {
                path: Box::new(ast::VariantPath {
                    enum_name: ident("Option"),
                    variant: ident("Some"),
                }),
                args: vec![bind("#pair")],
            })],
            body: block(vec![
                parts,
                advance,
                stmt(ast::StmtKind::Block(body.clone())),
            ]),
            span,
        };
        let none = ast::MatchArm {
            pats: vec![bind("None")],
            body: block(vec![stmt(ast::StmtKind::Break)]),
            span,
        };
        let next = expr(ast::ExprKind::Call {
            callee: ident("iter__next"),
            args: vec![name(VALUES)],
        });
        let turn = stmt(ast::StmtKind::Match {
            scrutinee: next,
            arms: vec![some, none],
        });
        let all = stmt(ast::StmtKind::Loop {
            body: block(vec![turn]),
        });

        let slot = self.hidden_slot();
        self.scopes.push(HashMap::new());
        let ty = Some(values.ty.clone());
        self.declare(VALUES, span, slot, ty, true, span.end);
        let all = self.stmts(std::slice::from_ref(&all));
        self.scopes.pop();
        let mut stmts = vec![hir::Stmt {
            kind: hir::StmtKind::Let { slot, init: values },
            span,
        }];
        stmts.extend(all);
        Some(hir::Stmt {
            kind: hir::StmtKind::Block(stmts),
            span,
        })
    }

    fn for_stmt(
        &mut self,
        var: &ast::Ident,
        iter: &ast::Expr,
        end: Option<&ast::Expr>,
        body: &ast::Block,
        span: Span,
    ) -> Option<hir::Stmt> {
        let iter = self.expr(iter);
        let end = end.map(|e| self.expr(e));
        if let Some(values) = &iter {
            let lazy = matches!(&values.ty, Type::Struct(n) if n.starts_with("Iter<"));
            if lazy && end.is_none() && self.fns.contains_key("iter__next") {
                return self.for_lazy(var, iter?, body, span);
            }
        }
        let (src, start, elem_ty, bound) = match (iter?, end) {
            (a, Some(b)) => {
                let b = b?;
                if a.ty != Type::Int || b.ty != Type::Int {
                    self.error(
                        Diagnostic::error(
                            format!(
                                "mismatched types: a range needs `Int` bounds, found `{}..{}`",
                                a.ty, b.ty
                            ),
                            a.span.merge(b.span),
                        )
                        .with_note("ranges `a..b` cover a <= i < b and work on `Int` only"),
                    );
                    return None;
                }
                (b, a, Type::Int, true)
            }
            (a, None) => {
                let a = match a.ty.clone() {
                    // a set is walked through its sorted element list
                    Type::Set(t) => hir::Expr {
                        span: a.span,
                        ty: Type::List(t),
                        kind: hir::ExprKind::Keys(Box::new(a)),
                    },
                    _ => a,
                };
                let Type::List(elem) = &a.ty else {
                    self.error(
                        Diagnostic::error(
                            format!("cannot iterate over a value of type `{}`", a.ty),
                            a.span,
                        )
                        .with_note(
                            "`for` works on lists, sets and integer ranges like `0..10`; use `keys(m)` or `values(m)` for a map",
                        ),
                    );
                    return None;
                };
                let elem = (**elem).clone();
                let zero = hir::Expr {
                    kind: hir::ExprKind::Int(0),
                    ty: Type::Int,
                    span: a.span,
                };
                (a, zero, elem, false)
            }
        };
        let (src_slot, idx_slot, var_slot) =
            (self.hidden_slot(), self.hidden_slot(), self.hidden_slot());
        let local = |slot: u32, ty: Type, span: Span| hir::Expr {
            kind: hir::ExprKind::Local(slot),
            ty,
            span,
        };
        let src_ty = src.ty.clone();
        let idx = local(idx_slot, Type::Int, span);
        let limit = if bound {
            local(src_slot, Type::Int, span)
        } else {
            hir::Expr {
                kind: hir::ExprKind::Len(Box::new(local(src_slot, src_ty, span))),
                ty: Type::Int,
                span,
            }
        };
        let cond = hir::Expr {
            kind: hir::ExprKind::Binary {
                op: BinaryOp::Lt,
                lhs: Box::new(idx.clone()),
                rhs: Box::new(limit),
            },
            ty: Type::Bool,
            span,
        };
        let value = if bound {
            idx.clone()
        } else {
            hir::Expr {
                kind: hir::ExprKind::Index {
                    base: Box::new(local(src_slot, src.ty.clone(), span)),
                    index: Box::new(idx.clone()),
                },
                ty: elem_ty.clone(),
                span,
            }
        };
        let one = hir::Expr {
            kind: hir::ExprKind::Int(1),
            ty: Type::Int,
            span,
        };
        let bump = hir::Expr {
            kind: hir::ExprKind::Binary {
                op: BinaryOp::Add,
                lhs: Box::new(idx),
                rhs: Box::new(one),
            },
            ty: Type::Int,
            span,
        };
        let mut loop_body = vec![
            hir::Stmt {
                kind: hir::StmtKind::Let {
                    slot: var_slot,
                    init: value,
                },
                span,
            },
            hir::Stmt {
                kind: hir::StmtKind::Assign {
                    slot: idx_slot,
                    value: bump,
                },
                span,
            },
        ];
        // The loop variable lives in its own scope; the body may shadow it.
        self.note(var.span, &elem_ty);
        self.names.add(var_slot, &var.name);
        self.scopes.push(HashMap::new());
        self.scopes.last_mut().expect("just pushed").insert(
            var.name.clone(),
            Var {
                slot: var_slot,
                ty: Some(elem_ty),
                mutable: false,
                value: None,
            },
        );
        self.loop_depth += 1;
        let user_body = self.scoped(&body.stmts);
        self.loop_depth -= 1;
        self.scopes.pop();
        loop_body.extend(user_body);
        let init_src = hir::Stmt {
            kind: hir::StmtKind::Let {
                slot: src_slot,
                init: src,
            },
            span,
        };
        let init_idx = hir::Stmt {
            kind: hir::StmtKind::Let {
                slot: idx_slot,
                init: start,
            },
            span,
        };
        let run = hir::Stmt {
            kind: hir::StmtKind::While {
                cond,
                body: loop_body,
            },
            span,
        };
        // Source order: in `a..b`, `a` is evaluated before `b`.
        let setup = if bound {
            vec![init_idx, init_src, run]
        } else {
            vec![init_src, init_idx, run]
        };
        Some(hir::Stmt {
            kind: hir::StmtKind::Block(setup),
            span,
        })
    }

    fn resolve_collection_type(&mut self, t: &ast::TypeRef) -> Option<Type> {
        let want = if t.name == "Map" { 2 } else { 1 };
        if t.args.len() != want {
            self.error(
                Diagnostic::error(
                    format!(
                        "`{}` takes exactly {want} type argument{}, but {} were supplied",
                        t.name,
                        if want == 1 { "" } else { "s" },
                        t.args.len()
                    ),
                    t.span,
                )
                .with_note("write it as `Map<String, Int>` or `Set<Int>`"),
            );
            return None;
        }
        let mut args = Vec::new();
        let mut ok = true;
        for (i, a) in t.args.iter().enumerate() {
            let Some(ty) = self.resolve_type(a) else {
                ok = false;
                continue;
            };
            if i == 0 && !ty.is_key() {
                self.error(
                    Diagnostic::error(
                        format!("`{ty}` cannot be used as a {} key", t.name.to_lowercase()),
                        a.span,
                    )
                    .with_note("keys must be integers, `String`, `Char` or `Bool`"),
                );
                ok = false;
            } else if i == 1 && !ty.is_value() {
                self.error(Diagnostic::error(
                    "a map cannot hold values of type `Unit`",
                    a.span,
                ));
                ok = false;
            }
            args.push(ty);
        }
        if !ok {
            return None;
        }
        let mut it = args.into_iter();
        let k = it.next()?;
        Some(match it.next() {
            Some(v) => Type::Map(Box::new(k), Box::new(v)),
            None => Type::Set(Box::new(k)),
        })
    }

    /// `Pair<Int, String>` written as a type.
    fn generic_type(&mut self, t: &ast::TypeRef, key: &str) -> Option<Type> {
        let wanted = self.template_params(key).len();
        if t.args.len() != wanted {
            let plural = if wanted == 1 { "" } else { "s" };
            self.error(Diagnostic::error(
                format!(
                    "`{}` takes {wanted} type argument{plural}, but {} {} supplied",
                    t.name,
                    t.args.len(),
                    if t.args.len() == 1 { "was" } else { "were" }
                ),
                t.span,
            ));
            return None;
        }
        let mut args = Vec::with_capacity(wanted);
        for a in &t.args {
            let arg = self.resolve_type(a)?;
            if !arg.is_value() {
                self.error(Diagnostic::error(
                    "a type argument cannot be `Unit`",
                    a.span,
                ));
                return None;
            }
            args.push(arg);
        }
        self.instantiate(key, args, t.span)
    }

    fn resolve_type(&mut self, t: &ast::TypeRef) -> Option<Type> {
        if t.is_fn {
            let types: Vec<Option<Type>> = t.args.iter().map(|a| self.resolve_type(a)).collect();
            let mut types = types.into_iter().collect::<Option<Vec<Type>>>()?;
            let ret = types.pop()?;
            if let Some(i) = types.iter().position(|p| !p.is_value()) {
                self.error(Diagnostic::error(
                    "a parameter cannot have type `Unit`",
                    t.args[i].span,
                ));
                return None;
            }
            let task = |t: &Type| self.holds_task(t, &mut HashSet::new());
            if types.iter().any(task) || task(&ret) {
                self.error(Diagnostic::error(
                    "a function type cannot mention task handles",
                    t.span,
                ));
                return None;
            }
            return Some(Type::Fn(types, Box::new(ret)));
        }
        if t.is_tuple {
            let mut members = Vec::new();
            let mut ok = true;
            for a in &t.args {
                match self.resolve_type(a) {
                    Some(m) if m.is_value() => members.push(m),
                    Some(_) => {
                        self.error(Diagnostic::error(
                            "a tuple member cannot have type `Unit`",
                            a.span,
                        ));
                        ok = false;
                    }
                    None => ok = false,
                }
            }
            if !ok {
                return None;
            }
            if members.len() < 2 || members.len() > MAX_TUPLE {
                self.error(Diagnostic::error(
                    format!("a tuple type needs between 2 and {MAX_TUPLE} members"),
                    t.span,
                ));
                return None;
            }
            return Some(Type::Tuple(members));
        }
        if let Some(ty) = self.type_params.get(&t.name).cloned() {
            if !t.args.is_empty() {
                self.error(Diagnostic::error(
                    format!("type `{}` takes no type arguments", t.name),
                    t.span,
                ));
                return None;
            }
            return Some(ty);
        }
        if t.name == "Task" {
            if t.args.len() != 1 {
                self.error(
                    Diagnostic::error(
                        format!(
                            "`Task` takes exactly 1 type argument, but {} were supplied",
                            t.args.len()
                        ),
                        t.span,
                    )
                    .with_note("write it as `Task<Int>`, `Task<Unit>`, ..."),
                );
                return None;
            }
            let inner = self.resolve_type(&t.args[0])?;
            return Some(Type::Task(Box::new(inner)));
        }
        if t.name == "List" {
            if t.args.len() != 1 {
                self.error(
                    Diagnostic::error(
                        format!(
                            "`List` takes exactly 1 type argument, but {} were supplied",
                            t.args.len()
                        ),
                        t.span,
                    )
                    .with_note("write it as `List<Int>`, `List<String>`, ..."),
                );
                return None;
            }
            let inner = self.resolve_type(&t.args[0])?;
            if !inner.is_value() {
                self.error(Diagnostic::error(
                    "a list cannot hold values of type `Unit`",
                    t.args[0].span,
                ));
                return None;
            }
            return Some(Type::List(Box::new(inner)));
        }
        if t.name == "Result" {
            if t.args.len() != 2 {
                self.error(
                    Diagnostic::error(
                        format!(
                            "`Result` takes exactly 2 type arguments, but {} were supplied",
                            t.args.len()
                        ),
                        t.span,
                    )
                    .with_note("write it as `Result<Int, String>`, `Result<Unit, String>`, ..."),
                );
                return None;
            }
            let ok = self.resolve_type(&t.args[0]);
            let err = self.resolve_type(&t.args[1]);
            return Some(Type::Result(Box::new(ok?), Box::new(err?)));
        }
        if t.name == "Option" {
            if t.args.len() != 1 {
                self.error(
                    Diagnostic::error(
                        format!(
                            "`Option` takes exactly 1 type argument, but {} were supplied",
                            t.args.len()
                        ),
                        t.span,
                    )
                    .with_note("write it as `Option<Int>`, `Option<String>`, ..."),
                );
                return None;
            }
            let inner = self.resolve_type(&t.args[0])?;
            if !inner.is_value() {
                self.error(Diagnostic::error(
                    "an `Option` cannot hold a value of type `Unit`",
                    t.args[0].span,
                ));
                return None;
            }
            return Some(Type::Option(Box::new(inner)));
        }
        if t.name == "Map" || t.name == "Set" {
            return self.resolve_collection_type(t);
        }
        let tkey = self.resolve_item(&t.name, t.span);
        if self.types.templates.contains_key(&tkey) {
            return self.generic_type(t, &tkey);
        }
        if self.traits.contains_key(&tkey) {
            if !t.args.is_empty() {
                self.error(Diagnostic::error(
                    format!("type `{}` takes no type arguments", t.name),
                    t.span,
                ));
                return None;
            }
            return Some(Type::Trait(tkey));
        }
        if self.enums.contains_key(&tkey) {
            if !t.args.is_empty() {
                self.error(Diagnostic::error(
                    format!("type `{}` takes no type arguments", t.name),
                    t.span,
                ));
                return None;
            }
            return Some(Type::Enum(tkey));
        }
        if self.structs.contains_key(&tkey) {
            if !t.args.is_empty() {
                self.error(Diagnostic::error(
                    format!("type `{}` takes no type arguments", t.name),
                    t.span,
                ));
                return None;
            }
            return Some(Type::Struct(tkey));
        }
        let builtin = Type::from_name(&t.name)
            .or_else(|| brique_types::SocketKind::from_name(&t.name).map(Type::Socket));
        if let Some(ty) = builtin {
            if !t.args.is_empty() {
                self.error(Diagnostic::error(
                    format!("type `{}` takes no type arguments", t.name),
                    t.span,
                ));
                return None;
            }
            return Some(ty);
        }
        let mut d = Diagnostic::error(format!("unknown type `{}`", t.name), t.span);
        if Type::is_planned(&t.name) {
            d = d.with_note(format!(
                "`{}` is part of the language design but not implemented in this version",
                t.name
            ));
        } else {
            d = d.with_note(
                "available types: Int, Float, Bool, String, Char, Unit, UInt, Int8 to Int64, UInt8 to UInt64, Byte, Float32, List<T>, Map<K, V>, Set<T>, Result<T, E>, Option<T>, (T1, T2) and declared structs, enums and traits",
            );
        }
        self.error(d);
        None
    }

    fn stmt(&mut self, s: &ast::Stmt) -> Option<hir::Stmt> {
        match &s.kind {
            AS::Const(d) => {
                let known = self.const_value(d);
                let scope = self.scopes.last_mut().expect("scope stack is never empty");
                if scope.contains_key(&d.name.name) {
                    self.diags.push(Diagnostic::error(
                        format!("`{}` is already declared in this scope", d.name.name),
                        d.name.span,
                    ));
                } else {
                    scope.insert(d.name.name.clone(), Var::constant(known));
                }
                None // nothing happens at run time
            }
            AS::Let {
                name,
                mutable,
                ty,
                init,
            } => {
                let declared = ty.as_ref().map(|t| self.resolve_type(t));
                // The initializer is checked *before* the name enters scope.
                let expected = declared.as_ref().and_then(|d| d.as_ref());
                let init = self.expr_with(init, expected);
                let var_ty = match (&declared, &init) {
                    (Some(Some(d)), Some(e)) => {
                        if e.ty != *d {
                            self.error(
                                Diagnostic::error(
                                    format!("mismatched types: expected `{d}`, found `{}`", e.ty),
                                    e.span,
                                )
                                .with_note(format!(
                                    "`{}` was declared as `{d}`; there are no implicit conversions",
                                    name.name
                                )),
                            );
                        }
                        Some(d.clone())
                    }
                    (Some(Some(d)), None) => Some(d.clone()),
                    (Some(None), _) => None, // bad annotation: already reported
                    (None, Some(e)) => {
                        if e.ty == Type::Unit {
                            self.error(Diagnostic::error(
                                "cannot bind a value of type `Unit`",
                                e.span,
                            ));
                            None
                        } else {
                            Some(e.ty.clone())
                        }
                    }
                    (None, None) => None,
                };

                let slot = self.hidden_slot();
                self.names.add(slot, &name.name);
                if !self.declare(&name.name, name.span, slot, var_ty, *mutable, s.span.end) {
                    return None;
                }
                let init = init?;
                Some(hir::Stmt {
                    kind: hir::StmtKind::Let { slot, init },
                    span: s.span,
                })
            }
            AS::LetPattern {
                pattern,
                mutable,
                ty,
                init,
            } => self.let_pattern(pattern, *mutable, ty.as_ref(), init, s.span),
            AS::Assign {
                target,
                index,
                field,
                op,
                value,
            } => {
                if let Some(field) = field {
                    self.assign_field_stmt(target, field, *op, value, s.span)
                } else {
                    self.assign_stmt(target, index.as_ref(), *op, value, s.span)
                }
            }
            AS::AssignPath { target, op, value } => {
                self.assign_path_stmt(target, *op, value, s.span)
            }
            AS::While { cond, body } => {
                let cond = self.expr(cond);
                if let Some(c) = &cond {
                    if c.ty != Type::Bool {
                        self.error(Diagnostic::error(
                            format!(
                                "mismatched types: `while` condition must be `Bool`, found `{}`",
                                c.ty
                            ),
                            c.span,
                        ));
                    }
                }
                self.loop_depth += 1;
                let body = self.scoped(&body.stmts);
                self.loop_depth -= 1;
                let cond = cond?;
                Some(hir::Stmt {
                    kind: hir::StmtKind::While { cond, body },
                    span: s.span,
                })
            }
            AS::For {
                var,
                iter,
                end,
                body,
            } => self.for_stmt(var, iter, end.as_ref(), body, s.span),
            AS::Match { scrutinee, arms } => self.match_stmt(scrutinee, arms, s.span),
            AS::Loop { body } => {
                self.loop_depth += 1;
                let body = self.scoped(&body.stmts);
                self.loop_depth -= 1;
                Some(hir::Stmt {
                    kind: hir::StmtKind::Loop { body },
                    span: s.span,
                })
            }
            AS::Break | AS::Continue => {
                let (word, kind) = if matches!(s.kind, AS::Break) {
                    ("break", hir::StmtKind::Break)
                } else {
                    ("continue", hir::StmtKind::Continue)
                };
                if self.loop_depth == 0 {
                    self.error(Diagnostic::error(
                        format!("`{word}` outside of a loop"),
                        s.span,
                    ));
                    return None;
                }
                Some(hir::Stmt { kind, span: s.span })
            }
            AS::Return(value) => {
                // Check the value first so its own errors are always reported.
                let expected = self.ret.clone().flatten();
                let value = value.as_ref().map(|e| self.expr_with(e, expected.as_ref()));
                if self.infer_ret {
                    // the first `return` of a closure tells its type
                    let ty = match &value {
                        None => Type::Unit,
                        Some(v) => v.as_ref()?.ty.clone(),
                    };
                    self.ret = Some(Some(ty));
                    self.infer_ret = false;
                }
                let ret = match &self.ret {
                    None => {
                        self.error(
                            Diagnostic::error("`return` outside of a function", s.span)
                                .with_note("top-level code cannot return"),
                        );
                        return None;
                    }
                    Some(None) => return None, // bad signature, already reported
                    Some(Some(t)) => t.clone(),
                };
                let value = match (value, ret) {
                    (None, Type::Unit) => None,
                    (None, t) => {
                        self.error(Diagnostic::error(
                            format!("`return` needs a value of type `{t}`"),
                            s.span,
                        ));
                        return None;
                    }
                    (Some(None), _) => return None,
                    (Some(Some(e)), t) => {
                        if e.ty != t {
                            let fname = self.fn_name.clone();
                            self.error(
                                Diagnostic::error(
                                    format!("mismatched types: expected `{t}`, found `{}`", e.ty),
                                    e.span,
                                )
                                .with_note(format!("`{fname}` returns `{t}`")),
                            );
                            return None;
                        }
                        Some(e)
                    }
                };
                Some(hir::Stmt {
                    kind: hir::StmtKind::Return(value),
                    span: s.span,
                })
            }
            AS::Block(b) => {
                let body = self.scoped(&b.stmts);
                Some(hir::Stmt {
                    kind: hir::StmtKind::Block(body),
                    span: s.span,
                })
            }
            AS::Expr(e) => {
                if let AE::Call { callee, args } = &e.kind {
                    match callee.name.as_str() {
                        "print" => return self.print_stmt(args, e.span, s.span),
                        "assert" => return self.assert_stmt(args, e.span, s.span),
                        "push" => return self.push_stmt(args, e.span, s.span),
                        "insert" | "remove" => {
                            return self.collection_stmt(&callee.name, args, e.span, s.span)
                        }
                        _ => {}
                    }
                }
                let e = self.expr(e)?;
                if matches!(e.ty, Type::Result(..)) {
                    self.warnings.push(
                        Diagnostic::warning(
                            "unused `Result`: an error here would go unnoticed",
                            e.span,
                        )
                        .with_note("handle it with `match` or `?`, or use `unwrap(..)` to stop on an error"),
                    );
                }
                Some(hir::Stmt {
                    kind: hir::StmtKind::Expr(e),
                    span: s.span,
                })
            }
            AS::If {
                cond,
                then_block,
                else_branch,
            } => {
                let cond = self.expr(cond);
                if let Some(c) = &cond {
                    if c.ty != Type::Bool {
                        self.error(Diagnostic::error(
                            format!(
                                "mismatched types: `if` condition must be `Bool`, found `{}`",
                                c.ty
                            ),
                            c.span,
                        ));
                    }
                }
                let then_body = self.scoped(&then_block.stmts);
                let else_body = match else_branch {
                    None => Vec::new(),
                    Some(ast::Else::Block(b)) => self.scoped(&b.stmts),
                    Some(ast::Else::If(inner)) => self.stmt(inner).into_iter().collect(),
                };
                let cond = cond?;
                Some(hir::Stmt {
                    kind: hir::StmtKind::If {
                        cond,
                        then_body,
                        else_body,
                    },
                    span: s.span,
                })
            }
        }
    }

    fn assign_stmt(
        &mut self,
        target: &ast::Ident,
        index: Option<&ast::Expr>,
        op: Option<BinaryOp>,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        if let Some(index) = index {
            return self.assign_index_stmt(target, index, op, value, span);
        }
        // Check the right-hand side first so its own errors are always reported.
        let expected = self.lookup(&target.name).and_then(|v| v.ty);
        let value = self.expr_with(value, expected.as_ref());
        let Some(var) = self.lookup(&target.name) else {
            self.unknown_variable(&target.name, target.span);
            return None;
        };
        if var.value.is_some() {
            self.error(constant_change(&target.name, target.span));
            return None;
        }
        if !var.mutable {
            self.error(
                Diagnostic::error(
                    format!("cannot assign to immutable variable `{}`", target.name),
                    target.span,
                )
                .with_note("declare it with `var` instead of `let` to allow reassignment"),
            );
            return None;
        }
        let (var_ty, value) = (var.ty.clone()?, value?);
        let value = match op {
            None => {
                if value.ty != var_ty {
                    self.error(Diagnostic::error(
                        format!(
                            "mismatched types: `{}` has type `{var_ty}`, found `{}`",
                            target.name, value.ty
                        ),
                        value.span,
                    ));
                    return None;
                }
                value
            }
            Some(op) => {
                let result = binary_type(op, &var_ty, &value.ty);
                if result.as_ref() != Some(&var_ty) {
                    let msg = match result {
                        None => format!(
                            "operator `{}=` cannot be applied to `{var_ty}` and `{}`",
                            op.symbol(),
                            value.ty
                        ),
                        Some(t) => format!(
                            "mismatched types: `{}` has type `{var_ty}`, but `{}=` produces `{t}`",
                            target.name,
                            op.symbol()
                        ),
                    };
                    self.error(Diagnostic::error(msg, span).with_note(binary_hint(op)));
                    return None;
                }
                let lhs = hir::Expr {
                    kind: hir::ExprKind::Local(var.slot),
                    ty: var_ty.clone(),
                    span: target.span,
                };
                let vspan = value.span;
                operation(op, lhs, value, var_ty, target.span.merge(vspan))
            }
        };
        Some(hir::Stmt {
            kind: hir::StmtKind::Assign {
                slot: var.slot,
                value,
            },
            span,
        })
    }

    /// `a.b.c = v;`, `xs[i][j] += v;` and similar nested places, lowered to
    /// plain statements: copy the container one level up into a temporary,
    /// assign into it, then assign the temporary back (recursively).
    /// Index expressions are evaluated once, before anything else.
    /// Values are copy-on-write, so the temporary costs one copy of the
    /// container being changed.
    fn assign_path_stmt(
        &mut self,
        target: &ast::Expr,
        op: Option<BinaryOp>,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        fn name_of(e: &ast::Expr) -> String {
            match &e.kind {
                AE::Ident(n) => n.clone(),
                AE::Field { base, name } => format!("{}.{}", name_of(base), name.name),
                AE::Index { base, .. } => format!("{}[..]", name_of(base)),
                _ => "?".to_string(),
            }
        }
        // Replace every index inside `e` by a hidden variable (once).
        fn hoist(e: &ast::Expr, lets: &mut Vec<ast::Stmt>) -> ast::Expr {
            let kind = match &e.kind {
                AE::Field { base, name } => AE::Field {
                    base: Box::new(hoist(base, lets)),
                    name: name.clone(),
                },
                AE::Index { base, index } => {
                    let base = Box::new(hoist(base, lets));
                    // a literal gives the same value each time
                    let already = is_literal(index)
                        || matches!(&index.kind, AE::Ident(n) if n.starts_with('$'));
                    let index = if already {
                        index.clone()
                    } else {
                        let name = format!("$i{}", lets.len());
                        lets.push(ast::Stmt {
                            kind: ast::StmtKind::Let {
                                name: ast::Ident {
                                    name: name.clone(),
                                    span: index.span,
                                },
                                mutable: false,
                                ty: None,
                                init: (**index).clone(),
                            },
                            span: index.span,
                        });
                        Box::new(ast::Expr {
                            kind: AE::Ident(name),
                            span: index.span,
                        })
                    };
                    AE::Index { base, index }
                }
                other => other.clone(),
            };
            ast::Expr { kind, span: e.span }
        }
        // `place = value` (or `place op= value`) as a statement.
        fn assign_to(
            place: &ast::Expr,
            op: Option<BinaryOp>,
            value: ast::Expr,
            span: Span,
        ) -> ast::Stmt {
            let ident = |e: &ast::Expr| match &e.kind {
                AE::Ident(n) => Some(ast::Ident {
                    name: n.clone(),
                    span: e.span,
                }),
                _ => None,
            };
            let kind = match &place.kind {
                AE::Field { base, name } if ident(base).is_some() => ast::StmtKind::Assign {
                    target: ident(base).expect("checked"),
                    index: None,
                    field: Some(name.clone()),
                    op,
                    value,
                },
                AE::Index { base, index } if ident(base).is_some() => ast::StmtKind::Assign {
                    target: ident(base).expect("checked"),
                    index: Some((**index).clone()),
                    field: None,
                    op,
                    value,
                },
                _ => ast::StmtKind::AssignPath {
                    target: place.clone(),
                    op,
                    value,
                },
            };
            ast::Stmt { kind, span }
        }
        let (base, with_base): (&ast::Expr, Box<dyn Fn(ast::Expr) -> ast::Expr>) =
            match &target.kind {
                AE::Field { base, name } => {
                    let name = name.clone();
                    let sp = target.span;
                    (
                        base,
                        Box::new(move |b| ast::Expr {
                            kind: AE::Field {
                                base: Box::new(b),
                                name: name.clone(),
                            },
                            span: sp,
                        }),
                    )
                }
                AE::Index { base, index } => {
                    let index = index.clone();
                    let sp = target.span;
                    (
                        base,
                        Box::new(move |b| ast::Expr {
                            kind: AE::Index {
                                base: Box::new(b),
                                index: index.clone(),
                            },
                            span: sp,
                        }),
                    )
                }
                _ => return None, // the parser only builds field/index chains
            };
        let mut stmts = Vec::new();
        let base = hoist(base, &mut stmts);
        let index_lets = stmts.len();
        let tmp_name = name_of(&base);
        let tmp = ast::Expr {
            kind: AE::Ident(tmp_name.clone()),
            span: base.span,
        };
        stmts.push(ast::Stmt {
            kind: ast::StmtKind::Let {
                name: ast::Ident {
                    name: tmp_name,
                    span: base.span,
                },
                mutable: true,
                ty: None,
                init: base.clone(),
            },
            span: base.span,
        });
        // The value is computed before the base is copied: a function it calls
        // may change the variable the copy is written back to. It takes the
        // type of the place it goes to, so that `[]` and `Ok(..)` still infer.
        let place = self.peek_type(target);
        let stored = match place {
            Some(_) => ast::Expr {
                kind: AE::Ident("$v".to_string()),
                span: value.span,
            },
            None => value.clone(),
        };
        stmts.push(assign_to(&with_base(tmp.clone()), op, stored, span));
        stmts.push(assign_to(&base, None, tmp, span));
        self.scopes.push(HashMap::new());
        let mut body = self.stmts(&stmts[..index_lets]);
        if let Some(place) = place {
            let init = self.expr_with(value, Some(&place));
            let slot = self.next_slot;
            self.next_slot += 1;
            let var = Var {
                slot,
                ty: init.as_ref().map(|v| v.ty.clone()),
                mutable: false,
                value: None,
            };
            if let Some(scope) = self.scopes.last_mut() {
                scope.insert("$v".to_string(), var);
            }
            body.extend(init.map(|init| hir::Stmt {
                kind: hir::StmtKind::Let { slot, init },
                span: value.span,
            }));
        }
        body.extend(self.stmts(&stmts[index_lets..]));
        self.scopes.pop();
        Some(hir::Stmt {
            kind: hir::StmtKind::Block(body),
            span,
        })
    }

    /// The type `e` would have, without reporting anything about it.
    fn peek_type(&mut self, e: &ast::Expr) -> Option<Type> {
        let (errors, warnings, slot) = (self.diags.len(), self.warnings.len(), self.next_slot);
        let ty = self.expr(e).map(|e| e.ty);
        self.diags.truncate(errors);
        self.warnings.truncate(warnings);
        self.next_slot = slot;
        self.names.truncate(slot);
        ty
    }

    /// `p.f = v;` and `p.f += v;`
    fn assign_field_stmt(
        &mut self,
        target: &ast::Ident,
        field: &ast::Ident,
        op: Option<BinaryOp>,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        let field_expected = match self.lookup(&target.name).and_then(|v| v.ty) {
            Some(Type::Struct(sname)) => self
                .structs
                .get(&sname)
                .and_then(|i| i.fields.iter().find(|(n, _)| *n == field.name))
                .map(|(_, t)| t.clone()),
            _ => None,
        };
        let value = self.expr_with(value, field_expected.as_ref());
        let Some(var) = self.lookup(&target.name) else {
            self.unknown_variable(&target.name, target.span);
            return None;
        };
        if var.value.is_some() {
            self.error(constant_change(&target.name, target.span));
            return None;
        }
        if !var.mutable {
            self.error(
                Diagnostic::error(
                    format!(
                        "cannot assign to a field of immutable variable `{}`",
                        target.name
                    ),
                    target.span,
                )
                .with_note(if target.name == "self" && self.ret.is_some() {
                    "`self` is a copy: change `var copy = self;` and return the result"
                } else {
                    "declare it with `var` instead of `let` to allow changes"
                }),
            );
            return None;
        }
        let var_ty = var.ty.clone()?;
        let Type::Struct(sname) = &var_ty else {
            self.error(
                Diagnostic::error(
                    format!(
                        "cannot assign to field `{}` of `{}`: it has type `{var_ty}`, not a struct",
                        field.name, target.name
                    ),
                    target.span,
                )
                .with_note("`p.f = value` works on struct variables"),
            );
            return None;
        };
        let info = self.structs.get(sname)?;
        if !info.ok {
            return None;
        }
        let Some((idx, (_, fty))) = info
            .fields
            .iter()
            .enumerate()
            .find(|(_, (n, _))| *n == field.name)
        else {
            self.error(Diagnostic::error(
                format!("struct `{sname}` has no field `{}`", field.name),
                field.span,
            ));
            return None;
        };
        let (idx, fty) = (idx as u32, fty.clone());
        let value = value?;
        let value = match op {
            None => {
                if value.ty != fty {
                    self.error(Diagnostic::error(
                        format!(
                            "mismatched types: field `{}` has type `{fty}`, found `{}`",
                            field.name, value.ty
                        ),
                        value.span,
                    ));
                    return None;
                }
                value
            }
            Some(op) => {
                let result = binary_type(op, &fty, &value.ty);
                if result.as_ref() != Some(&fty) {
                    self.error(
                        Diagnostic::error(
                            format!(
                                "operator `{}=` cannot be applied to field `{}` of type `{fty}` and `{}`",
                                op.symbol(),
                                field.name,
                                value.ty
                            ),
                            span,
                        )
                        .with_note(binary_hint(op)),
                    );
                    return None;
                }
                let cur = hir::Expr {
                    kind: hir::ExprKind::TupleField {
                        base: Box::new(hir::Expr {
                            kind: hir::ExprKind::Local(var.slot),
                            ty: var_ty.clone(),
                            span: target.span,
                        }),
                        field: idx,
                    },
                    ty: fty.clone(),
                    span: target.span,
                };
                let vspan = value.span;
                operation(op, cur, value, fty, target.span.merge(vspan))
            }
        };
        Some(hir::Stmt {
            kind: hir::StmtKind::SetField {
                slot: var.slot,
                field: idx,
                value,
            },
            span,
        })
    }

    /// `xs[i] += v;`: the index, then the value, are computed once; then it is
    /// `xs[i] = xs[i] + v;`.
    fn compound_index_stmt(
        &mut self,
        target: &ast::Ident,
        index: &ast::Expr,
        op: BinaryOp,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        let expr = |kind: AE, span: Span| ast::Expr { kind, span };
        let var = self.lookup(&target.name);
        if !var.is_some_and(|v| v.mutable && v.value.is_none()) {
            // reports what is wrong with the variable
            self.assign_index_stmt(target, index, None, value, span);
            return None;
        }
        let place = expr(
            AE::Index {
                base: Box::new(expr(AE::Ident(target.name.clone()), target.span)),
                index: Box::new(index.clone()),
            },
            target.span.merge(index.span),
        );
        let ty = self.peek_type(&place);
        self.scopes.push(HashMap::new());
        let mut body = Vec::new();
        let mut keep = |this: &mut Self, name: &str, e: &ast::Expr, ty: Option<&Type>| {
            let init = this.expr_with(e, ty);
            let slot = this.hidden_slot();
            let var = Var {
                slot,
                ty: init.as_ref().map(|v| v.ty.clone()),
                mutable: false,
                value: None,
            };
            if let Some(scope) = this.scopes.last_mut() {
                scope.insert(name.to_string(), var);
            }
            body.extend(init.map(|init| hir::Stmt {
                kind: hir::StmtKind::Let { slot, init },
                span: e.span,
            }));
            expr(AE::Ident(name.to_string()), e.span)
        };
        let index = if is_literal(index) {
            index.clone()
        } else {
            keep(self, "$i", index, None)
        };
        let value = keep(self, "$v", value, ty.as_ref());
        let now = expr(
            AE::Index {
                base: Box::new(expr(AE::Ident(target.name.clone()), target.span)),
                index: Box::new(index.clone()),
            },
            place.span,
        );
        let sum = expr(
            AE::Binary {
                op,
                lhs: Box::new(now),
                rhs: Box::new(value),
            },
            span,
        );
        let change = self.assign_index_stmt(target, &index, None, &sum, span);
        self.scopes.pop();
        body.push(change?);
        Some(hir::Stmt {
            kind: hir::StmtKind::Block(body),
            span,
        })
    }

    /// `xs[i] = v;`
    fn assign_index_stmt(
        &mut self,
        target: &ast::Ident,
        index: &ast::Expr,
        op: Option<BinaryOp>,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        if let Some(op) = op {
            return self.compound_index_stmt(target, index, op, value, span);
        }
        let elem_expected = match self.lookup(&target.name).and_then(|v| v.ty) {
            Some(Type::List(t)) => Some(*t),
            Some(Type::Map(_, v)) => Some(*v),
            _ => None,
        };
        let key_expected = match self.lookup(&target.name).and_then(|v| v.ty) {
            Some(Type::Map(k, _)) => Some(*k),
            _ => None,
        };
        let index = self.expr_with(index, key_expected.as_ref());
        let value = self.expr_with(value, elem_expected.as_ref());
        let Some(var) = self.lookup(&target.name) else {
            self.unknown_variable(&target.name, target.span);
            return None;
        };
        if var.value.is_some() {
            self.error(constant_change(&target.name, target.span));
            return None;
        }
        if !var.mutable {
            self.error(
                Diagnostic::error(
                    format!(
                        "cannot assign to an element of immutable variable `{}`",
                        target.name
                    ),
                    target.span,
                )
                .with_note("declare it with `var` instead of `let` to allow changes"),
            );
            return None;
        }
        let var_ty = var.ty.clone()?;
        if let Type::Map(k, v) = &var_ty {
            let (key, value) = (index?, value?);
            let mut good = true;
            if key.ty != **k {
                good = false;
                self.error(Diagnostic::error(
                    format!(
                        "mismatched types: `{}` has `{k}` keys, found `{}`",
                        target.name, key.ty
                    ),
                    key.span,
                ));
            }
            if value.ty != **v {
                good = false;
                self.error(Diagnostic::error(
                    format!(
                        "mismatched types: `{}` holds `{v}` values, found `{}`",
                        target.name, value.ty
                    ),
                    value.span,
                ));
            }
            if !good {
                return None;
            }
            return Some(hir::Stmt {
                kind: hir::StmtKind::MapSet {
                    slot: var.slot,
                    key,
                    value,
                },
                span,
            });
        }
        let Type::List(elem) = &var_ty else {
            self.error(
                Diagnostic::error(
                    format!(
                        "cannot index into `{}`: it has type `{var_ty}`, not a list or map",
                        target.name
                    ),
                    target.span,
                )
                .with_note("only lists support `xs[i] = value`"),
            );
            return None;
        };
        let (index, value) = (index?, value?);
        let mut good = true;
        if index.ty != Type::Int {
            good = false;
            self.error(Diagnostic::error(
                format!(
                    "mismatched types: a list index must be `Int`, found `{}`",
                    index.ty
                ),
                index.span,
            ));
        }
        if value.ty != **elem {
            good = false;
            self.error(
                Diagnostic::error(
                    format!(
                        "mismatched types: `{}` holds `{elem}` elements, found `{}`",
                        target.name, value.ty
                    ),
                    value.span,
                )
                .with_note("all elements of a list have the same type"),
            );
        }
        if !good {
            return None;
        }
        Some(hir::Stmt {
            kind: hir::StmtKind::SetIndex {
                slot: var.slot,
                index,
                value,
            },
            span,
        })
    }

    /// `push(xs, v);`
    fn push_stmt(
        &mut self,
        args: &[ast::Expr],
        call_span: Span,
        stmt_span: Span,
    ) -> Option<hir::Stmt> {
        if args.len() != 2 {
            self.error(Diagnostic::error(
                format!(
                    "`push` takes exactly 2 arguments, but {} were supplied",
                    args.len()
                ),
                call_span,
            ));
            for a in args {
                self.expr(a);
            }
            return None;
        }
        let AE::Ident(name) = &args[0].kind else {
            self.error(
                Diagnostic::error(
                    "the first argument of `push` must be the name of a list variable",
                    args[0].span,
                )
                .with_note("`push` changes a `var` list in place: `push(xs, value)`"),
            );
            self.expr(&args[1]);
            return None;
        };
        let Some(var) = self.lookup(name) else {
            self.unknown_variable(name, args[0].span);
            self.expr(&args[1]);
            return None;
        };
        let elem = match &var.ty {
            Some(Type::List(t)) => Some((**t).clone()),
            Some(other) => {
                self.error(Diagnostic::error(
                    format!("`push` needs a list, but `{name}` has type `{other}`"),
                    args[0].span,
                ));
                self.expr(&args[1]);
                return None;
            }
            None => None, // poisoned declaration, already reported
        };
        let value = self.expr_with(&args[1], elem.as_ref());
        if var.value.is_some() {
            self.error(constant_change(name, args[0].span));
            return None;
        }
        if !var.mutable {
            self.error(
                Diagnostic::error(
                    format!("cannot push to immutable variable `{name}`"),
                    args[0].span,
                )
                .with_note("declare it with `var` instead of `let` to allow changes"),
            );
            return None;
        }
        let (elem, value) = (elem?, value?);
        if value.ty != elem {
            self.error(
                Diagnostic::error(
                    format!(
                        "mismatched types: `{name}` holds `{elem}` elements, found `{}`",
                        value.ty
                    ),
                    value.span,
                )
                .with_note("all elements of a list have the same type"),
            );
            return None;
        }
        Some(hir::Stmt {
            kind: hir::StmtKind::Push {
                slot: var.slot,
                value,
            },
            span: stmt_span,
        })
    }

    /// `insert(s, v);` and `remove(c, k);`
    fn collection_stmt(
        &mut self,
        name: &str,
        args: &[ast::Expr],
        call_span: Span,
        stmt_span: Span,
    ) -> Option<hir::Stmt> {
        if args.len() != 2 {
            self.error(Diagnostic::error(
                format!(
                    "`{name}` takes exactly 2 arguments, but {} were supplied",
                    args.len()
                ),
                call_span,
            ));
            for a in args {
                self.expr(a);
            }
            return None;
        }
        let AE::Ident(var_name) = &args[0].kind else {
            self.error(
                Diagnostic::error(
                    format!("the first argument of `{name}` must be the name of a variable"),
                    args[0].span,
                )
                .with_note(format!("`{name}` changes a `var` collection in place")),
            );
            self.expr(&args[1]);
            return None;
        };
        let Some(var) = self.lookup(var_name) else {
            self.unknown_variable(var_name, args[0].span);
            self.expr(&args[1]);
            return None;
        };
        let key_ty = match (&var.ty, name) {
            (Some(Type::Set(t)), _) => Some((**t).clone()),
            (Some(Type::Map(k, _)), "remove") => Some((**k).clone()),
            (Some(other), _) => {
                let wants = if name == "insert" {
                    "a set"
                } else {
                    "a map or set"
                };
                self.error(Diagnostic::error(
                    format!("`{name}` needs {wants}, but `{var_name}` has type `{other}`"),
                    args[0].span,
                ));
                self.expr(&args[1]);
                return None;
            }
            (None, _) => None,
        };
        let value = self.expr_with(&args[1], key_ty.as_ref());
        if var.value.is_some() {
            self.error(constant_change(var_name, args[0].span));
            return None;
        }
        if !var.mutable {
            self.error(
                Diagnostic::error(
                    format!("cannot change immutable variable `{var_name}`"),
                    args[0].span,
                )
                .with_note("declare it with `var` instead of `let` to allow changes"),
            );
            return None;
        }
        let (key_ty, value) = (key_ty?, value?);
        if value.ty != key_ty {
            self.error(Diagnostic::error(
                format!(
                    "mismatched types: `{var_name}` has `{key_ty}` keys, found `{}`",
                    value.ty
                ),
                value.span,
            ));
            return None;
        }
        let kind = if name == "insert" {
            hir::StmtKind::SetAdd {
                slot: var.slot,
                value,
            }
        } else {
            hir::StmtKind::Remove {
                slot: var.slot,
                key: value,
            }
        };
        Some(hir::Stmt {
            kind,
            span: stmt_span,
        })
    }

    /// `contains(c, k)`, `keys(c)`, `values(m)`.
    fn collection_query(
        &mut self,
        name: &str,
        mut checked: Vec<Option<hir::Expr>>,
        span: Span,
    ) -> Option<hir::Expr> {
        let arity = if name == "contains" { 2 } else { 1 };
        if checked.len() != arity {
            self.error(Diagnostic::error(
                format!(
                    "`{name}` takes exactly {arity} argument{}, but {} were supplied",
                    if arity == 1 { "" } else { "s" },
                    checked.len()
                ),
                span,
            ));
            return None;
        }
        let key = if arity == 2 {
            checked.pop().flatten()
        } else {
            None
        };
        let base = checked.pop().flatten()?;
        let (key_ty, list_ty) = match (&base.ty, name) {
            (Type::Map(k, _), "contains") => ((**k).clone(), Type::Bool),
            (Type::Set(t), "contains") => ((**t).clone(), Type::Bool),
            (Type::Map(k, _), "keys") => ((**k).clone(), Type::List(k.clone())),
            (Type::Set(t), "keys") => ((**t).clone(), Type::List(t.clone())),
            (Type::Map(k, v), "values") => ((**k).clone(), Type::List(v.clone())),
            (other, _) => {
                let wants = if name == "values" {
                    "a map"
                } else {
                    "a map or set"
                };
                self.error(Diagnostic::error(
                    format!("mismatched types: `{name}` expects {wants}, found `{other}`"),
                    base.span,
                ));
                return None;
            }
        };
        match name {
            "contains" => {
                let key = key?;
                if key.ty != key_ty {
                    self.error(Diagnostic::error(
                        format!("mismatched types: expected `{key_ty}`, found `{}`", key.ty),
                        key.span,
                    ));
                    return None;
                }
                Some(hir::Expr {
                    kind: hir::ExprKind::Has {
                        base: Box::new(base),
                        key: Box::new(key),
                    },
                    ty: list_ty,
                    span,
                })
            }
            "keys" => Some(hir::Expr {
                kind: hir::ExprKind::Keys(Box::new(base)),
                ty: list_ty,
                span,
            }),
            _ => Some(hir::Expr {
                kind: hir::ExprKind::Values(Box::new(base)),
                ty: list_ty,
                span,
            }),
        }
    }

    fn map_lit(
        &mut self,
        pairs: &[(ast::Expr, ast::Expr)],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        if pairs.is_empty() {
            return match expected {
                Some(Type::Map(..)) => Some(hir::Expr {
                    kind: hir::ExprKind::MapLit(Vec::new()),
                    ty: expected?.clone(),
                    span,
                }),
                Some(Type::Set(_)) => Some(hir::Expr {
                    kind: hir::ExprKind::SetLit(Vec::new()),
                    ty: expected?.clone(),
                    span,
                }),
                _ => {
                    self.error(
                        Diagnostic::error("cannot infer the type of an empty `{}`", span)
                            .with_note(
                                "add a type annotation, e.g. `let m: Map<String, Int> = {};`",
                            ),
                    );
                    None
                }
            };
        }
        let (mut kt, mut vt) = match expected {
            Some(Type::Map(k, v)) => (Some((**k).clone()), Some((**v).clone())),
            _ => (None, None),
        };
        let mut out = Vec::with_capacity(pairs.len());
        let mut good = true;
        for (k, v) in pairs {
            let key = self.expr_with(k, kt.as_ref());
            let val = self.expr_with(v, vt.as_ref());
            let (Some(key), Some(val)) = (key, val) else {
                good = false;
                continue;
            };
            if !key.ty.is_key() {
                self.error(
                    Diagnostic::error(
                        format!("`{}` cannot be used as a map key", key.ty),
                        key.span,
                    )
                    .with_note("keys must be integers, `String`, `Char` or `Bool`"),
                );
                good = false;
                continue;
            }
            if !val.ty.is_value() {
                self.error(Diagnostic::error(
                    "a map cannot hold values of type `Unit`",
                    val.span,
                ));
                good = false;
                continue;
            }
            match &kt {
                None => kt = Some(key.ty.clone()),
                Some(t) if *t != key.ty => {
                    self.error(
                        Diagnostic::error(
                            format!("mismatched types: expected `{t}`, found `{}`", key.ty),
                            key.span,
                        )
                        .with_note("all keys of a map must have the same type"),
                    );
                    good = false;
                    continue;
                }
                Some(_) => {}
            }
            match &vt {
                None => vt = Some(val.ty.clone()),
                Some(t) if *t != val.ty => {
                    self.error(
                        Diagnostic::error(
                            format!("mismatched types: expected `{t}`, found `{}`", val.ty),
                            val.span,
                        )
                        .with_note("all values of a map must have the same type"),
                    );
                    good = false;
                    continue;
                }
                Some(_) => {}
            }
            out.push((key, val));
        }
        if !good {
            return None;
        }
        let ty = Type::Map(Box::new(kt?), Box::new(vt?));
        Some(hir::Expr {
            kind: hir::ExprKind::MapLit(out),
            ty,
            span,
        })
    }

    fn set_lit(
        &mut self,
        items: &[ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let mut et = match expected {
            Some(Type::Set(t)) => Some((**t).clone()),
            _ => None,
        };
        let mut out = Vec::with_capacity(items.len());
        let mut good = true;
        for item in items {
            let Some(x) = self.expr_with(item, et.as_ref()) else {
                good = false;
                continue;
            };
            if !x.ty.is_key() {
                self.error(
                    Diagnostic::error(
                        format!("`{}` cannot be used as a set element", x.ty),
                        x.span,
                    )
                    .with_note("set elements must be `Int`, `String` or `Bool`"),
                );
                good = false;
                continue;
            }
            match &et {
                None => et = Some(x.ty.clone()),
                Some(t) if *t != x.ty => {
                    self.error(
                        Diagnostic::error(
                            format!("mismatched types: expected `{t}`, found `{}`", x.ty),
                            x.span,
                        )
                        .with_note("all elements of a set must have the same type"),
                    );
                    good = false;
                    continue;
                }
                Some(_) => {}
            }
            out.push(x);
        }
        if !good {
            return None;
        }
        let ty = Type::Set(Box::new(et?));
        Some(hir::Expr {
            kind: hir::ExprKind::SetLit(out),
            ty,
            span,
        })
    }

    /// `assert(cond)` or `assert(cond, "literal message")`.
    fn assert_stmt(
        &mut self,
        args: &[ast::Expr],
        call_span: Span,
        stmt_span: Span,
    ) -> Option<hir::Stmt> {
        if args.is_empty() || args.len() > 2 {
            self.error(Diagnostic::error(
                format!(
                    "`assert` takes 1 or 2 arguments, but {} were supplied",
                    args.len()
                ),
                call_span,
            ));
            for a in args {
                self.expr(a);
            }
            return None;
        }
        let cond = self.expr(&args[0])?;
        if cond.ty != Type::Bool {
            self.error(Diagnostic::error(
                format!("`assert` needs a `Bool` condition, found `{}`", cond.ty),
                cond.span,
            ));
            return None;
        }
        let message = match args.get(1) {
            None => "assertion failed".to_string(),
            Some(ast::Expr {
                kind: ast::ExprKind::Str(text),
                ..
            }) => format!("assertion failed: {text}"),
            Some(other) => {
                self.error(Diagnostic::error(
                    "the message of `assert` must be a plain string literal",
                    other.span,
                ));
                return None;
            }
        };
        Some(hir::Stmt {
            kind: hir::StmtKind::Assert { cond, message },
            span: stmt_span,
        })
    }

    fn print_stmt(
        &mut self,
        args: &[ast::Expr],
        call_span: Span,
        stmt_span: Span,
    ) -> Option<hir::Stmt> {
        if args.len() != 1 {
            self.error(Diagnostic::error(
                format!(
                    "`print` takes exactly 1 argument, but {} were supplied",
                    args.len()
                ),
                call_span,
            ));
            // still check the arguments so errors inside them are reported
            for a in args {
                self.expr(a);
            }
            return None;
        }
        let arg = self.expr(&args[0])?;
        if arg.ty == Type::Unit {
            self.error(Diagnostic::error(
                "cannot print a value of type `Unit`",
                arg.span,
            ));
            return None;
        }
        Some(hir::Stmt {
            kind: hir::StmtKind::Print(arg),
            span: stmt_span,
        })
    }

    /// `"a {x} b"` becomes the parts, each turned into a `String`.
    fn interpolation(&mut self, parts: &[ast::InterpPart], span: Span) -> Option<hir::Expr> {
        let mut out = Vec::with_capacity(parts.len());
        let mut ok = true;
        for part in parts {
            let value = match part {
                ast::InterpPart::Lit(text) => Some(hir::Expr {
                    kind: hir::ExprKind::Str(text.clone()),
                    ty: Type::String,
                    span,
                }),
                ast::InterpPart::Expr(e) => self.expr(e),
            };
            let Some(value) = value else {
                ok = false; // keep going: report errors in every hole
                continue;
            };
            let span = value.span;
            let convert = |f, value| hir::ExprKind::StrCall {
                f,
                args: vec![value],
            };
            let kind = match value.ty {
                Type::String => {
                    out.push(value);
                    continue;
                }
                Type::Unit => {
                    self.error(Diagnostic::error(
                        "cannot interpolate a value of type `Unit`",
                        span,
                    ));
                    ok = false;
                    continue;
                }
                Type::Int => convert(brique_types::StrFn::IntToStr, value),
                Type::Float => convert(brique_types::StrFn::FloatToStr, value),
                Type::Bool => convert(brique_types::StrFn::BoolToStr, value),
                _ => hir::ExprKind::Show(Box::new(value)),
            };
            out.push(hir::Expr {
                kind,
                ty: Type::String,
                span,
            });
        }
        ok.then_some(hir::Expr {
            kind: hir::ExprKind::Concat(out),
            ty: Type::String,
            span,
        })
    }

    fn expr(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        self.expr_with(e, None)
    }

    /// Check an expression. `expected` is the type the context wants, if it
    /// knows. Literals that cannot infer their own type (`[]`) use it, and
    /// where it is a trait, a value of a type that implements it is accepted:
    /// the only conversion that is not written out.
    fn expr_with(&mut self, e: &ast::Expr, expected: Option<&Type>) -> Option<hir::Expr> {
        match expected {
            Some(Type::Trait(key)) => self.expr_as_trait(e, key),
            _ => {
                let value = self.expr_value(e, expected);
                if let Some(v) = &value {
                    self.note(e.span, &v.ty);
                }
                value
            }
        }
    }

    /// Remember a type for [`check_and_note`]. The first one stays: a generic
    /// body is checked on its own before its copies.
    fn note(&mut self, at: Span, ty: &Type) {
        if let Some(noted) = &mut self.noted {
            noted
                .entry((at.start, at.end))
                .or_insert_with(|| ty.clone());
        }
    }

    #[inline(never)]
    fn expr_as_trait(&mut self, e: &ast::Expr, key: &str) -> Option<hir::Expr> {
        let value = self.expr_value(e, Some(&Type::Trait(key.to_string())))?;
        self.note(e.span, &value.ty);
        if let Type::Param(p) = &value.ty {
            if self
                .bounds
                .get(p)
                .is_some_and(|b| b.iter().any(|t| t == key))
            {
                // Only met while a generic body is checked: never compiled.
                return Some(hir::Expr {
                    ty: Type::Trait(key.to_string()),
                    ..value
                });
            }
        }
        let (Type::Struct(of) | Type::Enum(of)) = &value.ty else {
            return Some(value); // the caller reports a mismatch
        };
        let info = &self.traits[key];
        let Some(variant) = info.impls.iter().position(|t| t == of) else {
            let problem = Diagnostic::error(
                format!("mismatched types: expected `{key}`, found `{of}`"),
                value.span,
            )
            .with_note(format!(
                "`{of}` does not implement `{key}`: add `impl {key} for {of} {{ .. }}`"
            ));
            self.error(problem);
            return None;
        };
        let def = info.def;
        Some(hir::Expr {
            ty: Type::Trait(key.to_string()),
            span: value.span,
            kind: hir::ExprKind::EnumNew {
                def,
                variant: variant as u32,
                fields: vec![value],
            },
        })
    }

    /// A number, with its sign. It is an `Int` or a `Float`, unless the context
    /// wants another numeric type; then it is one of that type, if it fits.
    /// `None` when `e` is something else or needs nothing special.
    #[inline(never)]
    fn number_literal(
        &mut self,
        e: &ast::Expr,
        expected: Option<&Type>,
    ) -> Option<Option<hir::Expr>> {
        let (negative, digits) = match &e.kind {
            AE::Unary {
                op: UnaryOp::Neg,
                operand,
            } => (true, &**operand),
            _ => (false, e),
        };
        let whole = match digits.kind {
            AE::Int(n) => i128::from(n),
            AE::LargeInt(n) => i128::from(n),
            AE::Float(x) if expected == Some(&Type::Float32) => {
                let x = if negative { -x } else { x } as f32;
                if x.is_infinite() {
                    self.error(Diagnostic::error(
                        "float literal is out of range for `Float32`",
                        e.span,
                    ));
                    return Some(None);
                }
                return Some(Some(hir::Expr {
                    kind: hir::ExprKind::Float32(x),
                    ty: Type::Float32,
                    span: e.span,
                }));
            }
            _ => return None,
        };
        let n = if negative { -whole } else { whole };
        let kind = match expected {
            Some(Type::Small(s)) => i64::try_from(n)
                .ok()
                .filter(|n| s.holds(*n))
                .map(hir::ExprKind::Int),
            Some(Type::UInt) => u64::try_from(n).ok().map(hir::ExprKind::UInt),
            _ if matches!(digits.kind, AE::Int(_)) => return None,
            _ => i64::try_from(n).ok().map(hir::ExprKind::Int),
        };
        let ty = match expected {
            Some(t @ (Type::Small(_) | Type::UInt)) => t.clone(),
            _ => Type::Int,
        };
        let Some(kind) = kind else {
            self.error(if ty == Type::Int {
                Diagnostic::error(
                    "integer literal is too large for `Int` (64-bit signed)",
                    e.span,
                )
                .with_note(format!(
                    "the largest `Int` is {}; a `UInt` goes up to {}",
                    i64::MAX,
                    u64::MAX
                ))
            } else {
                does_not_fit(&n.to_string(), &ty, e.span)
            });
            return Some(None);
        };
        Some(Some(hir::Expr {
            kind,
            ty,
            span: e.span,
        }))
    }

    /// `to_int(x)`, `to_uint8(x)`...: from any numeric type or `Char`.
    fn convert(&mut self, name: &str, arg: hir::Expr, to: Type, span: Span) -> Option<hir::Expr> {
        let from = arg.ty.clone();
        let number = matches!(from, Type::Int | Type::Float) || is_new_number(&from);
        if from == to {
            self.error(Diagnostic::error(
                format!("`{name}` is not needed: this value already has type `{from}`"),
                arg.span,
            ));
            return None;
        }
        let float = |t: &Type| matches!(t, Type::Float | Type::Float32);
        if !(number || from == Type::Char)
            || (to == Type::Char && float(&from))
            || (float(&to) && from == Type::Char)
        {
            self.error(
                Diagnostic::error(
                    format!("mismatched types: `{name}` cannot convert a `{from}`"),
                    arg.span,
                )
                .with_note(if to == Type::Char {
                    "it takes the code of a character, an integer"
                } else {
                    "it takes a number"
                }),
            );
            return None;
        }
        let num = |f, value: hir::Expr, ty| hir::Expr {
            kind: hir::ExprKind::NumCall {
                f,
                args: vec![value],
            },
            ty,
            span,
        };
        let plain = |kind, value: hir::Expr, ty| hir::Expr {
            kind: hir::ExprKind::Convert {
                kind,
                operand: Box::new(value),
            },
            ty,
            span,
        };
        // first to one of `Int`, `UInt` and `Float`, then to the type wanted
        let arg = match from {
            Type::Small(_) => hir::Expr {
                ty: Type::Int, // held the same way
                ..arg
            },
            Type::Char => num(NumFn::CharToInt, arg, Type::Int),
            Type::Float32 => num(NumFn::Float32ToFloat, arg, Type::Float),
            _ => arg,
        };
        let as_int = |arg: hir::Expr| match arg.ty {
            Type::UInt => num(NumFn::UIntToInt, arg, Type::Int),
            Type::Float => plain(hir::Conversion::FloatToInt, arg, Type::Int),
            _ => arg,
        };
        let as_float = |arg: hir::Expr| match arg.ty {
            Type::UInt => num(NumFn::UIntToFloat, arg, Type::Float),
            Type::Int => plain(hir::Conversion::IntToFloat, arg, Type::Float),
            _ => arg,
        };
        Some(match to {
            Type::Int => as_int(arg),
            Type::Small(s) => num(NumFn::Fit(s), as_int(arg), to),
            Type::Char => num(NumFn::IntToChar, as_int(arg), to),
            Type::UInt => match arg.ty {
                Type::Float => num(NumFn::FloatToUInt, arg, to),
                Type::UInt => arg,
                _ => num(NumFn::IntToUInt, arg, to),
            },
            Type::Float32 => num(NumFn::FloatToFloat32, as_float(arg), to),
            _ => as_float(arg),
        })
    }

    fn expr_value(&mut self, e: &ast::Expr, expected: Option<&Type>) -> Option<hir::Expr> {
        let span = e.span;
        if let Some(literal) = self.number_literal(e, expected) {
            return literal;
        }
        let (kind, ty) = match &e.kind {
            // always handled above
            AE::LargeInt(_) => return None,
            AE::Char(c) => (hir::ExprKind::Char(*c), Type::Char),
            AE::Int(n) => (hir::ExprKind::Int(*n), Type::Int),
            AE::Float(n) => (hir::ExprKind::Float(*n), Type::Float),
            AE::Bool(b) => (hir::ExprKind::Bool(*b), Type::Bool),
            AE::Str(s) => (hir::ExprKind::Str(s.clone()), Type::String),
            AE::Interp(parts) => return self.interpolation(parts, span),
            AE::Ident(name) => match self.lookup(name) {
                None if name == "None" => return self.option_none(expected, span),
                Some(Var {
                    value: Some(value),
                    ty,
                    ..
                }) => {
                    if name.contains("::") {
                        self.resolve_item(name, span); // reports a private one
                    }
                    let ty = ty?;
                    if let hir::ExprKind::Str(s) = &value {
                        self.const_text += s.len();
                        if self.const_text > MAX_CONST_TEXT {
                            self.error(Diagnostic::error(
                                "constant strings are copied too many times",
                                span,
                            ));
                            return None;
                        }
                    }
                    (value, ty)
                }
                Some(v) => (hir::ExprKind::Local(v.slot), v.ty?),
                None => {
                    if let Some(f) = self.function_value(name, span) {
                        return f;
                    }
                    self.unknown_variable(name, span);
                    return None;
                }
            },
            AE::Closure(c) => {
                return match expected {
                    Some(Type::Fn(params, ret)) => {
                        let params: Vec<Option<Type>> = params.iter().cloned().map(Some).collect();
                        self.closure(c, Some(&params), Some(ret), span)
                    }
                    _ => self.closure(c, None, None, span),
                }
            }
            AE::CallValue { callee, args } => {
                let Some(callee) = self.expr(callee) else {
                    for a in args {
                        if !matches!(a.kind, AE::Closure(_)) {
                            self.expr(a);
                        }
                    }
                    return None;
                };
                return self.call_value(callee, args, span);
            }
            AE::List(items) => {
                let want = match expected {
                    Some(Type::List(t)) => Some(&**t),
                    _ => None,
                };
                let mut elems = Vec::with_capacity(items.len());
                let mut elem_ty: Option<Type> = want.cloned();
                let mut good = true;
                for item in items {
                    let Some(x) = self.expr_with(item, elem_ty.as_ref()) else {
                        good = false;
                        continue;
                    };
                    if !x.ty.is_value() {
                        self.error(Diagnostic::error(
                            "a list cannot hold values of type `Unit`",
                            x.span,
                        ));
                        good = false;
                        continue;
                    }
                    match &elem_ty {
                        None => elem_ty = Some(x.ty.clone()),
                        Some(t) if *t != x.ty => {
                            self.error(
                                Diagnostic::error(
                                    format!("mismatched types: expected `{t}`, found `{}`", x.ty),
                                    x.span,
                                )
                                .with_note("all elements of a list must have the same type"),
                            );
                            good = false;
                            continue;
                        }
                        Some(_) => {}
                    }
                    elems.push(x);
                }
                if !good {
                    return None;
                }
                let Some(elem_ty) = elem_ty else {
                    self.error(
                        Diagnostic::error("cannot infer the element type of an empty list", span)
                            .with_note("add a type annotation, e.g. `let xs: List<Int> = [];`"),
                    );
                    return None;
                };
                (hir::ExprKind::List(elems), Type::List(Box::new(elem_ty)))
            }
            AE::Match { scrutinee, arms } => {
                return self.match_expr(scrutinee, arms, expected, span)
            }
            AE::MapLit(pairs) => return self.map_lit(pairs, expected, span),
            AE::SetLit(items) => return self.set_lit(items, expected, span),
            AE::Tuple(items) => {
                if items.len() > MAX_TUPLE {
                    self.error(Diagnostic::error(
                        format!("a tuple can have at most {MAX_TUPLE} members"),
                        span,
                    ));
                    return None;
                }
                let wanted: Option<&Vec<Type>> = match expected {
                    Some(Type::Tuple(ts)) if ts.len() == items.len() => Some(ts),
                    _ => None,
                };
                let mut elems = Vec::with_capacity(items.len());
                let mut good = true;
                for (i, item) in items.iter().enumerate() {
                    let Some(x) = self.expr_with(item, wanted.map(|w| &w[i])) else {
                        good = false;
                        continue;
                    };
                    if !x.ty.is_value() {
                        self.error(Diagnostic::error(
                            "a tuple member cannot have type `Unit`",
                            x.span,
                        ));
                        good = false;
                        continue;
                    }
                    elems.push(x);
                }
                if !good {
                    return None;
                }
                let ty = Type::Tuple(elems.iter().map(|x| x.ty.clone()).collect());
                (hir::ExprKind::Tuple(elems), ty)
            }
            AE::Try(inner) => return self.try_expr(inner, span),
            AE::MethodCall { base, method, args } => {
                return self.method_call(base, method, args, expected, span)
            }
            AE::Variant { path, args, parens } => {
                return self.variant_value(path, args, *parens, expected, span)
            }
            AE::StructLit { name, fields } => {
                return self.struct_value(name, fields, expected, span)
            }
            AE::Field { base, name } => {
                let base = self.expr(base)?;
                let Type::Struct(sname) = &base.ty else {
                    let note = if matches!(base.ty, Type::Tuple(_)) {
                        "tuple members are numbered: `.0`, `.1`, ..."
                    } else if matches!(base.ty, Type::Trait(_)) {
                        "a value seen through a trait only has the trait's methods"
                    } else {
                        "`.name` works on struct values"
                    };
                    self.error(
                        Diagnostic::error(
                            format!(
                                "cannot read field `{}` of a value of type `{}`",
                                name.name, base.ty
                            ),
                            span,
                        )
                        .with_note(note),
                    );
                    return None;
                };
                let info = self.structs.get(sname)?;
                if !info.ok {
                    return None;
                }
                let Some((idx, (_, ty))) = info
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| *n == name.name)
                else {
                    let mut problem = Diagnostic::error(
                        format!("struct `{sname}` has no field `{}`", name.name),
                        name.span,
                    );
                    if self.methods.contains(&format!("{sname}.{}", name.name)) {
                        problem = problem.with_note(format!(
                            "`{0}` is a method: call it with `{0}()`",
                            name.name
                        ));
                    }
                    self.error(problem);
                    return None;
                };
                let (idx, ty) = (idx as u32, ty.clone());
                (
                    hir::ExprKind::TupleField {
                        base: Box::new(base),
                        field: idx,
                    },
                    ty,
                )
            }
            AE::Index { base, index } => {
                let base = self.expr(base);
                let key = match base.as_ref().map(|b| &b.ty) {
                    Some(Type::Map(k, _)) => Some((**k).clone()),
                    _ => None,
                };
                let index = self.expr_with(index, key.as_ref());
                let (base, index) = (base?, index?);
                if let Type::Map(k, v) = &base.ty {
                    if index.ty != **k {
                        self.error(Diagnostic::error(
                            format!(
                                "mismatched types: this map has `{k}` keys, found `{}`",
                                index.ty
                            ),
                            index.span,
                        ));
                        return None;
                    }
                    let ty = (**v).clone();
                    return Some(hir::Expr {
                        kind: hir::ExprKind::MapGet {
                            base: Box::new(base),
                            key: Box::new(index),
                        },
                        ty,
                        span,
                    });
                }
                let Type::List(elem) = &base.ty else {
                    self.error(
                        Diagnostic::error(
                            format!("cannot index into a value of type `{}`", base.ty),
                            base.span,
                        )
                        .with_note(
                            "only lists and maps can be indexed with `[i]`; use `.0`, `.1`, ... for tuples",
                        ),
                    );
                    return None;
                };
                if index.ty != Type::Int {
                    self.error(Diagnostic::error(
                        format!(
                            "mismatched types: a list index must be `Int`, found `{}`",
                            index.ty
                        ),
                        index.span,
                    ));
                    return None;
                }
                let ty = (**elem).clone();
                (
                    hir::ExprKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                    ty,
                )
            }
            AE::TupleField { base, field } => {
                let base = self.expr(base)?;
                let Type::Tuple(members) = &base.ty else {
                    self.error(
                        Diagnostic::error(
                            format!(
                                "cannot read field `.{field}` of a value of type `{}`",
                                base.ty
                            ),
                            span,
                        )
                        .with_note("`.N` works on tuples only"),
                    );
                    return None;
                };
                let Some(ty) = members.get(*field as usize).cloned() else {
                    self.error(Diagnostic::error(
                        format!(
                            "the tuple type `{}` has no field `.{field}` (it has {} members, numbered from 0)",
                            base.ty,
                            members.len()
                        ),
                        span,
                    ));
                    return None;
                };
                (
                    hir::ExprKind::TupleField {
                        base: Box::new(base),
                        field: *field,
                    },
                    ty,
                )
            }
            AE::Await(inner) => {
                let mut inner = self.expr(inner)?;
                // `await` before a built-in function that waits
                if let hir::ExprKind::IoCall { f, .. } = &inner.kind {
                    if f.can_wait() {
                        let ty = Type::Task(Box::new(inner.ty.clone()));
                        if let hir::ExprKind::IoCall { f, args } = inner.kind {
                            inner = hir::Expr {
                                kind: hir::ExprKind::IoStart { f, args },
                                ty,
                                span: inner.span,
                            };
                        } else {
                            return None;
                        }
                    }
                }
                let Type::Task(t) = &inner.ty else {
                    self.error(
                        Diagnostic::error(
                            format!("`await` expects a `Task`, found `{}`", inner.ty),
                            span,
                        )
                        .with_note("calling an `async fn` produces a `Task<T>`, and some functions wait, such as `sleep`, `http_get` or `tcp_accept`"),
                    );
                    return None;
                };
                let ty = (**t).clone();
                (hir::ExprKind::Await(Box::new(inner)), ty)
            }
            AE::Unary { op, operand } => {
                let operand = self.expr_with(operand, expected.filter(|t| is_new_number(t)))?;
                let num = |f, value: hir::Expr| hir::ExprKind::NumCall {
                    f,
                    args: vec![value],
                };
                match (op, &operand.ty) {
                    (UnaryOp::Neg, Type::Float32) => {
                        return Some(hir::Expr {
                            kind: num(NumFn::NegFloat32, operand),
                            ty: Type::Float32,
                            span,
                        })
                    }
                    (UnaryOp::Neg, Type::Small(s)) if s.is_signed() => {
                        let (s, ty) = (*s, operand.ty.clone());
                        let negated = hir::Expr {
                            kind: hir::ExprKind::Unary {
                                op: *op,
                                operand: Box::new(operand),
                            },
                            ty: Type::Int,
                            span,
                        };
                        return Some(hir::Expr {
                            kind: num(NumFn::Fit(s), negated),
                            ty,
                            span,
                        });
                    }
                    _ => {}
                }
                let ty = match (op, &operand.ty) {
                    (UnaryOp::Neg, Type::Int) => Type::Int,
                    (UnaryOp::Neg, Type::Float) => Type::Float,
                    (UnaryOp::Not, Type::Bool) => Type::Bool,
                    (op, t) => {
                        self.error(Diagnostic::error(
                            format!("operator `{}` cannot be applied to `{t}`", op.symbol()),
                            span,
                        ));
                        return None;
                    }
                };
                (
                    hir::ExprKind::Unary {
                        op: *op,
                        operand: Box::new(operand),
                    },
                    ty,
                )
            }
            AE::Binary { op, lhs, rhs } => {
                // Check both sides before bailing so each side's errors appear.
                // A literal takes the type of the other side, so it is checked last.
                let equality = matches!(op, BinaryOp::Eq | BinaryOp::Ne);
                let wanted = expected
                    .filter(|t| is_new_number(t) && !equality && !is_comparison(*op))
                    .cloned();
                let side = |known: &Option<hir::Expr>| {
                    let ty = known.as_ref().map(|k| k.ty.clone());
                    ty.filter(|t| equality || is_new_number(t))
                };
                let (l, r) = if is_literal(lhs) && !is_literal(rhs) {
                    let r = self.expr_with(rhs, wanted.as_ref());
                    let l = self.expr_with(lhs, side(&r).as_ref().filter(|t| is_new_number(t)));
                    (l, r)
                } else {
                    let l = self.expr_with(lhs, wanted.as_ref());
                    let r = self.expr_with(rhs, side(&l).as_ref());
                    (l, r)
                };
                let (l, r) = (l?, r?);
                if matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                    && l.ty == r.ty
                    && self.holds_task(&l.ty, &mut HashSet::new())
                {
                    self.error(
                        Diagnostic::error(
                            format!(
                                "operator `{}` cannot compare `{}`: task handles have no equality",
                                op.symbol(),
                                l.ty
                            ),
                            span,
                        )
                        .with_note("`await` the tasks and compare their results"),
                    );
                    return None;
                }
                let Some(ty) = binary_type(*op, &l.ty, &r.ty) else {
                    self.error(
                        Diagnostic::error(
                            format!(
                                "operator `{}` cannot be applied to `{}` and `{}`",
                                op.symbol(),
                                l.ty,
                                r.ty
                            ),
                            span,
                        )
                        .with_note(if l.ty == r.ty && matches!(l.ty, Type::Fn(..)) {
                            "functions cannot be compared or combined; call them and use the results"
                        } else {
                            binary_hint(*op)
                        }),
                    );
                    return None;
                };
                return Some(operation(*op, l, r, ty, span));
            }
            AE::Call { callee, args } => return self.call_expr(callee, args, expected, span),
        };
        Some(hir::Expr { kind, ty, span })
    }

    /// `Name { field: value, .. }`. For a generic struct the type arguments
    /// are learnt from the values.
    #[inline(never)]
    fn struct_value(
        &mut self,
        name: &ast::Ident,
        fields: &[(ast::Ident, ast::Expr)],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let skey = self.resolve_item(&name.name, name.span);
        let generic = self.is_struct_template(&skey);
        let layout = if generic {
            self.opaque_key(&skey)
        } else {
            skey.clone()
        };
        let Some(info) = self.structs.get(&layout) else {
            for (_, e) in fields {
                self.expr(e);
            }
            // a broken generic struct has reported its own errors
            if !generic {
                self.error(
                    Diagnostic::error(format!("unknown struct `{}`", name.name), name.span)
                        .with_note("structs are declared with `struct Name { field: Type }`"),
                );
            }
            return None;
        };
        let (mut def, ok) = (info.index, info.ok);
        let decl: Vec<(String, Type)> = info.fields.clone();
        let hint = match expected {
            Some(Type::Struct(k)) if generic => self.copy_arguments(&skey, k),
            _ => HashMap::new(),
        };
        let mut known = HashMap::new();
        let mut slots: Vec<Option<hir::Expr>> = vec![None; decl.len()];
        let mut good = ok;
        let order = if generic {
            generics::inference_order(fields.iter().map(|(_, e)| e))
        } else {
            (0..fields.len()).collect()
        };
        for (fname, fexpr) in order.into_iter().map(|i| &fields[i]) {
            let Some(pos) = decl.iter().position(|(n, _)| *n == fname.name) else {
                self.expr(fexpr);
                if ok {
                    self.error(Diagnostic::error(
                        format!("struct `{}` has no field `{}`", name.name, fname.name),
                        fname.span,
                    ));
                }
                good = false;
                continue;
            };
            let want = &decl[pos].1;
            let value = if generic && ok {
                self.infer_value(fexpr, want, &mut known, &hint)
            } else {
                self.expr_with(fexpr, Some(want)).map(|v| {
                    let fits = generic || v.ty == *want;
                    (v, fits)
                })
            };
            let Some((v, fits)) = value else {
                good = false;
                continue;
            };
            if slots[pos].is_some() {
                self.error(Diagnostic::error(
                    format!("field `{}` is given more than once", fname.name),
                    fname.span,
                ));
                good = false;
            } else if !fits {
                let shown = self.shown(want, &known, v.span);
                self.error(Diagnostic::error(
                    format!(
                        "mismatched types: field `{}` has type `{shown}`, found `{}`",
                        fname.name, v.ty
                    ),
                    v.span,
                ));
                good = false;
            } else {
                slots[pos] = Some(v);
            }
        }
        if good {
            let missing: Vec<&str> = decl
                .iter()
                .zip(&slots)
                .filter(|(_, s)| s.is_none())
                .map(|((n, _), _)| n.as_str())
                .collect();
            if !missing.is_empty() {
                self.error(Diagnostic::error(
                    format!(
                        "missing field{} in `{}`: {}",
                        if missing.len() == 1 { "" } else { "s" },
                        name.name,
                        missing.join(", ")
                    ),
                    span,
                ));
                good = false;
            }
        }
        if !good {
            return None;
        }
        let mut ty = Type::Struct(skey.clone());
        if generic {
            let names = self.template_params(&skey);
            let place = format!("`{}`", name.name);
            let args = self.inferred(&names, &known, &hint, &place, &[], span)?;
            ty = self.instantiate(&skey, args, span)?;
            let Type::Struct(key) = &ty else {
                return None;
            };
            let info = &self.structs[key];
            if !info.ok {
                return None;
            }
            def = info.index;
        }
        let exprs = slots.into_iter().flatten().collect();
        Some(hir::Expr {
            kind: hir::ExprKind::StructNew { def, fields: exprs },
            ty,
            span,
        })
    }

    /// `Enum::Variant`, `Type::function(..)` and the built-in variants. Kept
    /// out of `expr_with`, which recurses once per nesting level, so that its
    /// stack frame stays small.
    #[inline(never)]
    fn variant_value(
        &mut self,
        path: &ast::VariantPath,
        args: &[ast::Expr],
        parens: bool,
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let (ename, vname) = (&path.enum_name, &path.variant);
        match (ename.name.as_str(), vname.name.as_str()) {
            ("Result", name @ ("Ok" | "Err")) => {
                return self.result_new(name, args, expected, span)
            }
            ("Result", name) => {
                self.error(Diagnostic::error(
                    format!("`Result` has no variant `{name}`; it has `Ok` and `Err`"),
                    vname.span,
                ));
                return None;
            }
            ("Option", "Some") => return self.option_some(args, expected, span),
            ("Option", "None") if !parens => return self.option_none(expected, span),
            ("Option", "None") => {
                self.error(Diagnostic::error(
                    "`None` takes no value: write `None`",
                    span,
                ));
                return None;
            }
            ("Option", name) => {
                self.error(Diagnostic::error(
                    format!("`Option` has no variant `{name}`; it has `Some` and `None`"),
                    vname.span,
                ));
                return None;
            }
            _ => {}
        }
        if let Some(call) = self.associated_call(path, args, parens, expected, span) {
            return call;
        }
        let ekey = self.resolve_item(&ename.name, ename.span);
        let generic = self.is_enum_template(&ekey);
        let layout = if generic {
            self.opaque_key(&ekey)
        } else {
            ekey.clone()
        };
        let Some(info) = self.enums.get(&layout) else {
            for a in args {
                self.expr(a);
            }
            if generic {
                return None; // the declaration's own errors are reported
            }
            if self.traits.contains_key(&ekey) {
                self.error(
                    Diagnostic::error(format!("`{}` is a trait", ename.name), ename.span)
                        .with_note("call its methods on a value, as in `value.method()`"),
                );
                return None;
            }
            self.error(
                Diagnostic::error(format!("unknown enum `{}`", ename.name), ename.span)
                    .with_note("enums are declared with `enum Name { Variant, ... }`"),
            );
            return None;
        };
        let (mut def, ok) = (info.index, info.ok);
        let Some(vi) = info.variants.iter().position(|(n, _)| *n == vname.name) else {
            for a in args {
                self.expr(a);
            }
            if ok {
                self.error(Diagnostic::error(
                    format!("enum `{}` has no variant `{}`", ename.name, vname.name),
                    vname.span,
                ));
            }
            return None;
        };
        let payload: Vec<Type> = info.variants[vi].1.clone();
        if args.len() != payload.len() {
            for a in args {
                self.expr(a);
            }
            if generic && !ok {
                return None; // the declaration's own errors are reported
            }
            self.error(Diagnostic::error(
                format!(
                    "variant `{}::{}` takes {} value{}, but {} {} supplied",
                    ename.name,
                    vname.name,
                    payload.len(),
                    if payload.len() == 1 { "" } else { "s" },
                    args.len(),
                    if args.len() == 1 { "was" } else { "were" }
                ),
                span,
            ));
            return None;
        }
        let hint = match expected {
            Some(Type::Enum(k)) if generic => self.copy_arguments(&ekey, k),
            _ => HashMap::new(),
        };
        let mut known = HashMap::new();
        let mut good = true;
        let mut fields: Vec<Option<hir::Expr>> = args.iter().map(|_| None).collect();
        let order = if generic {
            generics::inference_order(args.iter())
        } else {
            (0..args.len()).collect()
        };
        for i in order {
            let (a, want) = (&args[i], &payload[i]);
            let value = if generic && ok {
                self.infer_value(a, want, &mut known, &hint)
            } else {
                self.expr_with(a, Some(want)).map(|v| {
                    let fits = generic || v.ty == *want;
                    (v, fits)
                })
            };
            match value {
                Some((v, true)) => fields[i] = Some(v),
                Some((v, false)) => {
                    good = false;
                    let shown = self.shown(want, &known, v.span);
                    self.error(Diagnostic::error(
                        format!("mismatched types: expected `{shown}`, found `{}`", v.ty),
                        v.span,
                    ));
                }
                None => good = false,
            }
        }
        if !good || !ok && generic {
            return None;
        }
        let mut ty = Type::Enum(ekey.clone());
        if generic {
            let names = self.template_params(&ekey);
            let place = format!("`{}::{}`", ename.name, vname.name);
            let args = self.inferred(&names, &known, &hint, &place, &[], span)?;
            ty = self.instantiate(&ekey, args, span)?;
            let Type::Enum(key) = &ty else {
                return None;
            };
            let info = &self.enums[key];
            if !info.ok {
                return None;
            }
            def = info.index;
        }
        let fields = fields.into_iter().flatten().collect();
        Some(hir::Expr {
            kind: hir::ExprKind::EnumNew {
                def,
                variant: vi as u32,
                fields,
            },
            ty,
            span,
        })
    }

    /// Whether a value of type `ty` can hold a task handle.
    fn holds_task(&self, ty: &Type, seen: &mut HashSet<String>) -> bool {
        match ty {
            Type::Task(_) => true,
            Type::List(t) | Type::Set(t) | Type::Option(t) => self.holds_task(t, seen),
            Type::Map(k, v) | Type::Result(k, v) => {
                self.holds_task(k, seen) || self.holds_task(v, seen)
            }
            Type::Tuple(ts) => ts.iter().any(|t| self.holds_task(t, seen)),
            // `seen` stops the walk on recursive types.
            Type::Trait(n) => {
                seen.insert(n.clone())
                    && self.traits.get(n).is_some_and(|info| {
                        info.impls.iter().any(|t| {
                            let ty = if self.structs.contains_key(t) {
                                Type::Struct(t.clone())
                            } else {
                                Type::Enum(t.clone())
                            };
                            self.holds_task(&ty, seen)
                        })
                    })
            }
            Type::Struct(n) => {
                seen.insert(n.clone())
                    && self
                        .structs
                        .get(n)
                        .is_some_and(|s| s.fields.iter().any(|(_, t)| self.holds_task(t, seen)))
            }
            Type::Enum(n) => {
                seen.insert(n.clone())
                    && self.enums.get(n).is_some_and(|e| {
                        e.variants
                            .iter()
                            .any(|(_, ts)| ts.iter().any(|t| self.holds_task(t, seen)))
                    })
            }
            _ => false,
        }
    }

    /// Library functions on strings. `None` means "not a string library
    /// call" (the ordinary rules apply); `Some(None)` is a call that was
    /// reported as an error. The names added after 1.0-alpha (everything but
    /// `len` and `contains`) can still be defined by the user; the user's
    /// function then wins.
    fn string_lib(
        &mut self,
        name: &str,
        checked: &mut Vec<Option<hir::Expr>>,
        user_defined: bool,
        span: Span,
    ) -> Option<Option<hir::Expr>> {
        use brique_types::StrFn as F;
        let first_ty = checked
            .first()
            .and_then(|e| e.as_ref())
            .map(|e| e.ty.clone());
        let s = Type::String;
        let strs = Type::List(Box::new(Type::String));
        let (f, params, ret): (F, Vec<Type>, Type) = match name {
            "len" | "contains" if first_ty.as_ref() == Some(&Type::String) => {
                if name == "len" {
                    (F::Len, vec![s], Type::Int)
                } else {
                    (F::Contains, vec![s.clone(), s], Type::Bool)
                }
            }
            _ if user_defined => return None,
            "starts_with" => (F::StartsWith, vec![s.clone(), s], Type::Bool),
            "ends_with" => (F::EndsWith, vec![s.clone(), s], Type::Bool),
            "find" => (F::Find, vec![s.clone(), s], Type::Int),
            "substr" => (F::Substr, vec![s, Type::Int, Type::Int], Type::String),
            "to_upper" => (F::ToUpper, vec![s], Type::String),
            "to_lower" => (F::ToLower, vec![s], Type::String),
            "trim" => (F::Trim, vec![s], Type::String),
            "replace" => (F::Replace, vec![s.clone(), s.clone(), s], Type::String),
            "split" => (F::Split, vec![s.clone(), s], strs),
            "join" => (F::Join, vec![strs, s], Type::String),
            "parse_int" => (
                F::ParseInt,
                vec![s],
                Type::Result(Box::new(Type::Int), Box::new(Type::String)),
            ),
            "is_int" => (F::IsInt, vec![s], Type::Bool),
            "fixed" => (F::Fixed, vec![Type::Float, Type::Int], Type::String),
            "pad_left" => (F::PadLeft, vec![s.clone(), Type::Int, s], Type::String),
            "pad_right" => (F::PadRight, vec![s.clone(), Type::Int, s], Type::String),
            "repeat" => (F::Repeat, vec![s, Type::Int], Type::String),
            "chars" => (F::Chars, vec![s], Type::List(Box::new(Type::Char))),
            "bytes" => (
                F::Bytes,
                vec![s],
                Type::List(Box::new(Type::Small(Small::U8))),
            ),
            "from_chars" => (
                F::FromChars,
                vec![Type::List(Box::new(Type::Char))],
                Type::String,
            ),
            "to_string" => match first_ty {
                Some(t) if t.is_int_like() => (F::IntToStr, vec![t], Type::String),
                Some(Type::Float) => (F::FloatToStr, vec![Type::Float], Type::String),
                Some(Type::Bool) => (F::BoolToStr, vec![Type::Bool], Type::String),
                Some(Type::UInt | Type::Float32 | Type::Char) if checked.len() == 1 => {
                    return Some(checked.pop().flatten().map(|value| hir::Expr {
                        kind: hir::ExprKind::Show(Box::new(value)),
                        ty: Type::String,
                        span,
                    }))
                }
                Some(other) => {
                    self.error(Diagnostic::error(
                        format!("mismatched types: `to_string` expects a number, a Char or a Bool, found `{other}`"),
                        span,
                    ));
                    return Some(None);
                }
                None if checked.len() == 1 => return Some(None),
                None => (F::IntToStr, vec![Type::Int], Type::String),
            },
            _ => return None,
        };
        if checked.len() != params.len() {
            self.error(Diagnostic::error(
                format!(
                    "`{name}` takes {} argument{}, but {} {} supplied",
                    params.len(),
                    if params.len() == 1 { "" } else { "s" },
                    checked.len(),
                    if checked.len() == 1 { "was" } else { "were" }
                ),
                span,
            ));
            return Some(None);
        }
        let mut args = Vec::with_capacity(params.len());
        for (i, (arg, want)) in checked.drain(..).zip(&params).enumerate() {
            let Some(arg) = arg else {
                return Some(None);
            };
            if arg.ty != *want {
                self.error(Diagnostic::error(
                    format!(
                        "mismatched types: argument {} of `{name}` expects `{want}`, found `{}`",
                        i + 1,
                        arg.ty
                    ),
                    arg.span,
                ));
                return Some(None);
            }
            args.push(arg);
        }
        Some(Some(hir::Expr {
            kind: hir::ExprKind::StrCall { f, args },
            ty: ret,
            span,
        }))
    }

    /// Input/output functions. Same conventions as [`Self::string_lib`].
    fn io_lib(
        &mut self,
        name: &str,
        checked: &mut Vec<Option<hir::Expr>>,
        user_defined: bool,
        span: Span,
    ) -> Option<Option<hir::Expr>> {
        use brique_types::{IoFn as F, SocketKind as K};
        if user_defined {
            return None;
        }
        let s = Type::String;
        let texts = Type::List(Box::new(Type::String));
        let result = |ok: Type| Type::Result(Box::new(ok), Box::new(Type::String));
        let headers = || Type::Map(Box::new(Type::String), Box::new(Type::String));
        // the type of the first argument, if the function takes it
        let given = checked
            .first()
            .and_then(|a| a.as_ref())
            .map(|a| a.ty.clone());
        let socket = |kinds: &[K]| match given {
            Some(Type::Socket(k)) if kinds.contains(&k) => Type::Socket(k),
            _ => Type::Socket(K::Connection),
        };
        let (f, params, ret): (F, Vec<Type>, Type) = match name {
            "read_line" => (F::ReadLine, vec![], result(Type::String)),
            "read_file" => (F::ReadFile, vec![s], result(Type::String)),
            "write_file" => (F::WriteFile, vec![s.clone(), s], result(Type::Unit)),
            "append_file" => (F::AppendFile, vec![s.clone(), s], result(Type::Unit)),
            "file_exists" => (F::FileExists, vec![s], Type::Bool),
            "list_dir" => (F::ListDir, vec![s], result(texts)),
            "create_dir" => (F::CreateDir, vec![s], result(Type::Unit)),
            "remove_file" => (F::RemoveFile, vec![s], result(Type::Unit)),
            "remove_dir" => (F::RemoveDir, vec![s], result(Type::Unit)),
            "rename" => (F::Rename, vec![s.clone(), s], result(Type::Unit)),
            "copy_file" => (F::CopyFile, vec![s.clone(), s], result(Type::Unit)),
            "is_dir" => (F::IsDir, vec![s], Type::Bool),
            "file_size" => (F::FileSize, vec![s], result(Type::Int)),
            "path_join" => (F::PathJoin, vec![s.clone(), s], Type::String),
            "path_name" => (F::PathName, vec![s], Type::String),
            "path_parent" => (F::PathParent, vec![s], Type::String),
            "path_extension" => (F::PathExtension, vec![s], Type::String),
            "args" => (F::Args, vec![], texts),
            "env_var" => (F::EnvVar, vec![s.clone()], Type::Option(Box::new(s))),
            "run_command" => (
                F::RunCommand,
                vec![s, texts],
                result(Type::Tuple(vec![Type::Int, Type::String, Type::String])),
            ),
            "exit" => (F::Exit, vec![Type::Int], Type::Unit),
            "os_name" => (F::OsName, vec![], Type::String),
            "now" => (F::Now, vec![], Type::Int),
            "clock" => (F::Clock, vec![], Type::Int),
            "sleep" => (F::Sleep, vec![Type::Int], Type::Unit),
            "format_date" => (F::FormatDate, vec![Type::Int], Type::String),
            "parse_date" => (F::ParseDate, vec![s], result(Type::Int)),
            "date_parts" => (
                F::DateParts,
                vec![Type::Int],
                Type::Tuple(vec![Type::Int; 6]),
            ),
            "random" => (F::Random, vec![], Type::Float),
            "random_int" => (F::RandomInt, vec![Type::Int, Type::Int], Type::Int),
            "tcp_connect" => (
                F::TcpConnect,
                vec![Type::String, Type::Int],
                result(Type::Socket(K::Connection)),
            ),
            "tcp_listen" => (
                F::TcpListen,
                vec![Type::String, Type::Int],
                result(Type::Socket(K::Listener)),
            ),
            "run_command_input" => (
                F::RunCommandInput,
                vec![s.clone(), texts, s],
                result(Type::Tuple(vec![Type::Int, Type::String, Type::String])),
            ),
            "start_command" => (
                F::StartCommand,
                vec![s, texts],
                result(Type::Socket(K::Process)),
            ),
            "write_input" => (
                F::WriteInput,
                vec![Type::Socket(K::Process), s],
                result(Type::Unit),
            ),
            "close_input" => (F::CloseInput, vec![Type::Socket(K::Process)], Type::Unit),
            "read_output" => (
                F::ReadOutput,
                vec![Type::Socket(K::Process)],
                result(Type::String),
            ),
            "wait_command" => (
                F::WaitCommand,
                vec![Type::Socket(K::Process)],
                result(Type::Tuple(vec![Type::Int, Type::String, Type::String])),
            ),
            "kill_command" => (F::KillCommand, vec![Type::Socket(K::Process)], Type::Unit),
            "is_running" => (F::IsRunning, vec![Type::Socket(K::Process)], Type::Bool),
            "zone_offset" => (F::ZoneOffset, vec![s, Type::Int], result(Type::Int)),
            "local_zone" => (F::LocalZone, vec![], Type::String),
            "format_date_in" => (F::FormatDateIn, vec![Type::Int, s], result(Type::String)),
            "send_message" => (
                F::SendMessage,
                vec![Type::Socket(K::Worker), s],
                result(Type::Unit),
            ),
            "receive_message" => (
                F::ReceiveMessage,
                vec![Type::Socket(K::Worker)],
                result(Type::String),
            ),
            "wait_worker" => (
                F::WaitWorker,
                vec![Type::Socket(K::Worker)],
                result(Type::Unit),
            ),
            "tls_listen" => (
                F::TlsListen,
                vec![Type::String, Type::Int, Type::String, Type::String],
                result(Type::Socket(K::Listener)),
            ),
            "tcp_accept" => (
                F::TcpAccept,
                vec![Type::Socket(K::Listener)],
                result(Type::Socket(K::Connection)),
            ),
            "tcp_read" => (
                F::TcpRead,
                vec![Type::Socket(K::Connection)],
                result(Type::String),
            ),
            "tcp_read_line" => (
                F::TcpReadLine,
                vec![Type::Socket(K::Connection)],
                result(Type::String),
            ),
            "tcp_write" => (
                F::TcpWrite,
                vec![Type::Socket(K::Connection), Type::String],
                result(Type::Unit),
            ),
            "udp_open" => (
                F::UdpOpen,
                vec![Type::String, Type::Int],
                result(Type::Socket(K::Udp)),
            ),
            "udp_send" => (
                F::UdpSend,
                vec![Type::Socket(K::Udp), Type::String, Type::Int, Type::String],
                result(Type::Unit),
            ),
            "udp_receive" => (
                F::UdpReceive,
                vec![Type::Socket(K::Udp)],
                result(Type::Tuple(vec![Type::String, Type::String, Type::Int])),
            ),
            "close" => (F::Close, vec![socket(&K::ALL)], Type::Unit),
            "local_port" => (
                F::LocalPort,
                vec![socket(&[K::Connection, K::Listener, K::Udp])],
                Type::Int,
            ),
            "set_timeout" => (
                F::SetTimeout,
                vec![socket(&[K::Connection, K::Udp]), Type::Int],
                Type::Unit,
            ),
            "http_get" => (
                F::HttpGet,
                vec![Type::String],
                result(Type::Tuple(vec![Type::Int, Type::String])),
            ),
            "http_request" => (
                F::HttpRequest,
                vec![Type::String, Type::String, headers(), Type::String],
                result(Type::Tuple(vec![Type::Int, headers(), Type::String])),
            ),
            "http_read" => (
                F::HttpRead,
                vec![Type::Socket(K::Connection)],
                result(Type::Tuple(vec![
                    Type::String,
                    Type::String,
                    Type::String,
                    headers(),
                    Type::String,
                ])),
            ),
            "http_receive" => {
                // the field, the name given by the visitor, where it is, its size
                let file = vec![Type::String, Type::String, Type::String, Type::Int];
                (
                    F::HttpReceive,
                    vec![Type::Socket(K::Connection), s, Type::Int],
                    result(Type::Tuple(vec![
                        Type::String,
                        Type::String,
                        Type::String,
                        headers(),
                        Type::String,
                        Type::List(Box::new(Type::Tuple(file))),
                    ])),
                )
            }
            "image_resize" => (
                F::ImageResize,
                vec![s.clone(), s, Type::Int],
                result(Type::Tuple(vec![Type::String, Type::Int, Type::Int])),
            ),
            "image_clean" => (
                F::ImageClean,
                vec![s.clone(), s],
                result(Type::Tuple(vec![Type::String, Type::Int, Type::Int])),
            ),
            "http_reply" => (
                F::HttpReply,
                vec![
                    Type::Socket(K::Connection),
                    Type::Int,
                    headers(),
                    Type::String,
                ],
                result(Type::Unit),
            ),
            "url_parse" => (
                F::UrlParse,
                vec![Type::String],
                result(Type::Tuple(vec![
                    Type::String,
                    Type::String,
                    Type::Int,
                    Type::String,
                    Type::String,
                ])),
            ),
            "url_encode" => (F::UrlEncode, vec![Type::String], Type::String),
            "url_decode" => (F::UrlDecode, vec![Type::String], result(Type::String)),
            "url_query" => (F::UrlQuery, vec![Type::String], headers()),
            "http_send_file" => (
                F::HttpSendFile,
                vec![
                    Type::Socket(K::Connection),
                    Type::Int,
                    headers(),
                    Type::String,
                ],
                result(Type::Unit),
            ),
            "password_hash" => (F::PasswordHash, vec![Type::String], result(Type::String)),
            "password_check" => (
                F::PasswordCheck,
                vec![Type::String, Type::String],
                result(Type::Bool),
            ),
            "secret_token" => (F::SecretToken, vec![], result(Type::String)),
            "sha256" => (F::Sha256, vec![Type::String], Type::String),
            "totp_code" => (
                F::TotpCode,
                vec![Type::String, Type::Int],
                result(Type::String),
            ),
            "remote_address" => (
                F::RemoteAddress,
                vec![Type::Socket(K::Connection)],
                Type::String,
            ),
            "sqlite_open" => (F::SqliteOpen, vec![s], result(Type::Socket(K::Sqlite))),
            _ => return None,
        };
        let Some(args) = self.library_args(name, checked, &params, span) else {
            return Some(None);
        };
        Some(Some(hir::Expr {
            kind: hir::ExprKind::IoCall { f, args },
            ty: ret,
            span,
        }))
    }

    /// The arguments of the library function `name`; `None` after an error.
    fn library_args(
        &mut self,
        name: &str,
        checked: &mut Vec<Option<hir::Expr>>,
        params: &[Type],
        span: Span,
    ) -> Option<Vec<hir::Expr>> {
        if checked.len() != params.len() {
            self.error(Diagnostic::error(
                format!(
                    "`{name}` takes {} argument{}, but {} {} supplied",
                    params.len(),
                    if params.len() == 1 { "" } else { "s" },
                    checked.len(),
                    if checked.len() == 1 { "was" } else { "were" }
                ),
                span,
            ));
            return None;
        }
        let mut args = Vec::with_capacity(params.len());
        for (i, (arg, want)) in checked.drain(..).zip(params).enumerate() {
            let arg = arg?;
            if arg.ty != *want {
                self.error(Diagnostic::error(
                    format!(
                        "mismatched types: argument {} of `{name}` expects `{want}`, found `{}`",
                        i + 1,
                        arg.ty
                    ),
                    arg.span,
                ));
                return None;
            }
            args.push(arg);
        }
        Some(args)
    }

    /// The functions about JSON. Same conventions as [`Self::string_lib`].
    fn json_lib(
        &mut self,
        name: &str,
        checked: &mut Vec<Option<hir::Expr>>,
        user_defined: bool,
        span: Span,
    ) -> Option<Option<hir::Expr>> {
        use brique_types::JsonFn as F;
        if user_defined {
            return None;
        }
        let json = Type::Enum(JSON.to_string());
        let at = vec![json.clone(), Type::String]; // a value, and a path in it
        let statement = vec![
            Type::Socket(brique_types::SocketKind::Sqlite),
            Type::String,
            Type::List(Box::new(json.clone())),
        ];
        let (f, params, gives) = match name {
            "json_parse" => (F::Parse, vec![Type::String], json.clone()),
            "json_text" => (F::Text, vec![json.clone()], Type::String),
            "json_pretty" => (F::Pretty, vec![json.clone()], Type::String),
            "json_get" => (F::Get, at, json.clone()),
            "json_bool" => (F::Bool, at, Type::Bool),
            "json_int" => (F::Int, at, Type::Int),
            "json_float" => (F::Float, at, Type::Float),
            "json_string" => (F::String, at, Type::String),
            "json_list" => (F::List, at, Type::List(Box::new(json.clone()))),
            "sqlite_run" => (F::SqliteRun, statement, Type::Int),
            "sqlite_query" => {
                let row = Type::Map(Box::new(Type::String), Box::new(json.clone()));
                (F::SqliteQuery, statement, Type::List(Box::new(row)))
            }
            _ => return None,
        };
        let def = match self.enums.get(JSON) {
            Some(info) if self.json => info.index,
            _ => {
                self.error(
                    Diagnostic::error(
                        format!("`{name}` needs the built-in type `Json`, but the program declares its own"),
                        span,
                    )
                    .with_note("give the type of the program another name"),
                );
                return Some(None);
            }
        };
        let Some(args) = self.library_args(name, checked, &params, span) else {
            return Some(None);
        };
        let ty = if f.returns_result() {
            Type::Result(Box::new(gives), Box::new(Type::String))
        } else {
            gives
        };
        Some(Some(hir::Expr {
            kind: hir::ExprKind::JsonCall { f, def, args },
            ty,
            span,
        }))
    }

    /// Math functions. Same conventions as [`Self::string_lib`]; `min` and
    /// `max` with two arguments are math, with one argument they are list
    /// functions.
    fn math_lib(
        &mut self,
        name: &str,
        checked: &mut Vec<Option<hir::Expr>>,
        user_defined: bool,
        span: Span,
    ) -> Option<Option<hir::Expr>> {
        use brique_types::MathFn as F;
        if user_defined
            || !matches!(
                name,
                "abs"
                    | "sqrt"
                    | "pow"
                    | "floor"
                    | "ceil"
                    | "round"
                    | "min"
                    | "max"
                    | "sin"
                    | "cos"
                    | "tan"
                    | "ln"
                    | "exp"
                    | "asin"
                    | "acos"
                    | "atan"
                    | "atan2"
                    | "log10"
                    | "log2"
            )
            || (matches!(name, "min" | "max") && checked.len() == 1)
        {
            return None;
        }
        let arity = if matches!(name, "pow" | "atan2" | "min" | "max") {
            2
        } else {
            1
        };
        if checked.len() != arity {
            self.error(Diagnostic::error(
                format!(
                    "`{name}` takes {arity} argument{}, but {} {} supplied",
                    if arity == 1 { "" } else { "s" },
                    checked.len(),
                    if checked.len() == 1 { "was" } else { "were" }
                ),
                span,
            ));
            return Some(None);
        }
        let mut args = Vec::with_capacity(arity);
        for a in checked.drain(..) {
            let Some(a) = a else {
                return Some(None);
            };
            args.push(a);
        }
        let first = args[0].ty.clone();
        let numeric_overload = matches!(name, "abs" | "min" | "max");
        if numeric_overload {
            if !matches!(first, Type::Int | Type::Float) {
                self.error(Diagnostic::error(
                    format!("`{name}` expects an Int or Float, found `{first}`"),
                    args[0].span,
                ));
                return Some(None);
            }
        } else if first != Type::Float {
            let mut d = Diagnostic::error(
                format!("mismatched types: `{name}` expects `Float`, found `{first}`"),
                args[0].span,
            );
            if first == Type::Int {
                d = d.with_note("convert with `to_float(..)`");
            }
            self.error(d);
            return Some(None);
        }
        for a in &args[1..] {
            if a.ty != first {
                self.error(Diagnostic::error(
                    format!("mismatched types: expected `{first}`, found `{}`", a.ty),
                    a.span,
                ));
                return Some(None);
            }
        }
        let is_int = first == Type::Int;
        let f = match (name, is_int) {
            ("abs", true) => F::AbsInt,
            ("abs", false) => F::AbsFloat,
            ("min", true) => F::MinInt,
            ("min", false) => F::MinFloat,
            ("max", true) => F::MaxInt,
            ("max", false) => F::MaxFloat,
            ("sqrt", _) => F::Sqrt,
            ("pow", _) => F::Pow,
            ("floor", _) => F::Floor,
            ("ceil", _) => F::Ceil,
            ("round", _) => F::Round,
            ("sin", _) => F::Sin,
            ("cos", _) => F::Cos,
            ("tan", _) => F::Tan,
            ("ln", _) => F::Ln,
            ("asin", _) => F::Asin,
            ("acos", _) => F::Acos,
            ("atan", _) => F::Atan,
            ("atan2", _) => F::Atan2,
            ("log10", _) => F::Log10,
            ("log2", _) => F::Log2,
            _ => F::Exp,
        };
        Some(Some(hir::Expr {
            kind: hir::ExprKind::MathCall { f, args },
            ty: first,
            span,
        }))
    }

    /// Library functions on lists. Same conventions as [`Self::string_lib`]:
    /// `None` = not a list library call, `Some(None)` = reported error. A
    /// function defined by the user with the same name always wins.
    fn list_lib(
        &mut self,
        name: &str,
        checked: &mut Vec<Option<hir::Expr>>,
        user_defined: bool,
        span: Span,
    ) -> Option<Option<hir::Expr>> {
        use brique_types::ListFn as F;
        if user_defined
            || (matches!(name, "min" | "max") && checked.len() == 2)
            || !matches!(
                name,
                "sort"
                    | "reverse"
                    | "sum"
                    | "min"
                    | "max"
                    | "range"
                    | "slice"
                    | "unique"
                    | "flatten"
                    | "zip"
            )
        {
            return None;
        }
        let arity = match name {
            "range" | "zip" => 2,
            "slice" => 3,
            _ => 1,
        };
        if checked.len() != arity {
            self.error(Diagnostic::error(
                format!(
                    "`{name}` takes {arity} argument{}, but {} {} supplied",
                    if arity == 1 { "" } else { "s" },
                    checked.len(),
                    if checked.len() == 1 { "was" } else { "were" }
                ),
                span,
            ));
            return Some(None);
        }
        let mut args = Vec::with_capacity(arity);
        for a in checked.drain(..) {
            let Some(a) = a else {
                return Some(None);
            };
            args.push(a);
        }
        let want_int = |this: &mut Self, a: &hir::Expr, what: &str| -> bool {
            if a.ty == Type::Int {
                return true;
            }
            this.error(Diagnostic::error(
                format!(
                    "mismatched types: {what} of `{name}` expects `Int`, found `{}`",
                    a.ty
                ),
                a.span,
            ));
            false
        };
        let (f, ret) = if name == "range" {
            if !want_int(self, &args[0], "argument 1") || !want_int(self, &args[1], "argument 2") {
                return Some(None);
            }
            (F::Range, Type::List(Box::new(Type::Int)))
        } else {
            let Type::List(elem) = args[0].ty.clone() else {
                self.error(Diagnostic::error(
                    format!(
                        "mismatched types: `{name}` expects a list, found `{}`",
                        args[0].ty
                    ),
                    args[0].span,
                ));
                return Some(None);
            };
            let elem = *elem;
            let list_ty = args[0].ty.clone();
            let numeric = matches!(elem, Type::Int | Type::Float);
            match name {
                "sort" => {
                    if !elem.is_key() && !matches!(elem, Type::Float | Type::Float32) {
                        self.error(Diagnostic::error(
                            format!(
                                "`sort` needs a list of numbers, String, Char or Bool, found `{}`",
                                args[0].ty
                            ),
                            args[0].span,
                        ));
                        return Some(None);
                    }
                    (F::Sort, list_ty)
                }
                "reverse" => (F::Reverse, list_ty),
                "unique" => {
                    if !elem.is_key() && !matches!(elem, Type::Float | Type::Float32) {
                        self.error(Diagnostic::error(
                            format!(
                                "`unique` needs a list of numbers, String, Char or Bool, found `{}`",
                                args[0].ty
                            ),
                            args[0].span,
                        ));
                        return Some(None);
                    }
                    (F::Unique, list_ty)
                }
                "flatten" => {
                    if !matches!(elem, Type::List(_)) {
                        self.error(Diagnostic::error(
                            format!("`flatten` needs a list of lists, found `{}`", args[0].ty),
                            args[0].span,
                        ));
                        return Some(None);
                    }
                    (F::Flatten, elem)
                }
                "zip" => {
                    let Type::List(other) = args[1].ty.clone() else {
                        self.error(Diagnostic::error(
                            format!(
                                "mismatched types: `zip` expects two lists, found `{}`",
                                args[1].ty
                            ),
                            args[1].span,
                        ));
                        return Some(None);
                    };
                    let pair = Type::Tuple(vec![elem, *other]);
                    (F::Zip, Type::List(Box::new(pair)))
                }
                "slice" => {
                    if !want_int(self, &args[1], "argument 2")
                        || !want_int(self, &args[2], "argument 3")
                    {
                        return Some(None);
                    }
                    (F::Slice, list_ty)
                }
                _ => {
                    if !numeric {
                        self.error(Diagnostic::error(
                            format!(
                                "`{name}` needs a list of Int or Float, found `{}`",
                                args[0].ty
                            ),
                            args[0].span,
                        ));
                        return Some(None);
                    }
                    let is_int = elem == Type::Int;
                    let f = match (name, is_int) {
                        ("sum", true) => F::SumInt,
                        ("sum", false) => F::SumFloat,
                        ("min", true) => F::MinInt,
                        ("min", false) => F::MinFloat,
                        ("max", true) => F::MaxInt,
                        _ => F::MaxFloat,
                    };
                    (f, elem)
                }
            }
        };
        Some(Some(hir::Expr {
            kind: hir::ExprKind::ListCall { f, args },
            ty: ret,
            span,
        }))
    }

    fn call_expr(
        &mut self,
        callee: &ast::Ident,
        args: &[ast::Expr],
        expected_ty: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        // A variable that holds a function comes first.
        let variable = self.variable_type(&callee.name);
        if matches!(variable, Some(Some(Type::Fn(..)))) {
            let var = self.lookup(&callee.name)?;
            let f = hir::Expr {
                kind: hir::ExprKind::Local(var.slot),
                ty: var.ty?,
                span: callee.span,
            };
            return self.call_value(f, args, span);
        }
        // Parameter types give `[]` arguments something to infer from.
        let fkey = self.resolve_item(&callee.name, callee.span);
        let sig = self.fns.get(&fkey).cloned();
        if sig.is_none() && matches!(variable, Some(None)) {
            return None; // its declaration had an error
        }
        if sig.is_none() && closures::HIGHER_ORDER.contains(&callee.name.as_str()) {
            return self.higher_order(&callee.name, args, expected_ty, span);
        }
        if let Some(s) = sig.as_ref().filter(|s| s.generic.is_some()) {
            return self.generic_call(&callee.name, s, None, args, expected_ty, span);
        }
        if sig.is_none() && matches!(callee.name.as_str(), "Ok" | "Err") {
            return self.result_new(&callee.name, args, expected_ty, span);
        }
        if sig.is_none() && callee.name == "Some" {
            return self.option_some(args, expected_ty, span);
        }
        if sig.is_none() && callee.name == "None" {
            self.error(Diagnostic::error(
                "`None` takes no value: write `None`",
                span,
            ));
            return None;
        }
        let mut checked: Vec<Option<hir::Expr>> = Vec::with_capacity(args.len());
        let join_list = Type::List(Box::new(Type::String));
        let headers = Type::Map(Box::new(Type::String), Box::new(Type::String));
        let values = Type::List(Box::new(Type::Enum(JSON.to_string())));
        for (i, a) in args.iter().enumerate() {
            // The fallback of `unwrap_or` has the `Ok` type of the first argument.
            let fallback_ty = match checked.first() {
                Some(Some(hir::Expr {
                    ty: Type::Result(ok, _) | Type::Option(ok),
                    ..
                })) if sig.is_none() && i == 1 && callee.name == "unwrap_or" => {
                    Some((**ok).clone())
                }
                _ => None,
            };
            let key_ty;
            let expected = sig
                .as_ref()
                .filter(|s| s.ok)
                .and_then(|s| s.params.get(i))
                .or_else(|| match (callee.name.as_str(), i) {
                    _ if sig.is_some() => None,
                    ("join", 0) | ("run_command", 1) => Some(&join_list),
                    ("http_request" | "http_reply", 2) => Some(&headers),
                    ("sqlite_run" | "sqlite_query", 2) if self.json => Some(&values),
                    _ => None,
                })
                .or(match checked.first() {
                    Some(Some(hir::Expr {
                        ty: Type::Map(key, _) | Type::Set(key),
                        ..
                    })) if sig.is_none() && i == 1 && callee.name == "contains" => {
                        key_ty = (**key).clone();
                        Some(&key_ty)
                    }
                    _ => None,
                })
                .or(fallback_ty.as_ref());
            checked.push(self.expr_with(a, expected));
        }
        if let Some(r) = self.string_lib(&callee.name, &mut checked, sig.is_some(), span) {
            return r;
        }
        if let Some(r) = self.list_lib(&callee.name, &mut checked, sig.is_some(), span) {
            return r;
        }
        if let Some(r) = self.math_lib(&callee.name, &mut checked, sig.is_some(), span) {
            return r;
        }
        if let Some(r) = self.io_lib(&callee.name, &mut checked, sig.is_some(), span) {
            return r;
        }
        if let Some(r) = self.json_lib(&callee.name, &mut checked, sig.is_some(), span) {
            return r;
        }
        if sig.is_none() {
            if let Some(r) = self.result_lib(&callee.name, &mut checked, span) {
                return r;
            }
        }
        if callee.name == "yield_now" && sig.is_none() {
            if !checked.is_empty() {
                self.error(Diagnostic::error(
                    format!(
                        "`yield_now` takes 0 arguments, but {} {} supplied",
                        checked.len(),
                        if checked.len() == 1 { "was" } else { "were" }
                    ),
                    span,
                ));
                return None;
            }
            return Some(hir::Expr {
                kind: hir::ExprKind::Yield,
                ty: Type::Unit,
                span,
            });
        }
        if let Some(f) = brique_types::TaskFn::ALL
            .into_iter()
            .find(|f| f.name() == callee.name && sig.is_none())
        {
            if checked.len() != 1 {
                self.error(Diagnostic::error(
                    format!(
                        "`{}` takes 1 argument, but {} {} supplied",
                        f.name(),
                        checked.len(),
                        if checked.len() == 1 { "was" } else { "were" }
                    ),
                    span,
                ));
                return None;
            }
            let task = checked.pop()??;
            if !matches!(task.ty, Type::Task(_)) {
                self.error(Diagnostic::error(
                    format!("`{}` takes a task, but found `{}`", f.name(), task.ty),
                    task.span,
                ));
                return None;
            }
            return Some(hir::Expr {
                kind: hir::ExprKind::Task {
                    f,
                    task: Box::new(task),
                },
                ty: Type::Bool,
                span,
            });
        }
        match callee.name.as_str() {
            "print" => {
                self.error(
                    Diagnostic::error(
                        "`print` produces no value and cannot be used in an expression",
                        span,
                    )
                    .with_note("use `print(...)` as a statement on its own line"),
                );
                return None;
            }
            "push" => {
                self.error(
                    Diagnostic::error(
                        "`push` produces no value and cannot be used in an expression",
                        span,
                    )
                    .with_note("use `push(xs, value);` as a statement on its own line"),
                );
                return None;
            }
            "insert" | "remove" => {
                self.error(
                    Diagnostic::error(
                        format!(
                            "`{}` produces no value and cannot be used in an expression",
                            callee.name
                        ),
                        span,
                    )
                    .with_note(format!(
                        "use `{}(c, key);` as a statement on its own line",
                        callee.name
                    )),
                );
                return None;
            }
            "contains" | "keys" | "values" => {
                return self.collection_query(&callee.name, checked, span);
            }
            "len" => {
                if checked.len() != 1 {
                    self.error(Diagnostic::error(
                        format!(
                            "`len` takes exactly 1 argument, but {} were supplied",
                            checked.len()
                        ),
                        span,
                    ));
                    return None;
                }
                let arg = checked.pop().flatten()?;
                if !matches!(arg.ty, Type::List(_) | Type::Map(..) | Type::Set(_)) {
                    self.error(
                        Diagnostic::error(
                            format!(
                                "mismatched types: `len` expects a list, map or set, found `{}`",
                                arg.ty
                            ),
                            arg.span,
                        )
                        .with_note("`len` is available for lists, maps and sets"),
                    );
                    return None;
                }
                return Some(hir::Expr {
                    kind: hir::ExprKind::Len(Box::new(arg)),
                    ty: Type::Int,
                    span,
                });
            }
            _ => {}
        }
        let to = Type::from_conversion(&callee.name).filter(|_| sig.is_none());
        if let Some(to) = to {
            if checked.len() != 1 {
                self.error(Diagnostic::error(
                    format!(
                        "`{}` takes exactly 1 argument, but {} were supplied",
                        callee.name,
                        checked.len()
                    ),
                    span,
                ));
                return None;
            }
            let arg = checked.pop().flatten()?;
            return self.convert(&callee.name, arg, to, span);
        }
        let Some(sig) = sig else {
            let mut diag =
                Diagnostic::error(format!("unknown function `{}`", callee.name), callee.span);
            let standard = [
                "math",
                "strings",
                "collections",
                "io",
                "filesystem",
                "files",
            ];
            if let Some((module, name)) = callee.name.split_once("::") {
                if standard.contains(&module) {
                    diag = diag.with_note(format!(
                        "standard library functions take no module prefix: write `{name}(..)`"
                    ));
                }
            }
            self.error(diag);
            return None;
        };
        self.user_call(&callee.name, sig, None, checked, span)
    }
}

struct TypeEnv<'a> {
    structs: &'a HashMap<String, StructInfo>,
    enums: &'a HashMap<String, EnumInfo>,
}

/// Nesting depth of the struct or enum `name` (1 for plain fields), or `None`
/// if it contains itself through any chain of structs, enums, lists, tuples.
fn named_depth(
    name: &str,
    env: &TypeEnv<'_>,
    memo: &mut HashMap<String, Option<usize>>,
    visiting: &mut HashSet<String>,
) -> Option<usize> {
    if let Some(d) = memo.get(name) {
        return *d;
    }
    if !visiting.insert(name.to_string()) {
        // Back on a type still being measured: a recursive type. The edge
        // adds no nesting of its own, so it counts as a leaf.
        return Some(1);
    }
    let members: Vec<&Type> = if let Some(info) = env.structs.get(name) {
        info.fields.iter().map(|(_, t)| t).collect()
    } else if let Some(info) = env.enums.get(name) {
        info.variants.iter().flat_map(|(_, p)| p.iter()).collect()
    } else {
        Vec::new()
    };
    let mut depth = Some(1);
    for t in members {
        match type_depth(t, env, memo, visiting) {
            Some(d) => depth = depth.map(|cur| cur.max(d + 1)),
            None => {
                depth = None;
                break;
            }
        }
    }
    visiting.remove(name);
    memo.insert(name.to_string(), depth);
    depth
}

fn type_depth(
    ty: &Type,
    env: &TypeEnv<'_>,
    memo: &mut HashMap<String, Option<usize>>,
    visiting: &mut HashSet<String>,
) -> Option<usize> {
    match ty {
        Type::List(t) | Type::Set(t) | Type::Option(t) => {
            Some(type_depth(t, env, memo, visiting)? + 1)
        }
        Type::Map(k, v) | Type::Result(k, v) => {
            let (a, b) = (
                type_depth(k, env, memo, visiting)?,
                type_depth(v, env, memo, visiting)?,
            );
            Some(a.max(b) + 1)
        }
        Type::Tuple(ts) => {
            let mut max = 0;
            for t in ts {
                max = max.max(type_depth(t, env, memo, visiting)?);
            }
            Some(max + 1)
        }
        Type::Struct(n) | Type::Enum(n) => named_depth(n, env, memo, visiting),
        _ => Some(0),
    }
}

/// Does every path through `stmts` end in `return` (or loop forever)?
fn diverges(stmts: &[hir::Stmt]) -> bool {
    stmts.iter().any(stmt_diverges)
}

fn stmt_diverges(s: &hir::Stmt) -> bool {
    use hir::StmtKind as K;
    match &s.kind {
        K::Return(_) => true,
        K::Block(b) => diverges(b),
        K::If {
            then_body,
            else_body,
            ..
        } => !else_body.is_empty() && diverges(then_body) && diverges(else_body),
        // An endless `loop` never falls through; one that can `break` does.
        K::Loop { body } => !has_break(body),
        _ => false,
    }
}

/// Is there a `break` that targets the loop whose body is `stmts`?
/// (Nested loops own their own `break`s.)
fn has_break(stmts: &[hir::Stmt]) -> bool {
    use hir::StmtKind as K;
    stmts.iter().any(|s| match &s.kind {
        K::Break => true,
        K::Block(b) => has_break(b),
        K::If {
            then_body,
            else_body,
            ..
        } => has_break(then_body) || has_break(else_body),
        _ => false,
    })
}

/// A numeric type that a literal only has when the context wants it.
fn is_new_number(t: &Type) -> bool {
    matches!(t, Type::UInt | Type::Small(_) | Type::Float32)
}

fn is_comparison(op: BinaryOp) -> bool {
    use BinaryOp::*;
    matches!(op, Lt | Le | Gt | Ge)
}

/// Is `e` made of number literals only?
fn is_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        AE::Int(_) | AE::LargeInt(_) | AE::Float(_) => true,
        AE::Unary {
            op: UnaryOp::Neg,
            operand,
        } => is_literal(operand),
        AE::Binary { lhs, rhs, .. } => is_literal(lhs) && is_literal(rhs),
        _ => false,
    }
}

fn does_not_fit(n: &str, ty: &Type, span: Span) -> Diagnostic {
    let d = Diagnostic::error(format!("{n} does not fit in `{ty}`"), span);
    match ty {
        Type::Small(s) => {
            let (low, high) = s.range();
            d.with_note(format!("a `{ty}` goes from {low} to {high}"))
        }
        _ => d.with_note(format!("a `{ty}` goes from 0 to {}", u64::MAX)),
    }
}

/// `l op r`, whose type [`binary_type`] gave as `ty`.
fn operation(op: BinaryOp, l: hir::Expr, r: hir::Expr, ty: Type, span: Span) -> hir::Expr {
    let operator = match op {
        BinaryOp::Add => Some(Operator::Add),
        BinaryOp::Sub => Some(Operator::Sub),
        BinaryOp::Mul => Some(Operator::Mul),
        BinaryOp::Div => Some(Operator::Div),
        BinaryOp::Rem => Some(Operator::Rem),
        BinaryOp::Lt => Some(Operator::Lt),
        BinaryOp::Le => Some(Operator::Le),
        BinaryOp::Gt => Some(Operator::Gt),
        BinaryOp::Ge => Some(Operator::Ge),
        _ => None,
    };
    let f = match (&l.ty, operator) {
        (Type::UInt, Some(o)) => Some(NumFn::UInt(o)),
        (Type::Float32, Some(o)) => Some(NumFn::Float32(o)),
        (Type::Char, Some(o)) => Some(NumFn::Char(o)),
        _ => None,
    };
    if let Some(f) = f {
        return hir::Expr {
            kind: hir::ExprKind::NumCall {
                f,
                args: vec![l, r],
            },
            ty,
            span,
        };
    }
    let kind = hir::ExprKind::Binary {
        op,
        lhs: Box::new(l),
        rhs: Box::new(r),
    };
    match ty {
        // computed as `Int`, then checked
        Type::Small(s) => hir::Expr {
            kind: hir::ExprKind::NumCall {
                f: NumFn::Fit(s),
                args: vec![hir::Expr {
                    kind,
                    ty: Type::Int,
                    span,
                }],
            },
            ty,
            span,
        },
        ty => hir::Expr { kind, ty, span },
    }
}

fn binary_type(op: BinaryOp, l: &Type, r: &Type) -> Option<Type> {
    use BinaryOp::*;
    let number = |t: &Type| matches!(t, Type::Int | Type::Float) || is_new_number(t);
    match op {
        Add if l == r && (number(l) || *l == Type::String) => Some(l.clone()),
        Sub | Mul | Div | Rem if l == r && number(l) => Some(l.clone()),
        Lt | Le | Gt | Ge if l == r && (number(l) || *l == Type::Char) => Some(Type::Bool),
        Eq | Ne if l == r && l.is_value() && !matches!(l, Type::Fn(..)) => Some(Type::Bool),
        And | Or if *l == Type::Bool && *r == Type::Bool => Some(Type::Bool),
        _ => None,
    }
}

fn binary_hint(op: BinaryOp) -> &'static str {
    use BinaryOp::*;
    match op {
        Add => "`+` works on two numbers of the same type or two `String`s; there are no implicit conversions (use `to_float`, `to_int`, ..)",
        Sub | Mul | Div | Rem => "arithmetic operators need two numbers of the same type; convert explicitly with `to_float`, `to_int`, ..",
        Lt | Le | Gt | Ge => "ordering comparisons need two numbers of the same type or two `Char`s",
        Eq | Ne => "`==` and `!=` require both sides to have the same type",
        And | Or => "`&&` and `||` work on `Bool` operands only",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brique_parser::parse;

    fn check_src(src: &str) -> Result<hir::Program, Vec<Diagnostic>> {
        let (p, d) = parse(src);
        assert!(d.is_empty(), "parse errors: {d:?}");
        check(&p)
    }

    fn ok(src: &str) -> hir::Program {
        check_src(src).unwrap_or_else(|d| panic!("unexpected errors: {d:?}"))
    }

    fn errors(src: &str) -> Vec<String> {
        check_src(src)
            .expect_err("expected type errors")
            .into_iter()
            .map(|d| d.message)
            .collect()
    }

    #[test]
    fn vertical_slice_checks() {
        let h = ok(r#"
            let name: String = "BRIQUE";
            let answer: Int = 40 + 2;
            print(name);
            print(answer);
            if answer == 42 { print("yes"); } else { print("no"); }
        "#);
        assert_eq!(h.local_count, 2);
        assert_eq!(h.body.len(), 5);
    }

    #[test]
    fn inference() {
        let h = ok("let a = 1; let b = a + 2; let c = \"x\" + \"y\"; let d = a < b;");
        assert_eq!(h.local_count, 4);
        let types: Vec<Type> = h
            .body
            .iter()
            .map(|s| match &s.kind {
                hir::StmtKind::Let { init, .. } => init.ty.clone(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(types, [Type::Int, Type::Int, Type::String, Type::Bool]);
    }

    #[test]
    fn mismatched_annotation() {
        let e = errors("let x: Int = \"a\";");
        assert_eq!(e, ["mismatched types: expected `Int`, found `String`"]);
    }

    #[test]
    fn no_implicit_conversions() {
        assert!(errors("let x = 1 + \"a\";")[0].contains("cannot be applied to `Int` and `String`"));
        assert!(errors("let x = 1 == true;")[0].contains("cannot be applied"));
        assert!(errors("let x = true + true;")[0].contains("`Bool` and `Bool`"));
        assert!(errors("let x = \"a\" < \"b\";")[0].contains("cannot be applied"));
        assert!(errors("let x = !1;")[0].contains("operator `!`"));
        assert!(errors("let x = -true;")[0].contains("operator `-`"));
    }

    #[test]
    fn unknown_variable_and_function() {
        assert!(errors("print(nope);")[0].contains("unknown variable `nope`"));
        assert!(errors("foo(1);")[0].contains("unknown function `foo`"));
    }

    #[test]
    fn use_in_own_initializer_is_unknown() {
        assert!(errors("let x = x + 1;")[0].contains("unknown variable `x`"));
    }

    #[test]
    fn duplicate_declaration_same_scope() {
        let e = errors("let a = 1; let a = 2;");
        assert!(e[0].contains("already declared"));
    }

    #[test]
    fn shadowing_in_inner_scope_is_allowed() {
        let h = ok("let a = 1; if true { let a = \"s\"; print(a); } print(a);");
        assert_eq!(h.local_count, 2);
    }

    #[test]
    fn inner_variables_do_not_escape() {
        let e = errors("if true { let inner = 1; } print(inner);");
        assert!(e[0].contains("unknown variable `inner`"));
    }

    #[test]
    fn condition_must_be_bool() {
        let e = errors("if 1 { }");
        assert!(e[0].contains("`if` condition must be `Bool`"));
    }

    #[test]
    fn else_if_chains_check_each_condition() {
        let e = errors("if true { } else if 2 { } else { }");
        assert!(e[0].contains("`if` condition must be `Bool`"));
    }

    #[test]
    fn unknown_and_planned_types() {
        assert!(errors("let x: Banana = 1;")[0].contains("unknown type `Banana`"));
        let d = check_src("let x: Array = 1;").unwrap_err();
        assert!(d[0].notes[0].contains("not implemented"));
    }

    #[test]
    fn print_arity_and_value_use() {
        assert!(errors("print();")[0].contains("exactly 1 argument"));
        assert!(errors("print(1, 2);")[0].contains("exactly 1 argument"));
        assert!(errors("let x = print(1);")[0].contains("produces no value"));
    }

    #[test]
    fn one_mistake_yields_one_error() {
        // `bad` is unknown; the failed let must not cascade into later uses.
        let e = errors("let x = bad; print(x); let y = x + 1;");
        assert_eq!(e.len(), 1, "{e:?}");
    }

    #[test]
    fn independent_errors_are_all_reported() {
        let e = errors("let a: Int = true; let b: Bool = 1; print(zzz);");
        assert_eq!(e.len(), 3, "{e:?}");
    }

    #[test]
    fn expression_statements_are_allowed() {
        let h = ok("1 + 2;");
        assert!(matches!(h.body[0].kind, hir::StmtKind::Expr(_)));
    }

    #[test]
    fn var_assignment_checks() {
        let h = ok("var x = 1; x = 2; x += 3; x *= x; { x -= 1; }");
        assert_eq!(h.local_count, 1);
        ok("var s = \"a\"; s += \"b\"; s = s + \"c\";");
    }

    #[test]
    fn cannot_assign_to_let() {
        let e = errors("let x = 1; x = 2;");
        assert_eq!(e, ["cannot assign to immutable variable `x`"]);
        assert!(errors("let x = 1; x += 2;")[0].contains("immutable"));
    }

    #[test]
    fn assignment_type_errors() {
        assert!(errors("var x = 1; x = \"a\";")[0].contains("`x` has type `Int`, found `String`"));
        assert!(errors("var x = 1; x += \"a\";")[0].contains("operator `+=`"));
        assert!(errors("var s = \"a\"; s -= \"b\";")[0].contains("operator `-=`"));
        assert!(errors("var b = true; b += true;")[0].contains("operator `+=`"));
        assert!(errors("nope = 1;")[0].contains("unknown variable `nope`"));
    }

    #[test]
    fn failed_declaration_does_not_cascade_into_assignment() {
        let e = errors("var x: Banana = 1; x = 2; x += 1;");
        assert_eq!(e.len(), 1, "{e:?}");
    }

    #[test]
    fn rhs_errors_are_reported_even_when_target_is_bad() {
        let e = errors("let x = 1; x = missing;");
        assert_eq!(e.len(), 2, "{e:?}");
    }

    #[test]
    fn loops_check() {
        ok("var i = 0; while i < 3 { i += 1; if i == 2 { continue; } } loop { break; }");
        assert!(errors("while 1 { }")[0].contains("`while` condition must be `Bool`"));
        assert!(errors("var i = 0; while i { }")[0].contains("`while` condition"));
    }

    #[test]
    fn break_and_continue_need_a_loop() {
        assert_eq!(errors("break;"), ["`break` outside of a loop"]);
        assert_eq!(errors("continue;"), ["`continue` outside of a loop"]);
        assert!(errors("if true { break; }")[0].contains("outside of a loop"));
        // a loop that has ended no longer counts
        assert_eq!(errors("loop { break; } break;").len(), 1);
        // a bare block inside a loop is still inside the loop
        ok("loop { { break; } }");
    }

    #[test]
    fn loop_variables_are_scoped_to_the_body() {
        let e = errors("var i = 0; while i < 1 { let inner = 1; i += 1; } print(inner);");
        assert!(e[0].contains("unknown variable `inner`"));
        ok("var i = 0; while i < 2 { let t = i; i += 1; print(t); }");
    }

    #[test]
    fn functions_check_and_get_indices() {
        let h = ok("fn add(a: Int, b: Int) -> Int { return a + b; }
                    fn hi() { print(\"x\"); }
                    print(add(1, 2)); hi();");
        assert_eq!(h.functions.len(), 2);
        assert_eq!(h.functions[0].name, "add");
        assert_eq!(h.functions[0].arity, 2);
        assert_eq!(h.functions[0].ret, Type::Int);
        assert_eq!(h.functions[1].ret, Type::Unit);
        let hir::StmtKind::Print(e) = &h.body[0].kind else {
            panic!()
        };
        assert!(matches!(e.kind, hir::ExprKind::Call { func: 1, .. }));
    }

    #[test]
    fn calls_may_precede_declarations_and_recurse_mutually() {
        ok("print(even(10));
            fn even(n: Int) -> Bool { if n == 0 { return true; } return odd(n - 1); }
            fn odd(n: Int) -> Bool { if n == 0 { return false; } return even(n - 1); }");
    }

    #[test]
    fn call_argument_errors() {
        assert!(
            errors("fn f(a: Int) { } f();")[0].contains("takes 1 argument, but 0 were supplied")
        );
        assert!(errors("fn f() { } f(1);")[0].contains("takes 0 arguments, but 1 was supplied"));
        let d = check_src("fn f(a: Int) { } f(\"s\");").unwrap_err();
        assert!(d[0].message.contains("expected `Int`, found `String`"));
        assert!(d[0].notes[0].contains("argument 1"));
        assert!(errors("f(1);")[0].contains("unknown function `f`"));
    }

    #[test]
    fn errors_inside_arguments_are_still_reported() {
        let e = errors("fn f(a: Int) { } f(missing); f(1, nope);");
        assert!(
            e.iter().any(|m| m.contains("unknown variable `missing`")),
            "{e:?}"
        );
        assert!(
            e.iter().any(|m| m.contains("unknown variable `nope`")),
            "{e:?}"
        );
    }

    #[test]
    fn unit_results_cannot_be_used_as_values() {
        assert!(errors("fn f() { } let x = f();")[0].contains("`Unit`"));
        assert!(errors("fn f() { } print(f());")[0].contains("`Unit`"));
        ok("fn f() { } f();");
        ok("fn f() -> Int { return 1; } f();"); // discarding a value is fine
    }

    #[test]
    fn return_type_checks() {
        assert!(
            errors("fn f() -> Int { return \"s\"; }")[0].contains("expected `Int`, found `String`")
        );
        assert!(errors("fn f() -> Int { return; }")[0].contains("needs a value of type `Int`"));
        assert!(errors("fn f() { return 1; }")[0].contains("expected `Unit`, found `Int`"));
        ok("fn f() { return; } fn g() { return f(); }");
    }

    #[test]
    fn return_outside_function() {
        assert_eq!(errors("return 1;"), ["`return` outside of a function"]);
        assert!(errors("if true { return; }")[0].contains("outside of a function"));
    }

    #[test]
    fn missing_return_is_detected() {
        let e = errors("fn f(a: Int) -> Int { if a > 0 { return 1; } }");
        assert!(
            e[0].contains("may finish without returning a value"),
            "{e:?}"
        );
        assert!(errors("fn f() -> Int { }")[0].contains("may finish"));
        assert!(errors("fn f() -> Int { while true { return 1; } }")[0].contains("may finish"));
        assert!(errors("fn f() -> Int { loop { break; } }")[0].contains("may finish"));
        assert!(
            errors("fn f(a: Int) -> Int { if a > 0 { return 1; } else { } }")[0]
                .contains("may finish")
        );
    }

    #[test]
    fn all_paths_returning_is_accepted() {
        ok("fn f(a: Int) -> Int { if a > 0 { return 1; } else { return 2; } }");
        ok("fn f(a: Int) -> Int { if a > 0 { return 1; } else if a < 0 { return 2; } else { return 3; } }");
        ok("fn f() -> Int { loop { return 1; } }");
        ok("fn f() -> Int { loop { } }");
        ok("fn f() -> Int { { return 1; } }");
        ok("fn f(a: Int) -> Int { if a > 0 { print(1); } return 0; }");
        // a break in an inner loop does not make the outer `loop` finite
        ok("fn f() -> Int { loop { while true { break; } } }");
    }

    #[test]
    fn missing_return_does_not_cascade_from_other_errors() {
        let e = errors("fn f() -> Int { return missing; }");
        assert_eq!(e.len(), 1, "{e:?}");
    }

    #[test]
    fn duplicate_and_reserved_function_names() {
        assert!(errors("fn f() { } fn f() { }")[0].contains("function `f` is already defined"));
        assert!(errors("fn print() { }")[0].contains("`print` is built in"));
    }

    #[test]
    fn parameter_rules() {
        assert!(errors("fn f(a: Int, a: Int) { }")[0]
            .contains("parameter `a` is declared more than once"));
        assert!(errors("fn f(a: Banana) { }")[0].contains("unknown type `Banana`"));
        assert!(errors("fn f(a: Unit) { }")[0].contains("cannot have type `Unit`"));
        assert!(errors("fn f() -> Banana { }")[0].contains("unknown type `Banana`"));
        // parameters are immutable
        assert!(errors("fn f(a: Int) { a = 2; }")[0].contains("immutable variable `a`"));
        // and share the body's top-level scope
        assert!(errors("fn f(a: Int) { let a = 1; }")[0].contains("already declared"));
    }

    #[test]
    fn bad_signature_does_not_cascade_into_calls_or_body() {
        let e = errors("fn f(a: Banana) -> Int { return a; } print(f(1));");
        assert_eq!(e.len(), 1, "{e:?}");
        let e = errors("fn f() -> Banana { return 1; } let x = f();");
        assert_eq!(e.len(), 1, "{e:?}");
    }

    #[test]
    fn an_unknown_field_in_a_path_is_reported_once() {
        let e = errors("struct S { a: Int } var s = S { a: 1 }; s.b[0] = 1;");
        assert_eq!(e.len(), 1, "{e:?}");
    }

    #[test]
    fn only_top_level_variables_used_by_functions_are_globals() {
        let h = ok("let a = 1; var g = 2; fn f() -> Int { g = 3; return g; } print(a + f());");
        assert_eq!(h.globals, vec![1]);
        let h = ok("let g = 1; fn f(g: Int) -> Int { return g; } print(f(g));");
        assert!(h.globals.is_empty());
    }

    #[test]
    fn a_call_cannot_come_before_the_variables_it_needs() {
        let e = errors("fn f() { print(g); } f(); let g = 1;");
        assert!(e[0].contains("`f` uses the variable `g`"), "{e:?}");
        // two levels deep, with the variable needed last named
        let src = "fn a() { b(); print(x); } fn b() { print(y); } let x = 1; a(); let y = 2;";
        let e = errors(src);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("`a` uses the variable `y`"), "{e:?}");
    }

    #[test]
    fn locals_are_numbered_per_function() {
        let h = ok("let a = 1; fn f(x: Int, y: Int) -> Int { let z = x + y; return z; }");
        assert_eq!(h.local_count, 1);
        assert_eq!(h.functions[0].arity, 2);
        assert_eq!(h.functions[0].local_count, 3);
    }

    #[test]
    fn break_cannot_cross_a_function_boundary() {
        assert!(errors("loop { } fn f() { break; }")[0].contains("`break` outside of a loop"));
    }

    #[test]
    fn diagnostics_come_out_in_source_order() {
        let d = check_src("fn f() { nope1; }\nprint(nope2);\nfn g() { nope3; }").unwrap_err();
        let starts: Vec<_> = d.iter().map(|d| d.span.start).collect();
        let mut sorted = starts.clone();
        sorted.sort();
        assert_eq!(starts, sorted);
        assert_eq!(d.len(), 3);
    }

    #[test]
    fn float_typing() {
        let h = ok(
            "let a = 1.5; let b = a * 2.0 - 0.5; let c = -b; let d = a < b; let e: Float64 = 1e3;",
        );
        let tys: Vec<Type> = h
            .body
            .iter()
            .map(|s| match &s.kind {
                hir::StmtKind::Let { init, .. } => init.ty.clone(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            tys,
            [
                Type::Float,
                Type::Float,
                Type::Float,
                Type::Bool,
                Type::Float
            ]
        );
        ok("var x = 1.0; x += 2.5; x *= x; x -= 1.0; x /= 2.0; x %= 3.0;");
        ok("print(1.5 == 1.5); print(1.5 != 2.5);");
    }

    #[test]
    fn int_and_float_never_mix_implicitly() {
        for src in [
            "let x = 1 + 1.5;",
            "let x = 1.5 + 1;",
            "let x = 1 < 1.5;",
            "let x = 1 == 1.0;",
            "let x: Float = 1;",
            "let x: Int = 1.5;",
            "var f = 1.0; f = 2;",
            "var i = 1; i += 1.5;",
            "var f = 1.0; f += 1;",
            "fn g(x: Float) { } g(1);",
            "fn g() -> Int { return 1.5; }",
        ] {
            let e = errors(src);
            assert_eq!(e.len(), 1, "{src}: {e:?}");
        }
        assert!(errors("let x = !1.5;")[0].contains("operator `!`"));
        assert!(errors("let x = 1.5 && true;")[0].contains("cannot be applied"));
    }

    #[test]
    fn conversions() {
        let h = ok("let f = to_float(3); let i = to_int(2.9); print(to_int(to_float(1)));");
        assert_eq!(h.local_count, 2);
        assert!(errors("let x = to_float(1.5);")[0].contains("`to_float` is not needed"));
        assert!(errors("let x = to_int(1);")[0].contains("`to_int` is not needed"));
        assert!(errors("let x = to_float(1, 2);")[0].contains("exactly 1 argument"));
        assert!(errors("let x = to_float();")[0].contains("exactly 1 argument"));
        assert!(errors("let x = to_int(\"s\");")[0].contains("cannot convert a `String`"));
        assert!(errors("fn to_int() { }")[0].contains("`to_int` is built in"));
    }

    #[test]
    fn constants_do_not_fold_division_by_zero() {
        // Division by zero is a runtime error, not a compile-time one.
        ok("let x = 1 / 0;");
    }

    #[test]
    fn lists_and_tuples_type_check() {
        let h = ok("let xs = [1, 2, 3]; let t = (1, \"a\"); let n: Int = xs[0] + t.0 + len(xs); let s: String = t.1;");
        assert_eq!(h.local_count, 4);
        ok("let e: List<Int> = []; let n: List<List<String>> = [[], [\"a\"]];");
        ok("fn f(xs: List<Int>) -> Int { return len(xs); } let a = f([]);");
        ok("var xs: List<Int> = []; push(xs, 1); xs[0] = 2; xs = [];");
        ok("let a = [(1, 2)]; print(a[0].1); print([1] == [1]);");
    }

    #[test]
    fn traits_are_bounded() {
        let many: String = (0..300).map(|i| format!("fn m{i}(self); ")).collect();
        let e = errors(&format!("trait T {{ {many} }}"));
        assert!(e[0].contains("at most 255 methods"), "{e:?}");
        let methods: String = (0..200).map(|i| format!("fn m{i}(self) {{}} ")).collect();
        let types: String = (0..60)
            .map(|i| format!("struct S{i} {{ x: Int }} impl T for S{i} {{}} "))
            .collect();
        let e = errors(&format!(
            "trait T {{ {methods} }} {types} let t: T = S0 {{ x: 1 }}; t.m0();"
        ));
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("limit is 10000"), "{e:?}");
    }

    #[test]
    fn generics_are_bounded() {
        // 40 types two by two: 1600 copies asked for.
        let types: String = (0..40)
            .map(|i| format!("struct S{i} {{ x: Int }} let v{i} = S{i} {{ x: 1 }}; "))
            .collect();
        let calls: String = (0..1600)
            .map(|n| format!("f(v{}, v{}); ", n / 40, n % 40))
            .collect();
        let e = errors(&format!("fn f<A, B>(a: A, b: B) {{}} {types}{calls}"));
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("too many different types"), "{e:?}");

        // and as many copies of a generic struct
        let values: String = (0..1600)
            .map(|n| format!("let p{n} = P {{ a: v{}, b: v{} }}; ", n / 40, n % 40))
            .collect();
        let e = errors(&format!("struct P<A, B> {{ a: A, b: B }} {types}{values}"));
        assert!(
            e[0].contains("generic types are used with too many"),
            "{e:?}"
        );
        assert_eq!(
            e.iter().filter(|m| m.contains("too many")).count(),
            1,
            "{:?}",
            &e[..3]
        );
    }

    #[test]
    fn list_and_tuple_errors() {
        assert!(errors("let e = [];")[0].contains("cannot infer the element type"));
        assert!(errors("let x = [1, \"a\"];")[0].contains("expected `Int`, found `String`"));
        assert!(errors("let x = 1[0];")[0].contains("cannot index into"));
        assert!(errors("let x = [1][true];")[0].contains("index must be `Int`"));
        assert!(errors("let t = (1, 2); let x = t.2;")[0].contains("has no field `.2`"));
        assert!(errors("let x = 1; let y = x.0;")[0].contains("cannot read field"));
        assert!(errors("let xs = [1]; push(xs, 2);")[0].contains("immutable"));
        assert!(errors("let xs = [1]; xs[0] = 2;")[0].contains("immutable"));
        assert!(errors("var xs = [1]; push(xs, \"a\");")[0].contains("holds `Int`"));
        assert!(errors("var xs = [1]; xs[0] += \"a\";")[0].contains("`+` cannot be applied"));
        assert!(errors("var n = 1; push(n, 1);")[0].contains("needs a list"));
        assert!(errors("let x = len(1);")[0].contains("expects a list, map or set"));
        assert!(errors("let x: List = [1];")[0].contains("exactly 1 type argument"));
        assert!(errors("let x: Int<Int> = 1;")[0].contains("takes no type arguments"));
        assert!(errors("let x: List<Unit> = [];")[0].contains("`Unit`"));
        assert!(errors("let x: Option<Int> = 1;")[0].contains("expected `Option<Int>`"));
        assert!(errors("let x: Maybe<Int> = 1;")[0].contains("unknown type `Maybe`"));
        assert!(!errors("let x = push(y, 1);").is_empty());
    }

    #[test]
    fn maps_and_sets_check() {
        ok("var m: Map<String, Int> = {}; m[\"a\"] = 1; print(m[\"a\"]); remove(m, \"a\");");
        ok("var s = {1, 2}; insert(s, 3); print(contains(s, 3)); print(len(s)); for x in s { print(x); }");
        ok("let m = {1: [2]}; print(values(m)); print(keys(m));");
        assert!(errors("let s: Set<List<Int>> = {};")[0].contains("cannot be used as a set key"));
        assert!(errors("var m = {1: 2}; m[\"a\"] += 1;")[0].contains("`Int`"));
        assert!(errors("var m = {1: 2}; m[\"a\"] = 1;")[0].contains("has `Int` keys"));
        assert!(errors("var m = {1: 2}; insert(m, 1);")[0].contains("needs a set"));
        assert!(errors("let m = {1: 2}; print(values({1, 2}));")[0].contains("expects a map"));
        assert!(errors("let x = insert(1, 2);")[0].contains("produces no value"));
        assert!(errors("let m = {1: 2, 2: \"a\"};")[0].contains("expected `Int`, found `String`"));
    }

    #[test]
    fn unreachable_match_arms_warn() {
        let w = |src: &str| ok(src).warnings.len();
        assert_eq!(w("match 1 { _ => { } 2 => { } }"), 1);
        assert_eq!(
            w("let x = match true { true => 1, false => 2, _ => 3 };"),
            1
        );
        assert_eq!(w("match 1 { 1 => { } _ => { } }"), 0);
        assert_eq!(
            w("match (1, true) { (_, true) => { } (_, false) => { } }"),
            0
        );
        assert_eq!(
            w("match (1, true) { (_, _) => { } (0, _) => { } (_, true) => { } }"),
            1
        );
    }

    #[test]
    fn recursive_types_need_a_base_case() {
        ok("enum L { Nil, Cons(Int, L) } let x = L::Cons(1, L::Nil);");
        ok("struct D { kids: List<D> } let d = D { kids: [] };");
        ok("enum A { Stop, B(Bb) } enum Bb { C(A) }");
        assert!(errors("struct S { s: S }")[0].contains("has no finite values"));
        assert!(errors("enum E { A(E) }")[0].contains("has no finite values"));
        assert!(errors("struct T { p: (Int, T) }")[0].contains("has no finite values"));
    }
}
