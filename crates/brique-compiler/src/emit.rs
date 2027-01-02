//! Lowers typed HIR to bytecode. Contains no typing decisions: every choice
//! (e.g. `ADD` vs `CONCAT`) is read from the types the checker attached.

use std::collections::HashMap;

use brique_ast::{BinaryOp, UnaryOp};
use brique_bytecode::{
    CodeBuilder, Const, EnumDef, ExternDef, Function, LineEntry, Module, Op, StructDef, VariantDef,
    MAX_LOCALS, MAX_STACK_DEPTH,
};
use brique_diagnostics::{Diagnostic, SourceFile, Span};
use brique_semantics::hir::{
    Conversion, Expr, ExprKind, ExternSig, Program, Stmt, StmtKind, VarName, GLOBAL_SLOT,
};
use brique_types::{NumFn, Type};

use crate::debug::{DebugInfo, FunctionInfo, Place, Statement, Variable};

pub fn emit(program: &Program, file: &SourceFile) -> Result<(Module, DebugInfo), Diagnostic> {
    // Arity of every function by bytecode index (0 = main), so call sites can
    // track the operand-stack depth.
    let mut arities = vec![0];
    arities.extend(program.functions.iter().map(|f| f.arity));

    let structs = program
        .structs
        .iter()
        .map(|d| StructDef {
            name: d.name.clone(),
            fields: d.fields.clone(),
        })
        .collect();
    let enums = program
        .enums
        .iter()
        .map(|d| EnumDef {
            name: d.name.clone(),
            variants: d
                .variants
                .iter()
                .map(|(n, a)| VariantDef {
                    name: n.clone(),
                    arity: u8::try_from(*a).unwrap_or(u8::MAX),
                })
                .collect(),
        })
        .collect();
    let mut e = Emitter {
        file,
        code: CodeBuilder::new(),
        constants: Vec::new(),
        const_index: HashMap::new(),
        lines: Vec::new(),
        loops: Vec::new(),
        arities,
        externs: Vec::new(),
        extern_arities: Vec::new(),
        depth: 0,
        last_span: Span::default(),
        error: None,
        globals: program.globals.iter().copied().zip(0..).collect(),
        in_main: false,
        scratch: 0,
        scratch_used: false,
        names: HashMap::new(),
        info: FunctionInfo::default(),
        lowered: None,
    };

    let mut functions = Vec::with_capacity(program.functions.len() + 1);
    let mut debug = DebugInfo::default();
    e.in_main = true;
    e.name_variables(&program.names);
    functions.push(e.function("main", 0, program.local_count, None, &program.body));
    debug.functions.push(std::mem::take(&mut e.info));
    for slot in &program.globals {
        let name = program.names.iter().find(|n| n.slot == *slot);
        debug
            .globals
            .push(name.map(|n| n.name.clone()).unwrap_or_default());
    }
    e.in_main = false;
    for f in &program.functions {
        if let Some(x) = &f.ext {
            functions.push(e.extern_wrapper(f, x));
            debug.functions.push(FunctionInfo::default());
            continue;
        }
        e.name_variables(&f.names);
        functions.push(e.function(
            &f.name,
            f.arity,
            f.local_count,
            Some(f.ret.clone()),
            &f.body,
        ));
        debug.functions.push(std::mem::take(&mut e.info));
    }

    if let Some(d) = e.error {
        return Err(d);
    }
    if e.constants.len() > u32::MAX as usize
        || functions.len() > u32::MAX as usize
        || functions.iter().any(|f| f.code.len() > u32::MAX as usize)
    {
        return Err(Diagnostic::error(
            "program is too large to compile",
            Span::default(),
        ));
    }
    let module = Module {
        global_count: u32::try_from(program.globals.len()).unwrap_or(u32::MAX),
        constants: e.constants,
        externs: e.externs,
        structs,
        enums,
        functions,
    };
    Ok((module, debug))
}

struct Emitter<'a> {
    file: &'a SourceFile,
    code: CodeBuilder,
    constants: Vec<Const>,
    const_index: HashMap<String, u32>,
    lines: Vec<LineEntry>,
    /// Innermost-last stack of enclosing loops.
    loops: Vec<LoopCtx>,
    /// Arity per bytecode function index.
    arities: Vec<u32>,
    /// Foreign functions declared so far, and their parameter counts.
    externs: Vec<ExternDef>,
    extern_arities: Vec<u32>,
    /// Operand-stack depth at the current emission point (statically known,
    /// because every statement starts and ends with an empty stack).
    depth: u32,
    /// Span most recently passed to `mark`, used to locate emitter errors.
    last_span: Span,
    /// First error found while emitting; reported instead of a module.
    error: Option<Diagnostic>,
    /// Global index of each top-level variable that functions use, by the
    /// variable's slot in `main`.
    globals: HashMap<u32, u32>,
    /// Emitting the entry function, whose own slots may be globals.
    in_main: bool,
    /// Extra local of the current function, used to change a global in place,
    /// and whether any instruction needed it.
    scratch: u32,
    scratch_used: bool,
    /// Named slots of the current function; `true` see `VarName`.
    names: HashMap<u32, (String, bool)>,
    /// What a debugger will know about it.
    info: FunctionInfo,
    /// Inside an expression that the checker wrote as statements (`map(..)`):
    /// those that only have its place in the source are not in the program.
    lowered: Option<Span>,
}

/// Jump bookkeeping for one loop being emitted.
struct LoopCtx {
    /// Offset of the loop head; `continue` jumps back here.
    top: usize,
    /// Offsets of `JUMP`s emitted for `break`, patched to the loop end.
    breaks: Vec<usize>,
}

impl Emitter<'_> {
    fn fail(&mut self, message: impl Into<String>, span: Span) {
        if self.error.is_none() {
            self.error = Some(Diagnostic::error(message, span));
        }
    }

    /// The global a HIR variable slot refers to, if it is not a local one.
    fn global_of(&self, slot: u32) -> Option<u32> {
        let in_main = if slot & GLOBAL_SLOT != 0 {
            slot & !GLOBAL_SLOT
        } else if self.in_main {
            slot
        } else {
            return None;
        };
        self.globals.get(&in_main).copied()
    }

    fn load(&mut self, slot: u32) {
        match self.global_of(slot) {
            Some(g) => self.op(Op::LoadGlobal(g)),
            None => self.op(Op::LoadLocal(slot)),
        };
    }

    fn store(&mut self, slot: u32) {
        match self.global_of(slot) {
            Some(g) => self.op(Op::StoreGlobal(g)),
            None => self.op(Op::StoreLocal(slot)),
        };
    }

    /// Emit an instruction that changes a variable in place. A global is moved
    /// into a scratch local around it, so it is not copied; its operands are
    /// already on the stack, so nothing else runs in between.
    fn in_place(&mut self, slot: u32, instruction: impl FnOnce(u32) -> Op) {
        let Some(global) = self.global_of(slot) else {
            self.op(instruction(slot));
            return;
        };
        let scratch = self.scratch;
        self.scratch_used = true;
        self.op(Op::SwapGlobal(global, scratch));
        self.op(instruction(scratch));
        self.op(Op::SwapGlobal(global, scratch));
    }

    /// Emit one instruction, tracking operand-stack depth so that code which
    /// the verifier would reject is reported as an ordinary compile error.
    fn op(&mut self, op: Op) -> usize {
        let (mut pops, pushes) = op.stack_effect();
        if let Op::Spawn(i) = op {
            pops = self.arities.get(i as usize).copied().unwrap_or(0);
        }
        if let Op::Call(i) = op {
            pops = self.arities.get(i as usize).copied().unwrap_or(0);
        }
        if let Op::CallExtern(i) = op {
            pops = self.extern_arities.get(i as usize).copied().unwrap_or(0);
        }
        self.depth = self.depth.saturating_sub(pops) + pushes;
        if self.depth > MAX_STACK_DEPTH {
            let span = self.last_span;
            self.fail(
                format!(
                    "expression is too complex: it needs more than {MAX_STACK_DEPTH} operand stack slots"
                ),
                span,
            );
            self.depth = 0; // report once, keep going
        }
        self.code.emit(op)
    }

    /// An `extern fn` becomes an ordinary function that pushes its parameters
    /// and calls C, so call sites need no special case.
    fn extern_wrapper(&mut self, f: &brique_semantics::hir::Function, x: &ExternSig) -> Function {
        self.code = CodeBuilder::new();
        self.lines = Vec::new();
        self.depth = 0;
        let idx = self.externs.len() as u32;
        self.externs.push(ExternDef {
            lib: x.lib.clone(),
            name: x.symbol.clone(),
            params: x.params.clone(),
            ret: x.ret,
        });
        self.extern_arities.push(f.arity);
        for i in 0..f.arity {
            self.op(Op::LoadLocal(i));
        }
        self.op(Op::CallExtern(idx));
        self.op(Op::Return);
        Function {
            name: f.name.clone(),
            arity: f.arity,
            local_count: f.arity,
            code: std::mem::take(&mut self.code).finish(),
            lines: Vec::new(),
        }
    }

    fn name_variables(&mut self, names: &[VarName]) {
        let named = names
            .iter()
            .map(|n| (n.slot, (n.name.clone(), n.outlives_block)));
        self.names = named.collect();
    }

    fn here(&self) -> u32 {
        u32::try_from(self.code.here()).unwrap_or(u32::MAX)
    }

    /// The variable of `slot` exists from here on, if it has a name.
    fn declared(&mut self, slot: u32) {
        if let Some((name, outlives_block)) = self.names.get(&slot).cloned() {
            let place = match self.global_of(slot) {
                Some(g) => Place::Global(g),
                None => Place::Local(slot),
            };
            self.info.variables.push(Variable {
                name,
                place,
                start: self.here(),
                end: u32::MAX,
                outlives_block,
            });
        }
    }

    /// Emit one whole function and return it.
    fn function(
        &mut self,
        name: &str,
        arity: u32,
        local_count: u32,
        ret: Option<Type>,
        body: &[Stmt],
    ) -> Function {
        self.code = CodeBuilder::new();
        self.lines = Vec::new();
        self.loops.clear();
        self.depth = 0;
        self.scratch = local_count; // one past the function's own slots
        self.scratch_used = false;
        if local_count > MAX_LOCALS {
            let span = body.first().map_or(Span::default(), |s| s.span);
            self.fail(
                format!("function `{name}` has too many local variables (limit is {MAX_LOCALS})"),
                span,
            );
        }
        self.info = FunctionInfo::default();
        if let Some(s) = body.first() {
            self.info.part = self.file.part_index(s.span.start);
        }
        (0..arity).for_each(|slot| self.declared(slot));
        self.stmts(body);
        match ret {
            None => {
                self.op(Op::Halt);
            }
            Some(Type::Unit) => {
                self.op(Op::PushUnit);
                self.op(Op::Return);
            }
            // The checker proved every path returns; the trap makes the end of
            // the code well-formed and fails loudly if that were ever wrong.
            Some(_) => {
                self.op(Op::Trap);
            }
        }
        Function {
            name: name.to_string(),
            arity,
            local_count: local_count.saturating_add(u32::from(self.scratch_used)),
            code: std::mem::take(&mut self.code).finish(),
            lines: std::mem::take(&mut self.lines),
        }
    }

    /// Record that code emitted from here on belongs to `span`'s line.
    fn mark(&mut self, span: Span) {
        self.last_span = span;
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
        let before = self.info.variables.len();
        for s in stmts {
            self.stmt(s);
        }
        let end = self.here();
        for v in &mut self.info.variables[before..] {
            if !std::mem::take(&mut v.outlives_block) {
                v.end = v.end.min(end);
            }
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        self.mark(s.span);
        if self.lowered != Some(s.span) {
            let line = u32::try_from(self.file.line_col(s.span.start).0).unwrap_or(u32::MAX);
            let offset = self.here();
            // of two that start together, the inner one says more
            if self
                .info
                .statements
                .last()
                .is_some_and(|l| l.offset == offset)
            {
                self.info.statements.pop();
            }
            self.info.statements.push(Statement { offset, line });
        }
        match &s.kind {
            StmtKind::Let { slot, init } => {
                self.expr(init);
                self.store(*slot);
                self.declared(*slot);
            }
            StmtKind::Assign { slot, value } => {
                self.expr(value);
                self.store(*slot);
            }
            StmtKind::SetField { slot, field, value } => {
                self.expr(value);
                self.mark(s.span);
                let field = u8::try_from(*field).unwrap_or(u8::MAX);
                self.in_place(*slot, |s| Op::FieldSet(s, field));
            }
            StmtKind::Push { slot, value } => {
                self.expr(value);
                self.in_place(*slot, Op::ListPush);
            }
            StmtKind::SetIndex { slot, index, value } => {
                self.expr(index);
                self.expr(value);
                self.mark(s.span);
                self.in_place(*slot, Op::ListSet);
            }
            StmtKind::MapSet { slot, key, value } => {
                self.expr(key);
                self.expr(value);
                self.mark(s.span);
                self.in_place(*slot, Op::MapSet);
            }
            StmtKind::SetAdd { slot, value } => {
                self.expr(value);
                self.mark(s.span);
                self.in_place(*slot, Op::SetAdd);
            }
            StmtKind::Remove { slot, key } => {
                self.expr(key);
                self.in_place(*slot, Op::Remove);
            }
            StmtKind::Block(body) => self.stmts(body),
            StmtKind::Return(value) => {
                match value {
                    Some(e) => self.expr(e),
                    None => {
                        self.op(Op::PushUnit);
                    }
                }
                self.op(Op::Return);
            }
            StmtKind::While { cond, body } => {
                let top = self.code.here();
                self.expr(cond);
                let exit = self.op(Op::JumpIfFalse(0));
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
                let at = self.op(Op::Jump(0));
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
                self.op(Op::Print);
            }
            StmtKind::Assert { cond, message } => {
                // cond; JUMP_IF_TRUE ok; ASSERT_FAIL msg; ok:
                self.expr(cond);
                let j = self.op(Op::JumpIfTrue(0));
                let k = self.string_const(message);
                self.op(Op::AssertFail(k));
                let ok = self.code.here();
                self.code.patch_jump(j, ok);
            }
            StmtKind::Expr(e) => {
                self.expr(e);
                self.op(Op::Pop);
            }
            StmtKind::If {
                cond,
                then_body,
                else_body,
            } => {
                self.expr(cond);
                let to_else = self.op(Op::JumpIfFalse(0));
                self.stmts(then_body);
                if else_body.is_empty() {
                    let end = self.code.here();
                    self.code.patch_jump(to_else, end);
                } else {
                    let to_end = self.op(Op::Jump(0));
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
                self.op(Op::PushInt(*n));
            }
            ExprKind::Bool(b) => {
                self.op(Op::PushBool(*b));
            }
            ExprKind::Str(s) => {
                let i = self.string_const(s);
                self.op(Op::PushString(i));
            }
            ExprKind::Local(slot) => {
                self.load(*slot);
            }
            ExprKind::Float(n) => {
                self.op(Op::PushFloat(*n));
            }
            ExprKind::UInt(n) => {
                self.op(Op::PushUInt(*n));
            }
            ExprKind::Float32(x) => {
                self.op(Op::PushFloat(f64::from(*x)));
                self.op(Op::Num(NumFn::FloatToFloat32));
            }
            ExprKind::Char(c) => {
                self.op(Op::PushInt(i64::from(u32::from(*c))));
                self.op(Op::Num(NumFn::IntToChar));
            }
            ExprKind::NumCall { f, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::Num(*f));
            }
            ExprKind::List(items) => {
                self.op(Op::NewList);
                for item in items {
                    self.expr(item);
                    self.op(Op::ListAppend);
                }
            }
            ExprKind::Block { stmts, result } => {
                let around = self.lowered.replace(e.span);
                self.stmts(stmts);
                self.lowered = around;
                self.expr(result);
            }
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => {
                self.expr(cond);
                let to_else = self.op(Op::JumpIfFalse(0));
                let base = self.depth;
                self.expr(then);
                let to_end = self.op(Op::Jump(0));
                let else_at = self.code.here();
                self.code.patch_jump(to_else, else_at);
                self.depth = base;
                self.expr(otherwise);
                let end = self.code.here();
                self.code.patch_jump(to_end, end);
            }
            ExprKind::MapLit(pairs) => {
                self.op(Op::NewMap);
                for (k, v) in pairs {
                    self.expr(k);
                    self.expr(v);
                    self.mark(e.span);
                    self.op(Op::MapInsert);
                }
            }
            ExprKind::SetLit(items) => {
                self.op(Op::NewSet);
                for item in items {
                    self.expr(item);
                    self.mark(e.span);
                    self.op(Op::SetInsert);
                }
            }
            ExprKind::MapGet { base, key } => {
                self.expr(base);
                self.expr(key);
                self.mark(e.span);
                self.op(Op::MapGet);
            }
            ExprKind::Has { base, key } => {
                self.expr(base);
                self.expr(key);
                self.op(Op::Has);
            }
            ExprKind::Keys(c) => {
                self.expr(c);
                self.mark(e.span);
                self.op(Op::Keys);
            }
            ExprKind::Values(c) => {
                self.expr(c);
                self.mark(e.span);
                self.op(Op::Values);
            }
            ExprKind::StructNew { def, fields } => {
                for f in fields {
                    self.expr(f);
                }
                // the checker limits structs to 255 fields
                self.op(Op::MakeStruct(
                    *def,
                    u8::try_from(fields.len()).unwrap_or(u8::MAX),
                ));
            }
            ExprKind::EnumNew {
                def,
                variant,
                fields,
            } => {
                for f in fields {
                    self.expr(f);
                }
                // the checker limits variants and payloads to 255
                self.op(Op::MakeVariant(
                    *def,
                    u8::try_from(*variant).unwrap_or(u8::MAX),
                    u8::try_from(fields.len()).unwrap_or(u8::MAX),
                ));
            }
            ExprKind::Unit => {
                self.op(Op::PushUnit);
            }
            ExprKind::Concat(parts) => {
                // left to right, never more than two strings on the stack
                for (i, part) in parts.iter().enumerate() {
                    self.expr(part);
                    if i > 0 {
                        self.mark(e.span);
                        self.op(Op::Concat);
                    }
                }
            }
            ExprKind::Show(value) => {
                self.expr(value);
                self.mark(e.span);
                self.op(Op::Show);
            }
            ExprKind::Unwrap(base) => {
                self.expr(base);
                self.mark(e.span);
                self.op(Op::Unwrap);
            }
            ExprKind::Try { inner, slot } => {
                // keep the result; on `Err`, empty the stack and return it
                self.expr(inner);
                self.mark(e.span);
                self.op(Op::StoreLocal(*slot));
                self.op(Op::LoadLocal(*slot));
                self.op(Op::IsVariant(1));
                let to_ok = self.op(Op::JumpIfFalse(0));
                let base = self.depth;
                for _ in 0..base {
                    self.op(Op::Pop);
                }
                self.op(Op::LoadLocal(*slot));
                self.op(Op::Return);
                let ok_at = self.code.here();
                self.code.patch_jump(to_ok, ok_at);
                self.depth = base;
                self.op(Op::LoadLocal(*slot));
                self.op(Op::TupleGet(0));
            }
            ExprKind::IsVariant { base, variant } => {
                self.expr(base);
                self.op(Op::IsVariant(u8::try_from(*variant).unwrap_or(u8::MAX)));
            }
            ExprKind::Tuple(items) => {
                for item in items {
                    self.expr(item);
                }
                // the checker limits tuples to 255 members
                self.op(Op::MakeTuple(u8::try_from(items.len()).unwrap_or(u8::MAX)));
            }
            ExprKind::Index { base, index } => {
                self.expr(base);
                self.expr(index);
                self.mark(e.span);
                self.op(Op::ListGet);
            }
            ExprKind::TupleField { base, field } => {
                self.expr(base);
                // the checker guarantees `field` < the tuple size <= 255
                self.op(Op::TupleGet(u8::try_from(*field).unwrap_or(u8::MAX)));
            }
            ExprKind::IoCall { f, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::Io(*f));
            }
            ExprKind::IoStart { f, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::IoStart(*f));
            }
            ExprKind::JsonCall { f, def, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::Json(*f, *def));
            }
            ExprKind::MathCall { f, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::Math(*f));
            }
            ExprKind::ListCall { f, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::ListFn(*f));
            }
            ExprKind::StrCall { f, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::Str(*f));
            }
            ExprKind::Len(list) => {
                self.expr(list);
                self.op(Op::ListLen);
            }
            ExprKind::Convert { kind, operand } => {
                self.expr(operand);
                self.mark(e.span);
                self.op(match kind {
                    Conversion::IntToFloat => Op::IntToFloat,
                    Conversion::FloatToInt => Op::FloatToInt,
                });
            }
            ExprKind::Spawn { func, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::Spawn(*func));
            }
            ExprKind::Await(inner) => {
                self.expr(inner);
                self.mark(e.span);
                self.op(Op::Await);
            }
            ExprKind::Task { f, task } => {
                self.expr(task);
                self.mark(e.span);
                self.op(Op::Task(*f));
            }
            ExprKind::Yield => {
                self.mark(e.span);
                self.op(Op::Yield);
            }
            ExprKind::Closure { func, captures } => {
                for c in captures {
                    self.expr(c);
                }
                self.mark(e.span);
                // the checker allows at most 255
                let n = u8::try_from(captures.len()).unwrap_or(u8::MAX);
                self.op(Op::MakeClosure(*func, n));
            }
            ExprKind::Attempt(f) => {
                self.expr(f);
                self.mark(e.span);
                self.op(Op::Attempt);
            }
            ExprKind::CallValue { callee, args } => {
                self.expr(callee);
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span);
                self.op(Op::CallValue(u8::try_from(args.len()).unwrap_or(u8::MAX)));
            }
            ExprKind::Call { func, args } => {
                for a in args {
                    self.expr(a);
                }
                self.mark(e.span); // attribute the call itself to its own line
                self.op(Op::Call(*func));
            }
            ExprKind::Unary { op, operand } => {
                self.expr(operand);
                self.op(match (op, &operand.ty) {
                    (UnaryOp::Neg, Type::Float) => Op::FNeg,
                    (UnaryOp::Neg, _) => Op::Neg,
                    (UnaryOp::Not, _) => Op::Not,
                });
            }
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinaryOp::And => self.short_circuit(lhs, rhs, Op::JumpIfFalse(0)),
                BinaryOp::Or => self.short_circuit(lhs, rhs, Op::JumpIfTrue(0)),
                _ => {
                    self.expr(lhs);
                    self.expr(rhs);
                    self.mark(e.span); // attribute the operation itself to its own line
                    let float = lhs.ty == Type::Float;
                    self.op(match op {
                        BinaryOp::Add if lhs.ty == Type::String => Op::Concat,
                        BinaryOp::Add if float => Op::FAdd,
                        BinaryOp::Add => Op::Add,
                        BinaryOp::Sub if float => Op::FSub,
                        BinaryOp::Sub => Op::Sub,
                        BinaryOp::Mul if float => Op::FMul,
                        BinaryOp::Mul => Op::Mul,
                        BinaryOp::Div if float => Op::FDiv,
                        BinaryOp::Div => Op::Div,
                        BinaryOp::Rem if float => Op::FRem,
                        BinaryOp::Rem => Op::Rem,
                        // `==`/`!=` compare any two equal types, floats per IEEE 754
                        BinaryOp::Eq => Op::Eq,
                        BinaryOp::Ne => Op::Ne,
                        BinaryOp::Lt if float => Op::FLt,
                        BinaryOp::Lt => Op::Lt,
                        BinaryOp::Le if float => Op::FLe,
                        BinaryOp::Le => Op::Le,
                        BinaryOp::Gt if float => Op::FGt,
                        BinaryOp::Gt => Op::Gt,
                        BinaryOp::Ge if float => Op::FGe,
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
        self.op(Op::Dup);
        let j = self.op(jump);
        self.op(Op::Pop);
        self.expr(rhs);
        let end = self.code.here();
        self.code.patch_jump(j, end);
    }
}
