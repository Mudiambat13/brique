//! Recursive-descent statement parser with a Pratt expression parser.
//!
//! Errors are collected, not thrown: after a bad statement the parser skips to
//! a synchronisation point and keeps going, so one run reports many problems.

use brique_ast::*;
use brique_diagnostics::{Diagnostic, Span};
use brique_lexer::{lex_at, StrPart, Token, TokenKind};
use std::collections::HashSet;

/// Maximum syntactic nesting (blocks, parentheses, operator chains). Bounds the
/// recursion depth of every later phase, so hostile input cannot overflow the
/// stack.
pub const MAX_NESTING: usize = 256;

/// Longest chain of `.field` / `[index]` links in an assignment target.
pub const MAX_PLACE_LINKS: usize = 32;

/// After this many diagnostics the parser gives up: later errors are almost
/// always cascades, and unbounded output helps nobody.
pub const MAX_ERRORS: usize = 100;

/// Longest `import a::b::c` path.
pub const MAX_IMPORT_SEGMENTS: usize = 8;

fn last_segment(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// Parse `source`. The program is only meaningful when no diagnostics are returned.
pub fn parse(source: &str) -> (Program, Vec<Diagnostic>) {
    parse_at(source, 0)
}

/// Parse `source`, whose first byte has offset `base` in the shared offset
/// space of a multi-file program.
pub fn parse_at(source: &str, base: usize) -> (Program, Vec<Diagnostic>) {
    let (tokens, diags) = lex_at(source, base);
    let mut p = Parser {
        aliases: HashSet::new(),
        tokens,
        pos: 0,
        diags,
        depth: 0,
        no_struct: false,
        bare_arm: false,
        owner: None,
        owner_args: Vec::new(),
    };
    let mut stmts = Vec::new();
    let mut funcs = Vec::new();
    let mut structs = Vec::new();
    let mut enums = Vec::new();
    let mut imports = Vec::new();
    let mut consts = Vec::new();
    let mut traits = Vec::new();
    let mut impls = Vec::new();
    while !p.at(&TokenKind::Eof) && !p.too_many_errors() {
        let before = p.pos;
        let depth = p.depth;
        let public = p.at(&TokenKind::Pub);
        if public {
            p.advance();
            if !p.is_extern()
                && !matches!(
                    p.cur().kind,
                    TokenKind::Fn
                        | TokenKind::Async
                        | TokenKind::Enum
                        | TokenKind::Struct
                        | TokenKind::Const
                        | TokenKind::Trait
                )
            {
                let span = p.cur().span;
                p.diags.push(
                    Diagnostic::error(
                        format!(
                            "expected `fn`, `struct`, `enum`, `trait` or `const` after `pub`, found {}",
                            p.cur().kind.describe()
                        ),
                        span,
                    )
                    .with_note("only declarations can be public"),
                );
                p.recover(before);
                continue;
            }
        }
        let res = if p.is_extern() {
            p.extern_decl(public).map(|f| funcs.push(f))
        } else if p.at(&TokenKind::Async) {
            p.async_decl(public).map(|f| funcs.push(f))
        } else if p.at(&TokenKind::Fn) {
            p.fn_decl(public).map(|f| funcs.push(f))
        } else if p.at(&TokenKind::Enum) {
            p.enum_decl(public).map(|d| enums.push(d))
        } else if p.at(&TokenKind::Struct) {
            p.struct_decl(public).map(|d| structs.push(d))
        } else if p.at(&TokenKind::Import) {
            p.import_decl().map(|d| imports.push(d))
        } else if p.at(&TokenKind::Impl) {
            p.impl_block(&mut funcs, &mut impls)
        } else if p.at(&TokenKind::Trait) {
            p.trait_decl(public).map(|d| traits.push(d))
        } else if p.at(&TokenKind::Const) {
            p.const_decl(public).map(|d| consts.push(d))
        } else {
            p.stmt().map(|s| stmts.push(s))
        };
        if res.is_err() {
            p.depth = depth; // an early return skips the matching `leave`
            p.recover(before);
        }
    }
    p.diags.truncate(MAX_ERRORS + 1);
    if p.diags.len() > MAX_ERRORS {
        let span = p.cur().span;
        p.diags.push(Diagnostic::error(
            format!("too many errors; stopped parsing after {MAX_ERRORS}"),
            span,
        ));
    }
    (
        Program {
            funcs,
            structs,
            enums,
            stmts,
            imports,
            consts,
            traits,
            impls,
        },
        p.diags,
    )
}

type PResult<T> = Result<T, ()>;

/// What follows a function's signature.
#[derive(Clone, Copy, PartialEq)]
enum Body {
    /// `{ .. }`
    Required,
    /// `;`, as after `extern fn`.
    Extern,
    /// Either, as in a trait.
    Optional,
}

struct Parser {
    /// Names introduced by `import`; `alias::name` is read as one qualified name.
    aliases: HashSet<String>,
    tokens: Vec<Token>,
    pos: usize,
    diags: Vec<Diagnostic>,
    depth: usize,
    /// `true` while parsing an `if`/`while`/`for` header, where `Name {`
    /// starts the body block, not a struct literal.
    no_struct: bool,
    /// `true` while parsing a match arm written without braces: its statement
    /// ends at `,` or `}` instead of `;`.
    bare_arm: bool,
    /// The type of the `impl` block being parsed.
    owner: Option<String>,
    /// Its type arguments, for a generic type.
    owner_args: Vec<TypeRef>,
}

fn same_variant(a: &TokenKind, b: &TokenKind) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

impl Parser {
    fn cur(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn at(&self, k: &TokenKind) -> bool {
        same_variant(&self.cur().kind, k)
    }

    /// The kind of the token `n` places after the current one.
    fn peek_kind(&self, n: usize) -> &TokenKind {
        let i = (self.pos + n).min(self.tokens.len() - 1);
        &self.tokens[i].kind
    }

    fn advance(&mut self) -> Token {
        let t = self.cur().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn too_many_errors(&self) -> bool {
        self.diags.len() > MAX_ERRORS
    }

    fn prev_end(&self) -> usize {
        if self.pos == 0 {
            0
        } else {
            self.tokens[self.pos - 1].span.end
        }
    }

    fn err<T>(&mut self, d: Diagnostic) -> PResult<T> {
        self.diags.push(d);
        Err(())
    }

    fn expect(&mut self, kind: TokenKind, context: &str) -> PResult<Token> {
        if self.at(&kind) {
            Ok(self.advance())
        } else {
            let found = self.cur().clone();
            let msg = format!(
                "expected {}{}, found {}",
                kind.describe(),
                context,
                found.kind.describe()
            );
            self.err(Diagnostic::error(msg, found.span))
        }
    }

    /// A missing `;` is reported just after the previous token, where the
    /// programmer forgot it, rather than at whatever follows.
    /// Is the current token where a brace-less match arm ends?
    fn at_arm_end(&self) -> bool {
        self.bare_arm && matches!(self.cur().kind, TokenKind::Comma | TokenKind::RBrace)
    }

    fn arm_end_error<T>(&mut self) -> PResult<T> {
        let span = self.cur().span;
        self.err(Diagnostic::error(
            format!(
                "expected `,` or `}}` after the match arm, found {}",
                self.cur().kind.describe()
            ),
            span,
        ))
    }

    fn expect_semi(&mut self, context: &str) -> PResult<()> {
        if self.bare_arm {
            return if self.at_arm_end() {
                Ok(())
            } else {
                self.arm_end_error()
            };
        }
        if self.at(&TokenKind::Semi) {
            self.advance();
            Ok(())
        } else {
            let found = self.cur().kind.describe();
            let at = self.prev_end();
            self.err(Diagnostic::error(
                format!("expected `;`{context}, found {found}"),
                Span::new(at, at),
            ))
        }
    }

    /// Skip tokens until a likely statement boundary.
    fn recover(&mut self, stmt_start: usize) {
        if self.pos == stmt_start && !self.at(&TokenKind::Eof) {
            self.advance(); // guarantee progress
        }
        loop {
            match self.cur().kind {
                TokenKind::Eof | TokenKind::RBrace => return,
                TokenKind::Semi => {
                    self.advance();
                    return;
                }
                TokenKind::Let
                | TokenKind::Var
                | TokenKind::Const
                | TokenKind::Impl
                | TokenKind::Trait
                | TokenKind::If
                | TokenKind::While
                | TokenKind::For
                | TokenKind::Loop
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::Fn
                | TokenKind::Async
                | TokenKind::Struct
                | TokenKind::Enum
                | TokenKind::Match
                | TokenKind::Return => return,
                _ => {
                    self.advance();
                }
            }
        }
    }

    fn enter(&mut self) -> PResult<()> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            let span = self.cur().span;
            return self.err(Diagnostic::error(
                format!("code is nested too deeply (limit is {MAX_NESTING})"),
                span,
            ));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    // ---- statements -------------------------------------------------------

    /// `fn`/`struct`/`enum` inside a block. Kept out of `stmt` so its stack
    /// frame (which recurses once per nesting level) stays small.
    #[inline(never)]
    fn top_level_only(&mut self) -> PResult<Stmt> {
        let span = self.cur().span;
        let (what, kw) = match self.cur().kind {
            TokenKind::Fn => ("functions", "fn"),
            TokenKind::Async => ("functions", "async fn"),
            TokenKind::Struct => ("structs", "struct"),
            TokenKind::Impl => ("`impl` blocks", "impl"),
            TokenKind::Trait => ("traits", "trait"),
            _ => ("enums", "enum"),
        };
        self.skip_braces();
        self.err(
            Diagnostic::error(
                format!("{what} can only be declared at the top level"),
                span,
            )
            .with_note(format!("move this `{kw}` out of the enclosing block")),
        )
    }

    fn stmt(&mut self) -> PResult<Stmt> {
        match &self.cur().kind {
            TokenKind::Let | TokenKind::Var => self.let_stmt(),
            TokenKind::Const => self.const_stmt(),
            TokenKind::If => self.if_stmt(),
            TokenKind::While => self.while_stmt(),
            TokenKind::Loop => self.loop_stmt(),
            TokenKind::For => self.for_stmt(),
            TokenKind::Match => self.match_stmt(),
            TokenKind::Break | TokenKind::Continue => self.jump_stmt(),
            TokenKind::Return => self.return_stmt(),
            TokenKind::Fn
            | TokenKind::Async
            | TokenKind::Struct
            | TokenKind::Enum
            | TokenKind::Impl
            | TokenKind::Trait => self.top_level_only(),
            TokenKind::LBrace => {
                let b = self.block()?;
                Ok(Stmt {
                    span: b.span,
                    kind: StmtKind::Block(b),
                })
            }
            TokenKind::Ident(_) if self.assign_ahead() => self.assign_stmt(),
            TokenKind::RBrace => {
                let span = self.cur().span;
                self.err(Diagnostic::error("unmatched `}`", span))
            }
            _ => {
                let e = self.expr()?;
                let start = e.span.start;
                if Self::is_assign_op(&self.cur().kind) {
                    let span = self.cur().span;
                    return self.err(
                        Diagnostic::error("invalid assignment target", span)
                            .with_note("only a variable or `variable[index]` can be assigned to"),
                    );
                }
                self.expect_semi(" after expression")?;
                Ok(Stmt {
                    span: Span::new(start, self.prev_end()),
                    kind: StmtKind::Expr(e),
                })
            }
        }
    }

    fn is_assign_op(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::Assign
                | TokenKind::PlusEq
                | TokenKind::MinusEq
                | TokenKind::StarEq
                | TokenKind::SlashEq
                | TokenKind::PercentEq
        )
    }

    /// At an identifier: does this statement assign to `name` or `name[...]`?
    /// The scan never leaves the current statement (it stops at `;`, braces
    /// and end of file), so it costs time proportional to that statement.
    fn assign_ahead(&self) -> bool {
        let last = self.tokens.len() - 1;
        let at = |i: usize| &self.tokens[i.min(last)].kind;
        if Self::is_assign_op(at(self.pos + 1)) {
            return true;
        }
        let mut i = self.pos + 1;
        while i <= last {
            match at(i) {
                TokenKind::Dot if matches!(at(i + 1), TokenKind::Ident(_)) => i += 2,
                TokenKind::LBracket => {
                    let mut depth = 0usize;
                    loop {
                        match at(i) {
                            TokenKind::LBracket => depth += 1,
                            TokenKind::RBracket => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            TokenKind::Semi
                            | TokenKind::LBrace
                            | TokenKind::RBrace
                            | TokenKind::Eof => return false,
                            _ => {}
                        }
                        i += 1;
                    }
                    i += 1;
                }
                other => return Self::is_assign_op(other),
            }
        }
        false
    }

    fn assign_stmt(&mut self) -> PResult<Stmt> {
        let target = self.ident("as assignment target")?;
        let mut index: Option<Expr> = None;
        let mut field: Option<Ident> = None;
        let mut path: Option<Expr> = None;
        let mut links = 0usize;
        while self.at(&TokenKind::LBracket) || self.at(&TokenKind::Dot) {
            links += 1;
            if links > MAX_PLACE_LINKS {
                let span = self.cur().span;
                return self.err(Diagnostic::error(
                    format!("an assignment target can have at most {MAX_PLACE_LINKS} links"),
                    span,
                ));
            }
            if links == 2 {
                // switch to the general form
                let first = Expr {
                    kind: ExprKind::Ident(target.name.clone()),
                    span: target.span,
                };
                path = Some(match (index.take(), field.take()) {
                    (Some(i), _) => Expr {
                        span: target.span.merge(i.span),
                        kind: ExprKind::Index {
                            base: Box::new(first),
                            index: Box::new(i),
                        },
                    },
                    (_, Some(f)) => Expr {
                        span: target.span.merge(f.span),
                        kind: ExprKind::Field {
                            base: Box::new(first),
                            name: f,
                        },
                    },
                    _ => first,
                });
            }
            let (new_index, new_field, end) = if self.at(&TokenKind::LBracket) {
                self.advance();
                let i = self.nested_expr()?;
                let close = self.expect(TokenKind::RBracket, " to close the index")?;
                (Some(i), None, close.span)
            } else {
                self.advance();
                let f = self.ident("as the field name after `.`")?;
                let end = f.span;
                (None, Some(f), end)
            };
            if let Some(base) = path.take() {
                let span = base.span.merge(end);
                path = Some(Expr {
                    kind: match (new_index, new_field) {
                        (Some(i), _) => ExprKind::Index {
                            base: Box::new(base),
                            index: Box::new(i),
                        },
                        (_, Some(f)) => ExprKind::Field {
                            base: Box::new(base),
                            name: f,
                        },
                        _ => unreachable!("a link is an index or a field"),
                    },
                    span,
                });
            } else {
                index = new_index;
                field = new_field;
            }
        }
        let op_tok = self.advance();
        let op = match op_tok.kind {
            TokenKind::PlusEq => Some(BinaryOp::Add),
            TokenKind::MinusEq => Some(BinaryOp::Sub),
            TokenKind::StarEq => Some(BinaryOp::Mul),
            TokenKind::SlashEq => Some(BinaryOp::Div),
            TokenKind::PercentEq => Some(BinaryOp::Rem),
            _ => None,
        };
        let value = self.expr()?;
        self.expect_semi(" after assignment")?;
        if let Some(target) = path {
            return Ok(Stmt {
                span: Span::new(target.span.start, self.prev_end()),
                kind: StmtKind::AssignPath { target, op, value },
            });
        }
        Ok(Stmt {
            span: Span::new(target.span.start, self.prev_end()),
            kind: StmtKind::Assign {
                target,
                index,
                field,
                op,
                value,
            },
        })
    }

    fn while_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance().span.start; // `while`
        self.enter()?;
        let cond = self.header_expr()?;
        let body = self.block()?;
        self.leave();
        Ok(Stmt {
            span: Span::new(start, self.prev_end()),
            kind: StmtKind::While { cond, body },
        })
    }

    fn for_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance().span.start; // `for`
        self.enter()?;
        let var = self.ident("as the loop variable after `for`")?;
        self.expect(TokenKind::In, "after the loop variable")?;
        let iter = self.header_expr()?;
        let end = if self.at(&TokenKind::DotDot) {
            self.advance();
            Some(self.header_expr()?)
        } else {
            None
        };
        let body = self.block()?;
        self.leave();
        Ok(Stmt {
            span: Span::new(start, self.prev_end()),
            kind: StmtKind::For {
                var,
                iter,
                end,
                body,
            },
        })
    }

    fn loop_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance().span.start; // `loop`
        self.enter()?;
        let body = self.block()?;
        self.leave();
        Ok(Stmt {
            span: Span::new(start, self.prev_end()),
            kind: StmtKind::Loop { body },
        })
    }

    fn return_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance().span.start; // `return`
        let value = if self.at(&TokenKind::Semi) || self.at_arm_end() {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect_semi(" after `return`")?;
        Ok(Stmt {
            span: Span::new(start, self.prev_end()),
            kind: StmtKind::Return(value),
        })
    }

    /// `import a::b;`, also written `import a.b;`
    fn import_decl(&mut self) -> PResult<ImportDecl> {
        let start = self.advance().span.start; // `import`
        let mut path = vec![self.ident("as a module name")?];
        while self.at(&TokenKind::ColonColon) || self.at(&TokenKind::Dot) {
            self.advance();
            if path.len() >= MAX_IMPORT_SEGMENTS {
                let span = self.cur().span;
                return self.err(Diagnostic::error(
                    format!("a module path can have at most {MAX_IMPORT_SEGMENTS} segments"),
                    span,
                ));
            }
            path.push(self.ident("as a module name after `::` or `.`")?);
        }
        self.expect_semi(" after the import")?;
        let span = Span::new(start, self.prev_end());
        if let Some(last) = path.last() {
            self.aliases.insert(last.name.clone());
        }
        Ok(ImportDecl {
            module: String::new(),
            path,
            resolved: None,
            span,
        })
    }

    /// An identifier, or `alias::name` when `alias` was imported.
    fn qualified_name(&mut self, name: String, span: Span) -> (String, Span) {
        if self.aliases.contains(&name)
            && *self.peek_kind(0) == TokenKind::ColonColon
            && matches!(self.peek_kind(1), TokenKind::Ident(_))
        {
            self.advance(); // `::`
            let tok = self.advance();
            if let TokenKind::Ident(item) = tok.kind {
                return (format!("{name}::{item}"), span.merge(tok.span));
            }
        }
        (name, span)
    }

    /// `extern` is not a keyword: it starts a declaration only when followed
    /// by `fn` or a library name.
    fn is_extern(&self) -> bool {
        matches!(&self.cur().kind, TokenKind::Ident(n) if n == "extern")
            && matches!(self.peek_kind(1), TokenKind::Fn | TokenKind::Str(_))
    }

    fn extern_decl(&mut self, public: bool) -> PResult<FnDecl> {
        let start = self.advance().span.start; // `extern`
        let lib = if let TokenKind::Str(s) = &self.cur().kind {
            let s = s.clone();
            self.advance();
            Some(s)
        } else {
            None
        };
        if !self.at(&TokenKind::Fn) {
            let found = self.cur().kind.describe();
            let span = self.cur().span;
            return self.err(Diagnostic::error(
                format!("expected `fn` after the library name, found {found}"),
                span,
            ));
        }
        let mut f = self.fn_decl_inner(public, Body::Extern)?.0;
        f.span = Span::new(start, f.span.end);
        f.ext = Some(ExternDecl {
            lib,
            param_types: f
                .params
                .iter()
                .map(|p| Ident {
                    name: p.ty.name.clone(),
                    span: p.ty.span,
                })
                .collect(),
            ret: f.ret.as_ref().map(|r| Ident {
                name: r.name.clone(),
                span: r.span,
            }),
        });
        Ok(f)
    }

    fn async_decl(&mut self, public: bool) -> PResult<FnDecl> {
        let start = self.advance().span.start; // `async`
        if !self.at(&TokenKind::Fn) {
            let found = self.cur().kind.describe();
            let span = self.cur().span;
            return self.err(Diagnostic::error(
                format!("expected `fn` after `async`, found {found}"),
                span,
            ));
        }
        let mut f = self.fn_decl(public)?;
        f.is_async = true;
        f.span = Span::new(start, f.span.end);
        Ok(f)
    }

    /// `impl Type { fn ... }`, whose functions are returned as `Type.name`,
    /// or `impl Trait for Type { fn ... }`.
    fn impl_block(&mut self, funcs: &mut Vec<FnDecl>, impls: &mut Vec<TraitImpl>) -> PResult<()> {
        let start = self.advance().span.start; // `impl`
        let generics = self.type_params()?;
        let mut name = self.ident("as the type name after `impl`")?;
        let (qname, qspan) = self.qualified_name(name.name, name.span);
        name = Ident {
            name: qname,
            span: qspan,
        };
        let mut implemented = None;
        if self.at(&TokenKind::For) {
            self.advance();
            implemented = Some(name);
            name = self.ident("as the type name after `for`")?;
        }
        if self.at(&TokenKind::ColonColon) || name.name.contains("::") {
            let span = self.cur().span;
            self.skip_braces();
            return self.err(
                Diagnostic::error("expected `{` after the type name", span)
                    .with_note("an `impl` block belongs to the module that declares its type"),
            );
        }
        // `impl<A, B> Pair<A, B>`: the type takes the block's parameters, in order.
        let mut arguments = Vec::new();
        if self.at(&TokenKind::Lt) {
            self.advance();
            loop {
                arguments.push(self.type_ref()?);
                if !self.at(&TokenKind::Comma) {
                    break;
                }
                self.advance();
            }
            self.expect(TokenKind::Gt, " to close the type arguments")?;
        }
        if implemented.is_some() && !(generics.is_empty() && arguments.is_empty()) {
            let span = name.span;
            self.skip_braces();
            return self.err(Diagnostic::error(
                "a trait cannot be implemented for a generic type yet",
                span,
            ));
        }
        let same = arguments.len() == generics.len()
            && arguments
                .iter()
                .zip(&generics)
                .all(|(a, g)| !a.is_tuple && a.args.is_empty() && a.name == g.name.name);
        if !same {
            let span = name.span;
            self.skip_braces();
            return self.err(
                Diagnostic::error(
                    "the type of an `impl` block takes the block's type parameters, in order",
                    span,
                )
                .with_note("write `impl<A, B> Pair<A, B> { .. }`"),
            );
        }
        self.expect(TokenKind::LBrace, " after the type name")?;
        self.owner = Some(name.name.clone());
        self.owner_args = arguments;
        let mut methods = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) && !self.too_many_errors() {
            let before = self.pos;
            let depth = self.depth;
            let public = self.at(&TokenKind::Pub);
            if public {
                if implemented.is_some() {
                    let span = self.cur().span;
                    self.diags.push(
                        Diagnostic::error(
                            "a method of a trait takes the visibility of the trait",
                            span,
                        )
                        .with_note("remove `pub`"),
                    );
                }
                self.advance();
            }
            let res = if self.at(&TokenKind::Fn) {
                self.fn_decl(public)
            } else if self.at(&TokenKind::Async) {
                self.async_decl(public)
            } else {
                let span = self.cur().span;
                let found = self.cur().kind.describe();
                self.err(Diagnostic::error(
                    format!("expected `fn` in this `impl` block, found {found}"),
                    span,
                ))
            };
            match res {
                Ok(mut f) => {
                    f.owner = Some(name.clone());
                    f.name.name = format!("{}.{}", name.name, f.name.name);
                    f.owner_arity = generics.len();
                    f.type_params.splice(0..0, generics.iter().cloned());
                    methods.push(f);
                }
                Err(()) => {
                    self.depth = depth;
                    self.recover_method(before);
                }
            }
        }
        self.owner = None;
        self.owner_args = Vec::new();
        self.expect(TokenKind::RBrace, " to close the `impl` block")?;
        match implemented {
            Some(trait_name) => impls.push(TraitImpl {
                trait_name,
                owner: name,
                methods,
                module: String::new(),
                span: Span::new(start, self.prev_end()),
            }),
            None => funcs.append(&mut methods),
        }
        Ok(())
    }

    /// `trait Name { fn a(self); fn b(self) { .. } }`
    fn trait_decl(&mut self, public: bool) -> PResult<TraitDecl> {
        let start = self.advance().span.start; // `trait`
        let name = self.ident("as the trait name after `trait`")?;
        self.expect(TokenKind::LBrace, " after the trait name")?;
        self.owner = Some(name.name.clone());
        let mut methods: Vec<TraitMethod> = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) && !self.too_many_errors() {
            let before = self.pos;
            let depth = self.depth;
            match self.trait_method(&name) {
                Ok(m) => methods.push(m),
                Err(()) => {
                    self.depth = depth;
                    self.recover_method(before);
                }
            }
        }
        self.owner = None;
        self.expect(TokenKind::RBrace, " to close the trait")?;
        Ok(TraitDecl {
            public,
            name,
            methods,
            span: Span::new(start, self.prev_end()),
        })
    }

    fn trait_method(&mut self, owner: &Ident) -> PResult<TraitMethod> {
        let span = self.cur().span;
        if self.at(&TokenKind::Pub) {
            self.diags.push(
                Diagnostic::error(
                    "a method of a trait takes the visibility of the trait",
                    span,
                )
                .with_note("remove `pub`"),
            );
            self.advance();
        }
        if self.at(&TokenKind::Async) {
            let span = self.cur().span;
            return self.err(Diagnostic::error(
                "a trait method cannot be `async` yet",
                span,
            ));
        }
        if !self.at(&TokenKind::Fn) {
            let span = self.cur().span;
            let found = self.cur().kind.describe();
            return self.err(Diagnostic::error(
                format!("expected `fn` in this trait, found {found}"),
                span,
            ));
        }
        let (mut decl, has_body) = self.fn_decl_inner(false, Body::Optional)?;
        if decl.params.first().is_none_or(|p| p.name.name != "self") {
            self.diags.push(Diagnostic::error(
                "a method of a trait takes `self` as its first parameter",
                decl.name.span,
            ));
        }
        decl.owner = Some(owner.clone());
        decl.name.name = format!("{}.{}", owner.name, decl.name.name);
        Ok(TraitMethod { decl, has_body })
    }

    /// Skip to the end of the next `{ .. }`, to recover from a declaration
    /// that cannot be used at all. An enclosing block's `}` is left alone.
    fn skip_braces(&mut self) {
        let mut depth = 0usize;
        while !self.at(&TokenKind::Eof) {
            match self.cur().kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace if depth == 0 => return,
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        self.advance();
                        return;
                    }
                }
                _ => {}
            }
            self.advance();
        }
    }

    /// After a bad method: go to the next one, or to the `}` of the `impl`
    /// block, counting braces from where the bad one started.
    fn recover_method(&mut self, start: usize) {
        self.pos = start;
        let mut depth = 0usize;
        loop {
            match self.cur().kind {
                TokenKind::Eof => return,
                TokenKind::RBrace if depth == 0 => return,
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => depth -= 1,
                // `pub async fn`: stop at its first word only
                TokenKind::Fn | TokenKind::Async | TokenKind::Pub
                    if depth == 0
                        && self.pos > start
                        && !matches!(
                            self.tokens[self.pos - 1].kind,
                            TokenKind::Pub | TokenKind::Async
                        ) =>
                {
                    return
                }
                _ => {}
            }
            self.advance();
        }
    }

    fn fn_decl(&mut self, public: bool) -> PResult<FnDecl> {
        Ok(self.fn_decl_inner(public, Body::Required)?.0)
    }

    /// The declaration, and whether it was written with a body.
    fn fn_decl_inner(&mut self, public: bool, wanted: Body) -> PResult<(FnDecl, bool)> {
        let start = self.advance().span.start; // `fn`
        let name = self.ident("as the function name")?;
        let type_params = self.type_params()?;
        if let (Some(p), false) = (type_params.first(), wanted == Body::Required) {
            let what = if wanted == Body::Extern {
                "an `extern` function cannot be generic"
            } else {
                "a method of a trait cannot be generic"
            };
            self.diags.push(Diagnostic::error(what, p.name.span));
        }
        self.expect(TokenKind::LParen, " after the function name")?;
        let mut params = Vec::new();
        if !self.at(&TokenKind::RParen) {
            loop {
                let pname = self.ident("as a parameter name")?;
                let ty = if pname.name == "self" && self.owner.is_some() {
                    self.receiver(&pname, params.is_empty())?
                } else {
                    let note = if pname.name == "self" {
                        " (`self` needs no type only in a method of an `impl` block)"
                    } else {
                        " (parameters need a type)"
                    };
                    self.expect(TokenKind::Colon, note)?;
                    self.type_ref()?
                };
                params.push(Param { name: pname, ty });
                if self.at(&TokenKind::Comma) {
                    self.advance();
                    if self.at(&TokenKind::RParen) {
                        break; // trailing comma
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(TokenKind::RParen, " to close the parameter list")?;
        let ret = if self.at(&TokenKind::Arrow) {
            self.advance();
            Some(self.type_ref()?)
        } else {
            None
        };
        let has_body = match wanted {
            Body::Required => true,
            Body::Extern => false,
            Body::Optional => !self.at(&TokenKind::Semi),
        };
        let body = if !has_body {
            let note = if wanted == Body::Extern {
                " after an `extern` declaration"
            } else {
                " after a trait method without a body"
            };
            self.expect_semi(note)?;
            Block {
                stmts: Vec::new(),
                span: Span::new(self.prev_end(), self.prev_end()),
            }
        } else {
            if wanted == Body::Optional && !self.at(&TokenKind::LBrace) {
                let span = self.cur().span;
                let found = self.cur().kind.describe();
                return self.err(Diagnostic::error(
                    format!("expected `{{` or `;` after the method, found {found}"),
                    span,
                ));
            }
            self.enter()?;
            let body = self.block();
            self.leave();
            body?
        };
        let decl = FnDecl {
            public,
            ext: None,
            is_async: false,
            owner: None,
            name,
            type_params,
            owner_arity: 0,
            params,
            ret,
            span: Span::new(start, self.prev_end()),
            body,
        };
        Ok((decl, has_body))
    }

    /// `<T, U: Trait + Other>` after a name, if there is one.
    fn type_params(&mut self) -> PResult<Vec<TypeParam>> {
        let mut params = Vec::new();
        if !self.at(&TokenKind::Lt) {
            return Ok(params);
        }
        self.advance();
        loop {
            let name = self.ident("as a type parameter name")?;
            let mut bounds = Vec::new();
            if self.at(&TokenKind::Colon) {
                self.advance();
                loop {
                    let bound = self.ident("as a trait name")?;
                    let (name, span) = self.qualified_name(bound.name, bound.span);
                    bounds.push(Ident { name, span });
                    if !self.at(&TokenKind::Plus) {
                        break;
                    }
                    self.advance();
                }
            }
            params.push(TypeParam { name, bounds });
            if !self.at(&TokenKind::Comma) {
                break;
            }
            self.advance();
            if self.at(&TokenKind::Gt) {
                break; // trailing comma
            }
        }
        self.expect(TokenKind::Gt, " to close the type parameters")?;
        Ok(params)
    }

    /// The `<..>` of a struct or enum, whose parameters take no bounds.
    fn unbounded_type_params(&mut self) -> PResult<Vec<TypeParam>> {
        let params = self.type_params()?;
        if let Some(bound) = params.iter().find_map(|p| p.bounds.first()) {
            self.diags.push(
                Diagnostic::error("a type declaration takes no bounds", bound.span).with_note(
                    "put the bound on the `impl` block or on the functions that need it",
                ),
            );
        }
        Ok(params)
    }

    /// The type of the `self` parameter: the one of the `impl` block.
    fn receiver(&mut self, name: &Ident, first: bool) -> PResult<TypeRef> {
        if !first {
            return self.err(Diagnostic::error(
                "`self` must be the first parameter",
                name.span,
            ));
        }
        if self.at(&TokenKind::Colon) {
            let span = self.cur().span;
            return self.err(Diagnostic::error("write `self` without a type", span));
        }
        Ok(TypeRef {
            name: self.owner.clone().unwrap_or_default(),
            args: self.owner_args.clone(),
            is_tuple: false,
            is_fn: false,
            span: name.span,
        })
    }

    fn jump_stmt(&mut self) -> PResult<Stmt> {
        let tok = self.advance();
        let (kind, what) = if tok.kind == TokenKind::Break {
            (StmtKind::Break, "`break`")
        } else {
            (StmtKind::Continue, "`continue`")
        };
        self.expect_semi(&format!(" after {what}"))?;
        Ok(Stmt {
            span: Span::new(tok.span.start, self.prev_end()),
            kind,
        })
    }

    fn let_stmt(&mut self) -> PResult<Stmt> {
        let kw = self.advance(); // `let` or `var`
        let start = kw.span.start;
        let mutable = kw.kind == TokenKind::Var;
        // a lone name is the common case; the rest is a pattern
        let pattern = match (&self.cur().kind, self.peek_kind(1)) {
            (TokenKind::LParen, _) | (TokenKind::Ident(_), TokenKind::ColonColon) => true,
            (TokenKind::Ident(n), TokenKind::LParen | TokenKind::LBrace) => {
                n.starts_with(|c: char| c.is_uppercase())
            }
            _ => false,
        };
        if pattern {
            return self.let_pattern(start, mutable);
        }
        let name = self.ident(if mutable {
            "after `var`"
        } else {
            "after `let`"
        })?;
        let ty = if self.at(&TokenKind::Colon) {
            self.advance();
            Some(self.type_ref()?)
        } else {
            None
        };
        self.expect(TokenKind::Assign, " (variables must be initialized)")?;
        let init = self.expr()?;
        self.expect_semi(" after variable declaration")?;
        Ok(Stmt {
            span: Span::new(start, self.prev_end()),
            kind: StmtKind::Let {
                name,
                mutable,
                ty,
                init,
            },
        })
    }

    /// `let (a, b) = e;`, its keyword already read.
    #[inline(never)]
    fn let_pattern(&mut self, start: usize, mutable: bool) -> PResult<Stmt> {
        let pattern = self.pattern()?;
        let ty = if self.at(&TokenKind::Colon) {
            self.advance();
            Some(self.type_ref()?)
        } else {
            None
        };
        self.expect(TokenKind::Assign, " (variables must be initialized)")?;
        let init = self.expr()?;
        self.expect_semi(" after variable declaration")?;
        Ok(Stmt {
            span: Span::new(start, self.prev_end()),
            kind: StmtKind::LetPattern {
                pattern,
                mutable,
                ty,
                init,
            },
        })
    }

    #[inline(never)]
    fn const_stmt(&mut self) -> PResult<Stmt> {
        let d = self.const_decl(false)?;
        Ok(Stmt {
            span: d.span,
            kind: StmtKind::Const(Box::new(d)),
        })
    }

    fn const_decl(&mut self, public: bool) -> PResult<ConstDecl> {
        let start = self.advance().span.start; // `const`
        let name = self.ident("after `const`")?;
        let ty = if self.at(&TokenKind::Colon) {
            self.advance();
            Some(self.type_ref()?)
        } else {
            None
        };
        self.expect(TokenKind::Assign, " (a constant needs a value)")?;
        let value = self.expr()?;
        self.expect_semi(" after the constant")?;
        Ok(ConstDecl {
            public,
            name,
            ty,
            value,
            span: Span::new(start, self.prev_end()),
        })
    }

    fn ident(&mut self, context: &str) -> PResult<Ident> {
        if let TokenKind::Ident(n) = &self.cur().kind {
            let id = Ident {
                name: n.clone(),
                span: self.cur().span,
            };
            self.advance();
            Ok(id)
        } else {
            let found = self.cur().clone();
            let msg = format!(
                "expected identifier {context}, found {}",
                found.kind.describe()
            );
            self.err(Diagnostic::error(msg, found.span))
        }
    }

    fn type_ref(&mut self) -> PResult<TypeRef> {
        self.enter()?;
        let r = self.type_ref_inner();
        self.leave();
        r
    }

    /// `fn(Int, String) -> Bool`; without `->` it returns `Unit`.
    fn fn_type(&mut self) -> PResult<TypeRef> {
        let start = self.advance().span.start;
        self.expect(TokenKind::LParen, " after `fn` in a function type")?;
        let mut args = Vec::new();
        while !self.at(&TokenKind::RParen) {
            args.push(self.type_ref()?);
            if !self.at(&TokenKind::Comma) {
                break;
            }
            self.advance();
        }
        let close = self.expect(TokenKind::RParen, " to close the parameter types")?;
        args.push(if self.at(&TokenKind::Arrow) {
            self.advance();
            self.type_ref()?
        } else {
            TypeRef {
                name: "Unit".to_string(),
                args: Vec::new(),
                is_tuple: false,
                is_fn: false,
                span: close.span,
            }
        });
        Ok(TypeRef {
            name: "fn".to_string(),
            args,
            is_tuple: false,
            is_fn: true,
            span: Span::new(start, self.prev_end()),
        })
    }

    /// `|a, b: Int| ..`, `|| ..`. The body reaches as far as it can.
    #[inline(never)]
    fn closure(&mut self) -> PResult<Expr> {
        let open = self.advance();
        let mut params = Vec::new();
        if open.kind == TokenKind::Pipe {
            while !self.at(&TokenKind::Pipe) {
                let name = self.ident("as a parameter of the closure")?;
                let ty = if self.at(&TokenKind::Colon) {
                    self.advance();
                    Some(self.type_ref()?)
                } else {
                    None
                };
                params.push(ClosureParam { name, ty });
                if !self.at(&TokenKind::Comma) {
                    break;
                }
                self.advance();
            }
            self.expect(TokenKind::Pipe, " to close the parameters of the closure")?;
        }
        let ret = if self.at(&TokenKind::Arrow) {
            self.advance();
            Some(self.type_ref()?)
        } else {
            None
        };
        let body = if ret.is_some() || self.at(&TokenKind::LBrace) {
            let before = self.diags.len();
            let block = self.block();
            for d in &mut self.diags[before..] {
                if d.message.starts_with("expected `;`") && d.message.ends_with("found `}`") {
                    d.notes = vec![
                        "`{` after the parameters of a closure starts a block, which gives its result with `return`; for a single value write no braces: `|x| x + 1`".to_string(),
                    ];
                }
            }
            ClosureBody::Block(block?)
        } else {
            ClosureBody::Expr(Box::new(self.expr()?))
        };
        Ok(Expr {
            kind: ExprKind::Closure(Box::new(Closure { params, ret, body })),
            span: Span::new(open.span.start, self.prev_end()),
        })
    }

    fn type_ref_inner(&mut self) -> PResult<TypeRef> {
        if self.at(&TokenKind::LParen) {
            let start = self.advance().span.start;
            let mut args = Vec::new();
            if !self.at(&TokenKind::RParen) {
                loop {
                    args.push(self.type_ref()?);
                    if self.at(&TokenKind::Comma) {
                        self.advance();
                        if self.at(&TokenKind::RParen) {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
            self.expect(TokenKind::RParen, " to close the tuple type")?;
            return Ok(TypeRef {
                name: String::new(),
                args,
                is_tuple: true,
                is_fn: false,
                span: Span::new(start, self.prev_end()),
            });
        }
        if self.at(&TokenKind::Fn) {
            return self.fn_type();
        }
        let id = self.ident("as a type name")?;
        let (qname, qspan) = self.qualified_name(id.name, id.span);
        let id = Ident {
            name: qname,
            span: qspan,
        };
        let mut args = Vec::new();
        if self.at(&TokenKind::Lt) {
            self.advance();
            loop {
                args.push(self.type_ref()?);
                if self.at(&TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(TokenKind::Gt, " to close the type arguments")?;
        }
        Ok(TypeRef {
            name: id.name,
            args,
            is_tuple: false,
            is_fn: false,
            span: Span::new(id.span.start, self.prev_end()),
        })
    }

    fn block(&mut self) -> PResult<Block> {
        let open = self.expect(TokenKind::LBrace, "")?;
        self.enter()?;
        let saved = std::mem::replace(&mut self.no_struct, false);
        let saved_arm = std::mem::replace(&mut self.bare_arm, false);
        let mut stmts = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) && !self.too_many_errors() {
            let before = self.pos;
            let depth = self.depth;
            match self.stmt() {
                Ok(s) => stmts.push(s),
                Err(()) => {
                    self.depth = depth;
                    self.recover(before);
                }
            }
        }
        self.leave();
        self.no_struct = saved;
        self.bare_arm = saved_arm;
        if !self.at(&TokenKind::RBrace) {
            let span = self.cur().span;
            return self.err(
                Diagnostic::error("expected `}` to close this block, found end of file", span)
                    .with_note(format!(
                        "the block opened at byte offset {}",
                        open.span.start
                    )),
            );
        }
        let close = self.advance();
        Ok(Block {
            stmts,
            span: Span::new(open.span.start, close.span.end),
        })
    }

    fn if_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance().span.start; // `if`
        self.enter()?;
        let cond = self.header_expr()?;
        let then_block = self.block()?;
        let else_branch = if self.at(&TokenKind::Else) {
            self.advance();
            if self.at(&TokenKind::If) {
                Some(Else::If(Box::new(self.if_stmt()?)))
            } else {
                Some(Else::Block(self.block()?))
            }
        } else {
            None
        };
        self.leave();
        Ok(Stmt {
            span: Span::new(start, self.prev_end()),
            kind: StmtKind::If {
                cond,
                then_block,
                else_branch,
            },
        })
    }

    // ---- expressions (Pratt) ---------------------------------------------

    fn expr(&mut self) -> PResult<Expr> {
        self.expr_bp(0)
    }

    /// Binding powers: higher binds tighter; all binary operators are left-associative.
    fn infix_bp(kind: &TokenKind) -> Option<(BinaryOp, u8, u8)> {
        Some(match kind {
            TokenKind::PipePipe => (BinaryOp::Or, 1, 2),
            TokenKind::AmpAmp => (BinaryOp::And, 3, 4),
            TokenKind::EqEq => (BinaryOp::Eq, 5, 6),
            TokenKind::BangEq => (BinaryOp::Ne, 5, 6),
            TokenKind::Lt => (BinaryOp::Lt, 7, 8),
            TokenKind::Le => (BinaryOp::Le, 7, 8),
            TokenKind::Gt => (BinaryOp::Gt, 7, 8),
            TokenKind::Ge => (BinaryOp::Ge, 7, 8),
            TokenKind::Plus => (BinaryOp::Add, 9, 10),
            TokenKind::Minus => (BinaryOp::Sub, 9, 10),
            TokenKind::Star => (BinaryOp::Mul, 11, 12),
            TokenKind::Slash => (BinaryOp::Div, 11, 12),
            TokenKind::Percent => (BinaryOp::Rem, 11, 12),
            _ => return None,
        })
    }

    const PREFIX_BP: u8 = 13;

    fn expr_bp(&mut self, min_bp: u8) -> PResult<Expr> {
        self.enter()?;
        let result = self.expr_bp_inner(min_bp);
        self.leave();
        result
    }

    fn expr_bp_inner(&mut self, min_bp: u8) -> PResult<Expr> {
        let mut lhs = self.prefix()?;
        // Each loop iteration deepens the left-leaning tree, so count it
        // against the nesting budget too.
        let mut chain = 0usize;
        while let Some((op, l_bp, r_bp)) = Self::infix_bp(&self.cur().kind) {
            if l_bp < min_bp {
                break;
            }
            chain += 1;
            if self.depth + chain > MAX_NESTING {
                let span = self.cur().span;
                return self.err(Diagnostic::error(
                    format!("expression is too long or deeply nested (limit is {MAX_NESTING})"),
                    span,
                ));
            }
            self.advance();
            let rhs = self.expr_bp(r_bp)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> PResult<Expr> {
        let e = self.atom()?;
        self.postfix(e, true)
    }

    /// `e[i]`, `e.0` and `e?`, binding tighter than any operator. With
    /// `allow_try` false it stops before a `?` (the operand of `await`).
    fn postfix(&mut self, mut e: Expr, allow_try: bool) -> PResult<Expr> {
        let mut chain = 0usize;
        loop {
            let kind = &self.cur().kind;
            let is_try = allow_try && *kind == TokenKind::Question;
            // `f(x)` was read before; this is `(f)(x)`, `fs[0](x)` or `f(x)(y)`
            let is_call = *kind == TokenKind::LParen
                && self.pos > 0
                && matches!(
                    self.tokens[self.pos - 1].kind,
                    TokenKind::RParen | TokenKind::RBracket
                );
            if *kind != TokenKind::LBracket && *kind != TokenKind::Dot && !is_try && !is_call {
                return Ok(e);
            }
            chain += 1;
            if self.depth + chain > MAX_NESTING {
                let span = self.cur().span;
                return self.err(Diagnostic::error(
                    format!("expression is too long or deeply nested (limit is {MAX_NESTING})"),
                    span,
                ));
            }
            if is_call {
                let (args, close) = self.call_args()?;
                e = Expr {
                    span: e.span.merge(close),
                    kind: ExprKind::CallValue {
                        callee: Box::new(e),
                        args,
                    },
                };
            } else if is_try {
                let tok = self.advance();
                let span = e.span.merge(tok.span);
                e = Expr {
                    kind: ExprKind::Try(Box::new(e)),
                    span,
                };
            } else if self.at(&TokenKind::LBracket) {
                self.advance();
                let index = self.nested_expr()?;
                let close = self.expect(TokenKind::RBracket, " to close the index")?;
                let span = e.span.merge(close.span);
                e = Expr {
                    kind: ExprKind::Index {
                        base: Box::new(e),
                        index: Box::new(index),
                    },
                    span,
                };
            } else {
                self.advance(); // `.`
                let tok = self.cur().clone();
                if let TokenKind::Ident(name) = &tok.kind {
                    self.advance();
                    if self.at(&TokenKind::LParen) {
                        let method = Ident {
                            name: name.clone(),
                            span: tok.span,
                        };
                        let (args, close) = self.call_args()?;
                        e = Expr {
                            span: e.span.merge(close),
                            kind: ExprKind::MethodCall {
                                base: Box::new(e),
                                method,
                                args,
                            },
                        };
                        continue;
                    }
                    let span = e.span.merge(tok.span);
                    e = Expr {
                        kind: ExprKind::Field {
                            base: Box::new(e),
                            name: Ident {
                                name: name.clone(),
                                span: tok.span,
                            },
                        },
                        span,
                    };
                    continue;
                }
                let TokenKind::Int(n) = tok.kind else {
                    return self.err(Diagnostic::error(
                        format!(
                            "expected a field name or tuple field number after `.`, found {}",
                            tok.kind.describe()
                        ),
                        tok.span,
                    ));
                };
                self.advance();
                let Ok(field) = u32::try_from(n) else {
                    return self.err(Diagnostic::error(
                        "tuple field number is too large",
                        tok.span,
                    ));
                };
                let span = e.span.merge(tok.span);
                e = Expr {
                    kind: ExprKind::TupleField {
                        base: Box::new(e),
                        field,
                    },
                    span,
                };
            }
        }
    }

    /// The holes of a string, each parsed as one expression.
    #[inline(never)]
    fn interpolation(&mut self, parts: Vec<StrPart>, span: Span) -> PResult<Expr> {
        let mut out = Vec::with_capacity(parts.len());
        for part in parts {
            out.push(match part {
                StrPart::Lit(text) => InterpPart::Lit(text),
                StrPart::Code(tokens) => InterpPart::Expr(self.hole(tokens)?),
            });
        }
        Ok(Expr {
            kind: ExprKind::Interp(out),
            span,
        })
    }

    fn hole(&mut self, tokens: Vec<Token>) -> PResult<Expr> {
        let outer = std::mem::replace(&mut self.tokens, tokens);
        let pos = std::mem::replace(&mut self.pos, 0);
        let result = self.nested_expr().and_then(|e| {
            self.expect(TokenKind::RBrace, " to close this `{` in the string")?;
            Ok(e)
        });
        self.tokens = outer;
        self.pos = pos;
        result
    }

    fn atom(&mut self) -> PResult<Expr> {
        let tok = self.cur().clone();
        match tok.kind {
            TokenKind::Int(n) => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Int(n),
                    span: tok.span,
                })
            }
            TokenKind::LargeInt(n) => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::LargeInt(n),
                    span: tok.span,
                })
            }
            TokenKind::Char(c) => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Char(c),
                    span: tok.span,
                })
            }
            TokenKind::Float(n) => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Float(n),
                    span: tok.span,
                })
            }
            TokenKind::Str(s) => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Str(s),
                    span: tok.span,
                })
            }
            TokenKind::Interp(parts) => {
                self.advance();
                self.interpolation(parts, tok.span)
            }
            TokenKind::True | TokenKind::False => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Bool(tok.kind == TokenKind::True),
                    span: tok.span,
                })
            }
            TokenKind::Ident(name) => self.ident_atom(name, tok.span),
            TokenKind::LParen => self.paren_atom(tok.span),
            TokenKind::LBracket => self.list_atom(tok.span),
            TokenKind::Pipe | TokenKind::PipePipe => self.closure(),
            TokenKind::LBrace if !self.no_struct => self.brace_atom(tok.span),
            TokenKind::Match => self.match_expr(tok.span),
            TokenKind::Await => {
                self.advance();
                // `await t?` means `(await t)?`, so the operand stops before `?`.
                self.enter()?;
                let operand = self.atom().and_then(|a| self.postfix(a, false));
                self.leave();
                let operand = operand?;
                let span = tok.span.merge(operand.span);
                Ok(Expr {
                    kind: ExprKind::Await(Box::new(operand)),
                    span,
                })
            }
            TokenKind::Minus | TokenKind::Bang => {
                self.advance();
                let op = if tok.kind == TokenKind::Minus {
                    UnaryOp::Neg
                } else {
                    UnaryOp::Not
                };
                let operand = self.expr_bp(Self::PREFIX_BP)?;
                let span = tok.span.merge(operand.span);
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                    span,
                })
            }
            other => self.err(Diagnostic::error(
                format!("expected expression, found {}", other.describe()),
                tok.span,
            )),
        }
    }

    fn ident_atom(&mut self, name: String, span: Span) -> PResult<Expr> {
        self.advance();
        let (name, span) = self.qualified_name(name, span);
        if self.at(&TokenKind::ColonColon) {
            self.variant_expr(Ident { name, span })
        } else if self.at(&TokenKind::LParen) {
            self.call(Ident { name, span })
        } else if self.at(&TokenKind::LBrace)
            && !self.no_struct
            && last_segment(&name).starts_with(|c: char| c.is_uppercase())
        {
            self.struct_lit(Ident { name, span })
        } else {
            Ok(Expr {
                kind: ExprKind::Ident(name),
                span,
            })
        }
    }

    fn paren_atom(&mut self, open: Span) -> PResult<Expr> {
        self.advance();
        let first = self.nested_expr()?;
        if !self.at(&TokenKind::Comma) {
            self.expect(TokenKind::RParen, " to close this parenthesis")?;
            return Ok(first);
        }
        // a tuple: at least two elements
        let mut elems = vec![first];
        while self.at(&TokenKind::Comma) {
            self.advance();
            if self.at(&TokenKind::RParen) {
                break; // trailing comma
            }
            elems.push(self.nested_expr()?);
        }
        let close = self.expect(TokenKind::RParen, " to close this tuple")?;
        let span = open.merge(close.span);
        if elems.len() < 2 {
            return self.err(
                Diagnostic::error("a tuple needs at least two elements", span)
                    .with_note("write `(x)` for a parenthesized value"),
            );
        }
        Ok(Expr {
            kind: ExprKind::Tuple(elems),
            span,
        })
    }

    /// `match x { p => value, ... }` used as an expression.
    #[inline(never)]
    fn match_expr(&mut self, start: Span) -> PResult<Expr> {
        self.advance(); // `match`
        self.enter()?;
        let scrutinee = self.header_expr()?;
        self.expect(TokenKind::LBrace, " to start the match arms")?;
        let mut arms = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            if self.at(&TokenKind::Eof) {
                let span = self.cur().span;
                return self.err(Diagnostic::error(
                    "expected `}` to close this match, found end of file",
                    span,
                ));
            }
            let arm_start = self.cur().span.start;
            let mut pats = vec![self.pattern()?];
            while self.at(&TokenKind::Pipe) {
                self.advance();
                pats.push(self.pattern()?);
            }
            self.expect(TokenKind::FatArrow, " after the pattern")?;
            let body = self.nested_expr()?;
            let span = Span::new(arm_start, self.prev_end());
            arms.push(ExprArm { pats, body, span });
            if self.at(&TokenKind::Comma) {
                self.advance();
            } else if !self.at(&TokenKind::RBrace) {
                let span = self.cur().span;
                return self.err(
                    Diagnostic::error(
                        format!(
                            "expected `,` or `}}` after the match arm, found {}",
                            self.cur().kind.describe()
                        ),
                        span,
                    )
                    .with_note("arms of a `match` expression are separated by commas"),
                );
            }
        }
        let close = self.advance(); // `}`
        self.leave();
        Ok(Expr {
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: start.merge(close.span),
        })
    }

    /// `{}`, `{k: v, ...}` (map) or `{a, b, ...}` (set).
    fn brace_atom(&mut self, open: Span) -> PResult<Expr> {
        self.advance();
        if self.at(&TokenKind::RBrace) {
            let close = self.advance();
            return Ok(Expr {
                kind: ExprKind::MapLit(Vec::new()),
                span: open.merge(close.span),
            });
        }
        let first = self.nested_expr()?;
        if self.at(&TokenKind::Colon) {
            self.map_rest(open, first)
        } else {
            self.set_rest(open, first)
        }
    }

    #[inline(never)]
    fn map_rest(&mut self, open: Span, first: Expr) -> PResult<Expr> {
        self.advance();
        let mut pairs = vec![(first, self.nested_expr()?)];
        while self.at(&TokenKind::Comma) {
            self.advance();
            if self.at(&TokenKind::RBrace) {
                break;
            }
            let k = self.nested_expr()?;
            self.expect(TokenKind::Colon, " between a map key and its value")?;
            pairs.push((k, self.nested_expr()?));
        }
        let close = self.expect(TokenKind::RBrace, " to close this map")?;
        Ok(Expr {
            kind: ExprKind::MapLit(pairs),
            span: open.merge(close.span),
        })
    }

    #[inline(never)]
    fn set_rest(&mut self, open: Span, first: Expr) -> PResult<Expr> {
        let mut elems = vec![first];
        while self.at(&TokenKind::Comma) {
            self.advance();
            if self.at(&TokenKind::RBrace) {
                break;
            }
            elems.push(self.nested_expr()?);
        }
        let close = self.expect(TokenKind::RBrace, " to close this set")?;
        Ok(Expr {
            kind: ExprKind::SetLit(elems),
            span: open.merge(close.span),
        })
    }

    fn list_atom(&mut self, open: Span) -> PResult<Expr> {
        self.advance();
        let mut elems = Vec::new();
        while !self.at(&TokenKind::RBracket) {
            elems.push(self.nested_expr()?);
            if self.at(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        let close = self.expect(TokenKind::RBracket, " to close this list")?;
        Ok(Expr {
            kind: ExprKind::List(elems),
            span: open.merge(close.span),
        })
    }

    /// An expression inside brackets, where struct literals are allowed again.
    fn nested_expr(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.no_struct, false);
        let r = self.expr();
        self.no_struct = saved;
        r
    }

    /// The condition/iterator of `if`, `while`, `for`: `Name {` is the body.
    fn header_expr(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.no_struct, true);
        let r = self.expr();
        self.no_struct = saved;
        r
    }

    fn variant_expr(&mut self, enum_name: Ident) -> PResult<Expr> {
        self.advance(); // `::`
        let variant = self.ident("as the variant name after `::`")?;
        let mut args = Vec::new();
        let mut end = variant.span;
        let parens = self.at(&TokenKind::LParen);
        if parens {
            self.advance();
            while !self.at(&TokenKind::RParen) {
                args.push(self.nested_expr()?);
                if self.at(&TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            end = self
                .expect(TokenKind::RParen, " to close the variant payload")?
                .span;
        }
        Ok(Expr {
            span: enum_name.span.merge(end),
            kind: ExprKind::Variant {
                path: Box::new(VariantPath { enum_name, variant }),
                args,
                parens,
            },
        })
    }

    fn enum_decl(&mut self, public: bool) -> PResult<EnumDecl> {
        let start = self.advance().span.start; // `enum`
        let name = self.ident("as the enum name")?;
        let type_params = self.unbounded_type_params()?;
        self.expect(TokenKind::LBrace, " after the enum name")?;
        let mut variants = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            let vname = self.ident("as a variant name")?;
            let mut payload = Vec::new();
            if self.at(&TokenKind::LParen) {
                self.advance();
                while !self.at(&TokenKind::RParen) {
                    payload.push(self.type_ref()?);
                    if self.at(&TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, " to close the variant payload")?;
            }
            variants.push(VariantDecl {
                name: vname,
                payload,
            });
            if self.at(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::RBrace, " to close the enum")?;
        Ok(EnumDecl {
            public,
            name,
            type_params,
            variants,
            span: Span::new(start, self.prev_end()),
        })
    }

    fn match_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance().span.start; // `match`
        self.enter()?;
        let scrutinee = self.header_expr()?;
        self.expect(TokenKind::LBrace, " to start the match arms")?;
        let mut arms = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            if self.at(&TokenKind::Eof) {
                let span = self.cur().span;
                return self.err(Diagnostic::error(
                    "expected `}` to close this match, found end of file",
                    span,
                ));
            }
            let arm_start = self.cur().span.start;
            let mut pats = vec![self.pattern()?];
            while self.at(&TokenKind::Pipe) {
                self.advance();
                pats.push(self.pattern()?);
            }
            self.expect(TokenKind::FatArrow, " after the pattern")?;
            let body = if self.at(&TokenKind::LBrace) {
                let block = self.block()?;
                if self.at(&TokenKind::Comma) {
                    self.advance();
                }
                block
            } else {
                self.bare_arm_body()?
            };
            arms.push(MatchArm {
                pats,
                span: Span::new(arm_start, self.prev_end()),
                body,
            });
        }
        self.advance(); // `}`
        self.leave();
        Ok(Stmt {
            span: Span::new(start, self.prev_end()),
            kind: StmtKind::Match { scrutinee, arms },
        })
    }

    /// `pattern => statement,`: the statement, as a one-statement block.
    #[inline(never)]
    fn bare_arm_body(&mut self) -> PResult<Block> {
        let (problem, span) = match self.cur().kind {
            TokenKind::Let | TokenKind::Var => (
                Some("declare variables inside a block: `pattern => { ... }`"),
                self.cur().span,
            ),
            TokenKind::Comma | TokenKind::RBrace | TokenKind::Semi | TokenKind::Eof => (
                Some("expected a statement or `{` after `=>`"),
                self.cur().span,
            ),
            _ => (None, self.cur().span),
        };
        if let Some(message) = problem {
            return self.err(Diagnostic::error(message, span));
        }
        let saved = std::mem::replace(&mut self.bare_arm, true);
        let stmt = self.stmt();
        self.bare_arm = saved;
        let stmt = stmt?;
        // after `if`, `match` or a loop the comma is optional, as after a block
        if self.at(&TokenKind::Comma) {
            self.advance();
        } else if !self.at(&TokenKind::RBrace)
            && self.tokens[self.pos - 1].kind != TokenKind::RBrace
        {
            return self.arm_end_error();
        }
        Ok(Block {
            span: stmt.span,
            stmts: vec![stmt],
        })
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        self.enter()?;
        let r = self.pattern_inner();
        self.leave();
        r
    }

    /// `Name { f: p, g, .. }` (the name is already consumed).
    #[inline(never)]
    fn struct_pattern(&mut self, name: String, name_span: Span) -> PResult<Pattern> {
        self.advance(); // `{`
        let mut fields = Vec::new();
        let mut rest = false;
        while !self.at(&TokenKind::RBrace) {
            if self.at(&TokenKind::DotDot) {
                self.advance();
                rest = true;
                break;
            }
            let f = self.ident("as a field name in the struct pattern")?;
            let sub = if self.at(&TokenKind::Colon) {
                self.advance();
                Some(self.pattern()?)
            } else {
                None
            };
            fields.push((f, sub));
            if self.at(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        let close = self.expect(TokenKind::RBrace, " to close the struct pattern")?;
        Ok(Pattern {
            kind: PatKind::Struct(Box::new(StructPat {
                name: Ident {
                    name,
                    span: name_span,
                },
                fields,
                rest,
            })),
            span: name_span.merge(close.span),
        })
    }

    fn pattern_inner(&mut self) -> PResult<Pattern> {
        let tok = self.cur().clone();
        let simple = |kind: PatKind, span: Span| Ok(Pattern { kind, span });
        match tok.kind {
            TokenKind::Ident(name) => {
                self.advance();
                let (name, name_span) = self.qualified_name(name, tok.span);
                let tok = Token {
                    kind: TokenKind::Eof,
                    span: name_span,
                };
                if self.at(&TokenKind::ColonColon) {
                    self.advance();
                    let variant = self.ident("as the variant name after `::`")?;
                    let mut args = Vec::new();
                    let mut end = variant.span;
                    if self.at(&TokenKind::LParen) {
                        self.advance();
                        while !self.at(&TokenKind::RParen) {
                            args.push(self.pattern()?);
                            if self.at(&TokenKind::Comma) {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                        end = self
                            .expect(TokenKind::RParen, " to close the variant pattern")?
                            .span;
                    }
                    let span = tok.span.merge(end);
                    return simple(
                        PatKind::Variant {
                            path: Box::new(VariantPath {
                                enum_name: Ident {
                                    name,
                                    span: tok.span,
                                },
                                variant,
                            }),
                            args,
                        },
                        span,
                    );
                }
                // `Ok(..)` and `Err(..)` are the variants of `Result`, `Some(..)`
                // the one of `Option` that carries a value.
                if matches!(name.as_str(), "Ok" | "Err" | "Some") && self.at(&TokenKind::LParen) {
                    self.advance();
                    let mut args = Vec::new();
                    while !self.at(&TokenKind::RParen) {
                        args.push(self.pattern()?);
                        if self.at(&TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    let end = self
                        .expect(TokenKind::RParen, " to close the variant pattern")?
                        .span;
                    return simple(
                        PatKind::Variant {
                            path: Box::new(VariantPath {
                                enum_name: Ident {
                                    name: if name == "Some" {
                                        "Option".to_string()
                                    } else {
                                        "Result".to_string()
                                    },
                                    span: tok.span,
                                },
                                variant: Ident {
                                    name,
                                    span: tok.span,
                                },
                            }),
                            args,
                        },
                        tok.span.merge(end),
                    );
                }
                if self.at(&TokenKind::LBrace)
                    && last_segment(&name).starts_with(|c: char| c.is_uppercase())
                {
                    return self.struct_pattern(name, tok.span);
                }
                if name == "_" {
                    simple(PatKind::Wild, tok.span)
                } else {
                    simple(PatKind::Bind(name), tok.span)
                }
            }
            TokenKind::Int(n) => {
                self.advance();
                simple(PatKind::Int(n), tok.span)
            }
            TokenKind::Minus => {
                self.advance();
                let next = self.cur().clone();
                let TokenKind::Int(n) = next.kind else {
                    return self.err(Diagnostic::error(
                        "expected an integer literal after `-` in a pattern",
                        next.span,
                    ));
                };
                self.advance();
                simple(PatKind::Int(n.wrapping_neg()), tok.span.merge(next.span))
            }
            TokenKind::True | TokenKind::False => {
                self.advance();
                simple(PatKind::Bool(tok.kind == TokenKind::True), tok.span)
            }
            TokenKind::Char(c) => {
                self.advance();
                simple(PatKind::Char(c), tok.span)
            }
            TokenKind::Str(s) => {
                self.advance();
                simple(PatKind::Str(s), tok.span)
            }
            TokenKind::Interp(_) => self.err(Diagnostic::error(
                "patterns cannot use interpolation (write `{{` for a literal brace)",
                tok.span,
            )),
            TokenKind::Float(_) => self.err(
                Diagnostic::error(
                    "floating-point literals cannot be used as patterns",
                    tok.span,
                )
                .with_note("compare floats with `==` in an `if` instead"),
            ),
            TokenKind::LParen => {
                self.advance();
                let mut elems = Vec::new();
                let mut trailing = false;
                while !self.at(&TokenKind::RParen) {
                    elems.push(self.pattern()?);
                    trailing = false;
                    if self.at(&TokenKind::Comma) {
                        self.advance();
                        trailing = true;
                    } else {
                        break;
                    }
                }
                let close = self.expect(TokenKind::RParen, " to close this pattern")?;
                let span = tok.span.merge(close.span);
                if elems.len() == 1 && !trailing {
                    return Ok(elems.remove(0)); // plain grouping
                }
                if elems.len() < 2 {
                    return self.err(Diagnostic::error(
                        "a tuple pattern needs at least two elements",
                        span,
                    ));
                }
                simple(PatKind::Tuple(elems), span)
            }
            other => self.err(Diagnostic::error(
                format!("expected a pattern, found {}", other.describe()),
                tok.span,
            )),
        }
    }

    fn struct_decl(&mut self, public: bool) -> PResult<StructDecl> {
        let start = self.advance().span.start; // `struct`
        let name = self.ident("as the struct name")?;
        let type_params = self.unbounded_type_params()?;
        self.expect(TokenKind::LBrace, " after the struct name")?;
        let mut fields = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            let fname = self.ident("as a field name")?;
            self.expect(TokenKind::Colon, " after the field name")?;
            let ty = self.type_ref()?;
            fields.push(Param { name: fname, ty });
            if self.at(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::RBrace, " to close the struct")?;
        Ok(StructDecl {
            public,
            name,
            type_params,
            fields,
            span: Span::new(start, self.prev_end()),
        })
    }

    fn struct_lit(&mut self, name: Ident) -> PResult<Expr> {
        self.expect(TokenKind::LBrace, "")?;
        let mut fields = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            let fname = self.ident("as a field name")?;
            self.expect(TokenKind::Colon, " after the field name")?;
            let value = self.nested_expr()?;
            fields.push((fname, value));
            if self.at(&TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        let close = self.expect(TokenKind::RBrace, " to close the struct literal")?;
        let span = name.span.merge(close.span);
        Ok(Expr {
            kind: ExprKind::StructLit { name, fields },
            span,
        })
    }

    fn call(&mut self, callee: Ident) -> PResult<Expr> {
        let (args, close) = self.call_args()?;
        let span = callee.span.merge(close);
        Ok(Expr {
            kind: ExprKind::Call { callee, args },
            span,
        })
    }

    /// `(a, b)` of a call, and the span of the closing parenthesis.
    fn call_args(&mut self) -> PResult<(Vec<Expr>, Span)> {
        self.expect(TokenKind::LParen, "")?;
        let mut args = Vec::new();
        if !self.at(&TokenKind::RParen) {
            loop {
                args.push(self.nested_expr()?);
                if self.at(&TokenKind::Comma) {
                    self.advance();
                    if self.at(&TokenKind::RParen) {
                        break; // trailing comma
                    }
                } else {
                    break;
                }
            }
        }
        let close = self.expect(TokenKind::RParen, " to close this call")?;
        Ok((args, close.span))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(src: &str) -> Program {
        let (p, d) = parse(src);
        assert!(d.is_empty(), "unexpected diagnostics: {d:?}");
        p
    }

    fn errs(src: &str) -> Vec<String> {
        parse(src).1.into_iter().map(|d| d.message).collect()
    }

    /// S-expression rendering to assert precedence/associativity.
    fn sexp(e: &Expr) -> String {
        match &e.kind {
            ExprKind::Await(x) => format!("(await {})", sexp(x)),
            ExprKind::Try(x) => format!("(? {})", sexp(x)),
            ExprKind::Int(n) => n.to_string(),
            ExprKind::CallValue { .. } | ExprKind::Closure(_) => "closure".to_string(),
            ExprKind::LargeInt(n) => n.to_string(),
            ExprKind::Char(c) => format!("{c:?}"),
            ExprKind::Float(n) => format!("{n:?}"),
            ExprKind::Interp(parts) => {
                let a: Vec<_> = parts
                    .iter()
                    .map(|p| match p {
                        InterpPart::Lit(s) => format!("{s:?}"),
                        InterpPart::Expr(e) => sexp(e),
                    })
                    .collect();
                format!("(str {})", a.join(" "))
            }
            ExprKind::List(es) => {
                let a: Vec<_> = es.iter().map(sexp).collect();
                format!("[{}]", a.join(", "))
            }
            ExprKind::Tuple(es) => {
                let a: Vec<_> = es.iter().map(sexp).collect();
                format!("({})", a.join(", "))
            }
            ExprKind::Index { base, index } => format!("{}[{}]", sexp(base), sexp(index)),
            ExprKind::TupleField { base, field } => format!("{}.{field}", sexp(base)),
            ExprKind::Match { scrutinee, arms } => {
                format!("match {} [{}]", sexp(scrutinee), arms.len())
            }
            ExprKind::MapLit(ps) => {
                let xs: Vec<String> = ps
                    .iter()
                    .map(|(k, v)| format!("{}: {}", sexp(k), sexp(v)))
                    .collect();
                format!("{{{}}}", xs.join(", "))
            }
            ExprKind::SetLit(es) => {
                let xs: Vec<String> = es.iter().map(sexp).collect();
                format!("set{{{}}}", xs.join(", "))
            }
            ExprKind::Field { base, name } => format!("{}.{}", sexp(base), name.name),
            ExprKind::MethodCall { base, method, args } => {
                let xs: Vec<String> = args.iter().map(sexp).collect();
                format!("{}.{}({})", sexp(base), method.name, xs.join(", "))
            }
            ExprKind::Variant { path, args, .. } => {
                let xs: Vec<String> = args.iter().map(sexp).collect();
                format!(
                    "{}::{}({})",
                    path.enum_name.name,
                    path.variant.name,
                    xs.join(", ")
                )
            }
            ExprKind::StructLit { name, fields } => {
                let fs: Vec<String> = fields
                    .iter()
                    .map(|(n, e)| format!("{}: {}", n.name, sexp(e)))
                    .collect();
                format!("{} {{{}}}", name.name, fs.join(", "))
            }
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Str(s) => format!("{s:?}"),
            ExprKind::Ident(n) => n.clone(),
            ExprKind::Unary { op, operand } => format!("({} {})", op.symbol(), sexp(operand)),
            ExprKind::Binary { op, lhs, rhs } => {
                format!("({} {} {})", op.symbol(), sexp(lhs), sexp(rhs))
            }
            ExprKind::Call { callee, args } => {
                let a: Vec<_> = args.iter().map(sexp).collect();
                format!("{}({})", callee.name, a.join(", "))
            }
        }
    }

    fn expr_of(src: &str) -> String {
        let p = ok(&format!("{src};"));
        match &p.stmts[0].kind {
            StmtKind::Expr(e) => sexp(e),
            other => panic!("not an expression statement: {other:?}"),
        }
    }

    #[test]
    fn precedence_and_associativity() {
        assert_eq!(expr_of("1 + 2 * 3"), "(+ 1 (* 2 3))");
        assert_eq!(expr_of("1 - 2 - 3"), "(- (- 1 2) 3)");
        assert_eq!(expr_of("(1 + 2) * 3"), "(* (+ 1 2) 3)");
        assert_eq!(expr_of("a || b && c"), "(|| a (&& b c))");
        assert_eq!(expr_of("a == b < c"), "(== a (< b c))");
        assert_eq!(expr_of("1 + 2 < 3 + 4"), "(< (+ 1 2) (+ 3 4))");
        assert_eq!(expr_of("-a * b"), "(* (- a) b)");
        assert_eq!(expr_of("!a && b"), "(&& (! a) b)");
        assert_eq!(expr_of("- -1"), "(- (- 1))");
        assert_eq!(expr_of("10 % 3 * 2"), "(* (% 10 3) 2)");
    }

    #[test]
    fn question_mark_precedence() {
        assert_eq!(expr_of("-a?"), "(- (? a))");
        assert_eq!(expr_of("a? + b?"), "(+ (? a) (? b))");
        assert_eq!(expr_of("a??"), "(? (? a))");
        // the `?` of `await t?` applies to what the task produced
        assert_eq!(expr_of("await t?"), "(? (await t))");
        assert_eq!(expr_of("await await t?"), "(? (await (await t)))");
    }

    #[test]
    fn float_expressions() {
        assert_eq!(expr_of("1.5 + 2.0 * 3.25"), "(+ 1.5 (* 2.0 3.25))");
        assert_eq!(expr_of("-1.5"), "(- 1.5)");
        assert_eq!(expr_of("f(0.5, 1e2)"), "f(0.5, 100.0)");
    }

    #[test]
    fn calls() {
        assert_eq!(expr_of("print(1 + 2)"), "print((+ 1 2))");
        assert_eq!(expr_of("f()"), "f()");
        assert_eq!(expr_of("f(1, 2,)"), "f(1, 2)");
    }

    #[test]
    fn let_with_and_without_annotation() {
        let p = ok("let a: Int = 1; let b = true;");
        assert!(matches!(
            &p.stmts[0].kind,
            StmtKind::Let { ty: Some(t), .. } if t.name == "Int"
        ));
        assert!(matches!(&p.stmts[1].kind, StmtKind::Let { ty: None, .. }));
    }

    #[test]
    fn if_else_chain() {
        let p = ok("if a { x; } else if b { y; } else { z; }");
        let StmtKind::If { else_branch, .. } = &p.stmts[0].kind else {
            panic!()
        };
        let Some(Else::If(inner)) = else_branch else {
            panic!("expected else-if")
        };
        assert!(matches!(
            &inner.kind,
            StmtKind::If {
                else_branch: Some(Else::Block(_)),
                ..
            }
        ));
    }

    #[test]
    fn spans_cover_statements() {
        let src = "let x = 1;";
        let p = ok(src);
        assert_eq!(p.stmts[0].span, Span::new(0, src.len()));
    }

    #[test]
    fn missing_semicolon_points_after_previous_token() {
        let src = "let x = 1\nprint(x);";
        let (_, d) = parse(src);
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("expected `;`"));
        assert_eq!(d[0].span.start, 9); // right after the `1`
    }

    #[test]
    fn uninitialized_let_is_rejected() {
        let e = errs("let x: Int;");
        assert!(e[0].contains("expected `=`"), "{e:?}");
        assert!(e[0].contains("must be initialized"));
    }

    #[test]
    fn reports_expected_expression() {
        let e = errs("let x = ;");
        assert!(e[0].contains("expected expression, found `;`"), "{e:?}");
    }

    #[test]
    fn traits_and_their_implementations() {
        let p = ok(
            "pub trait S { fn a(self) -> Int; fn b(self) {} } struct P { x: Int } \
                    impl S for P { fn a(self) -> Int { return 1; } }",
        );
        assert!(p.funcs.is_empty());
        let t = &p.traits[0];
        assert!(t.public && !t.methods[0].has_body && t.methods[1].has_body);
        assert_eq!(t.methods[0].decl.name.name, "S.a");
        assert_eq!(t.methods[0].decl.params[0].ty.name, "S");
        assert_eq!(p.impls[0].methods[0].name.name, "P.a");
        assert_eq!(p.impls[0].methods[0].params[0].ty.name, "P");
    }

    #[test]
    fn trait_declarations_reject_what_they_cannot_hold() {
        assert!(errs("trait S { pub fn a(self); }")[0].contains("visibility of the trait"));
        assert!(errs("trait S { async fn a(self); }")[0].contains("cannot be `async`"));
        assert!(errs("trait S { fn a(x: Int); }")[0].contains("takes `self`"));
        assert!(errs("trait S { fn a(self) }")[0].contains("expected `{` or `;`"));
        assert!(errs("impl S for P { pub fn a(self) {} }")[0].contains("visibility of the trait"));
    }

    #[test]
    fn recovers_and_reports_multiple_errors() {
        let (p, d) = parse("let = 1;\nlet ok = 2;\nlet y = ;\nlet z = 3;");
        assert_eq!(d.len(), 2, "{d:?}");
        // the valid statements still parse
        assert_eq!(p.stmts.len(), 2);
    }

    #[test]
    fn recovery_inside_blocks() {
        let (p, d) = parse("if true { let = 1; let a = 2; }\nlet b = 3;");
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(p.stmts.len(), 2);
    }

    #[test]
    fn unclosed_block_and_paren() {
        assert!(errs("if true { let a = 1;")[0].contains("expected `}`"));
        assert!(errs("print((1 + 2);")[0].contains("expected `)`"));
        assert!(errs("print(1;")[0].contains("expected `)`"));
    }

    #[test]
    fn stray_closing_brace() {
        assert!(errs("}")[0].contains("unmatched `}`"));
    }

    #[test]
    fn lexer_errors_are_included() {
        let e = errs("let s = \"abc;");
        assert!(e.iter().any(|m| m.contains("unterminated string")));
    }

    #[test]
    fn terminates_on_garbage() {
        for src in [
            "",
            ")",
            "(((",
            "let let let",
            "} } }",
            "if if if",
            ";;;;",
            "else",
        ] {
            let _ = parse(src);
        }
    }

    #[test]
    fn deep_nesting_is_rejected_not_overflowed() {
        let src = format!("{}1{};", "(".repeat(10_000), ")".repeat(10_000));
        assert!(errs(&src)[0].contains("nested too deeply"));

        let src = format!("let x = {};", vec!["1"; 10_000].join(" + "));
        assert!(errs(&src)[0].contains("too long or deeply nested"));

        let src = format!("{}{}", "if true {".repeat(5_000), "}".repeat(5_000));
        assert!(errs(&src)[0].contains("nested too deeply"));
    }

    #[test]
    fn var_assignment_and_compound_assignment() {
        let p = ok("var x = 1; x = 2; x += 3; x -= 1; x *= 2; x /= 2; x %= 5;");
        assert!(matches!(
            &p.stmts[0].kind,
            StmtKind::Let { mutable: true, .. }
        ));
        let ops: Vec<_> = p.stmts[1..]
            .iter()
            .map(|s| match &s.kind {
                StmtKind::Assign { op, .. } => *op,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            ops,
            [
                None,
                Some(BinaryOp::Add),
                Some(BinaryOp::Sub),
                Some(BinaryOp::Mul),
                Some(BinaryOp::Div),
                Some(BinaryOp::Rem)
            ]
        );
        assert!(matches!(
            ok("let x = 1;").stmts[0].kind,
            StmtKind::Let { mutable: false, .. }
        ));
    }

    #[test]
    fn equality_statement_is_not_an_assignment() {
        let p = ok("x == 1;");
        assert!(matches!(p.stmts[0].kind, StmtKind::Expr(_)));
    }

    #[test]
    fn loops_and_jumps() {
        let p = ok("while a < 3 { a += 1; continue; } loop { break; } { let x = 1; }");
        assert!(matches!(p.stmts[0].kind, StmtKind::While { .. }));
        assert!(matches!(p.stmts[1].kind, StmtKind::Loop { .. }));
        assert!(matches!(p.stmts[2].kind, StmtKind::Block(_)));
        let StmtKind::While { body, .. } = &p.stmts[0].kind else {
            panic!()
        };
        assert!(matches!(body.stmts[1].kind, StmtKind::Continue));
    }

    #[test]
    fn loop_syntax_errors() {
        assert!(errs("while { }")[0].contains("expected expression"));
        assert!(errs("loop")[0].contains("expected `{`"));
        assert!(errs("break")[0].contains("expected `;` after `break`"));
        assert!(errs("x = ;")[0].contains("expected expression"));
        assert!(errs("x += 1")[0].contains("expected `;` after assignment"));
    }

    #[test]
    fn function_declarations() {
        let p = ok("fn add(a: Int, b: Int,) -> Int { return a + b; }\nfn hi() { print(\"x\"); }\nprint(add(1, 2));");
        assert_eq!(p.funcs.len(), 2);
        assert_eq!(p.stmts.len(), 1);
        let f = &p.funcs[0];
        assert_eq!(f.name.name, "add");
        assert_eq!(f.params.len(), 2);
        assert_eq!(f.ret.as_ref().unwrap().name, "Int");
        assert!(p.funcs[1].ret.is_none());
        assert!(p.funcs[1].params.is_empty());
    }

    #[test]
    fn return_statements() {
        let p = ok("fn f() -> Int { return 1 + 2; } fn g() { return; }");
        let StmtKind::Return(Some(_)) = &p.funcs[0].body.stmts[0].kind else {
            panic!()
        };
        assert!(matches!(
            p.funcs[1].body.stmts[0].kind,
            StmtKind::Return(None)
        ));
    }

    #[test]
    fn function_syntax_errors() {
        assert!(errs("fn () { }")[0].contains("expected identifier as the function name"));
        assert!(errs("fn f { }")[0].contains("expected `(`"));
        assert!(errs("fn f(a) { }")[0].contains("parameters need a type"));
        assert!(errs("fn f(a: Int { }")[0].contains("expected `)`"));
        assert!(errs("fn f() -> { }")[0].contains("expected identifier as a type name"));
        assert!(errs("fn f()")[0].contains("expected `{`"));
        assert!(errs("return 1")[0].contains("expected `;` after `return`"));
    }

    #[test]
    fn impl_blocks_declare_qualified_functions() {
        let p = ok("impl P { pub fn a(self, n: Int) {} async fn b() {} }");
        let names: Vec<&str> = p.funcs.iter().map(|f| f.name.name.as_str()).collect();
        assert_eq!(names, ["P.a", "P.b"]);
        assert_eq!(p.funcs[0].params[0].ty.name, "P");
        assert!(p.funcs[0].public && p.funcs[1].is_async);
        assert_eq!(
            p.funcs[1].owner.as_ref().map(|o| o.name.as_str()),
            Some("P")
        );
    }

    #[test]
    fn a_bad_method_does_not_break_the_rest_of_the_impl() {
        let (p, d) = parse("impl P { fn a(x) { if true {} } pub async fn b() {} } let z = 1;");
        assert_eq!(d.len(), 1, "{d:?}");
        assert!(d[0].message.contains("parameters need a type"));
        assert_eq!(p.funcs.len(), 1);
        assert_eq!(p.funcs[0].name.name, "P.b");
        assert_eq!(p.stmts.len(), 1);
        let e = errs("impl P { let y = 1; fn b() {} }");
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("expected `fn` in this `impl` block"));
    }

    #[test]
    fn nested_functions_are_rejected() {
        let e = errs("fn f() { fn g() { } }");
        assert!(e[0].contains("only be declared at the top level"), "{e:?}");
        let e = errs("if true { fn g() { } }");
        assert!(e[0].contains("top level"), "{e:?}");
    }

    #[test]
    fn recovery_continues_after_a_bad_function() {
        let (p, d) = parse("fn broken( { }\nfn ok() { }\nlet x = 1;");
        assert!(!d.is_empty());
        assert_eq!(p.funcs.len(), 1);
        assert_eq!(p.stmts.len(), 1);
    }

    #[test]
    fn list_tuple_index_and_field_expressions() {
        assert_eq!(expr_of("[1, 2, 3]"), "[1, 2, 3]");
        assert_eq!(expr_of("[]"), "[]");
        assert_eq!(expr_of("[1, 2,]"), "[1, 2]");
        assert_eq!(expr_of("(1, \"a\", true)"), "(1, \"a\", true)");
        assert_eq!(expr_of("(1, 2,)"), "(1, 2)");
        assert_eq!(expr_of("xs[0]"), "xs[0]");
        assert_eq!(expr_of("xs[i + 1][j]"), "xs[(+ i 1)][j]");
        assert_eq!(expr_of("t.0"), "t.0");
        assert_eq!(expr_of("t.0.1"), "t.0.1");
        assert_eq!(expr_of("f(1)[2].0"), "f(1)[2].0");
        assert_eq!(expr_of("(1, 2).1"), "(1, 2).1");
        // postfix binds tighter than unary and binary operators
        assert_eq!(expr_of("-xs[0] * 2"), "(* (- xs[0]) 2)");
        assert_eq!(
            expr_of("!flags[1] && t.0 > 1"),
            "(&& (! flags[1]) (> t.0 1))"
        );
        // parentheses still just group
        assert_eq!(expr_of("(1 + 2) * 3"), "(* (+ 1 2) 3)");
    }

    #[test]
    fn composite_type_annotations() {
        let p = ok("let a: List<Int> = x; let b: (Int, String) = x; let c: List<List<Float>> = x; let d: List<(Int, Int)> = x;");
        let ty = |i: usize| match &p.stmts[i].kind {
            StmtKind::Let { ty: Some(t), .. } => t.clone(),
            other => panic!("{other:?}"),
        };
        let a = ty(0);
        assert_eq!(
            (a.name.as_str(), a.args.len(), a.is_tuple),
            ("List", 1, false)
        );
        let b = ty(1);
        assert!(b.is_tuple && b.args.len() == 2 && b.name.is_empty());
        let c = ty(2);
        assert_eq!(c.args[0].args[0].name, "Float");
        let d = ty(3);
        assert!(d.args[0].is_tuple);
    }

    #[test]
    fn index_assignment_statements() {
        let p = ok("xs[0] = 1; xs[i + 1] += 2; x = 3;");
        let StmtKind::Assign { index, op, .. } = &p.stmts[0].kind else {
            panic!()
        };
        assert!(index.is_some() && op.is_none());
        let StmtKind::Assign { index, op, .. } = &p.stmts[1].kind else {
            panic!()
        };
        assert!(index.is_some() && op.is_some());
        let StmtKind::Assign { index, .. } = &p.stmts[2].kind else {
            panic!()
        };
        assert!(index.is_none());
        // an indexed expression that is not assigned stays an expression statement
        assert!(matches!(ok("xs[0];").stmts[0].kind, StmtKind::Expr(_)));
        assert!(matches!(ok("xs[0] == 1;").stmts[0].kind, StmtKind::Expr(_)));
    }

    #[test]
    fn collection_syntax_errors() {
        assert!(errs("(1,);")[0].contains("at least two elements"));
        assert!(errs("();")[0].contains("expected expression, found `)`"));
        assert!(errs("[1, 2;")[0].contains("expected `]`"));
        assert!(errs("xs[1;")[0].contains("expected `]`"));
        assert!(errs("t.;")[0].contains("tuple field number"));
        assert!(errs("let a: List<Int = x;")[0].contains("expected `>`"));
        assert!(errs("let a: (Int, = x;")[0].contains("expected identifier as a type name"));
        assert!(errs("f(x) = 2;")[0].contains("invalid assignment target"));
        assert!(errs("1 = 2;")[0].contains("invalid assignment target"));
    }

    #[test]
    fn hostile_postfix_and_type_nesting_is_bounded() {
        let src = format!("let x = a{};", "[0]".repeat(50_000));
        assert!(errs(&src)[0].contains("too long or deeply nested"));
        let src = format!("let x = a{};", ".0".repeat(50_000));
        assert!(errs(&src)[0].contains("too long or deeply nested"));
        let src = format!(
            "let x: {}Int{} = 1;",
            "List<".repeat(50_000),
            ">".repeat(50_000)
        );
        assert!(errs(&src)[0].contains("nested too deeply"));
        let src = format!("let x = {}1{};", "[".repeat(50_000), "]".repeat(50_000));
        assert!(errs(&src)[0].contains("nested too deeply"));
        // many unmatched index openers must stay linear, not quadratic
        let src = "a[ ".repeat(30_000) + ";";
        let started = std::time::Instant::now();
        let _ = parse(&src);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn error_count_is_capped() {
        let src = "let = 1;\n".repeat(10_000);
        let (_, d) = parse(&src);
        assert!(d.len() <= MAX_ERRORS + 2, "{} diagnostics", d.len());
        assert!(d.last().unwrap().message.contains("too many errors"));

        // Hostile nesting must not produce one error per nesting level.
        let (_, d) = parse(&"if true {".repeat(20_000));
        assert!(d.len() <= MAX_ERRORS + 2, "{} diagnostics", d.len());
    }

    #[test]
    fn moderately_long_chains_are_fine() {
        let src = format!("let x = {};", vec!["1"; 200].join(" + "));
        ok(&src);
    }

    #[test]
    fn never_panics_on_prefixes() {
        let src = "let a: Int = 1 + 2 * (3 - 4);\nif a >= 1 && !false { print(\"x\"); } else if a { } else { }";
        for end in 0..=src.len() {
            if src.is_char_boundary(end) {
                let _ = parse(&src[..end]);
            }
        }
    }

    #[test]
    fn for_statements() {
        let p = ok("for x in xs { } for i in 0..n + 1 { print(i); }");
        let StmtKind::For { var, end, .. } = &p.stmts[0].kind else {
            panic!()
        };
        assert!(var.name == "x" && end.is_none());
        let StmtKind::For { end, .. } = &p.stmts[1].kind else {
            panic!()
        };
        assert!(end.is_some());
        assert!(errs("for in xs { }")[0].contains("loop variable"));
        assert!(errs("for x xs { }")[0].contains("expected `in`"));
        assert!(errs("for x in { }")[0].contains("expected expression"));
        let deep = "for x in xs { ".repeat(5000);
        assert!(errs(&deep)[0].contains("nested too deeply"));
    }

    #[test]
    fn struct_declarations_literals_and_fields() {
        let p = ok("struct P { x: Int, y: List<Int>, } struct Q { a: P }");
        assert_eq!(p.structs.len(), 2);
        assert_eq!(p.structs[0].fields.len(), 2);
        assert_eq!(p.structs[0].name.name, "P");
        assert_eq!(expr_of("P { x: 1, y: [2] }"), "P {x: 1, y: [2]}");
        assert_eq!(expr_of("P { x: 1, }"), "P {x: 1}");
        assert_eq!(expr_of("p.x"), "p.x");
        assert_eq!(expr_of("p.a.x + t.0"), "(+ p.a.x t.0)");
        assert_eq!(expr_of("f(P { x: 1 }).x"), "f(P {x: 1}).x");
        assert_eq!(expr_of("xs[0].x"), "xs[0].x");
        // lowercase names are never struct literals
        assert!(matches!(ok("if x { }").stmts[0].kind, StmtKind::If { .. }));
    }

    #[test]
    fn struct_literal_vs_block_in_headers() {
        // `Name {` opens the body in `if`/`while`/`for` headers...
        let p = ok("if flag == Red { print(1); } while Done { } for x in Items { }");
        assert_eq!(p.stmts.len(), 3);
        // ...but parentheses bring struct literals back
        let p = ok("if (P { x: 1 }).x == 1 { print(1); }");
        assert_eq!(p.stmts.len(), 1);
        let p = ok("if f(P { x: 1 }) { let q = P { x: 2 }; }");
        assert_eq!(p.stmts.len(), 1);
    }

    #[test]
    fn field_assignment_statements() {
        let p = ok("p.x = 1; p.y += 2; x = 3; p.x == 1;");
        let StmtKind::Assign {
            field, index, op, ..
        } = &p.stmts[0].kind
        else {
            panic!()
        };
        assert!(field.as_ref().is_some_and(|f| f.name == "x") && index.is_none() && op.is_none());
        let StmtKind::Assign { field, op, .. } = &p.stmts[1].kind else {
            panic!()
        };
        assert!(field.is_some() && op.is_some());
        let StmtKind::Assign { field, .. } = &p.stmts[2].kind else {
            panic!()
        };
        assert!(field.is_none());
        assert!(matches!(p.stmts[3].kind, StmtKind::Expr(_)));
        assert!(errs("f().x = 1;")[0].contains("invalid assignment target"));
    }

    #[test]
    fn struct_syntax_errors() {
        assert!(errs("struct { x: Int }")[0].contains("struct name"));
        assert!(errs("struct P { x Int }")[0].contains("expected `:`"));
        assert!(errs("struct P { x: Int")[0].contains("expected `}`"));
        assert!(errs("struct P { 1: Int }")[0].contains("field name"));
        assert!(errs("{ struct P { x: Int } }")[0].contains("top level"));
        assert!(errs("let p = P { x 1 };")[0].contains("expected `:`"));
        assert!(errs("let p = P { x: 1;")[0].contains("expected `}`"));
        assert!(errs("p.;")[0].contains("field name or tuple field number"));
    }

    #[test]
    fn enum_declarations_and_variant_expressions() {
        let p = ok("enum Shape { Circle(Float), Rect(Float, Float), Empty, }");
        assert_eq!(p.enums.len(), 1);
        let v = &p.enums[0].variants;
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].payload.len(), 1);
        assert_eq!(v[1].payload.len(), 2);
        assert!(v[2].payload.is_empty());
        assert_eq!(expr_of("Shape::Empty"), "Shape::Empty()");
        assert_eq!(expr_of("Shape::Rect(1.0, 2.0)"), "Shape::Rect(1.0, 2.0)");
        assert_eq!(expr_of("Shape::Circle(f(x))"), "Shape::Circle(f(x))");
        assert!(errs("enum { A }")[0].contains("enum name"));
        assert!(errs("enum E { A(Int }")[0].contains("expected `)`"));
        assert!(errs("{ enum E { A } }")[0].contains("top level"));
        assert!(errs("let x = E::;")[0].contains("variant name"));
    }

    fn arms_of(src: &str) -> Vec<MatchArm> {
        match ok(src).stmts.remove(0).kind {
            StmtKind::Match { arms, .. } => arms,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn match_statements_and_patterns() {
        let arms = arms_of(
            "match s { Shape::Circle(r) => { } Shape::Rect(w, _) | Shape::Empty => { }, \
             (1, -2) => { } \"a\" => { } true => { } _ => { } x => { } }",
        );
        assert_eq!(arms.len(), 7);
        assert!(matches!(&arms[0].pats[0].kind, PatKind::Variant { args, .. } if args.len() == 1));
        assert_eq!(arms[1].pats.len(), 2);
        assert!(matches!(&arms[2].pats[0].kind, PatKind::Tuple(t) if t.len() == 2));
        assert!(
            matches!(&arms[2].pats[0].kind, PatKind::Tuple(t) if t[1].kind == PatKind::Int(-2))
        );
        assert!(matches!(&arms[3].pats[0].kind, PatKind::Str(s) if s == "a"));
        assert!(matches!(&arms[4].pats[0].kind, PatKind::Bool(true)));
        assert!(matches!(&arms[5].pats[0].kind, PatKind::Wild));
        assert!(matches!(&arms[6].pats[0].kind, PatKind::Bind(n) if n == "x"));
        // the scrutinee is not parsed as a struct literal
        assert_eq!(arms_of("match Red { _ => { } }").len(), 1);
        assert_eq!(arms_of("match (P { x: 1 }).x { _ => { } }").len(), 1);
        assert_eq!(arms_of("match x { }").len(), 0);
        // grouping parentheses
        assert!(matches!(
            &arms_of("match x { (a) => { } }")[0].pats[0].kind,
            PatKind::Bind(_)
        ));
    }

    #[test]
    fn match_syntax_errors() {
        assert!(errs("match x { 1 => print(1); }")[0].contains("expected `,` or `}`"));
        assert!(errs("match x { 1.5 => { } }")[0].contains("floating-point"));
        assert!(errs("match x { 1 { } }")[0].contains("expected `=>`"));
        assert!(errs("match x { (1,) => { } }")[0].contains("at least two"));
        assert!(errs("match x { => { } }")[0].contains("expected a pattern"));
        assert!(errs("match x { 1 => { }")[0].contains("end of file"));
        assert!(errs("match x { - a => { } }")[0].contains("integer literal after `-`"));
        let deep = format!(
            "match x {{ {}1{} => {{ }} }}",
            "(".repeat(5000),
            ", 2)".repeat(5000)
        );
        assert!(errs(&deep)[0].contains("nested too deeply"));
        let deep = "match x { _ => { match x { _ => { ".repeat(3000);
        assert!(errs(&deep)[0].contains("nested too deeply"));
        let deep = "match x { _ => ".repeat(3000);
        assert!(errs(&deep)[0].contains("nested too deeply"));
    }

    #[test]
    fn map_and_set_literals() {
        assert_eq!(expr_of("({})"), "{}");
        assert_eq!(expr_of("({\"a\": 1, \"b\": 2,})"), "{\"a\": 1, \"b\": 2}");
        assert_eq!(expr_of("({1, 2, 3})"), "set{1, 2, 3}");
        assert_eq!(expr_of("({x,})"), "set{x}");
        assert_eq!(expr_of("({ {1: [2]}: 3 })"), "{{1: [2]}: 3}");
        // a block statement is still a block
        assert!(matches!(
            ok("{ print(1); }").stmts[0].kind,
            StmtKind::Block(_)
        ));
        assert!(matches!(
            ok("let m = {1: 2}; m[1];").stmts[1].kind,
            StmtKind::Expr(_)
        ));
        let p = ok("let m: Map<String, List<Int>> = {}; let s: Set<Int> = {};");
        assert_eq!(p.stmts.len(), 2);
        assert!(errs("let m = {1: 2;")[0].contains("expected `}`"));
        assert!(errs("let m = {1: 2, 3};")[0].contains("expected `:`"));
        assert!(errs("let s = {1, 2;")[0].contains("expected `}`"));
        let deep = format!("let x = {}1{};", "{".repeat(5000), "}".repeat(5000));
        assert!(errs(&deep)[0].contains("nested too deeply"));
    }

    #[test]
    fn nested_assignment_targets() {
        let p = ok("a.b.c = 1; xs[0][1] += 2; a.b[i].c = 3; a[0] = 1; a.b = 2;");
        let kinds: Vec<&str> = p
            .stmts
            .iter()
            .map(|s| match s.kind {
                StmtKind::AssignPath { .. } => "path",
                StmtKind::Assign { .. } => "simple",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["path", "path", "path", "simple", "simple"]);
        let long = format!("a{} = 1;", ".b".repeat(5000));
        assert!(errs(&long)[0].contains("at most"));
        assert!(!errs("a.b. = 1;").is_empty());
    }

    #[test]
    fn match_expressions() {
        assert_eq!(expr_of("(match x { 1 => 2, _ => 3, })"), "match x [2]");
        assert_eq!(expr_of("1 + match x { _ => 2 }"), "(+ 1 match x [1])");
        // at statement start `match` is still a statement
        assert!(matches!(
            ok("match x { _ => { } }").stmts[0].kind,
            StmtKind::Match { .. }
        ));
        assert!(errs("let a = match x { 1 => 2 3 => 4 };")[0].contains("expected `,` or `}`"));
        let deep = format!(
            "let x = {}1{};",
            "match 1 { _ => ".repeat(5000),
            " }".repeat(5000)
        );
        assert!(errs(&deep)[0].contains("nested too deeply"));
    }

    #[test]
    fn struct_patterns() {
        let arms = arms_of("match p { P { x: 0, y } => { } P { .. } => { } P { } => { } }");
        let kinds: Vec<(usize, bool)> = arms
            .iter()
            .map(|a| match &a.pats[0].kind {
                PatKind::Struct(sp) => (sp.fields.len(), sp.rest),
                _ => panic!("not a struct pattern"),
            })
            .collect();
        assert_eq!(kinds, [(2, false), (0, true), (0, false)]);
        assert!(errs("match p { P { x: } => { } }")[0].contains("expected a pattern"));
        assert!(errs("match p { P { x => { } }")[0].contains("expected `}`"));
        assert!(errs("match p { P { 1 } => { } }")[0].contains("field name"));
    }

    #[test]
    fn imports_pub_and_qualified_names() {
        let p = ok("import util; import geo::shapes; pub fn f() { } pub struct P { x: Int } pub enum E { A }");
        assert_eq!(p.imports.len(), 2);
        assert_eq!(p.imports[1].target(), "geo::shapes");
        assert_eq!(p.imports[1].alias(), "shapes");
        assert!(p.funcs[0].public && p.structs[0].public && p.enums[0].public);
        let q = ok("fn g() { } struct Q { y: Int }");
        assert!(!q.funcs[0].public && !q.structs[0].public);
        // qualified names are joined only for imported aliases
        let p = ok(
            "import m; let a = m::f(1); let b = m::P { x: 1 }; let c = m::E::A; let t: m::P = b;",
        );
        assert_eq!(p.stmts.len(), 4);
        match &p.stmts[0].kind {
            StmtKind::Let { init, .. } => match &init.kind {
                ExprKind::Call { callee, .. } => assert_eq!(callee.name, "m::f"),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
        // without an import `m::f` is an enum variant path, left to the checker
        assert!(matches!(
            ok("let a = m::f(1);").stmts[0].kind,
            StmtKind::Let { .. }
        ));
        assert!(errs("pub let x = 1;")[0].contains("after `pub`"));
        assert!(errs("import ;")[0].contains("module name"));
        assert!(errs("import a::b")[0].contains("expected `;`"));
        let long = format!("import {};", vec!["a"; 20].join("::"));
        assert!(errs(&long)[0].contains("at most"));
    }

    #[test]
    fn errors_do_not_leak_nesting_depth() {
        let deep = format!("let b = {}1{};", "(".repeat(240), ")".repeat(240));
        let src = format!("{}{deep}", "match 1 { + }\n".repeat(20));
        let (_, diags) = parse(&src);
        assert!(!diags
            .iter()
            .any(|d| d.message.contains("nested too deeply")));
    }

    #[test]
    fn string_holes_are_parsed_as_expressions() {
        assert_eq!(
            expr_of(r#""a{1 + 2}{"b{c}"}""#),
            r#"(str "a" (+ 1 2) (str "b" c))"#
        );
        assert_eq!(expr_of(r#""{{x}}""#), r#""{x}""#);
    }
}
