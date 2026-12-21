//! Lowers typed HIR to bytecode. Contains no typing decisions: every choice
//! (e.g. `ADD` vs `CONCAT`) is read from the types the checker attached.

use std::collections::HashMap;

use brique_ast::{BinaryOp, UnaryOp};
use brique_bytecode::{CodeBuilder, Const, Function, LineEntry, Module, Op};
use brique_diagnostics::{Diagnostic, SourceFile, Span};
use brique_semantics::hir::{Expr, ExprKind, Program, Stmt, StmtKind};
use brique_types::Type;

pub fn emit(program: &Program, file: &SourceFile) -> Result<Module, Diagnostic> {
    let mut e = Emitter {
        file,
        code: CodeBuilder::new(),
        constants: Vec::new(),
        const_index: HashMap::new(),
        lines: Vec::new(),
        loops: Vec::new(),
    };
    e.stmts(&program.body);
    e.code.emit(Op::Halt);

    if e.constants.len() > u32::MAX as usize || e.code.here() > u32::MAX as usize {
        return Err(Diagnostic::error(
            "program is too large to compile",
            Span::default(),
        ));
    }
    Ok(Module {
        constants: e.constants,
        functions: vec![Function {
            name: "main".into(),
            arity: 0,
            local_count: program.local_count,
            code: e.code.finish(),
            lines: e.lines,
        }],
    })
}

struct Emitter<'a> {
    file: &'a SourceFile,
    code: CodeBuilder,
    constants: Vec<Const>,
    const_index: HashMap<String, u32>,
    lines: Vec<LineEntry>,
    /// Innermost-last stack of enclosing loops.
    loops: Vec<LoopCtx>,
}

/// Jump bookkeeping for one loop being emitted.
struct LoopCtx {
    /// Offset of the loop head; `continue` jumps back here.
    top: usize,
    /// Offsets of `JUMP`s emitted for `break`, patched to the loop end.
    breaks: Vec<usize>,
}

impl Emitter<'_> {
    /// Record that code emitted from here on belongs to `span`'s line.
    fn mark(&mut self, span: Span) {
        let line = u32::try_from(self.file.line_col(span.start).0).unwrap_or(u32::MAX);
        if self.lines.last().is_none_or(|l| l.line != line) {
            self.lines.push(LineEntry {
                offset: u32::try_from(self.code.here()).unwrap_or(u32::MAX),
                line,
            });
        }
    }

    fn string_const(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.const_index.get(s) {
            return i;
        }
        let i = self.constants.len() as u32;
        self.constants.push(Const::Str(s.to_string()));
        self.const_index.insert(s.to_string(), i);
        i
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        self.mark(s.span);
        match &s.kind {
            StmtKind::Let { slot, init } => {
                self.expr(init);
                self.code.emit(Op::StoreLocal(*slot));
            }
            StmtKind::Assign { slot, value } => {
                self.expr(value);
                self.code.emit(Op::StoreLocal(*slot));
            }
            StmtKind::Block(body) => self.stmts(body),
            StmtKind::While { cond, body } => {
                let top = self.code.here();
                self.expr(cond);
                let exit = self.code.emit(Op::JumpIfFalse(0));
                self.loop_body(top, body);
                let end = self.code.here();
                self.code.patch_jump(exit, end);
                self.finish_loop(end);
            }
            StmtKind::Loop { body } => {
                let top = self.code.here();
                self.loop_body(top, body);
                let end = self.code.here();
                self.finish_loop(end);
            }
            StmtKind::Break => {
                let at = self.code.emit(Op::Jump(0));
                self.loops
                    .last_mut()
                    .expect("checker guarantees `break` is inside a loop")
                    .breaks
                    .push(at);
            }
            StmtKind::Continue => {
                let top = self
                    .loops
                    .last()
                    .expect("checker guarantees `continue` is inside a loop")
                    .top;
                self.code
                    .emit(Op::Jump(u32::try_from(top).unwrap_or(u32::MAX)));
            }
            StmtKind::Print(e) => {
                self.expr(e);
                self.code.emit(Op::Print);
            }
            StmtKind::Expr(e) => {
                self.expr(e);
                self.code.emit(Op::Pop);
            }
            StmtKind::If {
                cond,
                then_body,
                else_body,
            } => {
                self.expr(cond);
                let to_else = self.code.emit(Op::JumpIfFalse(0));
                self.stmts(then_body);
                if else_body.is_empty() {
                    let end = self.code.here();
                    self.code.patch_jump(to_else, end);
                } else {
                    let to_end = self.code.emit(Op::Jump(0));
                    let else_at = self.code.here();
                    self.code.patch_jump(to_else, else_at);
                    self.stmts(else_body);
                    let end = self.code.here();
                    self.code.patch_jump(to_end, end);
                }
            }
        }
    }

    /// Emit a loop body followed by the back-edge to `top`.
    fn loop_body(&mut self, top: usize, body: &[Stmt]) {
        self.loops.push(LoopCtx {
            top,
            breaks: Vec::new(),
        });
        self.stmts(body);
        self.code
            .emit(Op::Jump(u32::try_from(top).unwrap_or(u32::MAX)));
    }

    /// Pop the loop context and point every `break` at `end`.
    fn finish_loop(&mut self, end: usize) {
        let ctx = self.loops.pop().expect("loop context was pushed");
        for at in ctx.breaks {
            self.code.patch_jump(at, end);
        }
    }

    fn expr(&mut self, e: &Expr) {
        self.mark(e.span);
        match &e.kind {
            ExprKind::Int(n) => {
                self.code.emit(Op::PushInt(*n));
            }
            ExprKind::Bool(b) => {
                self.code.emit(Op::PushBool(*b));
            }
            ExprKind::Str(s) => {
                let i = self.string_const(s);
                self.code.emit(Op::PushString(i));
            }
            ExprKind::Local(slot) => {
                self.code.emit(Op::LoadLocal(*slot));
            }
            ExprKind::Unary { op, operand } => {
                self.expr(operand);
                self.code.emit(match op {
                    UnaryOp::Neg => Op::Neg,
                    UnaryOp::Not => Op::Not,
                });
            }
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinaryOp::And => self.short_circuit(lhs, rhs, Op::JumpIfFalse(0)),
                BinaryOp::Or => self.short_circuit(lhs, rhs, Op::JumpIfTrue(0)),
                _ => {
                    self.expr(lhs);
                    self.expr(rhs);
                    self.mark(e.span); // attribute the operation itself to its own line
                    self.code.emit(match op {
                        BinaryOp::Add if lhs.ty == Type::String => Op::Concat,
                        BinaryOp::Add => Op::Add,
                        BinaryOp::Sub => Op::Sub,
                        BinaryOp::Mul => Op::Mul,
                        BinaryOp::Div => Op::Div,
                        BinaryOp::Rem => Op::Rem,
                        BinaryOp::Eq => Op::Eq,
                        BinaryOp::Ne => Op::Ne,
                        BinaryOp::Lt => Op::Lt,
                        BinaryOp::Le => Op::Le,
                        BinaryOp::Gt => Op::Gt,
                        BinaryOp::Ge => Op::Ge,
                        BinaryOp::And | BinaryOp::Or => unreachable!("handled above"),
                    });
                }
            },
        }
    }

    /// `lhs && rhs` / `lhs || rhs` with short-circuit evaluation:
    /// `lhs; DUP; J<cond> end; POP; rhs; end:` leaves exactly one Bool.
    fn short_circuit(&mut self, lhs: &Expr, rhs: &Expr, jump: Op) {
        self.expr(lhs);
        self.code.emit(Op::Dup);
        let j = self.code.emit(jump);
        self.code.emit(Op::Pop);
        self.expr(rhs);
        let end = self.code.here();
        self.code.patch_jump(j, end);
    }
}
