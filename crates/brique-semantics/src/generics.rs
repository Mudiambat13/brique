//! Generic functions. A generic body is checked once with its type parameters
//! opaque, so that a mistake is reported where it is written. Then every set of
//! types it is called with gets its own typed copy, and no backend ever sees a
//! type parameter.

use std::collections::{HashMap, HashSet, VecDeque};

use brique_ast as ast;
use brique_diagnostics::{Diagnostic, Span};
use brique_types::Type;

use crate::{display_fn, hir, module_of, Checker, Sig};

/// Most copies of generic functions in one program.
const MAX_INSTANCES: usize = 1_000;
/// Most source text those copies may add up to. Without a bound, a short
/// program could ask the compiler for gigabytes.
const MAX_INSTANCE_TEXT: usize = 4 * 1024 * 1024;
/// Most types named inside one type argument, and the longest its name may be.
const MAX_TYPE_SIZE: usize = 64;
const MAX_TYPE_NAME: usize = 1024;

/// Type names a type parameter cannot take.
const BUILTIN_TYPES: &[&str] = &[
    "Int", "Float", "Float64", "Bool", "String", "Unit", "List", "Map", "Set", "Task", "Result",
    "Option",
];

pub(crate) struct Generic {
    /// Index of the declaration in the function list.
    decl: usize,
    /// Each type parameter with the keys of the traits it asks for.
    params: Vec<(String, Vec<String>)>,
    /// The declaration has errors, so it is never copied.
    broken: bool,
}

#[derive(Default)]
pub(crate) struct Generics {
    list: Vec<Generic>,
    /// Table index of each copy, by function and type arguments.
    instances: HashMap<(usize, Vec<Type>), u32>,
    /// Copies still to be written.
    pending: VecDeque<(usize, Vec<Type>, u32)>,
    /// Source text copied so far.
    text: usize,
    /// The limit on copies was reported.
    full: bool,
    /// Table index of the first function the checker adds itself.
    pub(crate) first_synthetic: u32,
}

/// Number of types named in `ty`, counting no further than `limit`.
fn type_size(ty: &Type, limit: usize) -> usize {
    let mut size = 0;
    let mut todo = vec![ty];
    while let Some(t) = todo.pop() {
        size += 1;
        if size > limit {
            break;
        }
        match t {
            Type::List(t) | Type::Set(t) | Type::Option(t) | Type::Task(t) => todo.push(t),
            Type::Map(k, v) | Type::Result(k, v) => todo.extend([&**k, &**v]),
            Type::Tuple(ts) => todo.extend(ts),
            Type::Fn(ts, r) => {
                todo.extend(ts);
                todo.push(r);
            }
            _ => {}
        }
    }
    size
}

/// How much the type of `e` depends on what is expected of it: a value like
/// `[]` says nothing by itself, and a closure needs its parameter types.
fn needs_context(e: &ast::Expr) -> u8 {
    let empty = match &e.kind {
        ast::ExprKind::List(items) | ast::ExprKind::SetLit(items) => items.is_empty(),
        ast::ExprKind::MapLit(entries) => entries.is_empty(),
        ast::ExprKind::Ident(name) => name == "None",
        ast::ExprKind::Variant { args, .. } => args.is_empty(),
        ast::ExprKind::Call { args, .. } => args.is_empty(),
        ast::ExprKind::Closure(_) => return 2,
        _ => false,
    };
    u8::from(empty)
}

/// The order to check values in when their types teach each other: the ones
/// that cannot be typed alone come last, so that `f([], [1])` works.
pub(crate) fn inference_order<'a>(values: impl Iterator<Item = &'a ast::Expr>) -> Vec<usize> {
    let mut order: Vec<(u8, usize)> = values
        .enumerate()
        .map(|(i, e)| (needs_context(e), i))
        .collect();
    order.sort_unstable();
    order.into_iter().map(|(_, i)| i).collect()
}

/// A name cut short when the types in it are long.
pub(crate) fn cut(name: &str) -> String {
    match name.char_indices().nth(80) {
        Some((end, _)) => format!("{}..>", &name[..end]),
        None => name.to_string(),
    }
}

/// `name<Int, String>`.
fn instance_name(key: &str, types: &[Type]) -> String {
    let types: Vec<String> = types.iter().map(Type::to_string).collect();
    cut(&format!("{}<{}>", display_fn(key), types.join(", ")))
}

impl Checker {
    /// Too big to be a type argument.
    pub(crate) fn too_large(&self, ty: &Type) -> bool {
        type_size(ty, MAX_TYPE_SIZE) > MAX_TYPE_SIZE || ty.to_string().len() > MAX_TYPE_NAME
    }

    fn mentions_param(&self, ty: &Type) -> bool {
        match ty {
            Type::Param(_) => true,
            Type::List(t) | Type::Set(t) | Type::Option(t) | Type::Task(t) => {
                self.mentions_param(t)
            }
            Type::Map(k, v) | Type::Result(k, v) => {
                self.mentions_param(k) || self.mentions_param(v)
            }
            Type::Tuple(ts) => ts.iter().any(|t| self.mentions_param(t)),
            Type::Fn(ts, r) => ts.iter().any(|t| self.mentions_param(t)) || self.mentions_param(r),
            Type::Struct(n) | Type::Enum(n) => self
                .types
                .made
                .get(n)
                .is_some_and(|m| m.args.iter().any(|a| self.mentions_param(a))),
            _ => false,
        }
    }

    /// Is the type parameter `name` only where `Unit` can be: in a `Result`, or as
    /// what a function gives?
    fn unit_fits(&self, ty: &Type, name: &str) -> bool {
        let is_it = |t: &Type| matches!(t, Type::Param(p) if p == name);
        let side = |t: &Type| is_it(t) || self.unit_fits(t, name);
        match ty {
            Type::Param(_) => !is_it(ty),
            Type::Result(ok, err) => side(ok) && side(err),
            Type::Fn(params, ret) => params.iter().all(|p| self.unit_fits(p, name)) && side(ret),
            Type::List(t) | Type::Set(t) | Type::Task(t) | Type::Option(t) => {
                self.unit_fits(t, name)
            }
            Type::Map(k, v) => self.unit_fits(k, name) && self.unit_fits(v, name),
            Type::Tuple(all) => all.iter().all(|t| self.unit_fits(t, name)),
            Type::Struct(n) | Type::Enum(n) => {
                let made = self.types.made.get(n);
                made.is_none_or(|m| m.args.iter().all(|t| !is_it(t) && self.unit_fits(t, name)))
            }
            _ => true,
        }
    }

    /// Fill the type parameters of `pattern` with `types`; `None` while one of
    /// them is still unknown.
    pub(crate) fn substitute(
        &mut self,
        pattern: &Type,
        types: &HashMap<String, Type>,
        span: Span,
    ) -> Option<Type> {
        if !self.mentions_param(pattern) {
            return Some(pattern.clone());
        }
        let one = |c: &mut Self, t: &Type| c.substitute(t, types, span).map(Box::new);
        Some(match pattern {
            Type::Param(p) => types.get(p)?.clone(),
            Type::List(t) => Type::List(one(self, t)?),
            Type::Set(t) => Type::Set(one(self, t)?),
            Type::Option(t) => Type::Option(one(self, t)?),
            Type::Task(t) => Type::Task(one(self, t)?),
            Type::Map(k, v) => Type::Map(one(self, k)?, one(self, v)?),
            Type::Result(k, v) => Type::Result(one(self, k)?, one(self, v)?),
            Type::Fn(ts, r) => Type::Fn(
                ts.iter()
                    .map(|t| self.substitute(t, types, span))
                    .collect::<Option<_>>()?,
                one(self, r)?,
            ),
            Type::Tuple(ts) => Type::Tuple(
                ts.iter()
                    .map(|t| self.substitute(t, types, span))
                    .collect::<Option<_>>()?,
            ),
            Type::Struct(n) | Type::Enum(n) => {
                let made = &self.types.made[n];
                let (base, args) = (made.base.clone(), made.args.clone());
                let args = args
                    .iter()
                    .map(|a| self.substitute(a, types, span))
                    .collect::<Option<_>>()?;
                self.instantiate(&base, args, span)?
            }
            other => other.clone(),
        })
    }

    /// Learn the type parameters of `pattern` from the type `actual`. `false`
    /// if the two cannot be the same type.
    pub(crate) fn unify(
        &self,
        pattern: &Type,
        actual: &Type,
        types: &mut HashMap<String, Type>,
    ) -> bool {
        match (pattern, actual) {
            (Type::Param(p), _) => match types.get(p) {
                Some(known) => known == actual,
                None => {
                    types.insert(p.clone(), actual.clone());
                    true
                }
            },
            (Type::List(a), Type::List(b))
            | (Type::Set(a), Type::Set(b))
            | (Type::Option(a), Type::Option(b))
            | (Type::Task(a), Type::Task(b)) => self.unify(a, b, types),
            (Type::Map(k, v), Type::Map(l, w)) | (Type::Result(k, v), Type::Result(l, w)) => {
                self.unify(k, l, types) && self.unify(v, w, types)
            }
            (Type::Fn(a, r), Type::Fn(b, q)) if a.len() == b.len() => {
                a.iter().zip(b).all(|(a, b)| self.unify(a, b, types)) && self.unify(r, q, types)
            }
            (Type::Tuple(a), Type::Tuple(b)) if a.len() == b.len() => {
                a.iter().zip(b).all(|(a, b)| self.unify(a, b, types))
            }
            (Type::Struct(a), Type::Struct(b)) | (Type::Enum(a), Type::Enum(b))
                if self.mentions_param(pattern) =>
            {
                match (self.types.made.get(a), self.types.made.get(b)) {
                    (Some(x), Some(y)) if x.base == y.base => x
                        .args
                        .iter()
                        .zip(&y.args)
                        .all(|(a, b)| self.unify(a, b, types)),
                    _ => false,
                }
            }
            _ => pattern == actual,
        }
    }

    /// Check the value `e` given where `pattern` is declared. Returns it and
    /// whether its type fits what has been learnt so far.
    pub(crate) fn infer_value(
        &mut self,
        e: &ast::Expr,
        pattern: &Type,
        known: &mut HashMap<String, Type>,
        hint: &HashMap<String, Type>,
    ) -> Option<(hir::Expr, bool)> {
        let mut guess = hint.clone();
        guess.extend(known.iter().map(|(k, v)| (k.clone(), v.clone())));
        let value = match (&e.kind, pattern) {
            // what is known of its type is enough to check a closure
            (ast::ExprKind::Closure(c), Type::Fn(params, ret)) => {
                let params: Vec<Option<Type>> = params
                    .iter()
                    .map(|p| self.substitute(p, &guess, e.span))
                    .collect();
                let ret = self.substitute(ret, &guess, e.span);
                self.closure(c, Some(&params), ret.as_ref(), e.span)?
            }
            _ => {
                let want = self.substitute(pattern, &guess, e.span);
                self.expr_with(e, want.as_ref())?
            }
        };
        let fits = self.unify(pattern, &value.ty, known);
        Some((value, fits))
    }

    /// `pattern` with what is known filled in, for an error message.
    pub(crate) fn shown(
        &mut self,
        pattern: &Type,
        known: &HashMap<String, Type>,
        span: Span,
    ) -> Type {
        self.substitute(pattern, known, span)
            .unwrap_or_else(|| pattern.clone())
    }

    /// The type of each parameter in `names`, once every value has been seen.
    /// `place` is where they are needed, as in "call of `f`", and `maybe_unit`
    /// has those that stand where there can be nothing.
    pub(crate) fn inferred(
        &mut self,
        names: &[String],
        known: &HashMap<String, Type>,
        hint: &HashMap<String, Type>,
        place: &str,
        maybe_unit: &[String],
        span: Span,
    ) -> Option<Vec<Type>> {
        let mut types = Vec::with_capacity(names.len());
        for param in names {
            let Some(ty) = known.get(param).or_else(|| hint.get(param)).cloned() else {
                self.error(
                    Diagnostic::error(
                        format!("cannot tell which type `{param}` is in this {place}"),
                        span,
                    )
                    .with_note("give the result a type, as in `let x: List<Int> = ..`"),
                );
                return None;
            };
            if ty == Type::Unit && !maybe_unit.contains(param) {
                self.error(Diagnostic::error(
                    format!("`{param}` cannot be `Unit`"),
                    span,
                ));
                return None;
            }
            if self.too_large(&ty) {
                self.error(
                    Diagnostic::error(format!("the type given to `{param}` is too large"), span)
                        .with_note(
                            "a generic function that calls itself with a bigger type never ends",
                        ),
                );
                return None;
            }
            types.push(ty);
        }
        Some(types)
    }

    /// Check the `<..>` of `f`, the declaration at `decl`, and make its type
    /// parameters known while the signature is read. Returns the number of the
    /// generic function and whether the parameters were all valid.
    pub(crate) fn declare_generic(&mut self, decl: usize, f: &ast::FnDecl) -> (usize, bool) {
        let mut ok = true;
        let mut params: Vec<(String, Vec<String>)> = Vec::new();
        let mut seen = HashSet::new();
        for p in &f.type_params {
            let name = &p.name.name;
            if !seen.insert(name) {
                self.error(Diagnostic::error(
                    format!("type parameter `{name}` is declared more than once"),
                    p.name.span,
                ));
                ok = false;
                continue;
            }
            if self.is_type_name(name) {
                self.error(Diagnostic::error(
                    format!("`{name}` is already a type: give the type parameter another name"),
                    p.name.span,
                ));
                ok = false;
                continue;
            }
            let mut bounds = Vec::new();
            for b in &p.bounds {
                let key = self.resolve_item(&b.name, b.span);
                if !self.traits.contains_key(&key) {
                    self.error(Diagnostic::error(
                        format!("there is no trait named `{}`", b.name),
                        b.span,
                    ));
                    ok = false;
                } else if bounds.contains(&key) {
                    self.error(Diagnostic::error(
                        format!("trait `{}` is listed twice", b.name),
                        b.span,
                    ));
                    ok = false;
                } else {
                    bounds.push(key);
                }
            }
            params.push((name.clone(), bounds));
        }
        self.type_params = params
            .iter()
            .map(|(n, _)| (n.clone(), Type::Param(n.clone())))
            .collect();
        self.generics.list.push(Generic {
            decl,
            params,
            broken: false,
        });
        (self.generics.list.len() - 1, ok)
    }

    /// Every type parameter must be learnt from a call, so it has to appear in
    /// the signature.
    pub(crate) fn check_params_used(&mut self, f: &ast::FnDecl, sig: &[Type], ret: &Type) -> bool {
        let mut used = HashSet::new();
        let mut todo: Vec<&Type> = sig.iter().chain([ret]).collect();
        while let Some(t) = todo.pop() {
            match t {
                Type::Param(p) => {
                    used.insert(p.clone());
                }
                Type::List(t) | Type::Set(t) | Type::Option(t) | Type::Task(t) => todo.push(t),
                Type::Map(k, v) | Type::Result(k, v) => todo.extend([&**k, &**v]),
                Type::Tuple(ts) => todo.extend(ts),
                Type::Fn(ts, r) => {
                    todo.extend(ts);
                    todo.push(r);
                }
                Type::Struct(n) | Type::Enum(n) => {
                    todo.extend(self.types.made.get(n).into_iter().flat_map(|m| &m.args));
                }
                _ => {}
            }
        }
        let mut ok = true;
        for p in &f.type_params {
            if !used.contains(p.name.name.as_str()) {
                self.error(Diagnostic::error(
                    format!(
                        "type parameter `{}` appears in no parameter or return type",
                        p.name.name
                    ),
                    p.name.span,
                ));
                ok = false;
            }
        }
        ok
    }

    /// Is `name` the name of a type declared anywhere? A type parameter must
    /// not take it: `Pair<T>` has to mean one thing only.
    pub(crate) fn is_type_name(&self, name: &str) -> bool {
        BUILTIN_TYPES.contains(&name)
            || Type::is_planned(name)
            || self
                .struct_list
                .iter()
                .chain(&self.enum_list)
                .chain(&self.trait_list)
                .chain(self.types.templates.keys())
                .any(|key| crate::short_name(key) == name)
    }

    /// Does `ty` offer the methods of the trait `key`?
    fn implements(&self, ty: &Type, key: &str) -> bool {
        match ty {
            Type::Struct(n) | Type::Enum(n) => self.traits[key].impls.iter().any(|t| t == n),
            Type::Trait(n) => n == key,
            Type::Param(p) => self
                .bounds
                .get(p)
                .is_some_and(|b| b.iter().any(|t| t == key)),
            _ => false,
        }
    }

    /// The trait method `name` that the bounds of `param` provide.
    pub(crate) fn bound_method(&mut self, param: &str, name: &ast::Ident) -> Option<(String, Sig)> {
        let mut found: Vec<String> = Vec::new();
        for key in self.bounds.get(param).into_iter().flatten() {
            let fkey = format!("{key}.{}", name.name);
            if self.fns.contains_key(&fkey) {
                found.push(fkey);
            }
        }
        match found.as_slice() {
            [fkey] => {
                let sig = self.fns[fkey].clone();
                Some((fkey.clone(), sig))
            }
            [] => {
                self.error(
                    Diagnostic::error(
                        format!("`{param}` has no method `{}`", name.name),
                        name.span,
                    )
                    .with_note(format!(
                        "only the methods of its bounds can be used: write `<{param}: Trait>`"
                    )),
                );
                None
            }
            _ => {
                self.error(Diagnostic::error(
                    format!(
                        "more than one bound of `{param}` has a method `{}`",
                        name.name
                    ),
                    name.span,
                ));
                None
            }
        }
    }

    /// A call of the generic function `sig`: work out its type arguments from
    /// the arguments (and, failing that, from the type the context wants).
    pub(crate) fn generic_call(
        &mut self,
        name: &str,
        sig: &Sig,
        receiver: Option<hir::Expr>,
        args: &[ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Option<hir::Expr> {
        let g = sig.generic?;
        let skip = usize::from(receiver.is_some());
        let wanted = sig.params.len().saturating_sub(skip);
        if !sig.ok || args.len() != wanted {
            for a in args {
                self.expr(a);
            }
            if sig.ok {
                let plural = if wanted == 1 { "" } else { "s" };
                self.error(Diagnostic::error(
                    format!(
                        "function `{name}` takes {wanted} argument{plural}, but {} {} supplied",
                        args.len(),
                        if args.len() == 1 { "was" } else { "were" }
                    ),
                    span,
                ));
            }
            return None;
        }

        // What the context expects only guides: the arguments decide.
        let mut hint = HashMap::new();
        let expected = match (sig.is_async, expected) {
            (true, Some(Type::Task(t))) => Some(&**t),
            (true, _) => None,
            (false, t) => t,
        };
        if let Some(t) = expected {
            self.unify(&sig.ret, t, &mut hint);
        }
        let mut known = HashMap::new();
        let mut good = true;
        if let Some(r) = &receiver {
            self.unify(&sig.params[0], &r.ty, &mut known);
        }
        let mut values: Vec<Option<hir::Expr>> = args.iter().map(|_| None).collect();
        for i in inference_order(args.iter()) {
            let (a, pattern) = (&args[i], &sig.params[skip + i]);
            match self.infer_value(a, pattern, &mut known, &hint) {
                Some((value, true)) => values[i] = Some(value),
                Some((value, false)) => {
                    let shown = self.shown(pattern, &known, value.span);
                    self.error(
                        Diagnostic::error(
                            format!("mismatched types: expected `{shown}`, found `{}`", value.ty),
                            value.span,
                        )
                        .with_note(format!("in argument {} of the call to `{name}`", i + 1)),
                    );
                    good = false;
                }
                None => good = false,
            }
        }
        if !good {
            return None;
        }
        let mut hir_args: Vec<hir::Expr> = receiver.into_iter().collect();
        hir_args.extend(values.into_iter().flatten());

        let params = self.generics.list[g].params.clone();
        let names: Vec<String> = params.iter().map(|(p, _)| p.clone()).collect();
        let place = format!("call of `{name}`");
        let fits = |p: &&String| {
            let mut parts = sig.params.iter().chain([&sig.ret]);
            parts.all(|t| self.unit_fits(t, p))
        };
        let maybe_unit: Vec<String> = names.iter().filter(fits).cloned().collect();
        let types = self.inferred(&names, &known, &hint, &place, &maybe_unit, span)?;
        for ((param, bounds), ty) in params.iter().zip(&types) {
            if self.holds_task(ty, &mut HashSet::new()) {
                self.error(Diagnostic::error(
                    format!(
                        "`{param}` cannot be `{ty}`: a type parameter cannot hold task handles"
                    ),
                    span,
                ));
                return None;
            }
            for key in bounds {
                if !self.implements(ty, key) {
                    self.error(
                        Diagnostic::error(format!("`{ty}` does not implement `{key}`"), span)
                            .with_note(format!("`{name}` requires `{param}: {key}`")),
                    );
                    return None;
                }
            }
        }
        let by_name: HashMap<String, Type> = params
            .iter()
            .map(|(p, _)| p.clone())
            .zip(types.iter().cloned())
            .collect();
        let ret = self.substitute(&sig.ret, &by_name, span)?;

        // In the check of a generic body itself, nothing is copied.
        let index = if self.bounds.is_empty() {
            let index = self.instance(g, types, span)?;
            let caller = if self.ret.is_some() { self.cur_fn } else { 0 };
            self.calls.push((caller, index, span));
            index
        } else {
            0
        };
        let (kind, ty) = if sig.is_async {
            (
                hir::ExprKind::Spawn {
                    func: index,
                    args: hir_args,
                },
                Type::Task(Box::new(ret)),
            )
        } else {
            (
                hir::ExprKind::Call {
                    func: index,
                    args: hir_args,
                },
                ret,
            )
        };
        Some(hir::Expr { kind, ty, span })
    }

    /// The table index of the copy of generic function `g` for `types`.
    fn instance(&mut self, g: usize, types: Vec<Type>, span: Span) -> Option<u32> {
        let key = (g, types);
        if let Some(&index) = self.generics.instances.get(&key) {
            return Some(index);
        }
        let decl = self.generics.list[g].decl;
        let size = self.decl_sizes[decl];
        if self.generics.instances.len() >= MAX_INSTANCES
            || self.generics.text + size > MAX_INSTANCE_TEXT
        {
            if !self.generics.full {
                self.generics.full = true;
                self.error(
                    Diagnostic::error(
                        "generic functions are used with too many different types",
                        span,
                    )
                    .with_note(
                        "a generic function that calls itself with a bigger type never ends",
                    ),
                );
            }
            return None;
        }
        self.generics.text += size;
        let index = self.generics.first_synthetic + self.synthetic.len() as u32;
        let name = instance_name(&self.decl_names[decl], &key.1);
        self.synthetic.push(hir::Function {
            ext: None,
            name: name.clone(),
            arity: 0,
            params: Vec::new(),
            local_count: 0,
            names: Vec::new(),
            ret: Type::Unit,
            body: Vec::new(),
        });
        self.synthetic_names.insert(index, name);
        self.generics.pending.push_back((g, key.1.clone(), index));
        self.generics.instances.insert(key, index);
        Some(index)
    }

    /// Check each generic body on its own, then write the copies that calls
    /// asked for (which may ask for more).
    pub(crate) fn check_generics(&mut self, funcs: &[ast::FnDecl]) {
        for g in 0..self.generics.list.len() {
            let decl = self.generics.list[g].decl;
            let Some(sig) = self.decl_sigs[decl].clone().filter(|s| s.ok) else {
                self.generics.list[g].broken = true;
                continue;
            };
            let params = self.generics.list[g].params.clone();
            self.type_params = params
                .iter()
                .map(|(n, _)| (n.clone(), Type::Param(n.clone())))
                .collect();
            self.bounds = params.into_iter().collect();
            let (errors, calls, uses) =
                (self.diags.len(), self.calls.len(), self.global_uses.len());
            self.function_body(&funcs[decl], sig);
            self.calls.truncate(calls);
            self.global_uses.truncate(uses);
            self.generics.list[g].broken = self.diags.len() != errors;
        }
        self.bounds.clear();

        while let Some((g, types, index)) = self.generics.pending.pop_front() {
            let generic = &self.generics.list[g];
            if generic.broken {
                continue;
            }
            let decl = generic.decl;
            let by_name: HashMap<String, Type> = generic
                .params
                .iter()
                .map(|(p, _)| p.clone())
                .zip(types.iter().cloned())
                .collect();
            let Some(mut sig) = self.decl_sigs[decl].clone() else {
                continue;
            };
            let span = funcs[decl].name.span;
            let params: Option<Vec<Type>> = sig
                .params
                .iter()
                .map(|t| self.substitute(t, &by_name, span))
                .collect();
            let (Some(params), Some(ret)) = (params, self.substitute(&sig.ret, &by_name, span))
            else {
                continue;
            };
            sig.params = params;
            sig.ret = ret;
            sig.index = index;
            self.type_params = by_name;
            self.cur_mod = module_of(&funcs[decl].name.name).to_string();
            let (errors, warnings) = (self.diags.len(), self.warnings.len());
            let built = self.function_body(&funcs[decl], sig);
            // Warnings were given once, by the check of the generic body.
            self.warnings.truncate(warnings);
            let name = instance_name(&funcs[decl].name.name, &types);
            for d in &mut self.diags[errors..] {
                d.notes.push(format!("while building `{name}`"));
            }
            if let Some(mut function) = built {
                function.name = name;
                let at = (index - self.generics.first_synthetic) as usize;
                self.synthetic[at] = function;
            }
        }
        self.type_params.clear();
    }
}
