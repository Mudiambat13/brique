//! Which declaration each name of a program refers to.
//!
//! The syntax tree is walked with the same scopes as the type checker, whose
//! types (see `brique_compiler::analyze`) tell what a field or a method belongs
//! to. It works on programs with errors: names that lead nowhere are left out.

use std::collections::HashMap;

use brique_ast::{
    Block, ClosureBody, ConstDecl, Else, Expr, ExprKind, FnDecl, Ident, InterpPart, PatKind,
    Pattern, Program, Stmt, StmtKind, TypeParam, TypeRef,
};
use brique_compiler::Analysis;
use brique_diagnostics::{SourceFile, Span};
use brique_types::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Function,
    Method,
    Constant,
    Struct,
    Enum,
    Trait,
    Field,
    Variant,
}

/// Something declared outside function bodies.
#[derive(Debug)]
pub struct Item {
    pub kind: ItemKind,
    /// The name as it is written where it is declared.
    pub name: String,
    pub name_span: Span,
    /// The whole declaration.
    pub span: Span,
    /// The declaration without a function body, to show.
    pub signature: String,
    pub public: bool,
    pub module: String,
    /// Key of the type or trait it belongs to.
    pub owner: Option<String>,
    /// Takes `self`.
    pub takes_self: bool,
    /// Written in C.
    pub foreign: bool,
    /// The type it gives: of a field, or the result of a function.
    gives: Option<TypeRef>,
}

/// A variable, a parameter or a constant of a block.
#[derive(Debug)]
pub struct Local {
    pub name: String,
    pub span: Span,
    /// Where it can be used.
    pub scope: Span,
    /// `let`, `var`, `const`, or nothing.
    pub keyword: &'static str,
    pub ty: Option<String>,
    key: Option<String>,
    callable: bool,
    /// A top-level variable, which functions of the entry file see too.
    shared: bool,
}

impl Local {
    pub fn is_shared(&self) -> bool {
        self.shared
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Item(usize),
    Local(usize),
    /// A file of the program, by its position in `SourceFile::parts`.
    Module(usize),
    Builtin,
}

#[derive(Default)]
pub struct Index {
    pub items: Vec<Item>,
    pub locals: Vec<Local>,
    pub uses: Vec<(Span, Target)>,
    /// For each `value.name`, where the name is, and the key of the type of the
    /// value, or its type when it is not declared by the program.
    pub members: Vec<(Span, Member)>,
    /// By key: `geo::Point`, `geo::Point.area`, `geo::Point.x` (fields apart).
    by_key: HashMap<String, usize>,
    fields: HashMap<String, usize>,
    /// The traits each type implements, by key.
    implements: HashMap<String, Vec<String>>,
    /// Module leading to each alias, by `(module, alias)`.
    imports: HashMap<(String, String), String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Member {
    /// A struct, an enum or a trait.
    Of(String),
    /// A type parameter with these traits.
    Bounded(Vec<String>),
    /// This many values.
    Tuple(Vec<String>),
    Other,
}

fn plain(key: &str) -> &str {
    key.split('<').next().unwrap_or(key)
}

fn last(name: &str) -> &str {
    let name = name.rsplit("::").next().unwrap_or(name);
    name.rsplit('.').next().unwrap_or(name)
}

fn module_of(key: &str) -> &str {
    plain(key).rsplit_once("::").map_or("", |(m, _)| m)
}

fn in_module(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.to_string()
    } else {
        format!("{module}::{name}")
    }
}

/// The type an expression of type `ty` offers fields and methods of.
fn key_of(ty: &Type) -> Option<String> {
    match ty {
        Type::Struct(k) | Type::Enum(k) | Type::Trait(k) => Some(plain(k).to_string()),
        _ => None,
    }
}

impl Index {
    pub fn new(file: &SourceFile, analysis: &Analysis) -> Index {
        let mut index = Index::default();
        let program = &analysis.program;
        for i in &program.imports {
            let key = (i.module.clone(), i.alias().to_string());
            index.imports.entry(key).or_insert_with(|| i.target());
        }
        index.collect(file, program);
        let mut w = Walker {
            index,
            file,
            types: &analysis.types,
            scopes: Vec::new(),
            top: HashMap::new(),
            module: String::new(),
            bounds: HashMap::new(),
        };
        w.program(program);
        w.index
    }

    pub fn item(&self, key: &str) -> Option<&Item> {
        self.by_key.get(key).map(|i| &self.items[*i])
    }

    /// The module that `alias` leads to in `module`.
    pub fn imported(&self, module: &str, alias: &str) -> Option<&str> {
        self.imports
            .get(&(module.to_string(), alias.to_string()))
            .map(String::as_str)
    }

    pub fn aliases<'a>(&'a self, module: &'a str) -> impl Iterator<Item = &'a str> {
        self.imports
            .keys()
            .filter(move |(m, _)| m == module)
            .map(|(_, a)| a.as_str())
    }

    /// The key of the type or trait written `name` in `module`.
    pub fn type_key(&self, module: &str, name: &str) -> Option<String> {
        let key = match name.split_once("::") {
            Some((alias, rest)) => format!("{}::{rest}", self.imported(module, alias)?),
            None => in_module(module, name),
        };
        let kind = self.item(&key)?.kind;
        matches!(kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Trait).then_some(key)
    }

    fn method(&self, key: &str, name: &str) -> Option<usize> {
        let of = |k: &String| self.by_key.get(&format!("{k}.{name}")).copied();
        of(&key.to_string()).or_else(|| self.implements.get(key)?.iter().find_map(of))
    }

    /// Each type with the traits it implements, by key.
    pub fn implemented(&self) -> impl Iterator<Item = (&str, &Vec<String>)> {
        self.implements.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Fields, and functions with or without `self`, of a type.
    pub fn members_of(&self, key: &str) -> Vec<&Item> {
        let mut found: Vec<&Item> = Vec::new();
        let traits = self.implements.get(key).into_iter().flatten();
        for owner in std::iter::once(key).chain(traits.map(String::as_str)) {
            for item in &self.items {
                if item.owner.as_deref() == Some(owner)
                    && !found
                        .iter()
                        .any(|f| f.name == item.name && f.kind == item.kind)
                {
                    found.push(item);
                }
            }
        }
        found
    }

    /// What is at `offset`: the smallest name that covers it.
    pub fn at(&self, offset: usize) -> Option<(Span, Target)> {
        let covers = |s: &Span| s.start <= offset && offset <= s.end && s.start < s.end;
        let uses = self.uses.iter().copied();
        let items = self.items.iter().enumerate();
        let locals = self.locals.iter().enumerate();
        uses.chain(items.map(|(i, x)| (x.name_span, Target::Item(i))))
            .chain(locals.map(|(i, x)| (x.span, Target::Local(i))))
            .filter(|(s, _)| covers(s))
            .min_by_key(|(s, _)| s.end - s.start)
    }

    /// The variables that can be used at `offset`, innermost first.
    pub fn visible(&self, offset: usize, module: &str) -> Vec<&Local> {
        let mut found: Vec<&Local> = self
            .locals
            .iter()
            .filter(|l| {
                (l.scope.start <= offset && offset <= l.scope.end)
                    || (l.shared && module.is_empty() && self.in_function(offset))
            })
            .collect();
        found.sort_by_key(|l| std::cmp::Reverse((!l.shared, l.span.start)));
        let mut names = std::collections::HashSet::new();
        found.retain(|l| names.insert(l.name.as_str()));
        found
    }

    fn in_function(&self, offset: usize) -> bool {
        self.items.iter().any(|i| {
            matches!(i.kind, ItemKind::Function | ItemKind::Method)
                && i.span.start <= offset
                && offset <= i.span.end
        })
    }

    fn add(&mut self, key: String, item: Item) {
        let map = if item.kind == ItemKind::Field {
            &mut self.fields
        } else {
            &mut self.by_key
        };
        map.entry(key).or_insert(self.items.len());
        self.items.push(item);
    }

    fn collect(&mut self, file: &SourceFile, program: &Program) {
        let text = file.text();
        let slice = |a: usize, b: usize| -> String {
            let s = text.get(a..b).unwrap_or("");
            // continuation lines of a method are indented with it
            let line = text[..a].rfind('\n').map_or(0, |i| i + 1);
            let indent = &text[line..a];
            let indent = &indent[..indent.len() - indent.trim_start().len()];
            s.trim_end()
                .replace('\r', "")
                .replace(&format!("\n{indent}"), "\n")
        };
        let base = |kind, key: &str, name: Span, span: Span, public| Item {
            kind,
            name: last(plain(key)).to_string(),
            name_span: name,
            span,
            signature: String::new(),
            public,
            module: module_of(key).to_string(),
            owner: None,
            takes_self: false,
            foreign: false,
            gives: None,
        };
        let function = |f: &FnDecl| {
            let key = &f.name.name;
            let owner = key.rsplit_once('.').map(|(o, _)| o.to_string());
            let kind = if owner.is_some() {
                ItemKind::Method
            } else {
                ItemKind::Function
            };
            let has_body = f.body.span.start > f.span.start && f.body.span.end > f.body.span.start;
            let end = if has_body {
                f.body.span.start
            } else {
                f.span.end
            };
            let signature = slice(f.span.start, end);
            Item {
                signature: signature
                    .trim_end_matches([';', '{'])
                    .trim_end()
                    .to_string(),
                owner,
                takes_self: f.params.first().is_some_and(|p| p.name.name == "self"),
                gives: f.ret.clone(),
                foreign: f.ext.is_some(),
                ..base(kind, key, f.name.span, f.span, f.public)
            }
        };
        for d in &program.structs {
            let key = &d.name.name;
            let item = Item {
                signature: slice(d.span.start, d.span.end),
                ..base(ItemKind::Struct, key, d.name.span, d.span, d.public)
            };
            self.add(key.clone(), item);
            for f in &d.fields {
                let span = f.name.span.merge(f.ty.span);
                let item = Item {
                    name: f.name.name.clone(),
                    module: module_of(key).to_string(),
                    signature: slice(span.start, span.end),
                    owner: Some(key.clone()),
                    gives: Some(f.ty.clone()),
                    ..base(ItemKind::Field, key, f.name.span, span, true)
                };
                self.add(format!("{key}.{}", f.name.name), item);
            }
        }
        for d in &program.enums {
            let key = &d.name.name;
            let item = Item {
                signature: slice(d.span.start, d.span.end),
                ..base(ItemKind::Enum, key, d.name.span, d.span, d.public)
            };
            self.add(key.clone(), item);
            for v in &d.variants {
                let payload: Vec<String> = v
                    .payload
                    .iter()
                    .map(|t| slice(t.span.start, t.span.end))
                    .collect();
                let mut signature = format!("{}::{}", last(key), v.name.name);
                if !payload.is_empty() {
                    signature.push_str(&format!("({})", payload.join(", ")));
                }
                let item = Item {
                    name: v.name.name.clone(),
                    signature,
                    owner: Some(key.clone()),
                    ..base(ItemKind::Variant, key, v.name.span, v.name.span, true)
                };
                self.add(format!("{key}.{}", v.name.name), item);
            }
        }
        for d in &program.traits {
            let key = &d.name.name;
            let item = Item {
                signature: slice(d.span.start, d.span.end),
                ..base(ItemKind::Trait, key, d.name.span, d.span, d.public)
            };
            self.add(key.clone(), item);
            for m in &d.methods {
                let mut item = function(&m.decl);
                item.public = d.public;
                self.add(m.decl.name.name.clone(), item);
            }
        }
        for f in &program.funcs {
            self.add(f.name.name.clone(), function(f));
        }
        for d in &program.consts {
            let item = Item {
                signature: slice(d.span.start, d.span.end)
                    .trim_end_matches(';')
                    .to_string(),
                ..base(
                    ItemKind::Constant,
                    &d.name.name,
                    d.name.span,
                    d.span,
                    d.public,
                )
            };
            self.add(d.name.name.clone(), item);
        }
        for i in &program.impls {
            if let Some(t) = self.type_key(&i.module, &i.trait_name.name) {
                let of = in_module(&i.module, &i.owner.name);
                self.implements.entry(of).or_default().push(t);
            }
            for m in &i.methods {
                self.add(m.name.name.clone(), function(m));
            }
        }
    }
}

struct Walker<'a> {
    index: Index,
    file: &'a SourceFile,
    types: &'a brique_semantics::TypeTable,
    scopes: Vec<HashMap<String, usize>>,
    /// Top-level variables, for functions of the entry file.
    top: HashMap<String, usize>,
    module: String,
    /// Traits of the type parameters of the function.
    bounds: HashMap<String, Vec<String>>,
}

impl Walker<'_> {
    fn program(&mut self, p: &Program) {
        for i in &p.imports {
            self.module = i.module.clone();
            self.module_use(i.span, &i.target());
        }
        self.module.clear();
        let end = self.file.parts().first().map_or(0, |p| p.end);
        self.scopes = vec![HashMap::new()];
        for s in &p.stmts {
            self.stmt(s, end);
        }
        self.top = self.scopes.pop().unwrap_or_default();
        self.scopes.clear();
        for i in self.top.values() {
            self.index.locals[*i].shared = true;
        }
        for d in &p.structs {
            self.enter_item(&d.name.name, &d.type_params);
            for f in &d.fields {
                self.type_ref(&f.ty);
            }
        }
        for d in &p.enums {
            self.enter_item(&d.name.name, &d.type_params);
            for t in d.variants.iter().flat_map(|v| &v.payload) {
                self.type_ref(t);
            }
        }
        for d in &p.consts {
            self.enter_item(&d.name.name, &[]);
            self.constant(d);
        }
        for d in &p.traits {
            for m in &d.methods {
                self.function(&m.decl);
            }
        }
        for i in &p.impls {
            self.module = i.module.clone();
            self.bounds.clear();
            self.type_use(&i.trait_name);
            self.type_use(&i.owner);
            for m in &i.methods {
                self.function(m);
            }
        }
        for f in &p.funcs {
            self.function(f);
        }
    }

    fn enter_item(&mut self, key: &str, params: &[TypeParam]) {
        self.module = module_of(key).to_string();
        self.bounds.clear();
        for p in params {
            let traits = p
                .bounds
                .iter()
                .filter_map(|b| {
                    self.type_use(b);
                    self.index.type_key(&self.module, &b.name)
                })
                .collect();
            self.bounds.insert(p.name.name.clone(), traits);
        }
    }

    fn function(&mut self, f: &FnDecl) {
        self.enter_item(&f.name.name, &f.type_params);
        if let Some(o) = &f.owner {
            self.type_use(o);
        }
        self.scopes = vec![HashMap::new()];
        for p in &f.params {
            // the type of `self` is not written
            if p.name.name != "self" {
                self.type_ref(&p.ty);
            }
            self.declare(&p.name.name, p.name.span, f.span, "");
        }
        if let Some(t) = &f.ret {
            self.type_ref(t);
        }
        self.block(&f.body);
        self.scopes.clear();
    }

    /// The part of a name `alias::item` that is the item, after noting what the
    /// alias is.
    fn after_alias(&mut self, id: &Ident) -> Span {
        let Some((alias, rest)) = id.name.split_once("::") else {
            return id.span;
        };
        if let Some(m) = self.index.imported(&self.module, alias).map(str::to_string) {
            let at = Span::new(id.span.start, id.span.start + alias.len());
            self.module_use(at, &m);
        }
        Span::new(id.span.end.saturating_sub(rest.len()), id.span.end)
    }

    fn module_use(&mut self, at: Span, module: &str) {
        let part = self.file.parts().iter().position(|p| p.module == module);
        if let Some(i) = part {
            self.index.uses.push((at, Target::Module(i)));
        }
    }

    fn use_item(&mut self, at: Span, key: &str) -> bool {
        let found = self.index.by_key.get(key).copied();
        if let Some(i) = found {
            self.index.uses.push((at, Target::Item(i)));
        }
        found.is_some()
    }

    fn type_use(&mut self, id: &Ident) -> Option<String> {
        let key = self.index.type_key(&self.module, &id.name);
        let at = self.after_alias(id);
        match &key {
            Some(k) => {
                self.use_item(at, k);
            }
            None if crate::builtins::TYPES.iter().any(|t| t.name == id.name) => {
                self.index.uses.push((at, Target::Builtin));
            }
            None => {}
        }
        key
    }

    fn type_ref(&mut self, t: &TypeRef) {
        for a in &t.args {
            self.type_ref(a);
        }
        if !t.is_tuple && !t.is_fn {
            // the arguments are written after the name
            let end = t.span.start + t.name.len();
            self.type_use(&Ident {
                name: t.name.clone(),
                span: Span::new(t.span.start, end.min(t.span.end)),
            });
        }
    }

    fn declare(&mut self, name: &str, span: Span, scope: Span, keyword: &'static str) {
        let ty = self.types.get(&(span.start, span.end));
        let local = Local {
            name: name.to_string(),
            span,
            scope,
            keyword,
            ty: ty.map(Type::to_string),
            key: ty.and_then(key_of),
            callable: matches!(ty, Some(Type::Fn(..))),
            shared: false,
        };
        let i = self.index.locals.len();
        self.index.locals.push(local);
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name.to_string(), i);
        }
    }

    fn variable(&self, name: &str) -> Option<usize> {
        let inner = self.scopes.iter().rev().find_map(|s| s.get(name));
        inner
            .or_else(|| self.top.get(name).filter(|_| self.module.is_empty()))
            .copied()
    }

    /// A variable, constant or function used by its name.
    fn name(&mut self, id: &Ident, called: bool) {
        let item = match id.name.split_once("::") {
            Some((alias, rest)) => self
                .index
                .imported(&self.module, alias)
                .map(|m| format!("{m}::{rest}")),
            None => Some(in_module(&self.module, &id.name)),
        };
        let item = item.filter(|k| self.index.by_key.contains_key(k));
        let at = self.after_alias(id);
        if let Some(i) = self.variable(&id.name) {
            // a call goes to a function unless the variable holds one
            if !called || self.index.locals[i].callable || item.is_none() {
                self.index.uses.push((at, Target::Local(i)));
                return;
            }
        }
        match item {
            Some(k) => {
                self.use_item(at, &k);
            }
            None if crate::builtins::find(&id.name).is_some() => {
                self.index.uses.push((at, Target::Builtin));
            }
            None => {}
        }
    }

    /// Key of the type of `e`; works for places too, whose parts the checker
    /// does not note.
    fn key(&self, e: &Expr) -> Option<String> {
        if let Some(t) = self.types.get(&(e.span.start, e.span.end)) {
            return key_of(t);
        }
        match &e.kind {
            ExprKind::Ident(n) => self.index.locals[self.variable(n)?].key.clone(),
            ExprKind::Field { base, name } => {
                let key = format!("{}.{}", self.key(base)?, name.name);
                let field = &self.index.items[*self.index.fields.get(&key)?];
                self.index
                    .type_key(&field.module, &field.gives.as_ref()?.name)
            }
            _ => None,
        }
    }

    fn member(&mut self, base: &Expr, name: &Ident, call: bool) {
        let ty = self.types.get(&(base.span.start, base.span.end));
        let of = match ty {
            Some(Type::Param(p)) => {
                Member::Bounded(self.bounds.get(p).cloned().unwrap_or_default())
            }
            Some(Type::Tuple(ts)) => Member::Tuple(ts.iter().map(Type::to_string).collect()),
            _ => self.key(base).map_or(Member::Other, Member::Of),
        };
        let owners = match &of {
            Member::Of(k) => vec![k.clone()],
            Member::Bounded(b) => b.clone(),
            _ => Vec::new(),
        };
        let found = owners.iter().find_map(|k| {
            if call {
                self.index.method(k, &name.name)
            } else {
                self.index
                    .fields
                    .get(&format!("{k}.{}", name.name))
                    .copied()
            }
        });
        self.index.members.push((name.span, of));
        if let Some(i) = found {
            self.index.uses.push((name.span, Target::Item(i)));
        }
    }

    fn field_of(&mut self, key: Option<&String>, name: &Ident) {
        let i = key.and_then(|k| self.index.fields.get(&format!("{k}.{}", name.name)));
        if let Some(i) = i.copied() {
            self.index.uses.push((name.span, Target::Item(i)));
        }
    }

    /// `Type::name`.
    fn path(&mut self, owner: &Ident, name: &Ident) {
        match self.type_use(owner) {
            Some(k) => {
                if let Some(i) = self.index.method(&k, &name.name) {
                    self.index.uses.push((name.span, Target::Item(i)));
                }
            }
            None if matches!(owner.name.as_str(), "Result" | "Option" | "Json") => {
                self.index.uses.push((name.span, Target::Builtin));
            }
            None => {}
        }
    }

    fn pattern(&mut self, p: &Pattern, scope: Span) {
        match &p.kind {
            PatKind::Bind(n) => self.declare(n, p.span, scope, ""),
            PatKind::Tuple(ps) => ps.iter().for_each(|p| self.pattern(p, scope)),
            PatKind::Struct(s) => {
                let key = self.type_use(&s.name);
                for (name, p) in &s.fields {
                    self.field_of(key.as_ref(), name);
                    match p {
                        Some(p) => self.pattern(p, scope),
                        None => self.declare(&name.name, name.span, scope, ""),
                    }
                }
            }
            PatKind::Variant { path, args } => {
                self.path(&path.enum_name, &path.variant);
                args.iter().for_each(|p| self.pattern(p, scope));
            }
            _ => {}
        }
    }

    fn constant(&mut self, d: &ConstDecl) {
        if let Some(t) = &d.ty {
            self.type_ref(t);
        }
        // a constant is computed before the program runs: it sees no variable
        let top = std::mem::take(&mut self.top);
        self.expr(&d.value);
        self.top = top;
    }

    fn block(&mut self, b: &Block) {
        self.scopes.push(HashMap::new());
        for s in &b.stmts {
            self.stmt(s, b.span.end);
        }
        self.scopes.pop();
    }

    /// `end`: where the block around the statement ends.
    fn stmt(&mut self, s: &Stmt, end: usize) {
        let rest = Span::new(s.span.end, end.max(s.span.end));
        match &s.kind {
            StmtKind::Const(d) => {
                self.constant(d);
                self.declare(&d.name.name, d.name.span, rest, "const");
            }
            StmtKind::Let {
                name,
                mutable,
                ty,
                init,
            } => {
                if let Some(t) = ty {
                    self.type_ref(t);
                }
                self.expr(init);
                let keyword = if *mutable { "var" } else { "let" };
                self.declare(&name.name, name.span, rest, keyword);
            }
            StmtKind::LetPattern {
                pattern, ty, init, ..
            } => {
                if let Some(t) = ty {
                    self.type_ref(t);
                }
                self.expr(init);
                self.pattern(pattern, rest);
            }
            StmtKind::Assign {
                target,
                index,
                field,
                value,
                ..
            } => {
                self.name(target, false);
                if let Some(i) = index {
                    self.expr(i);
                }
                if let Some(f) = field {
                    let base = Expr {
                        kind: ExprKind::Ident(target.name.clone()),
                        span: target.span,
                    };
                    self.member(&base, f, false);
                }
                self.expr(value);
            }
            StmtKind::AssignPath { target, value, .. } => {
                self.expr(target);
                self.expr(value);
            }
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            StmtKind::Loop { body } | StmtKind::Block(body) => self.block(body),
            StmtKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for a in arms {
                    self.scopes.push(HashMap::new());
                    a.pats.iter().for_each(|p| self.pattern(p, a.span));
                    self.block(&a.body);
                    self.scopes.pop();
                }
            }
            StmtKind::For {
                var,
                iter,
                end: to,
                body,
            } => {
                self.expr(iter);
                if let Some(e) = to {
                    self.expr(e);
                }
                self.scopes.push(HashMap::new());
                self.declare(&var.name, var.span, body.span, "");
                self.block(body);
                self.scopes.pop();
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => {}
            StmtKind::Return(Some(e)) | StmtKind::Expr(e) => self.expr(e),
            StmtKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.expr(cond);
                self.block(then_block);
                match else_branch {
                    Some(Else::Block(b)) => self.block(b),
                    Some(Else::If(s)) => self.stmt(s, end),
                    None => {}
                }
            }
        }
    }

    fn exprs(&mut self, list: &[Expr]) {
        list.iter().for_each(|e| self.expr(e));
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::LargeInt(_)
            | ExprKind::Char(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_) => {}
            ExprKind::Await(x) | ExprKind::Try(x) => self.expr(x),
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::TupleField { base, .. } => self.expr(base),
            ExprKind::Interp(parts) => {
                for p in parts {
                    if let InterpPart::Expr(e) = p {
                        self.expr(e);
                    }
                }
            }
            ExprKind::Ident(name) => self.name(
                &Ident {
                    name: name.clone(),
                    span: e.span,
                },
                false,
            ),
            ExprKind::List(xs) | ExprKind::SetLit(xs) | ExprKind::Tuple(xs) => self.exprs(xs),
            ExprKind::MapLit(entries) => {
                for (k, v) in entries {
                    self.expr(k);
                    self.expr(v);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for a in arms {
                    self.scopes.push(HashMap::new());
                    a.pats.iter().for_each(|p| self.pattern(p, a.span));
                    self.expr(&a.body);
                    self.scopes.pop();
                }
            }
            ExprKind::Index { base, index } => {
                self.expr(base);
                self.expr(index);
            }
            ExprKind::Variant { path, args, .. } => {
                self.path(&path.enum_name, &path.variant);
                self.exprs(args);
            }
            ExprKind::MethodCall { base, method, args } => {
                self.expr(base);
                self.member(base, method, true);
                self.exprs(args);
            }
            ExprKind::StructLit { name, fields } => {
                let key = self.type_use(name);
                for (f, v) in fields {
                    self.field_of(key.as_ref(), f);
                    self.expr(v);
                }
            }
            ExprKind::Field { base, name } => {
                self.expr(base);
                self.member(base, name, false);
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Call { callee, args } => {
                self.name(callee, true);
                self.exprs(args);
            }
            ExprKind::CallValue { callee, args } => {
                self.expr(callee);
                self.exprs(args);
            }
            ExprKind::Closure(c) => {
                self.scopes.push(HashMap::new());
                for p in &c.params {
                    if let Some(t) = &p.ty {
                        self.type_ref(t);
                    }
                    self.declare(&p.name.name, p.name.span, e.span, "");
                }
                if let Some(t) = &c.ret {
                    self.type_ref(t);
                }
                match &c.body {
                    ClosureBody::Expr(e) => self.expr(e),
                    ClosureBody::Block(b) => self.block(b),
                }
                self.scopes.pop();
            }
        }
    }
}
