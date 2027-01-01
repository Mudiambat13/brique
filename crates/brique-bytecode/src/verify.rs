//! Bytecode verifier.
//!
//! Establishes, for every function, before anything executes:
//! * every instruction decodes and lies fully inside the code;
//! * constant, local and global indices are in range, `PUSH_STRING` names a
//!   string;
//! * jump targets are instruction boundaries inside the function;
//! * `CALL` names an existing function other than the entry function, and
//!   `RETURN` is reached with exactly one value on the stack;
//! * the operand stack never underflows or exceeds [`MAX_STACK_DEPTH`] on any
//!   path, and every join point is reached with one consistent depth;
//! * execution cannot fall off the end of the code.
//!
//! It does **not** prove value types (an `ADD` on a `Bool`); the VM checks
//! those dynamically and reports a runtime error instead of misbehaving.

use std::fmt;

use crate::{Const, Module, Op};

/// Largest operand-stack depth the verifier accepts.
pub const MAX_STACK_DEPTH: u32 = 1024;
/// Largest number of local slots per function.
pub const MAX_LOCALS: u32 = 65_536;
/// Largest number of global slots per module.
pub const MAX_GLOBALS: u32 = 65_536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    pub function: Option<String>,
    pub offset: Option<usize>,
    pub message: String,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid bytecode")?;
        if let Some(func) = &self.function {
            write!(f, " in function `{func}`")?;
        }
        if let Some(o) = self.offset {
            write!(f, " at offset {o}")?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for VerifyError {}

/// A module that passed [`verify`]. The VM accepts nothing else.
#[derive(Debug, Clone)]
pub struct VerifiedModule(Module);

impl VerifiedModule {
    pub fn module(&self) -> &Module {
        &self.0
    }
}

fn module_err(message: impl Into<String>) -> VerifyError {
    VerifyError {
        function: None,
        offset: None,
        message: message.into(),
    }
}

pub fn verify(module: Module) -> Result<VerifiedModule, VerifyError> {
    let Some(entry) = module.functions.first() else {
        return Err(module_err("module has no functions"));
    };
    if entry.arity != 0 {
        return Err(module_err("the entry function must take no parameters"));
    }
    if module.global_count > MAX_GLOBALS {
        return Err(module_err(format!(
            "too many globals ({})",
            module.global_count
        )));
    }
    for d in &module.structs {
        if d.fields.is_empty() || d.fields.len() > crate::MAX_FIELDS {
            return Err(module_err(format!(
                "struct `{}` must have between 1 and {} fields",
                d.name,
                crate::MAX_FIELDS
            )));
        }
    }
    for x in &module.externs {
        if x.name.is_empty() || x.params.len() > 4 || x.params.contains(&crate::CType::Unit) {
            return Err(module_err(format!(
                "extern `{}` must have a name, at most 4 parameters and no `Unit` parameter",
                x.name
            )));
        }
    }
    for d in &module.enums {
        if d.variants.is_empty() || d.variants.len() > crate::MAX_FIELDS {
            return Err(module_err(format!(
                "enum `{}` must have between 1 and {} variants",
                d.name,
                crate::MAX_FIELDS
            )));
        }
    }
    for f in &module.functions {
        verify_function(&module, f).map_err(|(offset, message)| VerifyError {
            function: Some(f.name.clone()),
            offset,
            message,
        })?;
    }
    Ok(VerifiedModule(module))
}

type FnResult<T> = Result<T, (Option<usize>, String)>;

fn verify_function(module: &Module, f: &crate::Function) -> FnResult<()> {
    if f.local_count > MAX_LOCALS {
        return Err((None, format!("too many locals ({})", f.local_count)));
    }
    if f.arity > f.local_count {
        return Err((None, "arity exceeds local count".into()));
    }
    if f.code.is_empty() {
        return Err((None, "function has no code".into()));
    }
    if u32::try_from(f.code.len()).is_err() {
        return Err((None, "function code is too large".into()));
    }
    let mut prev = None;
    for e in &f.lines {
        if prev.is_some_and(|p| e.offset < p) {
            return Err((None, "line table is not sorted".into()));
        }
        prev = Some(e.offset);
    }

    // Pass 1: decode linearly, validating operands and recording boundaries.
    let mut ops: Vec<(usize, Op)> = Vec::new();
    let mut is_start = vec![false; f.code.len()];
    let mut pc = 0;
    while pc < f.code.len() {
        let op = Op::decode(&f.code, pc).map_err(|e| (Some(pc), e.to_string()))?;
        match op {
            Op::PushString(i) | Op::AssertFail(i) => match module.constants.get(i as usize) {
                Some(Const::Str(_)) => {}
                None => return Err((Some(pc), format!("constant index {i} out of range"))),
            },
            Op::Spawn(i) => match module.functions.get(i as usize) {
                Some(_) if i != 0 => {}
                Some(_) => return Err((Some(pc), "cannot spawn the entry function".into())),
                None => return Err((Some(pc), format!("function index {i} out of range"))),
            },
            Op::CallExtern(i) => match module.externs.get(i as usize) {
                Some(_) => {}
                None => return Err((Some(pc), format!("extern index {i} out of range"))),
            },
            Op::Call(i) | Op::MakeClosure(i, _) => match module.functions.get(i as usize) {
                None => return Err((Some(pc), format!("function index {i} out of range"))),
                Some(_) if i == 0 => {
                    return Err((Some(pc), "the entry function cannot be called".into()));
                }
                Some(_) => {}
            },
            Op::LoadLocal(i)
            | Op::StoreLocal(i)
            | Op::ListPush(i)
            | Op::ListSet(i)
            | Op::MapSet(i)
            | Op::SetAdd(i)
            | Op::Remove(i)
            | Op::IncLocal(i, _)
                if i >= f.local_count =>
            {
                return Err((Some(pc), format!("local index {i} out of range")));
            }
            Op::MakeStruct(def, n) => match module.structs.get(def as usize) {
                Some(d) if d.fields.len() == n as usize && n > 0 => {}
                Some(_) => {
                    return Err((
                        Some(pc),
                        format!("struct {def}: field count does not match"),
                    ));
                }
                None => return Err((Some(pc), format!("struct index {def} out of range"))),
            },
            Op::MakeVariant(def, variant, n) => {
                let v = module
                    .enums
                    .get(def as usize)
                    .and_then(|d| d.variants.get(variant as usize));
                match v {
                    Some(v) if v.arity == n => {}
                    Some(_) => {
                        return Err((Some(pc), format!("enum {def}: payload size does not match")));
                    }
                    None => {
                        return Err((
                            Some(pc),
                            format!("enum {def} variant {variant} out of range"),
                        ));
                    }
                }
            }
            // What it makes must fit the enum, which is also the one it reads.
            Op::Json(_, def) if !is_json(module, def) => {
                return Err((Some(pc), format!("enum {def} is not `Json`")));
            }
            // These push values of enum 0, which must be shaped like `Result`.
            Op::Io(..) | Op::IoStart(..) | Op::Str(..) | Op::Json(..) | Op::Attempt
                if pushes_result(op) =>
            {
                let ok = module.enums.first().is_some_and(|d| {
                    d.variants.len() == 2 && d.variants.iter().all(|v| v.arity == 1)
                });
                if !ok {
                    return Err((Some(pc), "the module has no `Result` enum".into()));
                }
            }
            // The same for enum 1 and `Option`.
            Op::Io(io) if io.returns_option() => {
                let ok = module.enums.get(1).is_some_and(|d| {
                    d.variants.len() == 2 && d.variants[0].arity == 1 && d.variants[1].arity == 0
                });
                if !ok {
                    return Err((Some(pc), "the module has no `Option` enum".into()));
                }
            }
            Op::FieldSet(slot, _) if slot >= f.local_count => {
                return Err((Some(pc), format!("local index {slot} out of range")));
            }
            Op::LoadGlobal(g) | Op::StoreGlobal(g) | Op::SwapGlobal(g, _)
                if g >= module.global_count =>
            {
                return Err((Some(pc), format!("global index {g} out of range")));
            }
            Op::SwapGlobal(_, slot) if slot >= f.local_count => {
                return Err((Some(pc), format!("local index {slot} out of range")));
            }
            Op::MakeTuple(n) if n < 2 => {
                return Err((
                    Some(pc),
                    format!("a tuple needs at least 2 members, not {n}"),
                ));
            }
            _ => {}
        }
        is_start[pc] = true;
        ops.push((pc, op));
        pc += op.len();
    }

    // Pass 2: abstract interpretation of stack depth over all paths.
    let index_of = |offset: usize| ops.binary_search_by_key(&offset, |(o, _)| *o).ok();
    let mut depth_at: Vec<Option<u32>> = vec![None; ops.len()];
    let mut work: Vec<(usize, u32)> = vec![(0, 0)];

    while let Some((idx, depth)) = work.pop() {
        match depth_at[idx] {
            Some(seen) if seen == depth => continue,
            Some(seen) => {
                return Err((
                    Some(ops[idx].0),
                    format!("inconsistent stack depth at join point ({seen} vs {depth})"),
                ));
            }
            None => depth_at[idx] = Some(depth),
        }
        let (offset, op) = ops[idx];
        let (mut pops, pushes) = op.stack_effect();
        if let Op::Spawn(i) = op {
            pops = module.functions[i as usize].arity;
        }
        if let Op::Call(i) = op {
            // index already validated in pass 1
            pops = module.functions[i as usize].arity;
        }
        if let Op::CallExtern(i) = op {
            pops = module.externs[i as usize].params.len() as u32;
        }
        if pops > depth {
            return Err((Some(offset), "operand stack underflow".into()));
        }
        // The peak is reached mid-instruction only for DUP-like ops, where
        // pushes >= pops, so checking the result depth suffices.
        if op == Op::Return && depth != 1 {
            return Err((
                Some(offset),
                format!("`return` needs exactly one value on the stack, found {depth}"),
            ));
        }
        let after = depth - pops + pushes;
        if after > MAX_STACK_DEPTH {
            return Err((Some(offset), "operand stack too deep".into()));
        }

        let mut successors: Vec<usize> = Vec::with_capacity(2);
        let falls_through = !matches!(op, Op::Jump(_) | Op::Halt | Op::Return | Op::Trap);
        if falls_through {
            if idx + 1 >= ops.len() {
                return Err((
                    Some(offset),
                    "execution can run past the end of the code".into(),
                ));
            }
            successors.push(idx + 1);
        }
        if let Op::Jump(t)
        | Op::JumpIfFalse(t)
        | Op::JumpIfTrue(t)
        | Op::JumpIfNotLt(t)
        | Op::JumpIfNotLe(t)
        | Op::JumpIfNotGt(t)
        | Op::JumpIfNotGe(t) = op
        {
            let target = t as usize;
            match index_of(target).filter(|_| target < f.code.len() && is_start[target]) {
                Some(i) => successors.push(i),
                None => {
                    return Err((
                        Some(offset),
                        format!("jump target {t} is not an instruction boundary"),
                    ));
                }
            }
        }
        for s in successors {
            work.push((s, after));
        }
    }
    Ok(())
}

/// Has this enum the variants of `Json`?
fn is_json(module: &Module, def: u32) -> bool {
    use brique_types::JSON_VARIANTS as WANTED;
    module.enums.get(def as usize).is_some_and(|d| {
        d.variants.len() == WANTED.len()
            && d.variants
                .iter()
                .zip(WANTED)
                .all(|(v, (_, arity))| v.arity == arity)
    })
}

/// Library instructions that construct a `Result` (a value of enum 0).
fn pushes_result(op: Op) -> bool {
    match op {
        Op::Io(f) | Op::IoStart(f) => f.returns_result(),
        Op::Str(f) => f.returns_result(),
        Op::Json(f, _) => f.returns_result(),
        Op::Attempt => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CodeBuilder, Function};

    fn module_with(code: Vec<u8>, locals: u32, consts: Vec<Const>) -> Module {
        Module {
            global_count: 0,
            externs: vec![],
            constants: consts,
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: locals,
                code,
                lines: vec![],
            }],
        }
    }

    fn build(ops: &[Op]) -> Vec<u8> {
        let mut b = CodeBuilder::new();
        for op in ops {
            b.emit(*op);
        }
        b.finish()
    }

    fn err(m: Module) -> String {
        verify(m).expect_err("should be rejected").message
    }

    #[test]
    fn global_indices_are_checked() {
        let mut m = module_with(build(&[Op::LoadGlobal(1), Op::Pop, Op::Halt]), 0, vec![]);
        m.global_count = 1;
        let e = verify(m.clone()).unwrap_err();
        assert!(e.message.contains("global index 1 out of range"), "{e}");
        m.global_count = 2;
        assert!(verify(m.clone()).is_ok());
        m.global_count = MAX_GLOBALS + 1;
        let e = verify(m).unwrap_err();
        assert!(e.message.contains("too many globals"), "{e}");

        let mut m = module_with(build(&[Op::SwapGlobal(0, 1), Op::Halt]), 1, vec![]);
        m.global_count = 1;
        let e = verify(m).unwrap_err();
        assert!(e.message.contains("local index 1 out of range"), "{e}");
    }

    #[test]
    fn accepts_simple_program() {
        let code = build(&[Op::PushInt(1), Op::PushInt(2), Op::Add, Op::Print, Op::Halt]);
        assert!(verify(module_with(code, 0, vec![])).is_ok());
    }

    #[test]
    fn rejects_empty_module_and_bad_entry() {
        assert!(err(Module::default()).contains("no functions"));
        let mut m = module_with(build(&[Op::Halt]), 1, vec![]);
        m.functions[0].arity = 1;
        assert!(err(m).contains("no parameters"));
    }

    #[test]
    fn rejects_empty_code() {
        assert!(err(module_with(vec![], 0, vec![])).contains("no code"));
    }

    #[test]
    fn rejects_unknown_opcode_and_truncation() {
        assert!(err(module_with(vec![0xEE], 0, vec![])).contains("unknown opcode"));
        assert!(err(module_with(vec![0x01, 1, 2], 0, vec![])).contains("truncated"));
    }

    #[test]
    fn library_results_need_the_result_enum() {
        let parse = build(&[
            Op::PushString(0),
            Op::Str(brique_types::StrFn::ParseInt),
            Op::Pop,
            Op::Halt,
        ]);
        let text = vec![Const::Str("1".into())];
        assert!(err(module_with(parse, 0, text)).contains("`Result` enum"));
        let code = build(&[Op::Io(brique_types::IoFn::ReadLine), Op::Pop, Op::Halt]);
        assert!(err(module_with(code.clone(), 0, vec![])).contains("`Result` enum"));
        let mut m = module_with(code, 0, vec![]);
        let variant = |name: &str| crate::VariantDef {
            name: name.into(),
            arity: 1,
        };
        m.enums.push(crate::EnumDef {
            name: "Result".into(),
            variants: vec![variant("Ok"), variant("Err")],
        });
        assert!(verify(m).is_ok());
        let code = build(&[
            Op::PushString(0),
            Op::Io(brique_types::IoFn::EnvVar),
            Op::Pop,
            Op::Halt,
        ]);
        let text = vec![Const::Str("A".into())];
        assert!(err(module_with(code, 0, text)).contains("`Option` enum"));
        for f in [brique_types::JsonFn::Parse, brique_types::JsonFn::Text] {
            let code = build(&[Op::PushString(0), Op::Json(f, 2), Op::Pop, Op::Halt]);
            let text = vec![Const::Str("1".into())];
            assert!(err(module_with(code, 0, text)).contains("enum 2 is not `Json`"));
        }
    }

    #[test]
    fn rejects_stack_underflow() {
        let code = build(&[Op::Add, Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("underflow"));
        let code = build(&[Op::Pop, Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("underflow"));
    }

    #[test]
    fn rejects_falling_off_the_end() {
        let code = build(&[Op::PushInt(1), Op::Pop]);
        assert!(err(module_with(code, 0, vec![])).contains("past the end"));
    }

    #[test]
    fn rejects_bad_indices() {
        let code = build(&[Op::PushString(0), Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("constant index"));
        let code = build(&[Op::LoadLocal(0), Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("local index"));
        let code = build(&[Op::PushInt(1), Op::StoreLocal(5), Op::Halt]);
        assert!(err(module_with(code, 2, vec![])).contains("local index"));
    }

    #[test]
    fn accepts_list_and_tuple_code_and_checks_operands() {
        let ok = build(&[
            Op::NewList,
            Op::PushInt(1),
            Op::ListAppend,
            Op::StoreLocal(0),
            Op::LoadLocal(0),
            Op::PushInt(0),
            Op::ListGet,
            Op::PushInt(2),
            Op::MakeTuple(2),
            Op::TupleGet(1),
            Op::Pop,
            Op::PushInt(9),
            Op::ListPush(0),
            Op::PushInt(0),
            Op::PushInt(5),
            Op::ListSet(0),
            Op::LoadLocal(0),
            Op::ListLen,
            Op::Pop,
            Op::Halt,
        ]);
        assert!(verify(module_with(ok, 1, vec![])).is_ok());
        let code = build(&[Op::PushInt(1), Op::ListPush(3), Op::Halt]);
        assert!(err(module_with(code, 1, vec![])).contains("local index 3 out of range"));
        let code = build(&[Op::PushInt(0), Op::PushInt(1), Op::ListSet(1), Op::Halt]);
        assert!(err(module_with(code, 1, vec![])).contains("local index 1 out of range"));
        let code = build(&[Op::PushInt(1), Op::MakeTuple(1), Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("at least 2 members"));
        let code = build(&[Op::PushInt(1), Op::MakeTuple(2), Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("underflow"));
        let code = build(&[Op::ListLen, Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("underflow"));
    }

    #[test]
    fn struct_ops_are_checked_against_the_struct_table() {
        use crate::StructDef;
        let def = |n: usize| StructDef {
            name: "P".into(),
            fields: (0..n).map(|i| format!("f{i}")).collect(),
        };
        let with = |ops: &[Op], structs: Vec<StructDef>| {
            let mut m = module_with(build(ops), 1, vec![]);
            m.structs = structs;
            m
        };
        let good = [
            Op::PushInt(1),
            Op::PushInt(2),
            Op::MakeStruct(0, 2),
            Op::StoreLocal(0),
            Op::PushInt(5),
            Op::FieldSet(0, 1),
            Op::LoadLocal(0),
            Op::TupleGet(0),
            Op::Pop,
            Op::Halt,
        ];
        assert!(verify(with(&good, vec![def(2)])).is_ok());
        let bad = [Op::PushInt(1), Op::MakeStruct(0, 1), Op::Halt];
        assert!(err(with(&bad, vec![def(2)])).contains("field count"));
        assert!(err(with(&bad, vec![])).contains("struct index 0 out of range"));
        let bad = [Op::PushInt(1), Op::FieldSet(4, 0), Op::Halt];
        assert!(err(with(&bad, vec![def(1)])).contains("local index 4"));
        let ok = [Op::Halt];
        assert!(err(with(&ok, vec![def(0)])).contains("between 1 and 255"));
        assert!(err(with(&ok, vec![def(256)])).contains("between 1 and 255"));
    }

    #[test]
    fn variant_ops_are_checked_against_the_enum_table() {
        use crate::{EnumDef, VariantDef};
        let table = vec![EnumDef {
            name: "E".into(),
            variants: vec![
                VariantDef {
                    name: "A".into(),
                    arity: 0,
                },
                VariantDef {
                    name: "B".into(),
                    arity: 1,
                },
            ],
        }];
        let with = |ops: &[Op], enums: Vec<EnumDef>| {
            let mut m = module_with(build(ops), 0, vec![]);
            m.enums = enums;
            m
        };
        let good = [
            Op::PushInt(1),
            Op::MakeVariant(0, 1, 1),
            Op::IsVariant(1),
            Op::Pop,
            Op::MakeVariant(0, 0, 0),
            Op::TupleGet(0),
            Op::Pop,
            Op::Halt,
        ];
        assert!(verify(with(&good, table.clone())).is_ok());
        let bad = [Op::MakeVariant(0, 1, 0), Op::Halt];
        assert!(err(with(&bad, table.clone())).contains("payload size"));
        let bad = [Op::MakeVariant(0, 2, 0), Op::Halt];
        assert!(err(with(&bad, table.clone())).contains("variant 2 out of range"));
        let bad = [Op::MakeVariant(3, 0, 0), Op::Halt];
        assert!(err(with(&bad, table)).contains("out of range"));
        let empty = vec![EnumDef {
            name: "E".into(),
            variants: vec![],
        }];
        assert!(err(with(&[Op::Halt], empty)).contains("between 1 and 255 variants"));
    }

    #[test]
    fn checks_closures() {
        let code = |ops: &[Op]| module_with(build(ops), 0, vec![]);
        assert!(err(code(&[Op::MakeClosure(9, 0), Op::Pop, Op::Halt])).contains("9"));
        let short = [Op::PushUnit, Op::CallValue(1), Op::Pop, Op::Halt];
        assert!(err(code(&short)).contains("underflow"));
        let short = [Op::MakeClosure(0, 1), Op::Pop, Op::Halt];
        assert!(verify(code(&short)).is_err());
    }

    #[test]
    fn rejects_jump_into_operand_bytes_and_out_of_range() {
        // PUSH_INT occupies offsets 0..9; offset 3 is inside its operand.
        let code = build(&[Op::PushInt(0), Op::Jump(3), Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("not an instruction boundary"));
        let code = build(&[Op::Jump(9999), Op::Halt]);
        assert!(err(module_with(code, 0, vec![])).contains("not an instruction boundary"));
    }

    #[test]
    fn rejects_inconsistent_join_depth() {
        // if-like diamond where one arm leaves an extra value on the stack
        let mut b = CodeBuilder::new();
        b.emit(Op::PushBool(true));
        let jf = b.emit(Op::JumpIfFalse(0));
        b.emit(Op::PushInt(1)); // leaves +1 on this arm
        let end = b.here();
        b.emit(Op::Halt);
        b.patch_jump(jf, end);
        assert!(err(module_with(b.finish(), 0, vec![])).contains("inconsistent stack depth"));
    }

    #[test]
    fn rejects_unbounded_stack_growth_via_loop() {
        // loop: push; jump loop — depth differs on each visit of the join point
        let mut b = CodeBuilder::new();
        let top = b.here();
        b.emit(Op::PushInt(1));
        let j = b.emit(Op::Jump(0));
        b.patch_jump(j, top);
        assert!(err(module_with(b.finish(), 0, vec![])).contains("inconsistent stack depth"));
    }

    #[test]
    fn rejects_overly_deep_stack() {
        let mut ops = vec![Op::PushInt(0); MAX_STACK_DEPTH as usize + 1];
        ops.push(Op::Halt);
        assert!(err(module_with(build(&ops), 0, vec![])).contains("too deep"));
        let mut ops = vec![Op::PushInt(0); MAX_STACK_DEPTH as usize];
        ops.push(Op::Halt);
        assert!(verify(module_with(build(&ops), 0, vec![])).is_ok());
    }

    #[test]
    fn accepts_short_circuit_shape() {
        // a && b:  a; DUP; JIF end; POP; b; end:
        let mut b = CodeBuilder::new();
        b.emit(Op::PushBool(true));
        b.emit(Op::Dup);
        let jf = b.emit(Op::JumpIfFalse(0));
        b.emit(Op::Pop);
        b.emit(Op::PushBool(false));
        let end = b.here();
        b.emit(Op::Print);
        b.emit(Op::Halt);
        b.patch_jump(jf, end);
        assert!(verify(module_with(b.finish(), 0, vec![])).is_ok());
    }

    #[test]
    fn rejects_too_many_locals_and_unsorted_lines() {
        let m = module_with(build(&[Op::Halt]), MAX_LOCALS + 1, vec![]);
        assert!(err(m).contains("too many locals"));
        let mut m = module_with(build(&[Op::Halt]), 0, vec![]);
        m.functions[0].lines = vec![
            crate::LineEntry { offset: 5, line: 1 },
            crate::LineEntry { offset: 1, line: 2 },
        ];
        assert!(err(m).contains("not sorted"));
    }

    fn two_functions(main: &[Op], callee: &[Op], arity: u32, locals: u32) -> Module {
        let enc = |ops: &[Op]| {
            let mut b = CodeBuilder::new();
            for op in ops {
                b.emit(*op);
            }
            b.finish()
        };
        Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![
                Function {
                    name: "main".into(),
                    arity: 0,
                    local_count: 0,
                    code: enc(main),
                    lines: vec![],
                },
                Function {
                    name: "f".into(),
                    arity,
                    local_count: locals,
                    code: enc(callee),
                    lines: vec![],
                },
            ],
        }
    }

    #[test]
    fn accepts_calls_and_returns() {
        let m = two_functions(
            &[
                Op::PushInt(1),
                Op::PushInt(2),
                Op::Call(1),
                Op::Print,
                Op::Halt,
            ],
            &[Op::LoadLocal(0), Op::LoadLocal(1), Op::Add, Op::Return],
            2,
            2,
        );
        assert!(verify(m).is_ok());
    }

    #[test]
    fn extern_calls_are_checked() {
        use crate::{CType, ExternDef};
        let ext = |params: Vec<CType>| ExternDef {
            lib: None,
            name: "abs".into(),
            params,
            ret: CType::Int32,
        };
        // index out of range
        let mut m = module_with(build(&[Op::CallExtern(0), Op::Pop, Op::Halt]), 0, vec![]);
        assert!(err(m.clone()).contains("extern index 0 out of range"));
        // too few operands for the declared parameters
        m.externs = vec![ext(vec![CType::Int32])];
        assert!(err(m.clone()).contains("underflow"));
        // `Unit` parameter and too many parameters are malformed
        m.externs = vec![ext(vec![CType::Unit])];
        assert!(err(m.clone()).contains("must have a name"));
        m.externs = vec![ext(vec![CType::Int; 5])];
        assert!(err(m).contains("at most 4 parameters"));
    }

    #[test]
    fn rejects_bad_calls() {
        // out-of-range function index
        let m = two_functions(
            &[Op::Call(9), Op::Pop, Op::Halt],
            &[Op::PushUnit, Op::Return],
            0,
            0,
        );
        assert!(err(m).contains("function index 9 out of range"));
        // calling the entry function
        let m = two_functions(
            &[Op::Call(0), Op::Pop, Op::Halt],
            &[Op::PushUnit, Op::Return],
            0,
            0,
        );
        assert!(err(m).contains("entry function cannot be called"));
        // spawning the entry function, or a missing one
        let m = two_functions(
            &[Op::Spawn(0), Op::Pop, Op::Halt],
            &[Op::PushUnit, Op::Return],
            0,
            0,
        );
        assert!(err(m).contains("cannot spawn the entry function"));
        let m = two_functions(
            &[Op::Spawn(9), Op::Pop, Op::Halt],
            &[Op::PushUnit, Op::Return],
            0,
            0,
        );
        assert!(err(m).contains("function index 9 out of range"));
        // too few arguments on the stack for the callee's arity
        let m = two_functions(
            &[Op::PushInt(1), Op::Call(1), Op::Pop, Op::Halt],
            &[Op::LoadLocal(0), Op::Return],
            2,
            2,
        );
        assert!(err(m).contains("underflow"));
    }

    #[test]
    fn return_must_leave_exactly_the_value() {
        let m = two_functions(
            &[Op::Call(1), Op::Pop, Op::Halt],
            &[Op::PushInt(1), Op::PushInt(2), Op::Return],
            0,
            0,
        );
        assert!(err(m).contains("exactly one value"));
        let m = two_functions(&[Op::Call(1), Op::Pop, Op::Halt], &[Op::Return], 0, 0);
        assert!(err(m).contains("underflow"));
    }

    #[test]
    fn trap_and_return_end_a_function() {
        let m = two_functions(&[Op::Call(1), Op::Pop, Op::Halt], &[Op::Trap], 0, 0);
        assert!(verify(m).is_ok());
        // falling off the end of a callee is still rejected
        let m = two_functions(
            &[Op::Call(1), Op::Pop, Op::Halt],
            &[Op::PushInt(1), Op::Pop],
            0,
            0,
        );
        assert!(err(m).contains("past the end"));
    }

    #[test]
    fn rejects_arity_larger_than_locals() {
        let m = two_functions(&[Op::Halt], &[Op::PushUnit, Op::Return], 3, 1);
        assert!(err(m).contains("arity exceeds local count"));
    }

    #[test]
    fn random_byte_soup_never_panics() {
        // Deterministic xorshift so the test is reproducible.
        let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..5_000 {
            let len = (next() % 40) as usize + 1;
            let code: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            let _ = verify(module_with(code, 3, vec![Const::Str("a".into())]));
        }
    }
}
