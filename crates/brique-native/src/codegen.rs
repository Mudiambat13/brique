//! HIR to Cranelift IR.
//!
//! Numbers live in registers. Every other value is a box (see
//! `brique-runtime`) with one owner: a variable, or a temporary of the
//! expression being evaluated. An expression gives either a box it owns or a
//! place to read, inside a variable or a string literal; [`Gen::own`] turns the
//! second into the first. What is owned is given away exactly once or freed.
//! After a run-time error the program ends, so nothing is freed on that path.

use std::collections::{BTreeSet, HashMap};

use brique_ast::{BinaryOp, UnaryOp};
use brique_diagnostics::SourceFile;
use brique_runtime::{self as runtime, code, kind, offset, op};
use brique_semantics::hir::{self, Conversion, Expr, ExprKind, Stmt, StmtKind, GLOBAL_SLOT};
use brique_types::{CType, MathFn, NumFn, Operator, Type};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, FuncRef, InstBuilder, MemFlagsData, Signature, StackSlot,
    StackSlotData, StackSlotKind, Value,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, DataDescription, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};

use crate::NativeError;

/// Compiled program. Dropping it frees the machine code.
pub struct Compiled {
    /// Address of the finalized entry function; valid while `_module` lives.
    pub(crate) entry: *const u8,
    pub program: runtime::Program,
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

/// How a value is held. `Unit` is not held at all.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Int,
    Float,
    Bool,
    /// In the same register as an `Int`.
    UInt,
    Float32,
    /// As its code.
    Char,
    /// The handle of a task.
    Task,
    /// A pointer to a boxed value: strings, lists, structs, enums...
    Boxed,
}

impl Kind {
    fn ir(self) -> cranelift_codegen::ir::Type {
        match self {
            Kind::Int | Kind::UInt | Kind::Char | Kind::Task | Kind::Boxed => types::I64,
            Kind::Float => types::F64,
            Kind::Float32 => types::F32,
            Kind::Bool => types::I8,
        }
    }
}

fn kind_of(ty: &Type) -> Option<Kind> {
    match ty {
        Type::Int | Type::Small(_) => Some(Kind::Int),
        Type::UInt => Some(Kind::UInt),
        Type::Float32 => Some(Kind::Float32),
        Type::Char => Some(Kind::Char),
        Type::Float => Some(Kind::Float),
        Type::Bool => Some(Kind::Bool),
        Type::Unit => None,
        Type::Task(_) => Some(Kind::Task),
        _ => Some(Kind::Boxed),
    }
}

/// What the runtime calls a value held as `k`, which it is given.
fn code_of(k: Option<Kind>) -> i64 {
    match k {
        None => kind::UNIT,
        Some(Kind::Int) => kind::INT,
        Some(Kind::Float) => kind::FLOAT,
        Some(Kind::Bool) => kind::BOOL,
        Some(Kind::UInt) => kind::UINT,
        Some(Kind::Float32) => kind::FLOAT32,
        Some(Kind::Char) => kind::CHAR,
        Some(Kind::Task) => kind::TASK,
        Some(Kind::Boxed) => kind::OWNED,
    }
}

/// The result of an expression.
#[derive(Clone, Copy)]
enum Operand {
    Unit,
    Number(Value, Kind),
    /// A box that must be given away or freed.
    Owned(Value),
    /// A place that may be read until the end of the expression.
    Place(Value),
}

struct Helpers {
    clone: FuncRef,
    drop: FuncRef,
    print: FuncRef,
    concat: FuncRef,
    variant: FuncRef,
    code: FuncRef,
    field: FuncRef,
    index: FuncRef,
    unwrap: FuncRef,
    set_field: FuncRef,
    set_index: FuncRef,
    push: FuncRef,
    map_set: FuncRef,
    set_add: FuncRef,
    attempt: FuncRef,
    remove: FuncRef,
    op: FuncRef,
    fail: FuncRef,
    fail_conv: FuncRef,
    fail_assert: FuncRef,
    r#await: FuncRef,
    r#yield: FuncRef,
    task: FuncRef,
    r#extern: FuncRef,
    fmod: FuncRef,
    https: FuncRef,
    sqlite: FuncRef,
    images: FuncRef,
}

struct Shared<'p> {
    file: &'p SourceFile,
    func_ids: Vec<FuncId>,
    /// Return kind of every function (index 0 is `main`).
    rets: Vec<Option<Kind>>,
    texts: Vec<String>,
    /// Index of each global, by its slot in `main`.
    globals: HashMap<u32, i32>,
    /// Whether calls must check the stack, because they may run in a task.
    tasks: bool,
    near: bool,
    /// For each `async fn` that is called, the code that starts it.
    starters: HashMap<u32, FuncId>,
    largest_frame: usize,
}

/// What the code of a function comes from.
#[derive(Clone, Copy)]
enum Body<'a> {
    Stmts(&'a [Stmt]),
    /// A call of the C function of this index.
    Extern(i64, &'a hir::ExternSig),
    /// Calls function `.0`, which has these parameters, with arguments read
    /// from memory, and returns its result as 64 bits.
    Starter(u32, &'a [Type]),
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
    /// Every return goes through here, to free the variables.
    exit: Block,
    /// (continue target, break target) of the enclosing loops.
    loops: Vec<(Block, Block)>,
    callees: HashMap<u32, FuncRef>,
    /// Boxes owned by expressions that are not finished: `?` frees them.
    temporaries: Vec<Value>,
    /// Memory for the arguments of `rt_op`, and how many it must hold.
    arguments: Option<StackSlot>,
    most_arguments: usize,
    mf: MemFlagsData,
}

type Isa = std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>;

fn isa(builder: cranelift_codegen::isa::Builder, pic: bool, optimize: bool) -> Res<Isa> {
    let mut flags = settings::builder();
    for (k, v) in [
        ("use_colocated_libcalls", "false"),
        ("is_pic", if pic { "true" } else { "false" }),
        // touch the pages of a large frame in order, as systems that grow
        // the stack page by page need
        ("enable_probestack", "true"),
        ("probestack_strategy", "inline"),
        ("opt_level", if optimize { "speed" } else { "none" }),
    ] {
        flags.set(k, v).map_err(backend)?;
    }
    builder.finish(settings::Flags::new(flags)).map_err(backend)
}

/// Compile to an object file that defines what `brique-runtime` asks for:
/// `brique_entry` and the data of the program.
pub fn object(program: &hir::Program, file: &SourceFile, options: crate::Options) -> Res<Vec<u8>> {
    // the architecture without the extras of this processor, so that the
    // executable also runs on another computer
    let builder =
        cranelift_codegen::isa::lookup_by_name(runtime::archive::TARGET).map_err(backend)?;
    // For Windows, `pe.rs` puts the code and the runtime side by side: every
    // address is near, and is written relative to where it is used.
    let near = runtime::archive::TARGET.contains("windows");
    let isa = isa(builder, !near, options.release)?;
    let ob = ObjectBuilder::new(isa, "brique", default_libcall_names()).map_err(backend)?;
    let mut module = ObjectModule::new(ob);
    let (_, data) = lower(&mut module, program, file, near)?;
    let bytes = runtime::encode(
        &data,
        runtime::Allowed {
            files: options.allow_fs,
            ffi: options.allow_ffi,
            env: options.allow_env,
            run: options.allow_run,
            net: options.allow_net,
        },
    );
    let length = (bytes.len() as u64).to_le_bytes().to_vec();
    for (name, bytes) in [("brique_program", bytes), ("brique_program_length", length)] {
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
    for (name, address) in runtime::image::addresses() {
        jb.symbol(name, address);
    }
    let mut module = JITModule::new(jb);
    let (entry, program) = lower(&mut module, program, file, false)?;
    module.finalize_definitions().map_err(backend)?;
    let entry = module.get_finalized_function(entry);
    Ok(Compiled {
        entry,
        program,
        _module: module,
    })
}

/// Define every function of the program in `module`. `near`: the runtime will be
/// within reach of a short call.
fn lower(
    module: &mut dyn Module,
    program: &hir::Program,
    file: &SourceFile,
    near: bool,
) -> Res<(FuncId, runtime::Program)> {
    let ptr = module.target_config().pointer_type();

    // Every function takes the context pointer first: (ctx, params..) -> ret?
    let mut sigs = Vec::new();
    let mut rets = vec![None];
    let mut func_names = vec!["main".to_string()];
    let mut main_sig = module.make_signature();
    main_sig.params.push(AbiParam::new(ptr));
    sigs.push(main_sig);
    for f in &program.functions {
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(ptr));
        for p in &f.params {
            if let Some(k) = kind_of(p) {
                sig.params.push(AbiParam::new(k.ir()));
            }
        }
        let rk = kind_of(&f.ret);
        if let Some(k) = rk {
            sig.returns.push(AbiParam::new(k.ir()));
        }
        rets.push(rk);
        func_names.push(f.name.clone());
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
        texts: Vec::new(),
        globals: program.globals.iter().copied().zip(0..).collect(),
        tasks: program.tasks,
        near,
        starters: HashMap::new(),
        largest_frame: 0,
    };
    let mut fb_ctx = FunctionBuilderContext::new();
    let mut externs = Vec::new();
    for (i, sig) in sigs.iter().enumerate() {
        let (body, params): (Body, &[Type]) = if i == 0 {
            (Body::Stmts(&program.body), &[])
        } else {
            let f = &program.functions[i - 1];
            let body = match &f.ext {
                None => Body::Stmts(&f.body),
                Some(x) => {
                    externs.push(runtime::Extern {
                        library: x.lib.clone(),
                        symbol: x.symbol.clone(),
                    });
                    Body::Extern(externs.len() as i64 - 1, x)
                }
            };
            (body, &f.params)
        };
        let (id, ret) = (sh.func_ids[i], sh.rets[i]);
        define(
            module,
            &mut sh,
            &mut fb_ctx,
            id,
            sig,
            i as u32,
            ret,
            body,
            params,
        )?;
    }
    let mut starters: Vec<(u32, FuncId)> = sh.starters.iter().map(|(f, id)| (*f, *id)).collect();
    starters.sort_unstable();
    for (f, id) in starters {
        let body = Body::Starter(f, &program.functions[f as usize - 1].params);
        let sig = starter_signature(module);
        define(
            module,
            &mut sh,
            &mut fb_ctx,
            id,
            &sig,
            f,
            Some(Kind::Int),
            body,
            &[],
        )?;
    }
    let defs = runtime::Defs {
        structs: program
            .structs
            .iter()
            .map(|d| runtime::StructDef {
                name: d.name.clone(),
                fields: d.fields.clone(),
            })
            .collect(),
        enums: program
            .enums
            .iter()
            .map(|d| runtime::EnumDef {
                name: d.name.clone(),
                variants: d.variants.iter().map(|(n, _)| n.clone()).collect(),
            })
            .collect(),
    };
    Ok((
        sh.func_ids[0],
        runtime::Program {
            func_names,
            texts: sh.texts,
            defs,
            globals: program.globals.len(),
            largest_frame: sh.largest_frame,
            externs,
        },
    ))
}

fn starter_signature(module: &dyn Module) -> Signature {
    let mut sig = module.make_signature();
    let ptr = module.target_config().pointer_type();
    sig.params = vec![AbiParam::new(ptr), AbiParam::new(ptr)];
    sig.returns.push(AbiParam::new(types::I64));
    sig
}

/// Generate a function and give its code to `module`.
#[allow(clippy::too_many_arguments)]
fn define(
    module: &mut dyn Module,
    sh: &mut Shared<'_>,
    fb_ctx: &mut FunctionBuilderContext,
    id: FuncId,
    sig: &Signature,
    index: u32,
    ret: Option<Kind>,
    body: Body<'_>,
    params: &[Type],
) -> Res<()> {
    // The first time finds out which variables hold boxes; if there are any,
    // the second frees all of them at the end.
    let mut boxed = BTreeSet::new();
    loop {
        let mut ctx = Context::new();
        ctx.func.signature = sig.clone();
        let found = gen_function(
            module, sh, &mut ctx, fb_ctx, index, ret, body, params, &boxed,
        )?;
        if found == boxed {
            module.define_function(id, &mut ctx).map_err(backend)?;
            let frame = ctx
                .compiled_code()
                .and_then(|c| c.buffer.frame_layout())
                .ok_or_else(|| backend("the size of a frame is not known"))?;
            sh.largest_frame = sh.largest_frame.max(frame.frame_to_fp_offset as usize);
            return Ok(());
        }
        boxed = found;
    }
}

/// Generate one function, freeing the variables `boxed` at its end. Returns
/// the slots that hold boxes.
#[allow(clippy::too_many_arguments)]
fn gen_function(
    module: &mut dyn Module,
    sh: &mut Shared<'_>,
    ctx: &mut Context,
    fb_ctx: &mut FunctionBuilderContext,
    index: u32,
    ret: Option<Kind>,
    body: Body<'_>,
    params: &[Type],
    boxed: &BTreeSet<u32>,
) -> Res<BTreeSet<u32>> {
    let ptr = module.target_config().pointer_type();
    let mut b = FunctionBuilder::new(&mut ctx.func, fb_ctx);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let ctx_val = b.block_params(entry)[0];
    let values: Vec<Value> = b.block_params(entry)[1..].to_vec();
    let mut values = values.into_iter();
    let exit = b.create_block();
    if let Some(k) = ret {
        b.append_block_param(exit, k.ir());
    }
    let h = declare_helpers(module, &mut b, ptr, sh.near)?;
    let mut g = Gen {
        b,
        module,
        sh,
        h,
        ctx: ctx_val,
        func: index,
        ret,
        vars: HashMap::new(),
        exit,
        loops: Vec::new(),
        callees: HashMap::new(),
        temporaries: Vec::new(),
        arguments: None,
        most_arguments: 0,
        mf: MemFlagsData::trusted(),
    };
    for slot in boxed {
        let var = g.var(*slot, Kind::Boxed);
        let null = g.iconst(0);
        g.b.def_var(var, null);
    }
    for (slot, ty) in params.iter().enumerate() {
        if let Some(k) = kind_of(ty) {
            let v = values
                .next()
                .ok_or_else(|| backend("a parameter is missing"))?;
            let var = g.var(slot as u32, k);
            g.b.def_var(var, v);
        }
    }
    match body {
        Body::Stmts(list) => g.stmts(list)?,
        Body::Extern(i, x) => g.call_c(i, x)?,
        Body::Starter(f, params) => {
            let args = values
                .next()
                .ok_or_else(|| backend("a parameter is missing"))?;
            g.start_task(f, params, args);
        }
    }
    // Falling off the end: fine for `Unit`, a bug-guard otherwise.
    match g.ret {
        None => {
            g.b.ins().jump(exit, &[]);
        }
        Some(_) => g.fail_now(code::NO_RETURN, 0),
    }
    g.b.switch_to_block(exit);
    // before reading variables, which adds parameters to the block
    let result = g.b.block_params(exit).to_vec();
    for slot in boxed {
        let var = g.var(*slot, Kind::Boxed);
        let v = g.b.use_var(var);
        g.b.ins().call(g.h.drop, &[v]);
    }
    g.b.ins().return_(&result);
    if let Some(slot) = g.arguments {
        g.b.func.sized_stack_slots[slot].size =
            u32::try_from(g.most_arguments * 16).map_err(backend)?;
    }
    g.b.seal_all_blocks();
    let found = g
        .vars
        .keys()
        .filter(|(_, k)| *k == Kind::Boxed)
        .map(|(slot, _)| *slot)
        .collect();
    let cfg = g.module.target_config();
    g.b.finalize(cfg);
    Ok(found)
}

fn declare_helpers(
    module: &mut dyn Module,
    b: &mut FunctionBuilder<'_>,
    ptr: cranelift_codegen::ir::Type,
    near: bool,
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
        let function = module.declare_func_in_func(id, b.func);
        if near {
            b.func.dfg.ext_funcs[function].colocated = true;
        }
        Ok(function)
    };
    let i = types::I64;
    let f = types::F64;
    let p = ptr;
    Ok(Helpers {
        clone: import("rt_clone", &[p], Some(p))?,
        drop: import("rt_drop", &[p], None)?,
        print: import("rt_print", &[p, i, i, i, i], None)?,
        concat: import("rt_concat", &[p, p, p, i, i], Some(p))?,
        variant: import("rt_variant", &[p], Some(i))?,
        code: import("rt_code", &[p], Some(i))?,
        field: import("rt_field", &[p, i], Some(i))?,
        index: import("rt_index", &[p, p, i, i, i], Some(i))?,
        unwrap: import("rt_unwrap", &[p, p, i, i], Some(i))?,
        set_field: import("rt_set_field", &[p, p, i, i, i, i, i], None)?,
        set_index: import("rt_set_index", &[p, p, i, i, i, i, i], None)?,
        push: import("rt_push", &[p, p, i, i, i, i], None)?,
        map_set: import("rt_map_set", &[p, p, i, i, i, i, i, i], None)?,
        set_add: import("rt_set_add", &[p, p, i, i, i, i], None)?,
        attempt: import("rt_attempt", &[p, i, i], Some(i))?,
        remove: import("rt_remove", &[p, p, i, i, i, i], None)?,
        op: import("rt_op", &[p, i, p, i, i, i], Some(i))?,
        fail: import("rt_fail", &[p, i, i, i], None)?,
        fail_conv: import("rt_fail_conv", &[p, f, i, i], None)?,
        fail_assert: import("rt_fail_assert", &[p, i, i, i], None)?,
        r#await: import("rt_await", &[p, i, i, i], Some(i))?,
        r#yield: import("rt_yield", &[p], None)?,
        task: import("rt_task", &[p, i, i, i, i], Some(i))?,
        r#extern: import("rt_extern", &[p, i, i], Some(i))?,
        fmod: import("rt_fmod", &[f, f], Some(f))?,
        https: import("rt_https", &[], None)?,
        sqlite: import("rt_sqlite", &[], None)?,
        images: import("rt_images", &[], None)?,
    })
}

/// Whether evaluating `e` runs no function of the program, so that no global
/// can change meanwhile.
fn calls_nothing(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Local(_) => true,
        ExprKind::Unary { operand, .. } => calls_nothing(operand),
        ExprKind::NumCall { args, .. } => args.iter().all(calls_nothing),
        ExprKind::Binary { lhs, rhs, .. } => calls_nothing(lhs) && calls_nothing(rhs),
        _ => false,
    }
}

impl Gen<'_, '_> {
    fn line(&self, span: brique_diagnostics::Span) -> usize {
        self.sh.file.line_col(span.start).0
    }

    fn iconst(&mut self, v: i64) -> Value {
        self.b.ins().iconst(types::I64, v)
    }

    /// The line and the function, as the last arguments of most helpers.
    fn at(&mut self, line: usize) -> [Value; 2] {
        [self.iconst(line as i64), self.iconst(i64::from(self.func))]
    }

    // ---- variables

    fn var(&mut self, slot: u32, k: Kind) -> Variable {
        if let Some(v) = self.vars.get(&(slot, k)) {
            return *v;
        }
        let v = self.b.declare_var(k.ir());
        self.vars.insert((slot, k), v);
        v
    }

    /// The address and offset of the global a slot refers to, if any.
    fn global(&mut self, slot: u32, k: Kind) -> Option<(Value, i32)> {
        let in_main = if slot & GLOBAL_SLOT != 0 {
            slot & !GLOBAL_SLOT
        } else if self.func == 0 {
            slot
        } else {
            return None;
        };
        let index = *self.sh.globals.get(&in_main)?;
        let base = self
            .b
            .ins()
            .load(types::I64, self.mf, self.ctx, offset::GLOBALS);
        Some((base, index * 16 + if k == Kind::Boxed { 8 } else { 0 }))
    }

    /// What the variable holds; its box, for a boxed value.
    fn read(&mut self, slot: u32, k: Kind) -> Value {
        match self.global(slot, k) {
            Some((base, at)) => {
                let bits = self.b.ins().load(types::I64, self.mf, base, at);
                self.unpack(bits, k)
            }
            None => {
                let var = self.var(slot, k);
                self.b.use_var(var)
            }
        }
    }

    /// Give a variable a new value and free the old one.
    fn write(&mut self, slot: u32, value: Operand) {
        let (v, k) = match self.own(value) {
            Operand::Number(v, k) => (v, k),
            Operand::Owned(v) | Operand::Place(v) => (v, Kind::Boxed),
            Operand::Unit => return,
        };
        let old = (k == Kind::Boxed).then(|| self.read(slot, k));
        match self.global(slot, k) {
            Some((base, at)) => {
                let bits = self.pack(v, k);
                self.b.ins().store(self.mf, bits, base, at);
            }
            None => {
                let var = self.var(slot, k);
                self.b.def_var(var, v);
            }
        }
        if let Some(old) = old {
            self.b.ins().call(self.h.drop, &[old]);
        }
    }

    // ---- operands

    fn pack(&mut self, v: Value, k: Kind) -> Value {
        match k {
            Kind::Int | Kind::UInt | Kind::Char | Kind::Task | Kind::Boxed => v,
            Kind::Float32 => {
                let bits = self.b.ins().bitcast(types::I32, MemFlagsData::new(), v);
                self.b.ins().uextend(types::I64, bits)
            }
            Kind::Float => self.b.ins().bitcast(types::I64, MemFlagsData::new(), v),
            Kind::Bool => self.b.ins().uextend(types::I64, v),
        }
    }

    fn unpack(&mut self, bits: Value, k: Kind) -> Value {
        match k {
            Kind::Int | Kind::UInt | Kind::Char | Kind::Task | Kind::Boxed => bits,
            Kind::Float32 => {
                let bits = self.b.ins().ireduce(types::I32, bits);
                self.b.ins().bitcast(types::F32, MemFlagsData::new(), bits)
            }
            Kind::Float => self.b.ins().bitcast(types::F64, MemFlagsData::new(), bits),
            Kind::Bool => self.b.ins().ireduce(types::I8, bits),
        }
    }

    /// An operand as the pair that helpers take.
    fn pair(&mut self, o: Operand) -> [Value; 2] {
        let (bits, code) = match o {
            Operand::Unit => (self.iconst(0), kind::UNIT),
            Operand::Number(v, k) => (self.pack(v, k), code_of(Some(k))),
            Operand::Owned(v) => (v, kind::OWNED),
            Operand::Place(v) => (v, kind::BORROWED),
        };
        [bits, self.iconst(code)]
    }

    /// A result a helper gave: a number, or a box that is now ours.
    fn given(&mut self, bits: Value, k: Option<Kind>) -> Operand {
        match k {
            None => Operand::Unit,
            Some(Kind::Boxed) => Operand::Owned(bits),
            Some(k) => Operand::Number(self.unpack(bits, k), k),
        }
    }

    fn own(&mut self, o: Operand) -> Operand {
        match o {
            Operand::Place(v) => {
                let call = self.b.ins().call(self.h.clone, &[v]);
                Operand::Owned(self.b.inst_results(call)[0])
            }
            o => o,
        }
    }

    /// Free an operand that was only read.
    fn release(&mut self, o: Operand) {
        if let Operand::Owned(v) = o {
            self.b.ins().call(self.h.drop, &[v]);
        }
    }

    /// What `inside` (a result of `rt_field` or `rt_index`) becomes when
    /// `base`, which holds it, is done with.
    fn part(&mut self, inside: Value, k: Option<Kind>, base: Operand) -> Operand {
        let part = match k {
            Some(Kind::Boxed) => {
                let place = Operand::Place(inside);
                match base {
                    Operand::Place(_) => place,
                    _ => self.own(place),
                }
            }
            k => self.given(inside, k),
        };
        self.release(base);
        part
    }

    /// Evaluate a boxed value and return where it is.
    fn place(&mut self, e: &Expr) -> Res<(Value, Operand)> {
        let o = self.expr(e)?;
        match o {
            Operand::Owned(v) | Operand::Place(v) => Ok((v, o)),
            _ => unsupported("this value", self.line(e.span)),
        }
    }

    /// Evaluate several expressions, left to right.
    fn exprs<'e>(&mut self, list: impl IntoIterator<Item = &'e Expr>) -> Res<Vec<Operand>> {
        let before = self.temporaries.len();
        let mut all = Vec::new();
        for e in list {
            let o = self.expr(e)?;
            if let Operand::Owned(v) = o {
                self.temporaries.push(v);
            }
            all.push(o);
        }
        self.temporaries.truncate(before);
        Ok(all)
    }

    /// Evaluate an expression that must produce a number.
    fn value(&mut self, e: &Expr) -> Res<Value> {
        match self.expr(e)? {
            Operand::Number(v, _) => Ok(v),
            _ => unsupported("this operand", self.line(e.span)),
        }
    }

    // ---- helpers and errors

    /// Call `rt_op`. The operands are given away.
    fn op(&mut self, what: i64, args: &[Operand], ty: &Type, line: usize) -> Res<Operand> {
        let k = kind_of(ty);
        self.most_arguments = self.most_arguments.max(args.len());
        let slot = *self.arguments.get_or_insert_with(|| {
            self.b
                .create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 16, 3))
        });
        for (i, a) in args.iter().enumerate() {
            let [bits, code] = self.pair(*a);
            let at = i32::try_from(i * 16).map_err(backend)?;
            self.b.ins().stack_store(types::I64, bits, slot, at);
            self.b.ins().stack_store(types::I64, code, slot, at + 8);
        }
        let address = self.b.ins().stack_addr(types::I64, slot, 0);
        let (what, n) = (self.iconst(what), self.iconst(args.len() as i64));
        let [line, func] = self.at(line);
        let call = self
            .b
            .ins()
            .call(self.h.op, &[self.ctx, what, address, n, line, func]);
        let bits = self.b.inst_results(call)[0];
        self.propagate_error();
        Ok(self.given(bits, k))
    }

    /// Call the function `member` of a family of `rt_op` on expressions.
    /// What the function `f` needs besides the library.
    fn prepare(&mut self, f: brique_types::IoFn) {
        use brique_types::IoFn;
        let needed = match f {
            IoFn::HttpGet | IoFn::HttpRequest | IoFn::TlsListen => self.h.https,
            IoFn::SqliteOpen => self.h.sqlite,
            IoFn::ImageResize => self.h.images,
            _ => return,
        };
        self.b.ins().call(needed, &[]);
    }

    fn library(&mut self, what: i64, args: &[Expr], ty: &Type, line: usize) -> Res<Operand> {
        let args = self.exprs(args)?;
        self.op(what, &args, ty, line)
    }

    /// Leave the function after an error, freeing what it holds: `attempt`
    /// goes on after it, and so does a program whose task was cancelled.
    fn leave(&mut self) {
        for v in self.temporaries.clone() {
            self.release(Operand::Owned(v));
        }
        let zero = match self.ret {
            None => None,
            Some(Kind::Float) => Some(self.b.ins().f64const(0.0)),
            Some(Kind::Float32) => Some(self.b.ins().f32const(0.0)),
            Some(k) => Some(self.b.ins().iconst(k.ir(), 0)),
        };
        match zero {
            Some(v) => self.b.ins().jump(self.exit, &[v.into()]),
            None => self.b.ins().jump(self.exit, &[]),
        };
    }

    /// Record error `code` and leave the current function at once.
    fn fail_now(&mut self, c: i64, line: usize) {
        let c = self.iconst(c);
        let [line, func] = self.at(line);
        self.b.ins().call(self.h.fail, &[self.ctx, c, line, func]);
        self.leave();
    }

    /// Continue in a fresh block (used after a terminator).
    fn dead_block(&mut self) {
        let b = self.b.create_block();
        self.b.switch_to_block(b);
    }

    /// Run `then` in a block of its own, which must leave, if `bad` is true.
    fn unlikely(&mut self, bad: Value, then: impl FnOnce(&mut Self)) {
        let cold = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(cold);
        self.b.ins().brif(bad, cold, &[], cont, &[]);
        self.b.switch_to_block(cold);
        then(self);
        self.b.switch_to_block(cont);
    }

    /// If `bad` (an `I8` boolean) is true, fail with `code`.
    fn guard(&mut self, bad: Value, c: i64, line: usize) {
        self.unlikely(bad, |g| g.fail_now(c, line));
    }

    /// Return from the function if a callee or helper recorded an error.
    fn propagate_error(&mut self) {
        let err = self
            .b
            .ins()
            .load(types::I64, self.mf, self.ctx, offset::ERROR);
        let failed = self.b.ins().icmp_imm_s(IntCC::NotEqual, err, 0);
        self.unlikely(failed, Self::leave);
    }

    /// Decrement the fuel counter; fail when it is exhausted.
    fn burn_fuel(&mut self, line: usize) {
        let fuel = self
            .b
            .ins()
            .load(types::I64, self.mf, self.ctx, offset::FUEL);
        let left = self.b.ins().iadd_imm_s(fuel, -1);
        self.b.ins().store(self.mf, left, self.ctx, offset::FUEL);
        let out = self
            .b
            .ins()
            .icmp_imm_s(IntCC::SignedLessThanOrEqual, left, 0);
        self.guard(out, code::STEPS, line);
    }

    fn text(&mut self, text: &str) -> usize {
        match self.sh.texts.iter().position(|s| s == text) {
            Some(i) => i,
            None => {
                self.sh.texts.push(text.to_string());
                self.sh.texts.len() - 1
            }
        }
    }

    // ---- statements

    fn stmts(&mut self, list: &[Stmt]) -> Res<()> {
        for s in list {
            self.stmt(s)?;
        }
        Ok(())
    }

    fn return_value(&mut self, o: Operand) {
        match self.own(o) {
            Operand::Number(v, _) | Operand::Owned(v) | Operand::Place(v) => {
                self.b.ins().jump(self.exit, &[v.into()]);
            }
            Operand::Unit => {
                self.b.ins().jump(self.exit, &[]);
            }
        }
    }

    /// Change the boxed variable `slot` with `helper`, whose arguments are the
    /// context, the variable's box, `args`, and the position.
    fn change(&mut self, helper: FuncRef, slot: u32, args: &[Value], line: usize) {
        let target = self.read(slot, Kind::Boxed);
        let mut all = vec![self.ctx, target];
        all.extend_from_slice(args);
        all.extend(self.at(line));
        self.b.ins().call(helper, &all);
        self.propagate_error();
    }

    fn stmt(&mut self, s: &Stmt) -> Res<()> {
        let line = self.line(s.span);
        match &s.kind {
            StmtKind::Let { slot, init: value } | StmtKind::Assign { slot, value } => {
                let v = self.expr(value)?;
                self.write(*slot, v);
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
                let v = match e {
                    Some(e) => self.expr(e)?,
                    None => Operand::Unit,
                };
                self.return_value(v);
                self.dead_block();
            }
            StmtKind::Block(list) => self.stmts(list)?,
            StmtKind::Print(e) => {
                let v = self.expr(e)?;
                let [bits, code] = self.pair(v);
                let [line, func] = self.at(line);
                self.b
                    .ins()
                    .call(self.h.print, &[self.ctx, bits, code, line, func]);
                self.propagate_error();
            }
            StmtKind::Assert { cond, message } => {
                let c = self.value(cond)?;
                let text = self.text(message);
                let bad = self.b.ins().bxor_imm_s(c, 1);
                self.unlikely(bad, |g| {
                    let text = g.iconst(text as i64);
                    let [line, func] = g.at(line);
                    g.b.ins().call(g.h.fail_assert, &[g.ctx, text, line, func]);
                    g.leave();
                });
            }
            StmtKind::Expr(e) => {
                let v = self.expr(e)?;
                self.release(v);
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
            StmtKind::Push { slot, value } => {
                let v = self.expr(value)?;
                let v = self.pair(v);
                self.change(self.h.push, *slot, &v, line);
            }
            StmtKind::SetField { slot, field, value } => {
                let v = self.expr(value)?;
                let [bits, code] = self.pair(v);
                let field = self.iconst(i64::from(*field));
                self.change(self.h.set_field, *slot, &[field, bits, code], line);
            }
            StmtKind::SetIndex { slot, index, value } => {
                let i = self.value(index)?;
                let v = self.expr(value)?;
                let [bits, code] = self.pair(v);
                self.change(self.h.set_index, *slot, &[i, bits, code], line);
            }
            StmtKind::MapSet { slot, key, value } => {
                let both = self.exprs([key, value])?;
                let [k, kk] = self.pair(both[0]);
                let [v, vk] = self.pair(both[1]);
                self.change(self.h.map_set, *slot, &[k, kk, v, vk], line);
            }
            StmtKind::SetAdd { slot, value } => {
                let v = self.expr(value)?;
                let v = self.pair(v);
                self.change(self.h.set_add, *slot, &v, line);
            }
            StmtKind::Remove { slot, key } => {
                let k = self.expr(key)?;
                let k = self.pair(k);
                self.change(self.h.remove, *slot, &k, line);
            }
        }
        Ok(())
    }

    // ---- expressions

    /// A list, map or set literal: a new collection, then its items one by one.
    fn collection<'e>(
        &mut self,
        new: i64,
        add: FuncRef,
        items: impl IntoIterator<Item = Vec<&'e Expr>>,
        ty: &Type,
        line: usize,
    ) -> Res<Operand> {
        let made = self.op(new, &[], ty, line)?;
        let Operand::Owned(target) = made else {
            return unsupported("this collection", line);
        };
        self.temporaries.push(target);
        for item in items {
            let mut args = vec![self.ctx, target];
            for part in self.exprs(item)? {
                args.extend(self.pair(part));
            }
            args.extend(self.at(line));
            self.b.ins().call(add, &args);
            self.propagate_error();
        }
        self.temporaries.pop();
        Ok(made)
    }

    fn expr(&mut self, e: &Expr) -> Res<Operand> {
        let line = self.line(e.span);
        let k = kind_of(&e.ty);
        let number = match &e.kind {
            ExprKind::Unit => return Ok(Operand::Unit),
            ExprKind::Int(n) => self.iconst(*n),
            ExprKind::Float(x) => self.b.ins().f64const(*x),
            ExprKind::UInt(n) => self.iconst(*n as i64),
            ExprKind::Float32(x) => self.b.ins().f32const(*x),
            ExprKind::Char(c) => self.iconst(i64::from(u32::from(*c))),
            ExprKind::NumCall { f, args } => return self.num_call(*f, args, &e.ty, line),
            ExprKind::Bool(x) => self.b.ins().iconst(types::I8, i64::from(*x)),
            ExprKind::Str(text) => {
                let at = i32::try_from(self.text(text) * 8).map_err(backend)?;
                let all = self
                    .b
                    .ins()
                    .load(types::I64, self.mf, self.ctx, offset::LITERALS);
                let place = self.b.ins().load(types::I64, self.mf, all, at);
                return Ok(Operand::Place(place));
            }
            ExprKind::Local(slot) => {
                let Some(k) = k else {
                    return Ok(Operand::Unit);
                };
                let v = self.read(*slot, k);
                if k != Kind::Boxed {
                    return Ok(Operand::Number(v, k));
                }
                // a function called later in this expression could change a
                // global, so it is copied
                let place = Operand::Place(v);
                return Ok(match self.global(*slot, k) {
                    Some(_) => self.own(place),
                    None => place,
                });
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
            ExprKind::Binary { op, lhs, rhs } => return self.binary(*op, lhs, rhs, &e.ty, line),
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
                        self.unlikely(bad, |g| {
                            let [line, func] = g.at(line);
                            g.b.ins().call(g.h.fail_conv, &[g.ctx, x, line, func]);
                            g.leave();
                        });
                        self.b.ins().fcvt_to_sint_sat(types::I64, x)
                    }
                }
            }
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => {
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
                    match self.own(v) {
                        Operand::Number(v, _) | Operand::Owned(v) | Operand::Place(v) => {
                            self.b.ins().jump(done, &[v.into()]);
                        }
                        Operand::Unit => {
                            self.b.ins().jump(done, &[]);
                        }
                    }
                }
                self.b.switch_to_block(done);
                return Ok(match k {
                    None => Operand::Unit,
                    Some(k) => {
                        let v = self.b.block_params(done)[0];
                        if k == Kind::Boxed {
                            Operand::Owned(v)
                        } else {
                            Operand::Number(v, k)
                        }
                    }
                });
            }
            ExprKind::Block { stmts, result } => {
                self.stmts(stmts)?;
                let v = self.expr(result)?;
                // the block's variables may be used again for something else
                return Ok(self.own(v));
            }
            ExprKind::Call { func, args } => return self.call(*func, args, k, line),
            ExprKind::CallValue { callee, args } => return self.call_value(callee, args, k, line),
            ExprKind::Attempt(f) => return self.attempt(f, line),
            ExprKind::Closure { func, captures } => {
                let function = self.function(*func);
                let code = self.b.ins().func_addr(types::I64, function);
                let mut args = vec![Operand::Number(code, Kind::Int)];
                args.extend(self.exprs(captures)?);
                let what = op::CLOSURE | i64::from(*func) << op::MEMBER_SHIFT;
                return self.op(what, &args, &e.ty, line);
            }
            ExprKind::Concat(parts) => {
                let mut joined = Operand::Unit;
                for (i, part) in parts.iter().enumerate() {
                    if let Operand::Owned(v) = joined {
                        self.temporaries.push(v);
                    }
                    let next = self.expr(part)?;
                    if let Operand::Owned(_) = joined {
                        self.temporaries.pop();
                    }
                    joined = if i == 0 {
                        next
                    } else {
                        self.concat(joined, next, line)?
                    };
                }
                return Ok(joined);
            }
            ExprKind::List(items) => {
                let items = items.iter().map(|i| vec![i]);
                return self.collection(op::NEW_LIST, self.h.push, items, &e.ty, line);
            }
            ExprKind::MapLit(pairs) => {
                let items = pairs.iter().map(|(k, v)| vec![k, v]);
                return self.collection(op::NEW_MAP, self.h.map_set, items, &e.ty, line);
            }
            ExprKind::SetLit(items) => {
                let items = items.iter().map(|i| vec![i]);
                return self.collection(op::NEW_SET, self.h.set_add, items, &e.ty, line);
            }
            ExprKind::Tuple(items) => return self.library(op::TUPLE, items, &e.ty, line),
            ExprKind::StructNew { def, fields } => {
                let what = op::STRUCT | i64::from(*def) << op::MEMBER_SHIFT;
                return self.library(what, fields, &e.ty, line);
            }
            ExprKind::EnumNew {
                def,
                variant,
                fields,
            } => {
                let what = op::ENUM
                    | i64::from(*def) << op::MEMBER_SHIFT
                    | i64::from(*variant) << op::VARIANT_SHIFT;
                return self.library(what, fields, &e.ty, line);
            }
            ExprKind::IsVariant { base, variant } => {
                let (at, base) = self.inspect(base, true)?;
                let call = self.b.ins().call(self.h.variant, &[at]);
                let found = self.b.inst_results(call)[0];
                self.release(base);
                self.b
                    .ins()
                    .icmp_imm_s(IntCC::Equal, found, i64::from(*variant))
            }
            ExprKind::TupleField { base, field } => {
                let boxed = k == Some(Kind::Boxed);
                let (at, base) = self.inspect(base, !boxed)?;
                let field = self.iconst(i64::from(*field));
                let call = self.b.ins().call(self.h.field, &[at, field]);
                let inside = self.b.inst_results(call)[0];
                return Ok(self.part(inside, k, base));
            }
            ExprKind::Index { base, index } => {
                let boxed = k == Some(Kind::Boxed);
                let (at, base) = self.inspect(base, !boxed && calls_nothing(index))?;
                if let Operand::Owned(v) = base {
                    self.temporaries.push(v);
                }
                let i = self.value(index)?;
                let [line, func] = self.at(line);
                let call = self
                    .b
                    .ins()
                    .call(self.h.index, &[self.ctx, at, i, line, func]);
                let inside = self.b.inst_results(call)[0];
                // an index out of range leaves with `base` still ours
                self.propagate_error();
                if let Operand::Owned(_) = base {
                    self.temporaries.pop();
                }
                return Ok(self.part(inside, k, base));
            }
            ExprKind::Unwrap(base) => {
                let (at, base) = self.place(base)?;
                let [line, func] = self.at(line);
                let call = self
                    .b
                    .ins()
                    .call(self.h.unwrap, &[self.ctx, at, line, func]);
                let bits = self.b.inst_results(call)[0];
                if let Operand::Owned(v) = base {
                    self.temporaries.push(v);
                }
                self.propagate_error();
                if let Operand::Owned(_) = base {
                    self.temporaries.pop();
                }
                self.release(base);
                return Ok(self.given(bits, k));
            }
            ExprKind::Try { inner, slot } => {
                let result = self.expr(inner)?;
                self.write(*slot, result);
                let kept = self.read(*slot, Kind::Boxed);
                let call = self.b.ins().call(self.h.variant, &[kept]);
                let variant = self.b.inst_results(call)[0];
                let failed = self.b.ins().icmp_imm_s(IntCC::Equal, variant, 1);
                self.unlikely(failed, |g| {
                    for v in g.temporaries.clone() {
                        g.release(Operand::Owned(v));
                    }
                    g.return_value(Operand::Place(kept));
                });
                let first = self.iconst(0);
                let call = self.b.ins().call(self.h.field, &[kept, first]);
                let inside = self.b.inst_results(call)[0];
                // another `?` may use the same variable
                let v = self.part(inside, k, Operand::Place(kept));
                return Ok(self.own(v));
            }
            ExprKind::Show(value) => {
                return self.library(op::SHOW, std::slice::from_ref(value), &e.ty, line)
            }
            ExprKind::Len(c) => return self.library(op::LEN, std::slice::from_ref(c), &e.ty, line),
            ExprKind::Keys(c) => {
                return self.library(op::KEYS, std::slice::from_ref(c), &e.ty, line)
            }
            ExprKind::Values(c) => {
                return self.library(op::VALUES, std::slice::from_ref(c), &e.ty, line)
            }
            ExprKind::MapGet { base, key } => {
                let args = self.exprs([&**base, &**key])?;
                return self.op(op::MAP_GET, &args, &e.ty, line);
            }
            ExprKind::Has { base, key } => {
                let args = self.exprs([&**base, &**key])?;
                return self.op(op::HAS, &args, &e.ty, line);
            }
            ExprKind::MathCall {
                f: MathFn::Sqrt,
                args,
            } if args.len() == 1 => {
                let x = self.value(&args[0])?;
                self.b.ins().sqrt(x)
            }
            ExprKind::StrCall { f, args } => {
                let what = op::STRING | i64::from(f.code()) << op::MEMBER_SHIFT;
                return self.library(what, args, &e.ty, line);
            }
            ExprKind::ListCall { f, args } => {
                let what = op::LIST | i64::from(f.code()) << op::MEMBER_SHIFT;
                return self.library(what, args, &e.ty, line);
            }
            ExprKind::JsonCall { f, def, args } => {
                let what = op::JSON
                    | i64::from(f.code()) << op::MEMBER_SHIFT
                    | i64::from(*def) << op::VARIANT_SHIFT;
                return self.library(what, args, &e.ty, line);
            }
            ExprKind::MathCall { f, args } => {
                let what = op::MATH | i64::from(f.code()) << op::MEMBER_SHIFT;
                return self.library(what, args, &e.ty, line);
            }
            ExprKind::IoCall {
                f: brique_types::IoFn::StartWorker,
                args,
            } => {
                // the function is given by its number; what runs it is needed
                let Some(ExprKind::Int(func)) = args.first().map(|a| &a.kind) else {
                    return Err(backend("`start_worker` without a function"));
                };
                let func = u32::try_from(*func).map_err(backend)?;
                let code = self.starter(func)?;
                let what =
                    op::IO | i64::from(brique_types::IoFn::StartWorker.code()) << op::MEMBER_SHIFT;
                return self.op(what, &[Operand::Number(code, Kind::Int)], &e.ty, line);
            }
            ExprKind::IoCall { f, args } => {
                self.prepare(*f);
                let what = op::IO | i64::from(f.code()) << op::MEMBER_SHIFT;
                return self.library(what, args, &e.ty, line);
            }
            ExprKind::IoStart { f, args } => {
                self.prepare(*f);
                let what = op::IO_START | i64::from(f.code()) << op::MEMBER_SHIFT;
                return self.library(what, args, &e.ty, line);
            }
            ExprKind::Spawn { func, args } => return self.spawn(*func, args, &e.ty, line),
            ExprKind::Await(task) => {
                let task = self.value(task)?;
                let [line, func] = self.at(line);
                let call = self
                    .b
                    .ins()
                    .call(self.h.r#await, &[self.ctx, task, line, func]);
                let bits = self.b.inst_results(call)[0];
                self.propagate_error();
                return Ok(self.given(bits, k));
            }
            ExprKind::Task { f, task } => {
                let task = self.value(task)?;
                let what = self.iconst(i64::from(f.code()));
                let [line, func] = self.at(line);
                let call = self
                    .b
                    .ins()
                    .call(self.h.task, &[self.ctx, what, task, line, func]);
                let bits = self.b.inst_results(call)[0];
                self.propagate_error();
                return Ok(self.given(bits, k));
            }
            ExprKind::Yield => {
                self.b.ins().call(self.h.r#yield, &[self.ctx]);
                self.propagate_error();
                return Ok(Operand::Unit);
            }
        };
        match k {
            Some(k) => Ok(Operand::Number(number, k)),
            None => unsupported("this value", line),
        }
    }

    /// Like [`Gen::place`], for a value that is only looked into. With
    /// `at_once` (nothing else runs before, and nothing of it is kept) a
    /// global is read where it is.
    fn inspect(&mut self, e: &Expr, at_once: bool) -> Res<(Value, Operand)> {
        if let (ExprKind::Local(slot), true) = (&e.kind, at_once) {
            let v = self.read(*slot, Kind::Boxed);
            return Ok((v, Operand::Place(v)));
        }
        self.place(e)
    }

    /// An operation on the other numeric types. The usual case is computed
    /// here; when it fails, the runtime does it again and reports why.
    fn num_call(&mut self, f: NumFn, args: &[Expr], ty: &Type, line: usize) -> Res<Operand> {
        let args = self.exprs(args)?;
        let what = op::NUM | i64::from(f.code()) << op::MEMBER_SHIFT;
        let v = match args[..] {
            [Operand::Number(a, _)] => a,
            [Operand::Number(a, _), Operand::Number(..)] => a,
            _ => return unsupported("this operation", line),
        };
        let w = match args[..] {
            [_, Operand::Number(b, _)] => b,
            _ => v,
        };
        let i = self.b.ins();
        // the result, and whether it is wrong
        let (result, bad) = match f {
            NumFn::Fit(s) => {
                let (low, high) = s.range();
                let from_low = i.iadd_imm_s(v, low.wrapping_neg());
                let bad = self.b.ins().icmp_imm_u(
                    IntCC::UnsignedGreaterThan,
                    from_low,
                    high.wrapping_sub(low),
                );
                (v, Some(bad))
            }
            NumFn::IntToUInt | NumFn::UIntToInt => {
                (v, Some(i.icmp_imm_s(IntCC::SignedLessThan, v, 0)))
            }
            NumFn::UIntToFloat => (i.fcvt_from_uint(types::F64, v), None),
            NumFn::FloatToFloat32 => (i.fdemote(types::F32, v), None),
            NumFn::Float32ToFloat => (i.fpromote(types::F64, v), None),
            NumFn::CharToInt => (v, None),
            NumFn::NegFloat32 => (i.fneg(v), None),
            NumFn::UInt(o) => match o {
                Operator::Add => {
                    let (r, bad) = i.uadd_overflow(v, w);
                    (r, Some(bad))
                }
                Operator::Sub => {
                    let (r, bad) = i.usub_overflow(v, w);
                    (r, Some(bad))
                }
                Operator::Mul => {
                    let (r, bad) = i.umul_overflow(v, w);
                    (r, Some(bad))
                }
                Operator::Div | Operator::Rem => {
                    // the division itself must not run on zero
                    let zero = i.icmp_imm_s(IntCC::Equal, w, 0);
                    self.unlikely_num(zero, what, &args, ty, line)?;
                    let r = if o == Operator::Div {
                        self.b.ins().udiv(v, w)
                    } else {
                        self.b.ins().urem(v, w)
                    };
                    (r, None)
                }
                Operator::Lt => (i.icmp(IntCC::UnsignedLessThan, v, w), None),
                Operator::Le => (i.icmp(IntCC::UnsignedLessThanOrEqual, v, w), None),
                Operator::Gt => (i.icmp(IntCC::UnsignedGreaterThan, v, w), None),
                Operator::Ge => (i.icmp(IntCC::UnsignedGreaterThanOrEqual, v, w), None),
            },
            NumFn::Char(o) => {
                let cc = match o {
                    Operator::Lt => IntCC::UnsignedLessThan,
                    Operator::Le => IntCC::UnsignedLessThanOrEqual,
                    Operator::Gt => IntCC::UnsignedGreaterThan,
                    _ => IntCC::UnsignedGreaterThanOrEqual,
                };
                (i.icmp(cc, v, w), None)
            }
            NumFn::Float32(o) => {
                let r = match o {
                    Operator::Add => i.fadd(v, w),
                    Operator::Sub => i.fsub(v, w),
                    Operator::Mul => i.fmul(v, w),
                    Operator::Div => i.fdiv(v, w),
                    Operator::Lt => i.fcmp(FloatCC::LessThan, v, w),
                    Operator::Le => i.fcmp(FloatCC::LessThanOrEqual, v, w),
                    Operator::Gt => i.fcmp(FloatCC::GreaterThan, v, w),
                    Operator::Ge => i.fcmp(FloatCC::GreaterThanOrEqual, v, w),
                    Operator::Rem => return self.op(what, &args, ty, line),
                };
                (r, None)
            }
            NumFn::FloatToUInt | NumFn::IntToChar => return self.op(what, &args, ty, line),
        };
        if let Some(bad) = bad {
            self.unlikely_num(bad, what, &args, ty, line)?;
        }
        match kind_of(ty) {
            Some(k) => Ok(Operand::Number(result, k)),
            None => unsupported("this operation", line),
        }
    }

    /// If `bad`, let the runtime do the operation `what` and report its error.
    fn unlikely_num(
        &mut self,
        bad: Value,
        what: i64,
        args: &[Operand],
        ty: &Type,
        line: usize,
    ) -> Res<()> {
        let mut done = Ok(());
        self.unlikely(bad, |g| {
            done = g.op(what, args, ty, line).map(|_| ());
            g.leave();
        });
        done
    }

    fn concat(&mut self, a: Operand, b: Operand, line: usize) -> Res<Operand> {
        let (Operand::Owned(x) | Operand::Place(x), Operand::Owned(y) | Operand::Place(y)) = (a, b)
        else {
            return unsupported("joining these values", line);
        };
        let [line, func] = self.at(line);
        let call = self
            .b
            .ins()
            .call(self.h.concat, &[self.ctx, x, y, line, func]);
        let joined = self.b.inst_results(call)[0];
        self.propagate_error();
        self.release(a);
        self.release(b);
        Ok(Operand::Owned(joined))
    }

    /// The arguments of a call, given to the function, after the context.
    fn arguments(&mut self, args: &[Expr]) -> Res<Vec<Value>> {
        let before = self.temporaries.len();
        let mut vals = vec![self.ctx];
        for a in args {
            let v = self.expr(a)?;
            match self.own(v) {
                Operand::Number(v, _) => vals.push(v),
                Operand::Owned(v) | Operand::Place(v) => {
                    self.temporaries.push(v);
                    vals.push(v);
                }
                Operand::Unit => {}
            }
        }
        self.temporaries.truncate(before);
        Ok(vals)
    }

    /// Check and update the counters before a call; returns the call depth.
    fn enter_call(&mut self, line: usize) -> Value {
        // Depth is checked at the call site so the error names the caller's line.
        let depth = self
            .b
            .ins()
            .load(types::I64, self.mf, self.ctx, offset::DEPTH);
        let next = self.b.ins().iadd_imm_s(depth, 1);
        let max = self
            .b
            .ins()
            .load(types::I64, self.mf, self.ctx, offset::MAX_DEPTH);
        let too_deep = self.b.ins().icmp(IntCC::SignedGreaterThan, next, max);
        self.guard(too_deep, code::CALL_DEPTH, line);
        if self.sh.tasks {
            let sp = self.b.ins().get_stack_pointer(types::I64);
            let limit = self
                .b
                .ins()
                .load(types::I64, self.mf, self.ctx, offset::STACK_LIMIT);
            let full = self.b.ins().icmp(IntCC::UnsignedLessThan, sp, limit);
            self.guard(full, code::STACK, line);
        }
        self.b.ins().store(self.mf, next, self.ctx, offset::DEPTH);
        self.burn_fuel(line);
        depth
    }

    fn function(&mut self, func: u32) -> FuncRef {
        match self.callees.get(&func) {
            Some(r) => *r,
            None => {
                let id = self.sh.func_ids[func as usize];
                let r = self.module.declare_func_in_func(id, self.b.func);
                self.callees.insert(func, r);
                r
            }
        }
    }

    fn call(&mut self, func: u32, args: &[Expr], ret: Option<Kind>, line: usize) -> Res<Operand> {
        let vals = self.arguments(args)?;
        let depth = self.enter_call(line);
        let function = self.function(func);
        let inst = self.b.ins().call(function, &vals);
        Ok(self.after_call(inst, depth, ret))
    }

    /// Call the closure that `callee` gives.
    /// `attempt(f)`: call it, and give its error away instead of leaving.
    fn attempt(&mut self, f: &Expr, line: usize) -> Res<Operand> {
        let Type::Fn(_, ret) = &f.ty else {
            return unsupported("this call", line);
        };
        let ret = kind_of(ret);
        let (inst, depth) = self.start_call(f, &[], ret, line)?;
        let result = self.b.inst_results(inst).first().copied();
        self.b.ins().store(self.mf, depth, self.ctx, offset::DEPTH);
        let given = match (result, ret) {
            (Some(v), Some(Kind::Boxed)) => Operand::Owned(v),
            (Some(v), Some(k)) => Operand::Number(v, k),
            _ => Operand::Unit,
        };
        let [bits, code] = self.pair(given);
        let call = self.b.ins().call(self.h.attempt, &[self.ctx, bits, code]);
        let result = self.b.inst_results(call)[0];
        self.propagate_error();
        Ok(Operand::Owned(result))
    }

    fn call_value(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        ret: Option<Kind>,
        line: usize,
    ) -> Res<Operand> {
        let (inst, depth) = self.start_call(callee, args, ret, line)?;
        Ok(self.after_call(inst, depth, ret))
    }

    /// Call the function that `callee` gives. What must follow the call is left
    /// to do; also gives the number of calls in progress before.
    fn start_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        ret: Option<Kind>,
        line: usize,
    ) -> Res<(cranelift_codegen::ir::Inst, Value)> {
        let closure = self.expr(callee)?;
        let (Operand::Owned(closure) | Operand::Place(closure)) = self.own(closure) else {
            return unsupported("this call", line);
        };
        self.temporaries.push(closure);
        let mut vals = self.arguments(args)?;
        self.temporaries.pop();
        // the function takes the closure itself after its other parameters
        vals.push(closure);
        let mut sig = self.module.make_signature();
        for v in &vals {
            let ty = self.b.func.dfg.value_type(*v);
            sig.params.push(AbiParam::new(ty));
        }
        if let Some(k) = ret {
            sig.returns.push(AbiParam::new(k.ir()));
        }
        let sig = self.b.import_signature(sig);
        let depth = self.enter_call(line);
        let call = self.b.ins().call(self.h.code, &[closure]);
        let code = self.b.inst_results(call)[0];
        let inst = self.b.ins().call_indirect(sig, code, &vals);
        Ok((inst, depth))
    }

    /// The body of an `extern fn`: its parameters are the arguments.
    fn call_c(&mut self, index: i64, x: &hir::ExternSig) -> Res<()> {
        let (i, func) = (self.iconst(index), self.iconst(i64::from(self.func)));
        let call = self.b.ins().call(self.h.r#extern, &[self.ctx, i, func]);
        let address = self.b.inst_results(call)[0];
        self.propagate_error();
        let mut sig = self.module.make_signature();
        let mut args = Vec::new();
        for (slot, ty) in x.params.iter().enumerate() {
            let k = match ty {
                CType::Float => Kind::Float,
                _ => Kind::Int,
            };
            let mut v = self.read(slot as u32, k);
            if *ty == CType::Int32 {
                v = self.b.ins().ireduce(types::I32, v);
            }
            sig.params
                .push(AbiParam::new(self.b.func.dfg.value_type(v)));
            args.push(v);
        }
        match x.ret {
            CType::Int => sig.returns.push(AbiParam::new(types::I64)),
            CType::Int32 => sig.returns.push(AbiParam::new(types::I32)),
            CType::Float => sig.returns.push(AbiParam::new(types::F64)),
            CType::Unit => {}
        }
        let sig = self.b.import_signature(sig);
        let call = self.b.ins().call_indirect(sig, address, &args);
        let result = self.b.inst_results(call).first().copied();
        let result = match (result, x.ret) {
            (Some(v), CType::Int32) => {
                Operand::Number(self.b.ins().sextend(types::I64, v), Kind::Int)
            }
            (Some(v), CType::Float) => Operand::Number(v, Kind::Float),
            (Some(v), _) => Operand::Number(v, Kind::Int),
            (None, _) => Operand::Unit,
        };
        self.return_value(result);
        self.dead_block();
        Ok(())
    }

    /// The body of a starter (see [`Body::Starter`]).
    fn start_task(&mut self, func: u32, params: &[Type], args: Value) {
        let mut vals = vec![self.ctx];
        for k in params.iter().filter_map(kind_of) {
            let at = (vals.len() as i32 - 1) * 8;
            let bits = self.b.ins().load(types::I64, self.mf, args, at);
            vals.push(self.unpack(bits, k));
        }
        let function = self.function(func);
        let call = self.b.ins().call(function, &vals);
        let result = self.b.inst_results(call).first().copied();
        let bits = match (result, self.sh.rets[func as usize]) {
            (Some(v), Some(k)) => self.pack(v, k),
            _ => self.iconst(0),
        };
        self.return_value(Operand::Number(bits, Kind::Int));
        self.dead_block();
    }

    /// Call of an `async fn`: a new task.
    fn spawn(&mut self, func: u32, args: &[Expr], ty: &Type, line: usize) -> Res<Operand> {
        let values = self.exprs(args)?;
        let code = self.starter(func)?;
        let returns = self.iconst(code_of(self.sh.rets[func as usize]));
        let mut all = vec![
            Operand::Number(code, Kind::Int),
            Operand::Number(returns, Kind::Int),
        ];
        all.extend(values);
        self.op(op::SPAWN, &all, ty, line)
    }

    /// The address of the code that calls `func` with arguments read from memory.
    fn starter(&mut self, func: u32) -> Res<Value> {
        let id = match self.sh.starters.get(&func) {
            Some(id) => *id,
            None => {
                let sig = starter_signature(self.module);
                let id = self
                    .module
                    .declare_function(&format!("brique_start_{func}"), Linkage::Local, &sig)
                    .map_err(backend)?;
                self.sh.starters.insert(func, id);
                id
            }
        };
        let starter = self.module.declare_func_in_func(id, self.b.func);
        Ok(self.b.ins().func_addr(types::I64, starter))
    }

    fn after_call(
        &mut self,
        inst: cranelift_codegen::ir::Inst,
        depth: Value,
        ret: Option<Kind>,
    ) -> Operand {
        let result = self.b.inst_results(inst).first().copied();
        // Restore the depth and propagate a failure recorded by the callee.
        self.b.ins().store(self.mf, depth, self.ctx, offset::DEPTH);
        self.propagate_error();
        match (result, ret) {
            (Some(v), Some(Kind::Boxed)) => Operand::Owned(v),
            (Some(v), Some(k)) => Operand::Number(v, k),
            _ => Operand::Unit,
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        ty: &Type,
        line: usize,
    ) -> Res<Operand> {
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let a = self.value(lhs)?;
            let more = self.b.create_block();
            let done = self.b.create_block();
            self.b.append_block_param(done, types::I8);
            if op == BinaryOp::And {
                self.b.ins().brif(a, more, &[], done, &[a.into()]);
            } else {
                self.b.ins().brif(a, done, &[a.into()], more, &[]);
            }
            self.b.switch_to_block(more);
            let r = self.value(rhs)?;
            self.b.ins().jump(done, &[r.into()]);
            self.b.switch_to_block(done);
            return Ok(Operand::Number(self.b.block_params(done)[0], Kind::Bool));
        }
        let both = self.exprs([lhs, rhs])?;
        let (a, b) = match (both[0], both[1]) {
            (Operand::Number(a, _), Operand::Number(b, _)) => (a, b),
            (a, b) => {
                return match op {
                    BinaryOp::Add => self.concat(a, b, line),
                    BinaryOp::Eq => self.op(op::EQUAL, &[a, b], ty, line),
                    BinaryOp::Ne => match self.op(op::EQUAL, &[a, b], ty, line)? {
                        Operand::Number(v, k) => {
                            Ok(Operand::Number(self.b.ins().bxor_imm_s(v, 1), k))
                        }
                        o => Ok(o),
                    },
                    _ => unsupported("this operation", line),
                }
            }
        };
        let float = matches!(lhs.ty, Type::Float | Type::Float32);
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
                if !matches!(
                    lhs.ty,
                    Type::Int | Type::Small(_) | Type::UInt | Type::Char | Type::Bool
                ) {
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
        match kind_of(ty) {
            Some(k) => Ok(Operand::Number(v, k)),
            None => unsupported("this operation", line),
        }
    }
}
