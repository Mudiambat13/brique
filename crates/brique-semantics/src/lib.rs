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
const BUILTINS: &[&str] = &["print", "to_float", "to_int", "len", "push"];

/// Most members a tuple may have; tuple members live on the VM operand stack.
const MAX_TUPLE: usize = 255;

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
        structs: HashMap::new(),
        struct_list: Vec::new(),
        diags: Vec::new(),
    };
    c.collect_structs(&program.structs);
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
            structs: c
                .struct_list
                .iter()
                .map(|n| hir::StructDef {
                    name: n.clone(),
                    fields: c.structs[n].fields.iter().map(|(f, _)| f.clone()).collect(),
                })
                .collect(),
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

#[derive(Clone)]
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
    structs: HashMap<String, StructInfo>,
    /// Struct names by definition index.
    struct_list: Vec<String>,
    diags: Vec<Diagnostic>,
}

struct StructInfo {
    index: u32,
    fields: Vec<(String, Type)>,
    /// `false` if the declaration had errors; uses stay silent then.
    ok: bool,
}

/// Most structs a program may declare, and the deepest nesting of types a
/// struct field may have. Together they bound the recursion of the VM's
/// drop/compare/print code on hostile programs.
const MAX_STRUCTS: usize = 1000;
const MAX_TYPE_DEPTH: usize = 64;

impl Checker {
    fn collect_structs(&mut self, decls: &[ast::StructDecl]) {
        // Pass 1: register every name so fields may refer to any struct.
        let mut registered = Vec::new();
        for d in decls {
            let name = &d.name.name;
            let reserved =
                Type::from_name(name).is_some() || name == "List" || Type::is_planned(name);
            let ok = if reserved {
                self.error(Diagnostic::error(
                    format!("`{name}` is a built-in type name and cannot be used for a struct"),
                    d.name.span,
                ));
                false
            } else if self.structs.contains_key(name) {
                self.error(Diagnostic::error(
                    format!("struct `{name}` is already defined"),
                    d.name.span,
                ));
                false
            } else if self.struct_list.len() >= MAX_STRUCTS {
                self.error(Diagnostic::error(
                    format!("too many structs (limit is {MAX_STRUCTS})"),
                    d.name.span,
                ));
                false
            } else {
                self.structs.insert(
                    name.clone(),
                    StructInfo {
                        index: self.struct_list.len() as u32,
                        fields: Vec::new(),
                        ok: false,
                    },
                );
                self.struct_list.push(name.clone());
                true
            };
            registered.push(ok);
        }
        // Pass 2: resolve field types.
        for (d, _) in decls.iter().zip(&registered).filter(|(_, r)| **r) {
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
            let info = self.structs.get_mut(&d.name.name).expect("registered");
            info.fields = fields;
            info.ok = ok;
        }
        // Pass 3: no struct may contain itself (a value of it could never be
        // built, and unbounded nesting would be unbounded recursion at run
        // time), and nesting stays shallow.
        let mut memo: HashMap<String, Option<usize>> = HashMap::new();
        for (d, _) in decls.iter().zip(&registered).filter(|(_, r)| **r) {
            let name = &d.name.name;
            if !self.structs[name].ok {
                continue;
            }
            let mut visiting = HashSet::new();
            match struct_depth(name, &self.structs, &mut memo, &mut visiting) {
                None => {
                    self.error(
                        Diagnostic::error(
                            format!("struct `{name}` cannot contain itself"),
                            d.name.span,
                        )
                        .with_note(
                            "directly or through other structs, lists and tuples; recursive types are not supported yet",
                        ),
                    );
                    self.structs.get_mut(name).expect("registered").ok = false;
                }
                Some(depth) if depth > MAX_TYPE_DEPTH => {
                    self.error(Diagnostic::error(
                        format!(
                            "struct `{name}` nests types too deeply (limit is {MAX_TYPE_DEPTH})"
                        ),
                        d.name.span,
                    ));
                    self.structs.get_mut(name).expect("registered").ok = false;
                }
                Some(_) => {}
            }
        }
    }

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
        self.ret = Some(sig.ok.then(|| sig.ret.clone()));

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
                    ty: sig.ok.then(|| ty.clone()),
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
        self.scopes.iter().rev().find_map(|s| s.get(name).cloned())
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
                let Type::List(elem) = &a.ty else {
                    self.error(
                        Diagnostic::error(
                            format!("cannot iterate over a value of type `{}`", a.ty),
                            a.span,
                        )
                        .with_note("`for` works on lists and on integer ranges like `0..10`"),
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
        self.scopes.push(HashMap::new());
        self.scopes.last_mut().expect("just pushed").insert(
            var.name.clone(),
            Var {
                slot: var_slot,
                ty: Some(elem_ty),
                mutable: false,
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

    fn resolve_type(&mut self, t: &ast::TypeRef) -> Option<Type> {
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
        if self.structs.contains_key(&t.name) {
            if !t.args.is_empty() {
                self.error(Diagnostic::error(
                    format!("type `{}` takes no type arguments", t.name),
                    t.span,
                ));
                return None;
            }
            return Some(Type::Struct(t.name.clone()));
        }
        if let Some(ty) = Type::from_name(&t.name) {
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
                "available types: Int, Float, Bool, String, Unit, List<T>, (T1, T2) and declared structs",
            );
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
                        "push" => return self.push_stmt(args, e.span, s.span),
                        _ => {}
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
        if !var.mutable {
            self.error(
                Diagnostic::error(
                    format!(
                        "cannot assign to a field of immutable variable `{}`",
                        target.name
                    ),
                    target.span,
                )
                .with_note("declare it with `var` instead of `let` to allow changes"),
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
                hir::Expr {
                    kind: hir::ExprKind::Binary {
                        op,
                        lhs: Box::new(cur),
                        rhs: Box::new(value),
                    },
                    ty: fty,
                    span: target.span.merge(vspan),
                }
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

    /// `xs[i] = v;`
    fn assign_index_stmt(
        &mut self,
        target: &ast::Ident,
        index: &ast::Expr,
        op: Option<BinaryOp>,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        let elem_expected = match self.lookup(&target.name).and_then(|v| v.ty) {
            Some(Type::List(t)) => Some(*t),
            _ => None,
        };
        let index = self.expr(index);
        let value = self.expr_with(value, elem_expected.as_ref());
        if op.is_some() {
            self.error(
                Diagnostic::error(
                    "compound assignment to a list element is not supported",
                    span,
                )
                .with_note(format!(
                    "write `{0}[i] = {0}[i] + value` explicitly",
                    target.name
                )),
            );
            return None;
        }
        let Some(var) = self.lookup(&target.name) else {
            self.unknown_variable(&target.name, target.span);
            return None;
        };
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
        let Type::List(elem) = &var_ty else {
            self.error(
                Diagnostic::error(
                    format!(
                        "cannot index into `{}`: it has type `{var_ty}`, not a list",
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
        self.expr_with(e, None)
    }

    /// Check an expression. `expected` is the type the context wants, if it
    /// knows; only literals that cannot infer their own type (`[]`) use it.
    fn expr_with(&mut self, e: &ast::Expr, expected: Option<&Type>) -> Option<hir::Expr> {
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
            AE::StructLit { name, fields } => {
                let Some(info) = self.structs.get(&name.name) else {
                    for (_, e) in fields {
                        self.expr(e);
                    }
                    self.error(
                        Diagnostic::error(format!("unknown struct `{}`", name.name), name.span)
                            .with_note("structs are declared with `struct Name { field: Type }`"),
                    );
                    return None;
                };
                let (def, ok) = (info.index, info.ok);
                let decl: Vec<(String, Type)> = info.fields.clone();
                let mut slots: Vec<Option<hir::Expr>> = vec![None; decl.len()];
                let mut good = ok;
                for (fname, fexpr) in fields {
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
                    let Some(v) = self.expr_with(fexpr, Some(&decl[pos].1)) else {
                        good = false;
                        continue;
                    };
                    if slots[pos].is_some() {
                        self.error(Diagnostic::error(
                            format!("field `{}` is given more than once", fname.name),
                            fname.span,
                        ));
                        good = false;
                    } else if v.ty != decl[pos].1 {
                        self.error(Diagnostic::error(
                            format!(
                                "mismatched types: field `{}` has type `{}`, found `{}`",
                                fname.name, decl[pos].1, v.ty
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
                let exprs = slots.into_iter().flatten().collect();
                (
                    hir::ExprKind::StructNew { def, fields: exprs },
                    Type::Struct(name.name.clone()),
                )
            }
            AE::Field { base, name } => {
                let base = self.expr(base)?;
                let Type::Struct(sname) = &base.ty else {
                    let note = if matches!(base.ty, Type::Tuple(_)) {
                        "tuple members are numbered: `.0`, `.1`, ..."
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
                    self.error(Diagnostic::error(
                        format!("struct `{sname}` has no field `{}`", name.name),
                        name.span,
                    ));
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
                let index = self.expr(index);
                let (base, index) = (base?, index?);
                let Type::List(elem) = &base.ty else {
                    self.error(
                        Diagnostic::error(
                            format!("cannot index into a value of type `{}`", base.ty),
                            base.span,
                        )
                        .with_note(
                            "only lists can be indexed with `[i]`; use `.0`, `.1`, ... for tuples",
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
            AE::Unary { op, operand } => {
                let operand = self.expr(operand)?;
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
                let l = self.expr(lhs);
                let side = if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
                    l.as_ref().map(|l| l.ty.clone())
                } else {
                    None
                };
                let r = self.expr_with(rhs, side.as_ref());
                let (l, r) = (l?, r?);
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
            AE::Call { callee, args } => return self.call_expr(callee, args, span),
        };
        Some(hir::Expr { kind, ty, span })
    }

    fn call_expr(
        &mut self,
        callee: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        // Parameter types give `[]` arguments something to infer from.
        let sig = self.fns.get(&callee.name).cloned();
        let mut checked = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let expected = sig.as_ref().filter(|s| s.ok).and_then(|s| s.params.get(i));
            checked.push(self.expr_with(a, expected));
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
                if !matches!(arg.ty, Type::List(_)) {
                    self.error(
                        Diagnostic::error(
                            format!("mismatched types: `len` expects a list, found `{}`", arg.ty),
                            arg.span,
                        )
                        .with_note("`len` is available for lists"),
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
                    .with_note("there are no implicit conversions between `Int` and `Float`"),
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
        let Some(sig) = sig else {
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
                            format!("mismatched types: expected `{want}`, found `{}`", a.ty),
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
        Some(hir::Expr {
            kind: hir::ExprKind::Call {
                func: sig.index,
                args: hir_args,
            },
            ty: sig.ret,
            span,
        })
    }
}

/// Nesting depth of struct `name` (1 for a struct of plain fields), or
/// `None` if it contains itself through any chain of structs, lists, tuples.
fn struct_depth(
    name: &str,
    structs: &HashMap<String, StructInfo>,
    memo: &mut HashMap<String, Option<usize>>,
    visiting: &mut HashSet<String>,
) -> Option<usize> {
    if let Some(d) = memo.get(name) {
        return *d;
    }
    if !visiting.insert(name.to_string()) {
        return None; // back on a struct still being measured: a cycle
    }
    let mut depth = Some(1);
    if let Some(info) = structs.get(name) {
        for (_, t) in &info.fields {
            match type_depth(t, structs, memo, visiting) {
                Some(d) => depth = depth.map(|cur| cur.max(d + 1)),
                None => {
                    depth = None;
                    break;
                }
            }
        }
    }
    visiting.remove(name);
    memo.insert(name.to_string(), depth);
    depth
}

fn type_depth(
    ty: &Type,
    structs: &HashMap<String, StructInfo>,
    memo: &mut HashMap<String, Option<usize>>,
    visiting: &mut HashSet<String>,
) -> Option<usize> {
    match ty {
        Type::List(t) => Some(type_depth(t, structs, memo, visiting)? + 1),
        Type::Tuple(ts) => {
            let mut max = 0;
            for t in ts {
                max = max.max(type_depth(t, structs, memo, visiting)?);
            }
            Some(max + 1)
        }
        Type::Struct(n) => struct_depth(n, structs, memo, visiting),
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

fn binary_type(op: BinaryOp, l: &Type, r: &Type) -> Option<Type> {
    use BinaryOp::*;
    match (op, l, r) {
        (Add, Type::Int, Type::Int) => Some(Type::Int),
        (Add, Type::Float, Type::Float) => Some(Type::Float),
        (Add, Type::String, Type::String) => Some(Type::String),
        (Sub | Mul | Div | Rem, Type::Int, Type::Int) => Some(Type::Int),
        (Sub | Mul | Div | Rem, Type::Float, Type::Float) => Some(Type::Float),
        (Lt | Le | Gt | Ge, Type::Int, Type::Int) => Some(Type::Bool),
        (Lt | Le | Gt | Ge, Type::Float, Type::Float) => Some(Type::Bool),
        (Eq | Ne, a, b) if a == b && a.is_value() => Some(Type::Bool),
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
        assert!(errors("var xs = [1]; xs[0] += 1;")[0].contains("not supported"));
        assert!(errors("var n = 1; push(n, 1);")[0].contains("needs a list"));
        assert!(errors("let x = len(1);")[0].contains("expects a list"));
        assert!(errors("let x: List = [1];")[0].contains("exactly 1 type argument"));
        assert!(errors("let x: Int<Int> = 1;")[0].contains("takes no type arguments"));
        assert!(errors("let x: List<Unit> = [];")[0].contains("`Unit`"));
        assert!(errors("let x: Map<Int, Int> = 1;")[0].contains("unknown type `Map`"));
        assert!(!errors("let x = push(y, 1);").is_empty());
    }
}
