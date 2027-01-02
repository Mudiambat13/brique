//! Closures (`|x| x + 1`), functions used as values, and the built-in
//! functions that take one.
//!
//! The body of a closure becomes an ordinary function of the program. After its
//! parameters it takes one more: the closure itself, which holds a copy of each
//! local variable the body uses. The function starts by reading them into
//! variables of its own.

use std::collections::{HashMap, HashSet};

use brique_ast as ast;
use brique_ast::BinaryOp;
use brique_diagnostics::{Diagnostic, Span};
use brique_types::Type;

use crate::{diverges, hir, Checker, Var, OPTION_ENUM};

/// Most variables one closure can copy, and most parameters it can have.
const MAX_CAPTURES: usize = 255;
const MAX_PARAMS: usize = 254;

/// A local variable copied into a closure.
pub(crate) struct Capture {
    name: String,
    /// Its slot in the enclosing function, and in the closure's.
    outer: u32,
    inner: u32,
    ty: Type,
}

/// The function around the closure being checked, set aside meanwhile.
pub(crate) struct Enclosing {
    scopes: Vec<HashMap<String, Var>>,
    next_slot: u32,
    names: crate::Names,
    loop_depth: u32,
    ret: Option<Option<Type>>,
    infer_ret: bool,
    fn_name: String,
    cur_fn: u32,
    captures: Vec<Capture>,
}

/// Names of the functions below; a function of the program wins over them.
pub(crate) const HIGHER_ORDER: &[&str] = &[
    "map",
    "filter",
    "fold",
    "any",
    "all",
    "count",
    "position",
    "first_where",
    "sort_by",
    "attempt",
    "start_worker",
];

/// The other built-in functions, to explain why they are not values.
pub(crate) const LIBRARY: &[&str] = &[
    "abs",
    "acos",
    "append_file",
    "args",
    "asin",
    "atan",
    "atan2",
    "bytes",
    "ceil",
    "chars",
    "clock",
    "close",
    "copy_file",
    "cos",
    "create_dir",
    "date_parts",
    "ends_with",
    "env_var",
    "exit",
    "exp",
    "file_exists",
    "file_size",
    "find",
    "fixed",
    "flatten",
    "floor",
    "format_date",
    "from_chars",
    "http_get",
    "http_read",
    "http_receive",
    "http_reply",
    "http_request",
    "http_send_file",
    "image_clean",
    "image_resize",
    "is_dir",
    "is_err",
    "is_int",
    "is_none",
    "is_ok",
    "is_some",
    "join",
    "json_bool",
    "json_float",
    "json_get",
    "json_int",
    "json_list",
    "json_parse",
    "json_pretty",
    "json_string",
    "json_text",
    "list_dir",
    "ln",
    "local_port",
    "log10",
    "log2",
    "max",
    "min",
    "now",
    "os_name",
    "parse_date",
    "parse_int",
    "password_check",
    "password_hash",
    "pad_left",
    "pad_right",
    "path_extension",
    "path_join",
    "path_name",
    "path_parent",
    "pow",
    "random",
    "random_int",
    "range",
    "read_file",
    "read_line",
    "remote_address",
    "remove_dir",
    "remove_file",
    "rename",
    "repeat",
    "replace",
    "reverse",
    "round",
    "run_command",
    "secret_token",
    "set_timeout",
    "sha256",
    "sin",
    "sleep",
    "slice",
    "sort",
    "split",
    "sqlite_open",
    "sqlite_query",
    "sqlite_run",
    "sqrt",
    "starts_with",
    "substr",
    "sum",
    "tan",
    "tcp_accept",
    "tls_listen",
    "send_message",
    "receive_message",
    "wait_worker",
    "run_command_input",
    "start_command",
    "write_input",
    "close_input",
    "read_output",
    "wait_command",
    "kill_command",
    "is_running",
    "zone_offset",
    "local_zone",
    "format_date_in",
    "tcp_connect",
    "tcp_listen",
    "tcp_read",
    "tcp_read_line",
    "tcp_write",
    "to_lower",
    "totp_code",
    "to_string",
    "to_upper",
    "trim",
    "udp_open",
    "udp_receive",
    "udp_send",
    "unwrap",
    "unwrap_or",
    "url_decode",
    "url_encode",
    "url_parse",
    "url_query",
    "write_file",
];

fn local(slot: u32, ty: Type, span: Span) -> hir::Expr {
    hir::Expr {
        kind: hir::ExprKind::Local(slot),
        ty,
        span,
    }
}

/// A call that the language treats as a statement.
fn is_statement(e: &ast::Expr) -> bool {
    matches!(&e.kind, ast::ExprKind::Call { callee, .. }
        if matches!(callee.name.as_str(), "print" | "assert" | "push" | "insert" | "remove"))
}

impl Checker {
    /// Look for `name` around the closure being checked, and copy it into every
    /// closure from there to here.
    pub(crate) fn capture(&mut self, name: &str) -> Option<Var> {
        let (level, depth, var) = self.outer.iter().enumerate().rev().find_map(|(i, frame)| {
            let found = |(d, s): (usize, &HashMap<String, Var>)| Some((i, d, s.get(name)?.clone()));
            frame.scopes.iter().enumerate().rev().find_map(found)
        })?;
        if var.value.is_some() {
            return Some(var); // a constant
        }
        if self.outer[level].ret.is_none() && depth == 0 {
            // a top-level variable: closures see it as functions do
            let mut var = var;
            self.global_uses.push((self.cur_fn, var.slot));
            var.slot |= hir::GLOBAL_SLOT;
            return Some(var);
        }
        let mut copy = Var {
            mutable: false,
            ..var
        };
        let ty = copy.ty.clone()?;
        if self.holds_task(&ty, &mut HashSet::new()) {
            self.diags.push(Diagnostic::error(
                format!("a closure cannot use `{name}`, which holds a task handle"),
                self.closure_span,
            ));
            copy.ty = None;
            return Some(copy);
        }
        for i in level + 1..=self.outer.len() {
            let (scopes, next_slot, captures) = match self.outer.get_mut(i) {
                Some(f) => (&mut f.scopes, &mut f.next_slot, &mut f.captures),
                None => (&mut self.scopes, &mut self.next_slot, &mut self.captures),
            };
            let outer = copy.slot;
            copy.slot = *next_slot;
            *next_slot += 1;
            captures.push(Capture {
                name: name.to_string(),
                outer,
                inner: copy.slot,
                ty: ty.clone(),
            });
            // the first scope of a closure is there for these
            scopes[0].insert(name.to_string(), copy.clone());
        }
        Some(copy)
    }

    /// Is `name` a variable copied into the current closure?
    pub(crate) fn is_captured(&self, name: &str) -> bool {
        self.captures.iter().any(|c| c.name == name)
    }

    /// The type of the variable `name`, without using it.
    pub(crate) fn variable_type(&self, name: &str) -> Option<Option<Type>> {
        let inner = self.scopes.iter().rev();
        let outer = self.outer.iter().rev().flat_map(|f| f.scopes.iter().rev());
        let found = inner.chain(outer).find_map(|s| s.get(name));
        let global = || {
            let visible = self.ret.is_some() && self.cur_mod.is_empty();
            self.main_vars.get(name).filter(|_| visible)
        };
        found.or_else(global).map(|v| v.ty.clone())
    }

    /// The function making a value here, for the call graph.
    fn caller(&self) -> u32 {
        if self.ret.is_some() {
            self.cur_fn
        } else {
            0
        }
    }

    /// Reserve a place in the function table. In the check of a generic body
    /// itself nothing is kept.
    fn reserve(&mut self, name: &str, span: Span) -> Option<u32> {
        if !self.bounds.is_empty() {
            return None;
        }
        let index = self.generics.first_synthetic + self.synthetic.len() as u32;
        self.synthetic.push(hir::Function {
            ext: None,
            name: name.to_string(),
            arity: 0,
            params: Vec::new(),
            local_count: 0,
            names: Vec::new(),
            ret: Type::Unit,
            body: Vec::new(),
        });
        self.synthetic_names.insert(index, name.to_string());
        let caller = self.caller();
        self.calls.push((caller, index, span));
        Some(index)
    }

    /// `|a, b: Int| body`. `params` and `ret` are the types the context gives,
    /// as far as it knows them.
    pub(crate) fn closure(
        &mut self,
        c: &ast::Closure,
        params: Option<&[Option<Type>]>,
        ret: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let n = c.params.len();
        if n > MAX_PARAMS {
            self.error(Diagnostic::error(
                format!("a closure takes at most {MAX_PARAMS} parameters"),
                span,
            ));
            return None;
        }
        if let Some(p) = params.filter(|p| p.len() != n) {
            let plural = if p.len() == 1 { "" } else { "s" };
            self.error(Diagnostic::error(
                format!(
                    "this closure takes {n} parameter{}, but {} parameter{plural} {} expected",
                    if n == 1 { "" } else { "s" },
                    p.len(),
                    if p.len() == 1 { "is" } else { "are" }
                ),
                span,
            ));
            return None;
        }
        let mut types = Vec::with_capacity(n);
        for (i, p) in c.params.iter().enumerate() {
            let ty = match &p.ty {
                Some(t) => self.resolve_type(t),
                None => {
                    let known = params.and_then(|ps| ps[i].clone());
                    if known.is_none() {
                        self.error(
                            Diagnostic::error(
                                format!("cannot tell the type of `{}`", p.name.name),
                                p.name.span,
                            )
                            .with_note(format!("write it: `|{}: Int|`", p.name.name)),
                        );
                    }
                    known
                }
            };
            let task = ty
                .as_ref()
                .is_some_and(|t| self.holds_task(t, &mut HashSet::new()));
            if task {
                self.error(Diagnostic::error(
                    "a closure cannot take a task handle",
                    p.name.span,
                ));
            }
            types.push(ty.filter(|_| !task));
        }
        let declared = match &c.ret {
            Some(t) => Some(self.resolve_type(t)?),
            None => ret.cloned(),
        };

        let index = self.reserve("closure", span);
        let around = self.caller();
        let before = self.diags.len();
        let frame = Enclosing {
            scopes: std::mem::replace(&mut self.scopes, vec![HashMap::new(), HashMap::new()]),
            next_slot: std::mem::replace(&mut self.next_slot, n as u32 + 1),
            names: std::mem::take(&mut self.names),
            loop_depth: std::mem::take(&mut self.loop_depth),
            ret: self.ret.replace(declared.clone()),
            infer_ret: std::mem::replace(&mut self.infer_ret, declared.is_none()),
            fn_name: std::mem::replace(&mut self.fn_name, "closure".to_string()),
            cur_fn: std::mem::replace(&mut self.cur_fn, index.unwrap_or(around)),
            captures: std::mem::take(&mut self.captures),
        };
        self.outer.push(frame);
        let outer_span = std::mem::replace(&mut self.closure_span, span);
        for (slot, (p, ty)) in c.params.iter().zip(&types).enumerate() {
            if p.name.name == "_" {
                continue;
            }
            if let Some(t) = ty {
                self.note(p.name.span, t);
            }
            self.names.add(slot as u32, &p.name.name);
            let var = Var {
                slot: slot as u32,
                ty: ty.clone(),
                mutable: false,
                value: None,
            };
            if self.scopes[1].insert(p.name.name.clone(), var).is_some() {
                self.error(Diagnostic::error(
                    format!("parameter `{}` is declared more than once", p.name.name),
                    p.name.span,
                ));
            }
        }
        let body = self.closure_body(&c.body, declared.as_ref(), span);
        let ret = self.ret.take().flatten().unwrap_or(Type::Unit);

        let frame = self.outer.pop().expect("pushed above");
        let captures = std::mem::replace(&mut self.captures, frame.captures);
        let local_count = std::mem::replace(&mut self.next_slot, frame.next_slot);
        let mut names = std::mem::replace(&mut self.names, frame.names);
        for c in &captures {
            names.add(c.inner, &c.name);
        }
        let names = names.list();
        self.scopes = frame.scopes;
        self.loop_depth = frame.loop_depth;
        self.ret = frame.ret;
        self.infer_ret = frame.infer_ret;
        self.fn_name = frame.fn_name;
        self.cur_fn = frame.cur_fn;
        self.closure_span = outer_span;

        let body = body?;
        if self.diags.len() != before {
            return None;
        }
        if captures.len() > MAX_CAPTURES {
            self.error(Diagnostic::error(
                format!("a closure can use at most {MAX_CAPTURES} variables around it"),
                span,
            ));
            return None;
        }
        if self.holds_task(&ret, &mut HashSet::new()) {
            self.error(Diagnostic::error(
                "a closure cannot return a task handle",
                span,
            ));
            return None;
        }
        let mut params = types.into_iter().collect::<Option<Vec<Type>>>()?;
        let ty = Type::Fn(params.clone(), Box::new(ret.clone()));
        let itself = n as u32;
        let mut stmts: Vec<hir::Stmt> = captures
            .iter()
            .zip(0..)
            .map(|(c, field)| hir::Stmt {
                kind: hir::StmtKind::Let {
                    slot: c.inner,
                    init: hir::Expr {
                        kind: hir::ExprKind::TupleField {
                            base: Box::new(local(itself, ty.clone(), span)),
                            field,
                        },
                        ty: c.ty.clone(),
                        span,
                    },
                },
                span,
            })
            .collect();
        stmts.extend(body);
        params.push(ty.clone());
        if let Some(index) = index {
            self.synthetic[(index - self.generics.first_synthetic) as usize] = hir::Function {
                ext: None,
                name: "closure".to_string(),
                arity: params.len() as u32,
                params,
                local_count,
                names,
                ret,
                body: stmts,
            };
        }
        Some(hir::Expr {
            kind: hir::ExprKind::Closure {
                func: index.unwrap_or(0),
                captures: captures
                    .into_iter()
                    .map(|c| local(c.outer, c.ty, span))
                    .collect(),
            },
            ty,
            span,
        })
    }

    /// The statements of a closure. Its return type is left in `self.ret`.
    fn closure_body(
        &mut self,
        body: &ast::ClosureBody,
        declared: Option<&Type>,
        span: Span,
    ) -> Option<Vec<hir::Stmt>> {
        let stmt = |kind, span| hir::Stmt { kind, span };
        match body {
            ast::ClosureBody::Expr(e) if is_statement(e) => {
                let s = self.stmt(&ast::Stmt {
                    kind: ast::StmtKind::Expr((**e).clone()),
                    span: e.span,
                })?;
                if let Some(t) = declared.filter(|t| **t != Type::Unit) {
                    self.error(Diagnostic::error(
                        format!("mismatched types: this closure must return `{t}`"),
                        e.span,
                    ));
                }
                self.ret = Some(Some(Type::Unit));
                Some(vec![s])
            }
            ast::ClosureBody::Expr(e) => {
                let value = self.expr_with(e, declared)?;
                if let Some(t) = declared.filter(|t| **t != value.ty) {
                    self.error(Diagnostic::error(
                        format!("mismatched types: expected `{t}`, found `{}`", value.ty),
                        value.span,
                    ));
                    return None;
                }
                self.ret = Some(Some(value.ty.clone()));
                let at = value.span;
                Some(vec![if value.ty == Type::Unit {
                    stmt(hir::StmtKind::Expr(value), at)
                } else {
                    stmt(hir::StmtKind::Return(Some(value)), at)
                }])
            }
            ast::ClosureBody::Block(b) => {
                let before = self.diags.len();
                let body = self.stmts(&b.stmts);
                let ret = self.ret.clone().flatten().unwrap_or(Type::Unit);
                if self.diags.len() == before && ret != Type::Unit && !diverges(&body) {
                    self.error(
                        Diagnostic::error(
                            "this closure may finish without returning a value",
                            span,
                        )
                        .with_note(format!("every path must end in `return` of type `{ret}`")),
                    );
                    return None;
                }
                Some(body)
            }
        }
    }

    /// The function `name` used as a value; `None` if there is no such
    /// function.
    pub(crate) fn function_value(&mut self, name: &str, span: Span) -> Option<Option<hir::Expr>> {
        let key = self.resolve_item(name, span);
        let sig = self.fns.get(&key).cloned()?;
        if !sig.ok {
            return Some(None);
        }
        let problem = if sig.generic.is_some() {
            Some("is generic, so it cannot be used as a value")
        } else if sig.is_async {
            Some("is an `async fn`, so it cannot be used as a value")
        } else if sig.params.len() > MAX_PARAMS
            || sig
                .params
                .iter()
                .chain([&sig.ret])
                .any(|t| self.holds_task(t, &mut HashSet::new()))
        {
            Some("cannot be used as a value")
        } else {
            None
        };
        if let Some(p) = problem {
            self.error(Diagnostic::error(format!("`{name}` {p}"), span).with_note(
                if sig.is_async {
                    format!("call it in a closure and wait for it: `|x| await {name}(x)`")
                } else {
                    format!("call it in a closure: `|x| {name}(x)`")
                },
            ));
            return Some(None);
        }
        let ty = Type::Fn(sig.params.clone(), Box::new(sig.ret.clone()));
        let func = match self.function_values.get(&sig.index) {
            Some(&index) => {
                let caller = self.caller();
                self.calls.push((caller, index, span));
                index
            }
            None => match self.reserve(name, span) {
                Some(index) => {
                    self.function_values.insert(sig.index, index);
                    self.calls.push((index, sig.index, span));
                    let args = sig
                        .params
                        .iter()
                        .zip(0..)
                        .map(|(t, slot)| local(slot, t.clone(), span))
                        .collect();
                    let call = hir::Expr {
                        kind: hir::ExprKind::Call {
                            func: sig.index,
                            args,
                        },
                        ty: sig.ret.clone(),
                        span,
                    };
                    let kind = if sig.ret == Type::Unit {
                        hir::StmtKind::Expr(call)
                    } else {
                        hir::StmtKind::Return(Some(call))
                    };
                    let mut params = sig.params.clone();
                    params.push(ty.clone());
                    let at = (index - self.generics.first_synthetic) as usize;
                    self.synthetic[at] = hir::Function {
                        ext: None,
                        name: crate::display_fn(&key),
                        arity: params.len() as u32,
                        local_count: params.len() as u32,
                        names: Vec::new(),
                        params,
                        ret: sig.ret,
                        body: vec![hir::Stmt { kind, span }],
                    };
                    index
                }
                None => 0,
            },
        };
        Some(Some(hir::Expr {
            kind: hir::ExprKind::Closure {
                func,
                captures: Vec::new(),
            },
            ty,
            span,
        }))
    }

    /// `callee(args)` where `callee` is a value.
    pub(crate) fn call_value(
        &mut self,
        callee: hir::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let Type::Fn(params, ret) = callee.ty.clone() else {
            for a in args {
                self.expr(a);
            }
            self.error(Diagnostic::error(
                format!("a value of type `{}` cannot be called", callee.ty),
                callee.span,
            ));
            return None;
        };
        let mut values = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            values.push(self.expr_with(a, params.get(i)));
        }
        if args.len() != params.len() {
            self.error(
                Diagnostic::error(
                    format!(
                        "this function takes {} argument{}, but {} {} supplied",
                        params.len(),
                        if params.len() == 1 { "" } else { "s" },
                        args.len(),
                        if args.len() == 1 { "was" } else { "were" }
                    ),
                    span,
                )
                .with_note(format!("its type is `{}`", callee.ty)),
            );
            return None;
        }
        let values = values.into_iter().collect::<Option<Vec<_>>>()?;
        let mut good = true;
        for (v, t) in values.iter().zip(&params) {
            if v.ty != *t {
                good = false;
                self.error(Diagnostic::error(
                    format!("mismatched types: expected `{t}`, found `{}`", v.ty),
                    v.span,
                ));
            }
        }
        good.then(|| hir::Expr {
            kind: hir::ExprKind::CallValue {
                callee: Box::new(callee),
                args: values,
            },
            ty: *ret,
            span,
        })
    }

    /// Check `e`, which must be a function of `params`; `ret` is what it must
    /// return, when that is known.
    fn function_arg(
        &mut self,
        e: &ast::Expr,
        params: Vec<Type>,
        ret: Option<&Type>,
        name: &str,
    ) -> Option<(hir::Expr, Type)> {
        let f = match &e.kind {
            ast::ExprKind::Closure(c) => {
                let known: Vec<Option<Type>> = params.iter().cloned().map(Some).collect();
                self.closure(c, Some(&known), ret, e.span)?
            }
            _ => self.expr(e)?,
        };
        if let Type::Fn(p, r) = &f.ty {
            if *p == params && ret.is_none_or(|t| *t == **r) {
                let r = (**r).clone();
                return Some((f, r));
            }
        }
        let params: Vec<String> = params.iter().map(Type::to_string).collect();
        let ret = ret.map_or("..".to_string(), Type::to_string);
        self.error(Diagnostic::error(
            format!(
                "mismatched types: `{name}` needs a `fn({}) -> {ret}`, found `{}`",
                params.join(", "),
                f.ty
            ),
            f.span,
        ));
        None
    }

    /// `attempt(|| ..)`
    fn attempt(
        &mut self,
        args: &[ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let [f] = args else {
            self.error(
                Diagnostic::error(
                    format!(
                        "`attempt` takes 1 argument, but {} were supplied",
                        args.len()
                    ),
                    span,
                )
                .with_note("write a function that takes nothing: `attempt(|| ..)`"),
            );
            return None;
        };
        let ret = match expected {
            Some(Type::Result(t, _)) => Some((**t).clone()),
            _ => None,
        };
        let (f, ret) = self.function_arg(f, Vec::new(), ret.as_ref(), "attempt")?;
        if self.holds_task(&ret, &mut HashSet::new()) {
            self.error(Diagnostic::error(
                "`attempt` cannot give a task handle",
                f.span,
            ));
            return None;
        }
        Some(hir::Expr {
            kind: hir::ExprKind::Attempt(Box::new(f)),
            ty: Type::Result(Box::new(ret), Box::new(Type::String)),
            span,
        })
    }

    /// `start_worker(work)`: the function is given by its name, as it runs with
    /// nothing of what is around the call.
    fn start_worker(&mut self, args: &[ast::Expr], span: Span) -> Option<hir::Expr> {
        let link = Type::Socket(brique_types::SocketKind::Worker);
        let named = match args {
            [ast::Expr {
                kind: ast::ExprKind::Ident(name),
                ..
            }] if self.variable_type(name).is_none() => {
                let key = self.resolve_item(name, args[0].span);
                self.fns.get(&key).map(|s| {
                    let fits = s.params == [link.clone()] && s.ret == Type::Unit && !s.is_async;
                    (s.index, fits)
                })
            }
            _ => None,
        };
        let Some((index, true)) = named else {
            self.error(
                Diagnostic::error(
                    "`start_worker` takes the name of a function `fn(Worker)` of the program",
                    span,
                )
                .with_note("write `fn work(link: Worker) { .. }`, then `start_worker(work)`"),
            );
            return None;
        };
        self.workers.push((index, span));
        let function = hir::Expr {
            kind: hir::ExprKind::Int(i64::from(index)),
            ty: Type::Int,
            span,
        };
        Some(hir::Expr {
            kind: hir::ExprKind::IoCall {
                f: brique_types::IoFn::StartWorker,
                args: vec![function],
            },
            ty: Type::Result(Box::new(link), Box::new(Type::String)),
            span,
        })
    }

    /// `map`, `filter`, `fold`, `any` and `all`, written out as a loop.
    pub(crate) fn higher_order(
        &mut self,
        name: &str,
        args: &[ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        if name == "start_worker" {
            return self.start_worker(args, span);
        }
        if name == "attempt" {
            return self.attempt(args, expected, span);
        }
        let wanted = if name == "fold" { 3 } else { 2 };
        if args.len() != wanted {
            for a in args {
                if !matches!(a.kind, ast::ExprKind::Closure(_)) {
                    self.expr(a);
                }
            }
            self.error(
                Diagnostic::error(
                    format!(
                        "`{name}` takes {wanted} arguments, but {} {} supplied",
                        args.len(),
                        if args.len() == 1 { "was" } else { "were" }
                    ),
                    span,
                )
                .with_note(if name == "fold" {
                    "write `fold(list, start, |total, x| ..)`"
                } else {
                    "write a list, then a function: `map(xs, |x| ..)`"
                }),
            );
            return None;
        }
        let same = expected.filter(|t| name == "filter" && matches!(t, Type::List(_)));
        let list = self.expr_with(&args[0], same);
        let start = (name == "fold").then(|| self.expr_with(&args[1], expected));
        let list = list?;
        let Type::List(elem) = list.ty.clone() else {
            self.error(Diagnostic::error(
                format!("`{name}` needs a list, found `{}`", list.ty),
                list.span,
            ));
            return None;
        };
        let elem = *elem;
        let start = match start {
            Some(s) => Some(s?),
            None => None,
        };
        if let Some(s) = start.as_ref().filter(|s| !s.ty.is_value()) {
            self.error(Diagnostic::error(
                "`fold` needs a value to start from",
                s.span,
            ));
            return None;
        }
        let (params, ret) = match (&start, name) {
            (Some(s), _) => (vec![s.ty.clone(), elem.clone()], Some(s.ty.clone())),
            (None, "map" | "sort_by") => (vec![elem.clone()], None),
            _ => (vec![elem.clone()], Some(Type::Bool)),
        };
        // `let xs: List<Float32> = map(..)` says what the function returns
        let hint = match expected {
            Some(Type::List(t)) if name == "map" => Some((**t).clone()),
            _ => None,
        };
        let f_arg = &args[wanted - 1];
        let (f, returned) = match (&hint, &f_arg.kind) {
            (Some(t), ast::ExprKind::Closure(_)) => {
                self.function_arg(f_arg, params, Some(t), name)?
            }
            _ => self.function_arg(f_arg, params, ret.as_ref(), name)?,
        };
        if !returned.is_value() {
            self.error(
                Diagnostic::error("the function given to `map` returns nothing", f.span)
                    .with_note("use a `for` loop to do something with each element"),
            );
            return None;
        }

        let sortable = returned.is_key() || matches!(returned, Type::Float | Type::Float32);
        if name == "sort_by" && !sortable {
            self.error(Diagnostic::error(
                format!(
                    "`sort_by` needs a function that returns a number, String, Char or Bool, found `{returned}`"
                ),
                f.span,
            ));
            return None;
        }

        // let xs = list; let f = f; var out = start; var i = 0;
        // while i < len(xs) [&& more] { .. i += 1; }
        let (xs, func, out, i) = (
            self.hidden_slot(),
            self.hidden_slot(),
            self.hidden_slot(),
            self.hidden_slot(),
        );
        let expr = |kind, ty| hir::Expr { kind, ty, span };
        let stmt = |kind| hir::Stmt { kind, span };
        let binary = |op, a: hir::Expr, b: hir::Expr, ty| {
            expr(
                hir::ExprKind::Binary {
                    op,
                    lhs: Box::new(a),
                    rhs: Box::new(b),
                },
                ty,
            )
        };
        let int = |n| expr(hir::ExprKind::Int(n), Type::Int);
        let bool = |b| expr(hir::ExprKind::Bool(b), Type::Bool);
        let list_ty = list.ty.clone();
        let index = local(i, Type::Int, span);
        let item = expr(
            hir::ExprKind::Index {
                base: Box::new(local(xs, list_ty.clone(), span)),
                index: Box::new(index.clone()),
            },
            elem.clone(),
        );
        let length = expr(
            hir::ExprKind::Len(Box::new(local(xs, list_ty.clone(), span))),
            Type::Int,
        );
        // `first_where` and `position` give an `Option`: `None` until found
        let option = |variant, fields, ty| {
            expr(
                hir::ExprKind::EnumNew {
                    def: OPTION_ENUM,
                    variant,
                    fields,
                },
                ty,
            )
        };
        let returned_ty = returned.clone();
        let (out_ty, init) = match (start, name) {
            (Some(s), _) => (s.ty.clone(), s),
            (None, "map") => {
                let ty = Type::List(Box::new(returned.clone()));
                (ty.clone(), expr(hir::ExprKind::List(Vec::new()), ty))
            }
            (None, "filter") => (
                list_ty.clone(),
                expr(hir::ExprKind::List(Vec::new()), list_ty.clone()),
            ),
            (None, "sort_by") => {
                // the keys, then the list is sorted by them
                let ty = Type::List(Box::new(returned_ty));
                (ty.clone(), expr(hir::ExprKind::List(Vec::new()), ty))
            }
            (None, "count") => (Type::Int, int(0)),
            (None, "first_where" | "position") => {
                let held = if name == "position" {
                    Type::Int
                } else {
                    elem.clone()
                };
                let ty = Type::Option(Box::new(held));
                (ty.clone(), option(1, Vec::new(), ty))
            }
            _ => (Type::Bool, bool(name == "all")),
        };
        let so_far = local(out, out_ty.clone(), span);
        let mut cond = binary(BinaryOp::Lt, index.clone(), length, Type::Bool);
        if matches!(name, "any" | "all") {
            let more = binary(
                BinaryOp::Eq,
                so_far.clone(),
                bool(name == "all"),
                Type::Bool,
            );
            cond = binary(BinaryOp::And, cond, more, Type::Bool);
        }
        if matches!(name, "first_where" | "position") {
            let none = expr(
                hir::ExprKind::IsVariant {
                    base: Box::new(so_far.clone()),
                    variant: 1,
                },
                Type::Bool,
            );
            cond = binary(BinaryOp::And, cond, none, Type::Bool);
        }
        let mut call_args = vec![item.clone()];
        if name == "fold" {
            call_args.insert(0, so_far.clone());
        }
        let call = expr(
            hir::ExprKind::CallValue {
                callee: Box::new(local(func, f.ty.clone(), span)),
                args: call_args,
            },
            returned,
        );
        let when = |cond, slot, value| hir::StmtKind::If {
            cond,
            then_body: vec![stmt(hir::StmtKind::Assign { slot, value })],
            else_body: Vec::new(),
        };
        let step = match name {
            "count" => when(
                call,
                out,
                binary(BinaryOp::Add, so_far.clone(), int(1), Type::Int),
            ),
            "first_where" => when(call, out, option(0, vec![item], out_ty.clone())),
            "position" => when(call, out, option(0, vec![index.clone()], out_ty.clone())),
            "map" | "sort_by" => hir::StmtKind::Push {
                slot: out,
                value: call,
            },
            "filter" => hir::StmtKind::If {
                cond: call,
                then_body: vec![stmt(hir::StmtKind::Push {
                    slot: out,
                    value: item,
                })],
                else_body: Vec::new(),
            },
            _ => hir::StmtKind::Assign {
                slot: out,
                value: call,
            },
        };
        let next = hir::StmtKind::Assign {
            slot: i,
            value: binary(BinaryOp::Add, index, int(1), Type::Int),
        };
        let mut stmts = vec![stmt(hir::StmtKind::Let {
            slot: xs,
            init: list,
        })];
        // the order the arguments are written in
        if name == "fold" {
            stmts.push(stmt(hir::StmtKind::Let { slot: out, init }));
            stmts.push(stmt(hir::StmtKind::Let {
                slot: func,
                init: f,
            }));
        } else {
            stmts.push(stmt(hir::StmtKind::Let {
                slot: func,
                init: f,
            }));
            stmts.push(stmt(hir::StmtKind::Let { slot: out, init }));
        }
        stmts.push(stmt(hir::StmtKind::Let {
            slot: i,
            init: int(0),
        }));
        stmts.push(stmt(hir::StmtKind::While {
            cond,
            body: vec![stmt(step), stmt(next)],
        }));
        let (result, out_ty) = if name == "sort_by" {
            let sorted = hir::ExprKind::ListCall {
                f: brique_types::ListFn::SortBy,
                args: vec![local(xs, list_ty.clone(), span), so_far],
            };
            (expr(sorted, list_ty.clone()), list_ty)
        } else {
            (so_far, out_ty)
        };
        Some(hir::Expr {
            kind: hir::ExprKind::Block {
                stmts,
                result: Box::new(result),
            },
            ty: out_ty,
            span,
        })
    }
}
