//! Warnings about code that does nothing: variables that are never read,
//! private functions that nothing reaches and statements after `return`,
//! `break` or `continue`.
//!
//! It works on the syntax tree of a program that has already type-checked.
//! Where it cannot tell, it says nothing: two functions of the same name in two
//! modules count as used when either is.

use std::collections::{HashMap, HashSet};

use brique_ast::*;
use brique_diagnostics::{Diagnostic, SourceFile, Span};

/// The warnings for the files of the program itself: none for the packages it
/// depends on, nor for the parts that we add.
pub(crate) fn lint(program: &Program, file: &SourceFile) -> Vec<Diagnostic> {
    let mut lint = Lint::default();
    // The top-level code first: functions can read its variables.
    lint.scopes.push(HashMap::new());
    for s in &program.stmts {
        lint.stmt(s);
    }
    lint.after_jump(&program.stmts);
    let globals = lint.scopes.pop().unwrap_or_default();
    lint.globals = globals;
    lint.unused_functions(program);

    for (name, var) in std::mem::take(&mut lint.globals) {
        lint.report(&name, &var);
    }
    let mut found = lint.found;
    found.retain(|d| {
        file.parts().iter().any(|p| {
            !p.external && !crate::is_library(&p.name) && (p.start..p.end).contains(&d.span.start)
        })
    });
    found
}

struct Var {
    span: Span,
    read: bool,
}

#[derive(Default)]
struct Lint<'a> {
    scopes: Vec<HashMap<String, Var>>,
    globals: HashMap<String, Var>,
    /// The functions named by the code walked since the last time it was taken.
    named: Vec<&'a str>,
    found: Vec<Diagnostic>,
}

/// `geo::area` is named `area`.
fn last(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

impl<'a> Lint<'a> {
    fn unused_functions(&mut self, program: &'a Program) {
        // what the top-level code names
        let mut wanted = std::mem::take(&mut self.named);
        let mut private: HashMap<&str, Vec<&FnDecl>> = HashMap::new();
        for f in &program.funcs {
            let name = last(&f.name.name);
            // methods are reached through their type, tests by `brique test`
            let root = f.public || f.owner.is_some() || name == "main" || name.starts_with("test_");
            if root {
                self.function(f);
                wanted.append(&mut self.named);
            } else {
                private.entry(name).or_default().push(f);
            }
        }
        let methods = (program.traits.iter())
            .flat_map(|t| t.methods.iter().filter(|m| m.has_body).map(|m| &m.decl))
            .chain(program.impls.iter().flat_map(|i| &i.methods));
        for f in methods {
            self.function(f);
            wanted.append(&mut self.named);
        }
        let mut reached = HashSet::new();
        while let Some(name) = wanted.pop() {
            let name = last(name);
            if !reached.insert(name) {
                continue;
            }
            for f in private.get(name).into_iter().flatten() {
                self.function(f);
                wanted.append(&mut self.named);
            }
        }
        for (name, functions) in private {
            if reached.contains(name) {
                continue;
            }
            for f in functions {
                // its variables still deserve their own warnings
                self.function(f);
                self.named.clear();
                if !name.starts_with('_') {
                    self.found.push(
                        Diagnostic::warning(
                            format!("function `{name}` is never used"),
                            f.name.span,
                        )
                        .with_note(format!(
                            "remove it, make it `pub`, or name it `_{name}` to keep it"
                        )),
                    );
                }
            }
        }
    }

    fn function(&mut self, f: &'a FnDecl) {
        if f.ext.is_some() {
            return;
        }
        self.scopes.push(HashMap::new());
        self.block(&f.body);
        self.close();
    }

    fn report(&mut self, name: &str, var: &Var) {
        if !var.read && !name.starts_with('_') {
            self.found.push(
                Diagnostic::warning(format!("variable `{name}` is never read"), var.span)
                    .with_note(format!("if that is on purpose, name it `_{name}`")),
            );
        }
    }

    fn close(&mut self) {
        for (name, var) in self.scopes.pop().unwrap_or_default() {
            self.report(&name, &var);
        }
    }

    fn declare(&mut self, name: &str, span: Span) {
        let var = Var { span, read: false };
        if let Some(scope) = self.scopes.last_mut() {
            // the variable it hides, if any, is done with
            if let Some(old) = scope.insert(name.to_string(), var) {
                self.report(name, &old);
            }
        }
    }

    fn read(&mut self, name: &'a str) {
        let local = self.scopes.iter_mut().rev().find_map(|s| s.get_mut(name));
        match local {
            Some(var) => var.read = true,
            None => match self.globals.get_mut(name) {
                Some(var) => var.read = true,
                None => self.named.push(name),
            },
        }
    }

    fn block(&mut self, block: &'a Block) {
        self.scopes.push(HashMap::new());
        for s in &block.stmts {
            self.stmt(s);
        }
        self.after_jump(&block.stmts);
        self.close();
    }

    fn after_jump(&mut self, stmts: &[Stmt]) {
        let jump = stmts.iter().position(|s| {
            matches!(
                s.kind,
                StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue
            )
        });
        if let Some(next) = jump.and_then(|i| stmts.get(i + 1)) {
            self.found
                .push(Diagnostic::warning("unreachable code", next.span));
        }
    }

    /// Declares the names a pattern binds, once each: `a | b` binds them twice.
    fn pattern(&mut self, p: &'a Pattern, bound: &mut HashSet<&'a str>) {
        match &p.kind {
            PatKind::Bind(name) => {
                // `None` is written like a name
                if name != "None" && bound.insert(name) {
                    self.declare(name, p.span);
                }
            }
            PatKind::Tuple(ps) | PatKind::Variant { args: ps, .. } => {
                for p in ps {
                    self.pattern(p, bound);
                }
            }
            PatKind::Struct(s) => {
                for (field, p) in &s.fields {
                    match p {
                        Some(p) => self.pattern(p, bound),
                        None => {
                            if bound.insert(&field.name) {
                                self.declare(&field.name, field.span);
                            }
                        }
                    }
                }
            }
            PatKind::Wild
            | PatKind::Int(_)
            | PatKind::Char(_)
            | PatKind::Bool(_)
            | PatKind::Str(_) => {}
        }
    }

    /// The target of `a.b[i] = v` is written, not read; its indexes are read.
    fn place(&mut self, target: &'a Expr) {
        match &target.kind {
            ExprKind::Ident(_) => {}
            ExprKind::Index { base, index } => {
                self.place(base);
                self.expr(index);
            }
            ExprKind::Field { base, .. } | ExprKind::TupleField { base, .. } => self.place(base),
            _ => self.expr(target),
        }
    }

    fn stmt(&mut self, s: &'a Stmt) {
        match &s.kind {
            StmtKind::Const(c) => self.expr(&c.value),
            StmtKind::Let { name, init, .. } => {
                self.expr(init);
                self.declare(&name.name, name.span);
            }
            StmtKind::LetPattern { pattern, init, .. } => {
                self.expr(init);
                self.pattern(pattern, &mut HashSet::new());
            }
            StmtKind::Assign { index, value, .. } => {
                if let Some(i) = index {
                    self.expr(i);
                }
                self.expr(value);
            }
            StmtKind::AssignPath { target, value, .. } => {
                self.place(target);
                self.expr(value);
            }
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            StmtKind::Loop { body } => self.block(body),
            StmtKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.scopes.push(HashMap::new());
                    let mut bound = HashSet::new();
                    for p in &arm.pats {
                        self.pattern(p, &mut bound);
                    }
                    self.block(&arm.body);
                    self.close();
                }
            }
            StmtKind::For {
                var,
                iter,
                end,
                body,
            } => {
                self.expr(iter);
                if let Some(end) = end {
                    self.expr(end);
                }
                self.scopes.push(HashMap::new());
                self.declare(&var.name, var.span);
                self.block(body);
                self.close();
            }
            StmtKind::Break | StmtKind::Continue => {}
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            StmtKind::Block(b) => self.block(b),
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.expr(cond);
                self.block(then_block);
                match else_branch {
                    Some(Else::Block(b)) => self.block(b),
                    Some(Else::If(s)) => self.stmt(s),
                    None => {}
                }
            }
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::LargeInt(_)
            | ExprKind::Char(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_) => {}
            ExprKind::Ident(name) => self.read(name),
            ExprKind::Await(x) | ExprKind::Try(x) => self.expr(x),
            ExprKind::Interp(parts) => {
                for p in parts {
                    if let InterpPart::Expr(x) = p {
                        self.expr(x);
                    }
                }
            }
            ExprKind::List(xs) | ExprKind::SetLit(xs) | ExprKind::Tuple(xs) => {
                for x in xs {
                    self.expr(x);
                }
            }
            ExprKind::MapLit(pairs) => {
                for (k, v) in pairs {
                    self.expr(k);
                    self.expr(v);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.scopes.push(HashMap::new());
                    let mut bound = HashSet::new();
                    for p in &arm.pats {
                        self.pattern(p, &mut bound);
                    }
                    self.expr(&arm.body);
                    self.close();
                }
            }
            ExprKind::Index { base, index } => {
                self.expr(base);
                self.expr(index);
            }
            ExprKind::Variant { path, args, .. } => {
                // also `Type::function` and `module::function`
                self.named.push(&path.variant.name);
                for x in args {
                    self.expr(x);
                }
            }
            ExprKind::MethodCall { base, method, args } => {
                self.expr(base);
                // also `module.function(..)`
                self.named.push(&method.name);
                for x in args {
                    self.expr(x);
                }
            }
            ExprKind::StructLit { fields, .. } => {
                for (_, x) in fields {
                    self.expr(x);
                }
            }
            ExprKind::Field { base, .. } | ExprKind::TupleField { base, .. } => self.expr(base),
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Call { callee, args } => {
                self.read(&callee.name);
                for x in args {
                    self.expr(x);
                }
            }
            ExprKind::CallValue { callee, args } => {
                self.expr(callee);
                for x in args {
                    self.expr(x);
                }
            }
            ExprKind::Closure(c) => {
                self.scopes.push(HashMap::new());
                for p in &c.params {
                    self.declare(&p.name.name, p.name.span);
                    self.read(&p.name.name);
                }
                match &c.body {
                    ClosureBody::Expr(x) => self.expr(x),
                    ClosureBody::Block(b) => self.block(b),
                }
                self.close();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use brique_diagnostics::SourceFile;

    fn warned(text: &str) -> Vec<String> {
        let file = SourceFile::new("t.bq", text);
        let found = crate::warnings(&file);
        found.into_iter().map(|d| d.message).collect()
    }

    #[test]
    fn variables_that_are_never_read() {
        assert_eq!(warned("let a = 1;"), ["variable `a` is never read"]);
        assert_eq!(
            warned("var a = 1; a = 2; a += 1;"),
            ["variable `a` is never read"]
        );
        assert_eq!(
            warned("var xs = [1]; xs[0] = 2;"),
            ["variable `xs` is never read"]
        );
        assert_eq!(warned("let _a = 1;"), [""; 0]);
    }

    #[test]
    fn reading_from_elsewhere_counts() {
        assert_eq!(
            warned("let a = 1; fn f() -> Int { return a; } print(f());"),
            [""; 0]
        );
        assert_eq!(
            warned("let a = 1; let f = |x: Int| x + a; print(f(1));"),
            [""; 0]
        );
        assert_eq!(warned("let a = 1; print(\"{a}\");"), [""; 0]);
        assert_eq!(
            warned("let o: Option<Int> = None; match o { Some(n) => { print(n); } None => {} }"),
            [""; 0]
        );
    }

    #[test]
    fn functions_that_nothing_reaches() {
        assert_eq!(
            warned("fn a() { b(); } fn b() { a(); }"),
            ["function `a` is never used", "function `b` is never used"]
        );
        assert_eq!(
            warned("pub fn a() { b(); } fn b() {} fn test_c() {} fn _d() {}"),
            [""; 0]
        );
        assert_eq!(
            warned("fn double(n: Int) -> Int { return n * 2; } print(map([1], double));"),
            [""; 0]
        );
    }

    #[test]
    fn code_after_a_jump() {
        assert_eq!(
            warned("loop { break; print(1); print(2); }"),
            ["unreachable code"]
        );
    }
}
