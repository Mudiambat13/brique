//! HIR to Cranelift IR.

use std::collections::HashMap;

use brique_ast::{BinaryOp, UnaryOp};
use brique_diagnostics::SourceFile;
use brique_semantics::hir::{self, Conversion, Expr, ExprKind, Stmt, StmtKind};
use brique_types::{StrFn, Type};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, AbiParam, Block, FuncRef, InstBuilder, MemFlagsData, Value};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, DataDescription, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};

use crate::NativeError;
use brique_runtime::{self as runtime, code};

/// Compiled program. Dropping it frees the machine code.
pub struct Compiled {
    /// Address of the finalized entry function; valid while `_module` lives.
    pub(crate) entry: *const u8,
    pub strings: Vec<String>,
    pub func_names: Vec<String>,
    // Owns the executable memory behind `entry`.
    _module: JITModule,
}

type Res<T> = Result<T, NativeError>;

fn unsupported<T>(what: &str, line: usize) -> Res<T> {
    // line 0: the construct is in a signature, which carries no line
    let at = if line == 0 {
        String::new()
    } else {
        format!(" (line {line})")
    };
    Err(NativeError::Unsupported(format!("{what}{at}")))
}

fn backend<E: std::fmt::Display>(e: E) -> NativeError {
    NativeError::Backend(e.to_string())
}

/// Scalar representation of a HIR type: `None` means `Unit` (no value).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Int,
    Float,
    Bool,
    /// Index into the run-time string arena.
    Str,
}

impl Kind {
    fn ir(self) -> cranelift_codegen::ir::Type {
        match self {
            Kind::Int | Kind::Str => types::I64,
            Kind::Float => types::F64,
            Kind::Bool => types::I8,
        }
    }
}

fn kind_of(ty: &Type, line: usize) -> Res<Option<Kind>> {
    match ty {
        Type::Int => Ok(Some(Kind::Int)),
        Type::Float => Ok(Some(Kind::Float)),
        Type::Bool => Ok(Some(Kind::Bool)),
        Type::String => Ok(Some(Kind::Str)),
        Type::Unit => Ok(None),
        other => unsupported(&format!("values of type `{other}`"), line),
    }
}

struct Helpers {
    print_int: FuncRef,
    print_float: FuncRef,
    print_bool: FuncRef,
    print_str: FuncRef,
    fail: FuncRef,
    fail_conv: FuncRef,
    fail_assert: FuncRef,
    fmod: FuncRef,
    concat: FuncRef,
    int_to_str: FuncRef,
    float_to_str: FuncRef,
    bool_to_str: FuncRef,
    str_eq: FuncRef,
}

struct Shared<'p> {
    file: &'p SourceFile,
    func_ids: Vec<FuncId>,
    /// Return kind of every function (index 0 is `main`).
    rets: Vec<Option<Kind>>,
    strings: Vec<String>,
}

struct Gen<'g, 'p> {
    b: FunctionBuilder<'g>,
    module: &'g mut dyn Module,
    sh: &'g mut Shared<'p>,
    h: Helpers,
    ctx: Value,
    func: u32,
    ret: Option<Kind>,
    vars: HashMap<(u32, Kind), Variable>,
    /// (continue target, break target) of the enclosing loops.
    loops: Vec<(Block, Block)>,
    callees: HashMap<u32, FuncRef>,
    mf: MemFlagsData,
}

type Isa = std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>;

fn isa(builder: cranelift_codegen::isa::Builder, pic: bool, optimize: bool) -> Res<Isa> {
    let mut flags = settings::builder();
    for (k, v) in [
        ("use_colocated_libcalls", "false"),
        ("is_pic", if pic { "true" } else { "false" }),
        ("opt_level", if optimize { "speed" } else { "none" }),
    ] {
        flags.set(k, v).map_err(backend)?;
    }
    builder.finish(settings::Flags::new(flags)).map_err(backend)
}

/// Compile to an object file that defines what `brique-runtime` asks for:
/// `brique_entry` and the texts of the program.
pub fn object(program: &hir::Program, file: &SourceFile, optimize: bool) -> Res<Vec<u8>> {
    // the architecture without the extras of this processor, so that the
    // executable also runs on another computer
    let builder =
        cranelift_codegen::isa::lookup_by_name(runtime::archive::TARGET).map_err(backend)?;
    let isa = isa(builder, true, optimize)?;
    let ob = ObjectBuilder::new(isa, "brique", default_libcall_names()).map_err(backend)?;
    let mut module = ObjectModule::new(ob);
    let lowered = lower(&mut module, program, file)?;
    let texts = runtime::encode_texts(&lowered.names, &lowered.strings);
    let length = (texts.len() as u64).to_le_bytes().to_vec();
    for (name, bytes) in [("brique_texts", texts), ("brique_texts_length", length)] {
        let id = module
            .declare_data(name, Linkage::Export, false, false)
            .map_err(backend)?;
        let mut data = DataDescription::new();
        data.define(bytes.into_boxed_slice());
        data.set_align(8);
        module.define_data(id, &data).map_err(backend)?;
    }
    module.finish().emit().map_err(backend)
}

/// Compile into the memory of this process.
pub fn compile(program: &hir::Program, file: &SourceFile) -> Res<Compiled> {
    let isa = isa(cranelift_native::builder().map_err(backend)?, false, true)?;
    let mut jb = JITBuilder::with_isa(isa, default_libcall_names());
    jb.symbol("rt_print_int", runtime::rt_print_int as *const u8);
    jb.symbol("rt_print_float", runtime::rt_print_float as *const u8);
    jb.symbol("rt_print_bool", runtime::rt_print_bool as *const u8);
    jb.symbol("rt_print_str", runtime::rt_print_str as *const u8);
    jb.symbol("rt_fail", runtime::rt_fail as *const u8);
    jb.symbol("rt_fail_conv", runtime::rt_fail_conv as *const u8);
    jb.symbol("rt_fail_assert", runtime::rt_fail_assert as *const u8);
    jb.symbol("rt_fmod", runtime::rt_fmod as *const u8);
    jb.symbol("rt_concat", runtime::rt_concat as *const u8);
    jb.symbol("rt_int_to_str", runtime::rt_int_to_str as *const u8);
    jb.symbol("rt_float_to_str", runtime::rt_float_to_str as *const u8);
    jb.symbol("rt_bool_to_str", runtime::rt_bool_to_str as *const u8);
    jb.symbol("rt_str_eq", runtime::rt_str_eq as *const u8);
    let mut module = JITModule::new(jb);
    let lowered = lower(&mut module, program, file)?;
    module.finalize_definitions().map_err(backend)?;
    let entry = module.get_finalized_function(lowered.entry);
    Ok(Compiled {
        entry,
        strings: lowered.strings,
        func_names: lowered.names,
        _module: module,
    })
}

struct Lowered {
    entry: FuncId,
    strings: Vec<String>,
    names: Vec<String>,
}

/// Define every function of the program in `module`.
fn lower(module: &mut dyn Module, program: &hir::Program, file: &SourceFile) -> Res<Lowered> {
    if !program.globals.is_empty() {
        return unsupported("functions that use top-level variables", 0);
    }
    let ptr = module.target_config().pointer_type();

    // Every function takes the context pointer first: (ctx, params..) -> ret?
    let mut sigs = Vec::new();
    let mut rets = vec![None];
    let mut names = vec!["main".to_string()];
    let mut main_sig = module.make_signature();
    main_sig.params.push(AbiParam::new(ptr));
    sigs.push(main_sig);
    for f in &program.functions {
        if f.ext.is_some() {
            return unsupported(&format!("foreign function `{}`", f.name), 0);
        }
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(ptr));
        for p in &f.params {
            let Some(k) = kind_of(p, 0)? else {
                return unsupported(&format!("`Unit` parameter in `{}`", f.name), 0);
            };
            sig.params.push(AbiParam::new(k.ir()));
        }
        let rk = kind_of(&f.ret, 0)?;
        if let Some(k) = rk {
            sig.returns.push(AbiParam::new(k.ir()));
        }
        rets.push(rk);
        names.push(f.name.clone());
        sigs.push(sig);
    }
    let mut func_ids = Vec::new();
    for (i, sig) in sigs.iter().enumerate() {
        let (name, linkage) = if i == 0 {
            ("brique_entry".to_string(), Linkage::Export)
        } else {
            (format!("brique_fn_{i}"), Linkage::Local)
        };
        let id = module
            .declare_function(&name, linkage, sig)
            .map_err(backend)?;
        func_ids.push(id);
    }

    let mut sh = Shared {
        file,
        func_ids,
        rets,
        strings: Vec::new(),
    };
    let mut fb_ctx = FunctionBuilderContext::new();
    for (i, sig) in sigs.iter().enumerate() {
        let mut ctx = Context::new();
        ctx.func.signature = sig.clone();
        let (body, params): (&[Stmt], &[Type]) = if i == 0 {
            (&program.body, &[])
        } else {
            let f = &program.functions[i - 1];
            (&f.body, &f.params)
        };
        gen_function(
            module,
            &mut sh,
            &mut ctx,
            &mut fb_ctx,
            i as u32,
            body,
            params,
        )?;
        module
            .define_function(sh.func_ids[i], &mut ctx)
            .map_err(backend)?;
    }
    Ok(Lowered {
        entry: sh.func_ids[0],
        strings: sh.strings,
        names,
    })
}

fn gen_function(
    module: &mut dyn Module,
    sh: &mut Shared<'_>,
    ctx: &mut Context,
    fb_ctx: &mut FunctionBuilderContext,
    index: u32,
    body: &[Stmt],
    params: &[Type],
) -> Res<()> {
    let ptr = module.target_config().pointer_type();
    let ret = sh.rets[index as usize];
    let mut b = FunctionBuilder::new(&mut ctx.func, fb_ctx);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let ctx_val = b.block_params(entry)[0];
    let param_vals: Vec<Value> = b.block_params(entry)[1..].to_vec();
    let h = declare_helpers(module, &mut b, ptr)?;
    let mf = MemFlagsData::trusted();
    let mut g = Gen {
        b,
        module,
        sh,
        h,
        ctx: ctx_val,
        func: index,
        ret,
        vars: HashMap::new(),
        loops: Vec::new(),
        callees: HashMap::new(),
        mf,
    };
    for (slot, (ty, v)) in params.iter().zip(param_vals).enumerate() {
        if let Some(k) = kind_of(ty, 0)? {
            let var = g.var(slot as u32, k);
            g.b.def_var(var, v);
        }
    }
    g.stmts(body)?;
    // Falling off the end: fine for `Unit`, a bug-guard otherwise.
    match g.ret {
        None => {
            g.b.ins().return_(&[]);
        }
        Some(_) => {
            g.fail_now(code::NO_RETURN, 0);
        }
    }
    g.b.seal_all_blocks();
    let cfg = g.module.target_config();
    g.b.finalize(cfg);
    Ok(())
}

fn declare_helpers(
    module: &mut dyn Module,
    b: &mut FunctionBuilder<'_>,
    ptr: cranelift_codegen::ir::Type,
) -> Res<Helpers> {
    let mut import = |name: &str,
                      params: &[cranelift_codegen::ir::Type],
                      ret: Option<cranelift_codegen::ir::Type>|
     -> Res<FuncRef> {
        let mut sig = module.make_signature();
        for p in params {
            sig.params.push(AbiParam::new(*p));
        }
        if let Some(r) = ret {
            sig.returns.push(AbiParam::new(r));
        }
        let id = module
            .declare_function(name, Linkage::Import, &sig)
            .map_err(backend)?;
        Ok(module.declare_func_in_func(id, b.func))
    };
    let i = types::I64;
    let f = types::F64;
    Ok(Helpers {
        print_int: import("rt_print_int", &[ptr, i], None)?,
        print_float: import("rt_print_float", &[ptr, f], None)?,
        print_bool: import("rt_print_bool", &[ptr, i], None)?,
        print_str: import("rt_print_str", &[ptr, i], None)?,
        fail: import("rt_fail", &[ptr, i, i, i], None)?,
        fail_conv: import("rt_fail_conv", &[ptr, f, i, i], None)?,
        fail_assert: import("rt_fail_assert", &[ptr, i, i, i], None)?,
        fmod: import("rt_fmod", &[f, f], Some(f))?,
        concat: import("rt_concat", &[ptr, i, i, i, i], Some(i))?,
        int_to_str: import("rt_int_to_str", &[ptr, i, i, i], Some(i))?,
        float_to_str: import("rt_float_to_str", &[ptr, f, i, i], Some(i))?,
        bool_to_str: import("rt_bool_to_str", &[ptr, i, i, i], Some(i))?,
        str_eq: import("rt_str_eq", &[ptr, i, i], Some(i))?,
    })
}

impl Gen<'_, '_> {
    fn line(&self, span: brique_diagnostics::Span) -> usize {
        self.sh.file.line_col(span.start).0
    }

    fn var(&mut self, slot: u32, k: Kind) -> Variable {
        if let Some(v) = self.vars.get(&(slot, k)) {
            return *v;
        }
        let v = self.b.declare_var(k.ir());
        self.vars.insert((slot, k), v);
        v
    }

    /// Calls a helper that returns a new string (or records an error).
    fn string_call(&mut self, helper: FuncRef, values: &[Value], line: usize) -> Value {
        let (line, func) = (self.iconst(line as i64), self.iconst(i64::from(self.func)));
        let mut args = vec![self.ctx];
        args.extend_from_slice(values);
        args.extend([line, func]);
        let inst = self.b.ins().call(helper, &args);
        let result = self.b.inst_results(inst)[0];
        self.propagate_error();
        result
    }

    /// Interpolation: the parts joined left to right.
    fn join_parts(&mut self, parts: &[Expr], line: usize) -> Res<Value> {
        let Some((first, rest)) = parts.split_first() else {
            return unsupported("an empty string join", line);
        };
        let mut joined = self.value(first)?;
        for part in rest {
            let next = self.value(part)?;
            joined = self.string_call(self.h.concat, &[joined, next], line);
        }
        Ok(joined)
    }

    /// `to_string` of an `Int`, `Float` or `Bool`.
    fn text_of(&mut self, arg: &Expr, line: usize) -> Res<Value> {
        let v = self.value(arg)?;
        Ok(match arg.ty {
            Type::Int => self.string_call(self.h.int_to_str, &[v], line),
            Type::Float => self.string_call(self.h.float_to_str, &[v], line),
            Type::Bool => {
                let wide = self.b.ins().uextend(types::I64, v);
                self.string_call(self.h.bool_to_str, &[wide], line)
            }
            _ => return unsupported("converting this value to text", line),
        })
    }

    fn iconst(&mut self, v: i64) -> Value {
        self.b.ins().iconst(types::I64, v)
    }

    fn zero_ret(&mut self) {
        match self.ret {
            None => {
                self.b.ins().return_(&[]);
            }
            Some(Kind::Int | Kind::Str) => {
                let z = self.b.ins().iconst(types::I64, 0);
                self.b.ins().return_(&[z]);
            }
            Some(Kind::Bool) => {
                let z = self.b.ins().iconst(types::I8, 0);
                self.b.ins().return_(&[z]);
            }
            Some(Kind::Float) => {
                let z = self.b.ins().f64const(0.0);
                self.b.ins().return_(&[z]);
            }
        }
    }

    /// Record error `code` and leave the current function at once.
    fn fail_now(&mut self, c: i64, line: usize) {
        let (cv, lv, fv) = (
            self.iconst(c),
            self.iconst(line as i64),
            self.iconst(i64::from(self.func)),
        );
        self.b.ins().call(self.h.fail, &[self.ctx, cv, lv, fv]);
        self.zero_ret();
    }

    /// Continue in a fresh block (used after a terminator).
    fn dead_block(&mut self) {
        let b = self.b.create_block();
        self.b.switch_to_block(b);
    }

    /// If `bad` (an `I8` boolean) is true, fail with `code`.
    fn guard(&mut self, bad: Value, c: i64, line: usize) {
        let cold = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(cold);
        self.b.ins().brif(bad, cold, &[], cont, &[]);
        self.b.switch_to_block(cold);
        self.fail_now(c, line);
        self.b.switch_to_block(cont);
    }

    /// Decrement the fuel counter; fail when it is exhausted.
    fn burn_fuel(&mut self, line: usize) {
        let fuel = self.b.ins().load(types::I64, self.mf, self.ctx, 0);
        let left = self.b.ins().iadd_imm_s(fuel, -1);
        self.b.ins().store(self.mf, left, self.ctx, 0);
        let out = self
            .b
            .ins()
            .icmp_imm_s(IntCC::SignedLessThanOrEqual, left, 0);
        self.guard(out, code::STEPS, line);
    }

    fn stmts(&mut self, list: &[Stmt]) -> Res<()> {
        for s in list {
            self.stmt(s)?;
        }
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> Res<()> {
        let line = self.line(s.span);
        match &s.kind {
            StmtKind::Let { slot, init } => {
                let v = self.expr(init)?;
                match (kind_of(&init.ty, line)?, v) {
                    (Some(k), Some(v)) => {
                        let var = self.var(*slot, k);
                        self.b.def_var(var, v);
                    }
                    _ => return unsupported("`let` of a `Unit` value", line),
                }
            }
            StmtKind::Assign { slot, value } => {
                let v = self.expr(value)?;
                match (kind_of(&value.ty, line)?, v) {
                    (Some(k), Some(v)) => {
                        let var = self.var(*slot, k);
                        self.b.def_var(var, v);
                    }
                    _ => return unsupported("assignment of a `Unit` value", line),
                }
            }
            StmtKind::While { cond, body } => {
                let head = self.b.create_block();
                let work = self.b.create_block();
                let exit = self.b.create_block();
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                self.burn_fuel(line);
                let c = self.value(cond)?;
                self.b.ins().brif(c, work, &[], exit, &[]);
                self.b.switch_to_block(work);
                self.loops.push((head, exit));
                self.stmts(body)?;
                self.loops.pop();
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(exit);
            }
            StmtKind::Loop { body } => {
                let head = self.b.create_block();
                let exit = self.b.create_block();
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                self.burn_fuel(line);
                self.loops.push((head, exit));
                self.stmts(body)?;
                self.loops.pop();
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(exit);
            }
            StmtKind::Break => {
                let Some(&(_, exit)) = self.loops.last() else {
                    return unsupported("`break` outside a loop", line);
                };
                self.b.ins().jump(exit, &[]);
                self.dead_block();
            }
            StmtKind::Continue => {
                let Some(&(head, _)) = self.loops.last() else {
                    return unsupported("`continue` outside a loop", line);
                };
                self.b.ins().jump(head, &[]);
                self.dead_block();
            }
            StmtKind::Return(e) => {
                match e {
                    Some(e) => {
                        let v = self.value(e)?;
                        self.b.ins().return_(&[v]);
                    }
                    None => {
                        self.b.ins().return_(&[]);
                    }
                }
                self.dead_block();
            }
            StmtKind::Block(list) => self.stmts(list)?,
            StmtKind::Print(e) => self.print(e, line)?,
            StmtKind::Assert { cond, message } => {
                let c = self.value(cond)?;
                let idx = match self.sh.strings.iter().position(|s| s == message) {
                    Some(i) => i,
                    None => {
                        self.sh.strings.push(message.clone());
                        self.sh.strings.len() - 1
                    }
                };
                let bad = self.b.ins().bxor_imm_s(c, 1);
                let cold = self.b.create_block();
                let cont = self.b.create_block();
                self.b.set_cold_block(cold);
                self.b.ins().brif(bad, cold, &[], cont, &[]);
                self.b.switch_to_block(cold);
                let (mv, lv, fv) = (
                    self.iconst(idx as i64),
                    self.iconst(line as i64),
                    self.iconst(i64::from(self.func)),
                );
                self.b
                    .ins()
                    .call(self.h.fail_assert, &[self.ctx, mv, lv, fv]);
                self.zero_ret();
                self.b.switch_to_block(cont);
            }
            StmtKind::Expr(e) => {
                self.expr(e)?;
            }
            StmtKind::If {
                cond,
                then_body,
                else_body,
            } => {
                let c = self.value(cond)?;
                let t = self.b.create_block();
                let f = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(c, t, &[], f, &[]);
                self.b.switch_to_block(t);
                self.stmts(then_body)?;
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(f);
                self.stmts(else_body)?;
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
            StmtKind::Push { .. } => return unsupported("lists (`push`)", line),
            StmtKind::SetField { .. } => return unsupported("struct field assignment", line),
            StmtKind::SetIndex { .. } => return unsupported("list element assignment", line),
            StmtKind::MapSet { .. } => return unsupported("maps", line),
            StmtKind::SetAdd { .. } => return unsupported("sets", line),
            StmtKind::Remove { .. } => return unsupported("maps and sets (`remove`)", line),
        }
        Ok(())
    }

    fn print(&mut self, e: &Expr, line: usize) -> Res<()> {
        let Some(k) = kind_of(&e.ty, line)? else {
            return unsupported("printing a `Unit` value", line);
        };
        let v = self.value(e)?;
        match k {
            Kind::Int => {
                self.b.ins().call(self.h.print_int, &[self.ctx, v]);
            }
            Kind::Float => {
                self.b.ins().call(self.h.print_float, &[self.ctx, v]);
            }
            Kind::Bool => {
                let w = self.b.ins().uextend(types::I64, v);
                self.b.ins().call(self.h.print_bool, &[self.ctx, w]);
            }
            Kind::Str => {
                self.b.ins().call(self.h.print_str, &[self.ctx, v]);
            }
        }
        Ok(())
    }

    /// Return from the function if a callee or helper recorded an error.
    fn propagate_error(&mut self) {
        let err = self.b.ins().load(types::I64, self.mf, self.ctx, 16);
        let failed = self.b.ins().icmp_imm_s(IntCC::NotEqual, err, 0);
        let cold = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(cold);
        self.b.ins().brif(failed, cold, &[], cont, &[]);
        self.b.switch_to_block(cold);
        self.zero_ret();
        self.b.switch_to_block(cont);
    }

    /// Evaluate an expression that must produce a scalar.
    fn value(&mut self, e: &Expr) -> Res<Value> {
        match self.expr(e)? {
            Some(v) => Ok(v),
            None => unsupported("a `Unit` value used as an operand", self.line(e.span)),
        }
    }

    fn expr(&mut self, e: &Expr) -> Res<Option<Value>> {
        let line = self.line(e.span);
        let v = match &e.kind {
            ExprKind::Int(n) => self.iconst(*n),
            ExprKind::Float(x) => self.b.ins().f64const(*x),
            ExprKind::Bool(x) => self.b.ins().iconst(types::I8, i64::from(*x)),
            ExprKind::Local(slot) => {
                let Some(k) = kind_of(&e.ty, line)? else {
                    return unsupported("a `Unit` local", line);
                };
                let var = self.var(*slot, k);
                self.b.use_var(var)
            }
            ExprKind::Unary { op, operand } => {
                let x = self.value(operand)?;
                match (op, &operand.ty) {
                    (UnaryOp::Not, _) => self.b.ins().bxor_imm_s(x, 1),
                    (UnaryOp::Neg, Type::Float) => self.b.ins().fneg(x),
                    (UnaryOp::Neg, _) => {
                        let min = self.b.ins().icmp_imm_s(IntCC::Equal, x, i64::MIN);
                        self.guard(min, code::NEG, line);
                        self.b.ins().ineg(x)
                    }
                }
            }
            ExprKind::Binary { op, lhs, rhs } => return self.binary(*op, lhs, rhs, line).map(Some),
            ExprKind::Convert { kind, operand } => {
                let x = self.value(operand)?;
                match kind {
                    Conversion::IntToFloat => self.b.ins().fcvt_from_sint(types::F64, x),
                    Conversion::FloatToInt => {
                        // 2^63 is exactly representable; valid results lie in [-2^63, 2^63).
                        let lo = self.b.ins().f64const(-9_223_372_036_854_775_808.0);
                        let hi = self.b.ins().f64const(9_223_372_036_854_775_808.0);
                        let ge = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, x, lo);
                        let lt = self.b.ins().fcmp(FloatCC::LessThan, x, hi);
                        let ok = self.b.ins().band(ge, lt);
                        let bad = self.b.ins().icmp_imm_s(IntCC::Equal, ok, 0);
                        let cold = self.b.create_block();
                        let cont = self.b.create_block();
                        self.b.set_cold_block(cold);
                        self.b.ins().brif(bad, cold, &[], cont, &[]);
                        self.b.switch_to_block(cold);
                        let (lv, fv) =
                            (self.iconst(line as i64), self.iconst(i64::from(self.func)));
                        self.b.ins().call(self.h.fail_conv, &[self.ctx, x, lv, fv]);
                        self.zero_ret();
                        self.b.switch_to_block(cont);
                        self.b.ins().fcvt_to_sint_sat(types::I64, x)
                    }
                }
            }
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => {
                let k = kind_of(&e.ty, line)?;
                let c = self.value(cond)?;
                let (t, f, done) = (
                    self.b.create_block(),
                    self.b.create_block(),
                    self.b.create_block(),
                );
                if let Some(k) = k {
                    self.b.append_block_param(done, k.ir());
                }
                self.b.ins().brif(c, t, &[], f, &[]);
                for (blk, arm) in [(t, then), (f, otherwise)] {
                    self.b.switch_to_block(blk);
                    let v = self.expr(arm)?;
                    match (k, v) {
                        (Some(_), Some(v)) => self.b.ins().jump(done, &[v.into()]),
                        _ => self.b.ins().jump(done, &[]),
                    };
                }
                self.b.switch_to_block(done);
                return Ok(k.map(|_| self.b.block_params(done)[0]));
            }
            ExprKind::Block { stmts, result } => {
                self.stmts(stmts)?;
                return self.expr(result);
            }
            ExprKind::Call { func, args } => return self.call(*func, args, line),
            ExprKind::Str(text) => {
                let idx = match self.sh.strings.iter().position(|s| s == text) {
                    Some(i) => i,
                    None => {
                        self.sh.strings.push(text.clone());
                        self.sh.strings.len() - 1
                    }
                };
                self.iconst(idx as i64)
            }
            ExprKind::List(_) | ExprKind::Index { .. } | ExprKind::Len(_) => {
                return unsupported("lists", line)
            }
            ExprKind::Spawn { .. } | ExprKind::Await(_) | ExprKind::Yield => {
                return unsupported("async tasks", line)
            }
            ExprKind::Concat(parts) => return self.join_parts(parts, line).map(Some),
            ExprKind::Show(_) => return unsupported("interpolating this value", line),
            ExprKind::StrCall {
                f: StrFn::IntToStr | StrFn::FloatToStr | StrFn::BoolToStr,
                args,
            } if args.len() == 1 => return self.text_of(&args[0], line).map(Some),
            ExprKind::StrCall { .. } => return unsupported("string library functions", line),
            ExprKind::ListCall { .. } => return unsupported("list library functions", line),
            ExprKind::IoCall { .. } => return unsupported("input/output functions", line),
            ExprKind::MathCall { .. } => return unsupported("math library functions", line),
            ExprKind::StructNew { .. } => return unsupported("structs", line),
            ExprKind::EnumNew { def: 0 | 1, .. } | ExprKind::Unwrap(_) | ExprKind::Try { .. } => {
                return unsupported("`Result` and `Option` values", line)
            }
            ExprKind::EnumNew { .. } if matches!(e.ty, Type::Trait(_)) => {
                return unsupported("traits", line)
            }
            ExprKind::EnumNew { .. } | ExprKind::IsVariant { .. } => {
                return unsupported("enums", line)
            }
            // only occurs inside `Ok()`, which is refused above
            ExprKind::Unit => return unsupported("`Result` values", line),
            ExprKind::MapLit(_)
            | ExprKind::MapGet { .. }
            | ExprKind::Has { .. }
            | ExprKind::Keys(_)
            | ExprKind::Values(_) => return unsupported("maps", line),
            ExprKind::SetLit(_) => return unsupported("sets", line),
            ExprKind::Tuple(_) | ExprKind::TupleField { .. } => return unsupported("tuples", line),
        };
        Ok(Some(v))
    }

    fn call(&mut self, func: u32, args: &[Expr], line: usize) -> Res<Option<Value>> {
        let mut vals = vec![self.ctx];
        for a in args {
            vals.push(self.value(a)?);
        }
        // Depth is checked at the call site so the error names the caller's line.
        let depth = self.b.ins().load(types::I64, self.mf, self.ctx, 8);
        let next = self.b.ins().iadd_imm_s(depth, 1);
        let max = self.load_max_depth();
        let too_deep = self.b.ins().icmp(IntCC::SignedGreaterThan, next, max);
        self.guard(too_deep, code::CALL_DEPTH, line);
        self.b.ins().store(self.mf, next, self.ctx, 8);
        self.burn_fuel(line);
        let fref = match self.callees.get(&func) {
            Some(r) => *r,
            None => {
                let id = self.sh.func_ids[func as usize];
                let r = self.module.declare_func_in_func(id, self.b.func);
                self.callees.insert(func, r);
                r
            }
        };
        let inst = self.b.ins().call(fref, &vals);
        let res = self.b.inst_results(inst).first().copied();
        // Restore the depth and propagate a failure recorded by the callee.
        self.b.ins().store(self.mf, depth, self.ctx, 8);
        self.propagate_error();
        Ok(res)
    }

    fn load_max_depth(&mut self) -> Value {
        // `max_depth` is a plain Rust field after the repr(C) prefix; its offset
        // is fetched from the context layout at compile time.
        let off = i32::try_from(runtime::MAX_DEPTH_OFFSET).expect("small offset");
        self.b.ins().load(types::I64, self.mf, self.ctx, off)
    }

    fn binary(&mut self, op: BinaryOp, lhs: &Expr, rhs: &Expr, line: usize) -> Res<Value> {
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let l = self.value(lhs)?;
            let (eval_rhs, done) = (self.b.create_block(), self.b.create_block());
            self.b.append_block_param(done, types::I8);
            if op == BinaryOp::And {
                self.b.ins().brif(l, eval_rhs, &[], done, &[l.into()]);
            } else {
                self.b.ins().brif(l, done, &[l.into()], eval_rhs, &[]);
            }
            self.b.switch_to_block(eval_rhs);
            let r = self.value(rhs)?;
            self.b.ins().jump(done, &[r.into()]);
            self.b.switch_to_block(done);
            return Ok(self.b.block_params(done)[0]);
        }
        let a = self.value(lhs)?;
        let b = self.value(rhs)?;
        if lhs.ty == Type::String {
            let (lv, fv) = (self.iconst(line as i64), self.iconst(i64::from(self.func)));
            match op {
                BinaryOp::Add => {
                    let inst = self.b.ins().call(self.h.concat, &[self.ctx, a, b, lv, fv]);
                    let r = self.b.inst_results(inst)[0];
                    self.propagate_error();
                    return Ok(r);
                }
                BinaryOp::Eq | BinaryOp::Ne => {
                    let inst = self.b.ins().call(self.h.str_eq, &[self.ctx, a, b]);
                    let r = self.b.inst_results(inst)[0];
                    let eq = self.b.ins().icmp_imm_s(IntCC::NotEqual, r, 0);
                    return Ok(if op == BinaryOp::Eq {
                        eq
                    } else {
                        self.b.ins().bxor_imm_s(eq, 1)
                    });
                }
                _ => return unsupported("this string operation", line),
            }
        }
        let float = lhs.ty == Type::Float;
        let v = match (op, float) {
            (BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul, false) => {
                let (r, of) = match op {
                    BinaryOp::Add => self.b.ins().sadd_overflow(a, b),
                    BinaryOp::Sub => self.b.ins().ssub_overflow(a, b),
                    _ => self.b.ins().smul_overflow(a, b),
                };
                let c = match op {
                    BinaryOp::Add => code::ADD,
                    BinaryOp::Sub => code::SUB,
                    _ => code::MUL,
                };
                self.guard(of, c, line);
                r
            }
            (BinaryOp::Div | BinaryOp::Rem, false) => {
                let div = op == BinaryOp::Div;
                let zero = self.b.ins().icmp_imm_s(IntCC::Equal, b, 0);
                self.guard(
                    zero,
                    if div { code::DIV_ZERO } else { code::REM_ZERO },
                    line,
                );
                let is_min = self.b.ins().icmp_imm_s(IntCC::Equal, a, i64::MIN);
                let is_m1 = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1);
                let both = self.b.ins().band(is_min, is_m1);
                self.guard(
                    both,
                    if div {
                        code::DIV_OVERFLOW
                    } else {
                        code::REM_OVERFLOW
                    },
                    line,
                );
                if div {
                    self.b.ins().sdiv(a, b)
                } else {
                    self.b.ins().srem(a, b)
                }
            }
            (BinaryOp::Add, true) => self.b.ins().fadd(a, b),
            (BinaryOp::Sub, true) => self.b.ins().fsub(a, b),
            (BinaryOp::Mul, true) => self.b.ins().fmul(a, b),
            (BinaryOp::Div, true) => self.b.ins().fdiv(a, b),
            (BinaryOp::Rem, true) => {
                let inst = self.b.ins().call(self.h.fmod, &[a, b]);
                self.b.inst_results(inst)[0]
            }
            (cmp, true) => {
                let cc = match cmp {
                    BinaryOp::Eq => FloatCC::Equal,
                    BinaryOp::Ne => FloatCC::NotEqual,
                    BinaryOp::Lt => FloatCC::LessThan,
                    BinaryOp::Le => FloatCC::LessThanOrEqual,
                    BinaryOp::Gt => FloatCC::GreaterThan,
                    _ => FloatCC::GreaterThanOrEqual,
                };
                self.b.ins().fcmp(cc, a, b)
            }
            (cmp, false) => {
                if !matches!(lhs.ty, Type::Int | Type::Bool) {
                    return unsupported(&format!("comparison of `{}` values", lhs.ty), line);
                }
                let cc = match cmp {
                    BinaryOp::Eq => IntCC::Equal,
                    BinaryOp::Ne => IntCC::NotEqual,
                    BinaryOp::Lt => IntCC::SignedLessThan,
                    BinaryOp::Le => IntCC::SignedLessThanOrEqual,
                    BinaryOp::Gt => IntCC::SignedGreaterThan,
                    _ => IntCC::SignedGreaterThanOrEqual,
                };
                self.b.ins().icmp(cc, a, b)
            }
        };
        Ok(v)
    }
}
