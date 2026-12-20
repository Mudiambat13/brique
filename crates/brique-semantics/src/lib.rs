//! Name resolution and static type checking.
//!
//! Rules (version 0.1.0):
//! * No implicit conversions: operand and initializer types must match exactly.
//! * `let` bindings are immutable and lexically scoped; a name may be shadowed
//!   in an inner scope but not redeclared in the same scope.
//! * A variable is in scope only *after* its initializer.
//! * Errors are collected; an expression that failed to type-check is
//!   "poisoned" and silently propagates so one mistake yields one diagnostic.

pub mod hir;

use std::collections::HashMap;

use brique_ast::{self as ast, BinaryOp, ExprKind as AE, StmtKind as AS, UnaryOp};
use brique_diagnostics::{Diagnostic, Span};
use brique_types::Type;

/// Check a parsed program. Returns the typed HIR or every diagnostic found.
pub fn check(program: &ast::Program) -> Result<hir::Program, Vec<Diagnostic>> {
    let mut c = Checker {
        scopes: vec![HashMap::new()],
        next_slot: 0,
        diags: Vec::new(),
    };
    let body = c.stmts(&program.stmts);
    if c.diags.is_empty() {
        Ok(hir::Program {
            body,
            local_count: c.next_slot,
        })
    } else {
        Err(c.diags)
    }
}

#[derive(Clone, Copy)]
struct Var {
    slot: u32,
    /// `None`: the declaration had an error; uses are accepted silently.
    ty: Option<Type>,
}

struct Checker {
    scopes: Vec<HashMap<String, Var>>,
    next_slot: u32,
    diags: Vec<Diagnostic>,
}

impl Checker {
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
            AS::Let { name, ty, init } => {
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
                scope.insert(name.name.clone(), Var { slot, ty: var_ty });
                let init = init?;
                Some(hir::Stmt {
                    kind: hir::StmtKind::Let { slot, init },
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
            AE::Bool(b) => (hir::ExprKind::Bool(*b), Type::Bool),
            AE::Str(s) => (hir::ExprKind::Str(s.clone()), Type::String),
            AE::Ident(name) => match self.lookup(name) {
                Some(v) => (hir::ExprKind::Local(v.slot), v.ty?),
                None => {
                    self.error(
                        Diagnostic::error(format!("unknown variable `{name}`"), span)
                            .with_note("variables must be declared with `let` before use"),
                    );
                    return None;
                }
            },
            AE::Unary { op, operand } => {
                let operand = self.expr(operand)?;
                let ty = match (op, operand.ty) {
                    (UnaryOp::Neg, Type::Int) => Type::Int,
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
                for a in args {
                    self.expr(a);
                }
                if callee.name == "print" {
                    self.error(
                        Diagnostic::error(
                            "`print` produces no value and cannot be used in an expression",
                            span,
                        )
                        .with_note("use `print(...)` as a statement on its own line"),
                    );
                } else {
                    self.error(Diagnostic::error(
                        format!("unknown function `{}`", callee.name),
                        callee.span,
                    ));
                }
                return None;
            }
        };
        Some(hir::Expr { kind, ty, span })
    }
}

fn binary_type(op: BinaryOp, l: Type, r: Type) -> Option<Type> {
    use BinaryOp::*;
    match (op, l, r) {
        (Add, Type::Int, Type::Int) => Some(Type::Int),
        (Add, Type::String, Type::String) => Some(Type::String),
        (Sub | Mul | Div | Rem, Type::Int, Type::Int) => Some(Type::Int),
        (Lt | Le | Gt | Ge, Type::Int, Type::Int) => Some(Type::Bool),
        (Eq | Ne, a, b) if a == b && a != Type::Unit => Some(Type::Bool),
        (And | Or, Type::Bool, Type::Bool) => Some(Type::Bool),
        _ => None,
    }
}

fn binary_hint(op: BinaryOp) -> &'static str {
    use BinaryOp::*;
    match op {
        Add => "`+` works on two `Int`s or two `String`s; there are no implicit conversions",
        Sub | Mul | Div | Rem => "arithmetic operators work on `Int` operands only",
        Lt | Le | Gt | Ge => "ordering comparisons work on `Int` operands only",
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
        let d = check_src("let x: Float64 = 1;").unwrap_err();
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
    fn constants_do_not_fold_division_by_zero() {
        // Division by zero is a runtime error, not a compile-time one.
        ok("let x = 1 / 0;");
    }
}
