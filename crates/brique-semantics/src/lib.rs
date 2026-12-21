//! Name resolution and static type checking.
//!
//! Rules (version 0.3.0):
//! * No implicit conversions: operand and initializer types must match exactly.
//! * `let` bindings are immutable, `var` bindings are mutable; both are lexically scoped; a name may be shadowed
//!   in an inner scope but not redeclared in the same scope.
//! * A variable is in scope only *after* its initializer.
//! * Functions are declared at the top level and may be called before their
//!   declaration (signatures are collected first). A function body sees only its
//!   parameters, its own locals and other functions, never top-level variables.
//! * A function with a non-`Unit` return type must `return` on every path.
//! * Errors are collected; an expression that failed to type-check is
//!   "poisoned" and silently propagates so one mistake yields one diagnostic.

pub mod hir;

use std::collections::{HashMap, HashSet};

use brique_ast::{self as ast, BinaryOp, ExprKind as AE, StmtKind as AS, UnaryOp};
use brique_diagnostics::{Diagnostic, Span};
use brique_types::Type;

/// Names the language defines itself; user functions cannot reuse them.
const BUILTINS: &[&str] = &["print", "to_float", "to_int"];

/// Check a parsed program. Returns the typed HIR or every diagnostic found.
pub fn check(program: &ast::Program) -> Result<hir::Program, Vec<Diagnostic>> {
    /// Most parameters a function may declare; call arguments live on the VM
    /// operand stack, which is bounded.
    const MAX_PARAMS: usize = 255;

    let mut c = Checker {
        scopes: vec![HashMap::new()],
        next_slot: 0,
        loop_depth: 0,
        ret: None,
        fn_name: String::new(),
        fns: HashMap::new(),
        decl_sigs: Vec::new(),
        main_names: HashSet::new(),
        diags: Vec::new(),
    };
    c.collect_signatures(&program.funcs, MAX_PARAMS);

    // Entry code first, so its top-level names are known when a function body
    // refers to one by mistake.
    let body = c.stmts(&program.stmts);
    let local_count = c.next_slot;
    c.main_names = c.scopes[0].keys().cloned().collect();

    let mut functions = Vec::new();
    for (i, f) in program.funcs.iter().enumerate() {
        if let Some(func) = c.function(f, i) {
            functions.push(func);
        }
    }

    if c.diags.is_empty() {
        Ok(hir::Program {
            body,
            local_count,
            functions,
        })
    } else {
        // Functions are checked after `main`; report in source order.
        c.diags.sort_by_key(|d| d.span.start);
        Err(c.diags)
    }
}

/// A function's resolved signature.
#[derive(Clone)]
struct Sig {
    /// Index in the bytecode function table (`main` is 0).
    index: u32,
    params: Vec<Type>,
    ret: Type,
    /// `false` when a written type was invalid; calls are then accepted
    /// silently because the error was already reported.
    ok: bool,
}

#[derive(Clone, Copy)]
struct Var {
    slot: u32,
    /// `None`: the declaration had an error; uses are accepted silently.
    ty: Option<Type>,
    mutable: bool,
}

struct Checker {
    scopes: Vec<HashMap<String, Var>>,
    next_slot: u32,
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
    main_names: HashSet<String>,
    diags: Vec<Diagnostic>,
}

impl Checker {
    fn collect_signatures(&mut self, funcs: &[ast::FnDecl], max_params: usize) {
        for (i, f) in funcs.iter().enumerate() {
            let name = &f.name.name;
            if BUILTINS.contains(&name.as_str()) {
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
                self.error(Diagnostic::error(
                    format!("function `{name}` is already defined"),
                    f.name.span,
                ));
                self.decl_sigs.push(None);
                continue;
            }
            let mut ok = true;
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
            let sig = Sig {
                index: i as u32 + 1,
                params,
                ret,
                ok,
            };
            self.fns.insert(name.clone(), sig.clone());
            self.decl_sigs.push(Some(sig));
        }
    }

    /// Check one function body. Returns `None` if the declaration was rejected
    /// or its body has errors.
    fn function(&mut self, f: &ast::FnDecl, decl_index: usize) -> Option<hir::Function> {
        let sig = self.decl_sigs[decl_index].clone()?;
        let errors_before = self.diags.len();
        self.scopes = vec![HashMap::new()];
        self.next_slot = 0;
        self.loop_depth = 0;
        self.fn_name = f.name.name.clone();
        self.ret = Some(sig.ok.then_some(sig.ret));

        for (p, ty) in f.params.iter().zip(sig.params.iter()) {
            let slot = self.next_slot;
            self.next_slot += 1;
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
                    ty: sig.ok.then_some(*ty),
                    mutable: false,
                },
            );
        }

        let body = self.stmts(&f.body.stmts);
        let clean = self.diags.len() == errors_before;
        if clean && sig.ok && sig.ret != Type::Unit && !diverges(&body) {
            self.error(
                Diagnostic::error(
                    format!(
                        "function `{}` may finish without returning a value",
                        f.name.name
                    ),
                    f.name.span,
                )
                .with_note(format!(
                    "every path must end in `return` of type `{}`; a `while` loop is assumed to be able to end, use `loop` for an endless one",
                    sig.ret
                )),
            );
            return None;
        }
        if !clean {
            return None;
        }
        Some(hir::Function {
            name: f.name.name.clone(),
            arity: f.params.len() as u32,
            local_count: self.next_slot,
            ret: sig.ret,
            body,
        })
    }

    fn unknown_variable(&mut self, name: &str, span: Span) {
        let note = if self.ret.is_some() && self.main_names.contains(name) {
            "functions cannot read top-level variables; pass the value as a parameter"
        } else {
            "variables must be declared with `let` or `var` before use"
        };
        self.error(Diagnostic::error(format!("unknown variable `{name}`"), span).with_note(note));
    }

    fn error(&mut self, d: Diagnostic) {
        self.diags.push(d);
    }

    fn lookup(&self, name: &str) -> Option<Var> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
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

    fn resolve_type(&mut self, t: &ast::TypeRef) -> Option<Type> {
        if let Some(ty) = Type::from_name(&t.name) {
            return Some(ty);
        }
        let mut d = Diagnostic::error(format!("unknown type `{}`", t.name), t.span);
        if Type::is_planned(&t.name) {
            d = d.with_note(format!(
                "`{}` is part of the language design but not implemented in this version",
                t.name
            ));
        } else {
            d = d.with_note("available types: Int, Bool, String, Unit");
        }
        self.error(d);
        None
    }

    fn stmt(&mut self, s: &ast::Stmt) -> Option<hir::Stmt> {
        match &s.kind {
            AS::Let {
                name,
                mutable,
                ty,
                init,
            } => {
                let declared = ty.as_ref().map(|t| self.resolve_type(t));
                // The initializer is checked *before* the name enters scope.
                let init = self.expr(init);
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
                        Some(*d)
                    }
                    (Some(Some(d)), None) => Some(*d),
                    (Some(None), _) => None, // bad annotation: already reported
                    (None, Some(e)) => {
                        if e.ty == Type::Unit {
                            self.error(Diagnostic::error(
                                "cannot bind a value of type `Unit`",
                                e.span,
                            ));
                            None
                        } else {
                            Some(e.ty)
                        }
                    }
                    (None, None) => None,
                };

                let scope = self.scopes.last_mut().expect("scope stack is never empty");
                if scope.contains_key(&name.name) {
                    self.diags.push(
                        Diagnostic::error(
                            format!("`{}` is already declared in this scope", name.name),
                            name.span,
                        )
                        .with_note(
                            "choose a different name, or declare it in an inner block to shadow it",
                        ),
                    );
                    return None;
                }
                let slot = self.next_slot;
                self.next_slot += 1;
                scope.insert(
                    name.name.clone(),
                    Var {
                        slot,
                        ty: var_ty,
                        mutable: *mutable,
                    },
                );
                let init = init?;
                Some(hir::Stmt {
                    kind: hir::StmtKind::Let { slot, init },
                    span: s.span,
                })
            }
            AS::Assign { target, op, value } => self.assign_stmt(target, *op, value, s.span),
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
                let value = value.as_ref().map(|e| self.expr(e));
                let ret = match self.ret {
                    None => {
                        self.error(
                            Diagnostic::error("`return` outside of a function", s.span)
                                .with_note("top-level code cannot return"),
                        );
                        return None;
                    }
                    Some(None) => return None, // bad signature, already reported
                    Some(Some(t)) => t,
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
                    if callee.name == "print" {
                        return self.print_stmt(args, e.span, s.span);
                    }
                }
                let e = self.expr(e)?;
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
        op: Option<BinaryOp>,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        // Check the right-hand side first so its own errors are always reported.
        let value = self.expr(value);
        let Some(var) = self.lookup(&target.name) else {
            self.unknown_variable(&target.name, target.span);
            return None;
        };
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
        let (var_ty, value) = (var.ty?, value?);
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
                let result = binary_type(op, var_ty, value.ty);
                if result != Some(var_ty) {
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
                    ty: var_ty,
                    span: target.span,
                };
                let vspan = value.span;
                hir::Expr {
                    kind: hir::ExprKind::Binary {
                        op,
                        lhs: Box::new(lhs),
                        rhs: Box::new(value),
                    },
                    ty: var_ty,
                    span: target.span.merge(vspan),
                }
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

    fn expr(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        let span = e.span;
        let (kind, ty) = match &e.kind {
            AE::Int(n) => (hir::ExprKind::Int(*n), Type::Int),
            AE::Float(n) => (hir::ExprKind::Float(*n), Type::Float),
            AE::Bool(b) => (hir::ExprKind::Bool(*b), Type::Bool),
            AE::Str(s) => (hir::ExprKind::Str(s.clone()), Type::String),
            AE::Ident(name) => match self.lookup(name) {
                Some(v) => (hir::ExprKind::Local(v.slot), v.ty?),
                None => {
                    self.unknown_variable(name, span);
                    return None;
                }
            },
            AE::Unary { op, operand } => {
                let operand = self.expr(operand)?;
                let ty = match (op, operand.ty) {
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
                let l = self.expr(lhs);
                let r = self.expr(rhs);
                let (l, r) = (l?, r?);
                let Some(ty) = binary_type(*op, l.ty, r.ty) else {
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
                        .with_note(binary_hint(*op)),
                    );
                    return None;
                };
                (
                    hir::ExprKind::Binary {
                        op: *op,
                        lhs: Box::new(l),
                        rhs: Box::new(r),
                    },
                    ty,
                )
            }
            AE::Call { callee, args } => {
                // Check every argument so errors inside them are reported.
                let mut checked = Vec::with_capacity(args.len());
                for a in args {
                    checked.push(self.expr(a));
                }
                if callee.name == "print" {
                    self.error(
                        Diagnostic::error(
                            "`print` produces no value and cannot be used in an expression",
                            span,
                        )
                        .with_note("use `print(...)` as a statement on its own line"),
                    );
                    return None;
                }
                let conversion = match callee.name.as_str() {
                    "to_float" => Some((hir::Conversion::IntToFloat, Type::Int, Type::Float)),
                    "to_int" => Some((hir::Conversion::FloatToInt, Type::Float, Type::Int)),
                    _ => None,
                };
                if let Some((kind, from, to)) = conversion {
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
                    if arg.ty != from {
                        self.error(
                            Diagnostic::error(
                                format!(
                                    "mismatched types: `{}` expects `{from}`, found `{}`",
                                    callee.name, arg.ty
                                ),
                                arg.span,
                            )
                            .with_note(
                                "there are no implicit conversions between `Int` and `Float`",
                            ),
                        );
                        return None;
                    }
                    return Some(hir::Expr {
                        kind: hir::ExprKind::Convert {
                            kind,
                            operand: Box::new(arg),
                        },
                        ty: to,
                        span,
                    });
                }
                let Some(sig) = self.fns.get(&callee.name).cloned() else {
                    self.error(Diagnostic::error(
                        format!("unknown function `{}`", callee.name),
                        callee.span,
                    ));
                    return None;
                };
                if !sig.ok {
                    return None; // the signature's own error was reported
                }
                if checked.len() != sig.params.len() {
                    let plural = if sig.params.len() == 1 { "" } else { "s" };
                    self.error(Diagnostic::error(
                        format!(
                            "function `{}` takes {} argument{plural}, but {} {} supplied",
                            callee.name,
                            sig.params.len(),
                            checked.len(),
                            if checked.len() == 1 { "was" } else { "were" }
                        ),
                        span,
                    ));
                    return None;
                }
                let mut good = true;
                let mut hir_args = Vec::with_capacity(checked.len());
                for (i, (arg, want)) in checked.into_iter().zip(sig.params.iter()).enumerate() {
                    match arg {
                        Some(a) if a.ty == *want => hir_args.push(a),
                        Some(a) => {
                            good = false;
                            self.error(
                                Diagnostic::error(
                                    format!(
                                        "mismatched types: expected `{want}`, found `{}`",
                                        a.ty
                                    ),
                                    a.span,
                                )
                                .with_note(format!(
                                    "in argument {} of the call to `{}`",
                                    i + 1,
                                    callee.name
                                )),
                            );
                        }
                        None => good = false,
                    }
                }
                if !good {
                    return None;
                }
                (
                    hir::ExprKind::Call {
                        func: sig.index,
                        args: hir_args,
                    },
                    sig.ret,
                )
            }
        };
        Some(hir::Expr { kind, ty, span })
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

fn binary_type(op: BinaryOp, l: Type, r: Type) -> Option<Type> {
    use BinaryOp::*;
    match (op, l, r) {
        (Add, Type::Int, Type::Int) => Some(Type::Int),
        (Add, Type::Float, Type::Float) => Some(Type::Float),
        (Add, Type::String, Type::String) => Some(Type::String),
        (Sub | Mul | Div | Rem, Type::Int, Type::Int) => Some(Type::Int),
        (Sub | Mul | Div | Rem, Type::Float, Type::Float) => Some(Type::Float),
        (Lt | Le | Gt | Ge, Type::Int, Type::Int) => Some(Type::Bool),
        (Lt | Le | Gt | Ge, Type::Float, Type::Float) => Some(Type::Bool),
        (Eq | Ne, a, b) if a == b && a != Type::Unit => Some(Type::Bool),
        (And | Or, Type::Bool, Type::Bool) => Some(Type::Bool),
        _ => None,
    }
}

fn binary_hint(op: BinaryOp) -> &'static str {
    use BinaryOp::*;
    match op {
        Add => "`+` works on two `Int`s, two `Float`s or two `String`s; there are no implicit conversions (use `to_float` / `to_int`)",
        Sub | Mul | Div | Rem => "arithmetic operators need two `Int`s or two `Float`s; convert explicitly with `to_float` / `to_int`",
        Lt | Le | Gt | Ge => "ordering comparisons need two `Int`s or two `Float`s",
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
                hir::StmtKind::Let { init, .. } => init.ty,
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
        let d = check_src("let x: Float32 = 1;").unwrap_err();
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
    fn functions_cannot_see_top_level_variables() {
        let d = check_src("let g = 1; fn f() -> Int { return g; }").unwrap_err();
        assert!(d[0].message.contains("unknown variable `g`"));
        assert!(d[0].notes[0].contains("pass the value as a parameter"));
        let d = check_src("var g = 1; fn f() { g = 2; }").unwrap_err();
        assert!(d[0].notes[0].contains("parameter"));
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
                hir::StmtKind::Let { init, .. } => init.ty,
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
        assert!(
            errors("let x = to_float(1.5);")[0].contains("`to_float` expects `Int`, found `Float`")
        );
        assert!(errors("let x = to_int(1);")[0].contains("`to_int` expects `Float`, found `Int`"));
        assert!(errors("let x = to_float(1, 2);")[0].contains("exactly 1 argument"));
        assert!(errors("let x = to_float();")[0].contains("exactly 1 argument"));
        assert!(errors("let x = to_int(\"s\");")[0].contains("expects `Float`"));
        assert!(errors("fn to_int() { }")[0].contains("`to_int` is built in"));
    }

    #[test]
    fn constants_do_not_fold_division_by_zero() {
        // Division by zero is a runtime error, not a compile-time one.
        ok("let x = 1 / 0;");
    }
}
