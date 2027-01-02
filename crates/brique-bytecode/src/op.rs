//! Instruction set and its byte encoding.
//!
//! Encoding: one opcode byte followed by little-endian operands.
//! Jump operands are absolute byte offsets within the function's code.

use std::fmt;

pub mod opcode {
    pub const PUSH_INT: u8 = 0x01;
    pub const PUSH_BOOL: u8 = 0x02;
    pub const PUSH_STRING: u8 = 0x03;
    pub const PUSH_UNIT: u8 = 0x04;
    pub const PUSH_FLOAT: u8 = 0x05;
    pub const LOAD_LOCAL: u8 = 0x10;
    pub const STORE_LOCAL: u8 = 0x11;
    pub const LOAD_GLOBAL: u8 = 0x14;
    pub const STORE_GLOBAL: u8 = 0x15;
    pub const SWAP_GLOBAL: u8 = 0x16;
    pub const DUP: u8 = 0x12;
    pub const POP: u8 = 0x13;
    pub const ADD: u8 = 0x20;
    pub const SUB: u8 = 0x21;
    pub const MUL: u8 = 0x22;
    pub const DIV: u8 = 0x23;
    pub const REM: u8 = 0x24;
    pub const NEG: u8 = 0x25;
    pub const CONCAT: u8 = 0x26;
    pub const FADD: u8 = 0x27;
    pub const FSUB: u8 = 0x28;
    pub const FMUL: u8 = 0x29;
    pub const FDIV: u8 = 0x2A;
    pub const FREM: u8 = 0x2B;
    pub const FNEG: u8 = 0x2C;
    pub const EQ: u8 = 0x30;
    pub const NE: u8 = 0x31;
    pub const LT: u8 = 0x32;
    pub const LE: u8 = 0x33;
    pub const GT: u8 = 0x34;
    pub const GE: u8 = 0x35;
    pub const NOT: u8 = 0x36;
    pub const FLT: u8 = 0x38;
    pub const FLE: u8 = 0x39;
    pub const FGT: u8 = 0x3A;
    pub const FGE: u8 = 0x3B;
    pub const JUMP: u8 = 0x40;
    pub const JUMP_IF_FALSE: u8 = 0x41;
    pub const JUMP_IF_TRUE: u8 = 0x42;
    pub const PRINT: u8 = 0x50;
    pub const TRAP: u8 = 0x52;
    pub const CALL: u8 = 0x60;
    pub const RETURN: u8 = 0x61;
    pub const INT_TO_FLOAT: u8 = 0x70;
    pub const FLOAT_TO_INT: u8 = 0x71;
    pub const NEW_LIST: u8 = 0x80;
    pub const LIST_APPEND: u8 = 0x81;
    pub const MAKE_TUPLE: u8 = 0x82;
    pub const LIST_GET: u8 = 0x83;
    pub const TUPLE_GET: u8 = 0x84;
    pub const LIST_LEN: u8 = 0x85;
    pub const LIST_PUSH: u8 = 0x86;
    pub const LIST_SET: u8 = 0x87;
    pub const MAKE_STRUCT: u8 = 0x88;
    pub const FIELD_SET: u8 = 0x89;
    pub const MAKE_VARIANT: u8 = 0x8A;
    pub const IS_VARIANT: u8 = 0x8B;
    pub const UNWRAP: u8 = 0x8C;
    pub const SHOW: u8 = 0x8D;
    pub const NEW_MAP: u8 = 0x90;
    pub const NEW_SET: u8 = 0x91;
    pub const MAP_INSERT: u8 = 0x92;
    pub const SET_INSERT: u8 = 0x93;
    pub const MAP_GET: u8 = 0x94;
    pub const HAS: u8 = 0x95;
    pub const KEYS: u8 = 0x96;
    pub const VALUES: u8 = 0x97;
    pub const MAP_SET: u8 = 0x98;
    pub const SET_ADD: u8 = 0x99;
    pub const REMOVE: u8 = 0x9A;
    pub const INC_LOCAL: u8 = 0xA0;
    pub const ADD_IMM: u8 = 0xA1;
    pub const SUB_IMM: u8 = 0xA2;
    pub const MUL_IMM: u8 = 0xA3;
    pub const DIV_IMM: u8 = 0xA4;
    pub const REM_IMM: u8 = 0xA5;
    pub const JUMP_IF_NOT_LT: u8 = 0xA6;
    pub const JUMP_IF_NOT_LE: u8 = 0xA7;
    pub const JUMP_IF_NOT_GT: u8 = 0xA8;
    pub const JUMP_IF_NOT_GE: u8 = 0xA9;
    pub const ASSERT_FAIL: u8 = 0xAA;
    pub const STR: u8 = 0xAB;
    pub const LIST_FN: u8 = 0xAC;
    pub const MATH: u8 = 0xAD;
    pub const IO: u8 = 0xAE;
    pub const CALL_EXTERN: u8 = 0xAF;
    pub const SPAWN: u8 = 0xB0;
    pub const AWAIT: u8 = 0xB1;
    pub const YIELD: u8 = 0xB2;
    pub const NUM: u8 = 0xB3;
    pub const PUSH_UINT: u8 = 0xB4;
    pub const MAKE_CLOSURE: u8 = 0xB5;
    pub const CALL_VALUE: u8 = 0xB6;
    pub const IO_START: u8 = 0xB7;
    pub const JSON: u8 = 0xB8;
    pub const ATTEMPT: u8 = 0xB9;
    pub const TASK: u8 = 0xBA;
    pub const HALT: u8 = 0xFF;
}

/// Not `Eq`: `PushFloat` carries an `f64`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    PushInt(i64),
    /// Pushes an IEEE 754 binary64 value (operand stored as its 8 bytes, LE).
    PushFloat(f64),
    PushUInt(u64),
    PushBool(bool),
    /// Operand: constant-pool index of a string.
    PushString(u32),
    /// Pushes the `Unit` value.
    PushUnit,
    LoadLocal(u32),
    StoreLocal(u32),
    /// Pushes a copy of global `n` (a top-level variable functions use).
    LoadGlobal(u32),
    /// Pops a value into global `n`.
    StoreGlobal(u32),
    /// Exchanges global `.0` with local `.1`, so that the instructions that
    /// change a local in place can change a global without copying it.
    SwapGlobal(u32, u32),
    Dup,
    Pop,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    /// String concatenation.
    Concat,
    // Float arithmetic follows IEEE 754: no overflow or division-by-zero errors.
    FAdd,
    FSub,
    FMul,
    FDiv,
    /// Remainder with the sign of the dividend (`fmod`).
    FRem,
    FNeg,
    FLt,
    FLe,
    FGt,
    FGe,
    /// `Int` to `Float` (rounds to nearest for magnitudes above 2^53).
    IntToFloat,
    /// `Float` to `Int`, truncating toward zero; NaN or an out-of-range value
    /// is a runtime error.
    FloatToInt,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Not,
    Jump(u32),
    /// Pops a `Bool`; jumps when it is false.
    JumpIfFalse(u32),
    /// Pops a `Bool`; jumps when it is true.
    JumpIfTrue(u32),
    /// Pops a value and writes it, followed by a newline, to the output.
    Print,
    /// Calls function `index`: pops its `arity` arguments (the last argument is
    /// on top, so argument 0 ends up in local slot 0), runs it in a new frame
    /// and pushes its return value.
    Call(u32),
    /// `MakeClosure(func, n)`: pops `n` values, pushes a closure that holds
    /// them.
    MakeClosure(u32, u8),
    /// Call the closure under `n` arguments. Its function gets the arguments,
    /// then the closure.
    CallValue(u8),
    /// Pops the return value and returns to the caller (ends the program when
    /// executed by the entry function).
    Return,
    /// Aborts with a runtime error. The compiler emits it after code that must
    /// never be reached (the end of a non-`Unit` function).
    Trap,
    /// Pushes a new empty list.
    NewList,
    /// Pops a value and a list (value on top); pushes the list with the value
    /// appended. Used to build list literals.
    ListAppend,
    /// Pops `n` values (2..=255; the last member is on top) and pushes a tuple.
    MakeTuple(u8),
    /// Pops an index and a list (index on top); pushes the element. A negative
    /// or too-large index is a runtime error.
    ListGet,
    /// Pops a tuple and pushes its member `n`.
    TupleGet(u8),
    /// Pops a list and pushes its length as an `Int`.
    ListLen,
    /// Pops a value and appends it to the list stored in local `n` (in place).
    ListPush(u32),
    /// Pops a value and an index (value on top) and replaces that element of
    /// the list stored in local `n` (in place; out of range is a runtime error).
    ListSet(u32),
    /// Pops `n` field values (the last field on top) and pushes a value of
    /// struct definition `def`; `n` must equal the definition's field count.
    MakeStruct(u32, u8),
    /// Pops a value and stores it into field `k` of the struct held in local
    /// `slot` (in place).
    FieldSet(u32, u8),
    /// Pops `n` payload values (last on top) and pushes variant `variant` of
    /// enum `def`; `n` must equal that variant's arity.
    MakeVariant(u32, u8, u8),
    /// Pops an enum value and pushes whether it is variant `n`.
    IsVariant(u8),
    /// The `Ok` value of a `Result`; a run-time error on `Err`.
    Unwrap,
    /// Replace the value on top with the text `print` would write for it.
    Show,
    /// Pushes a new empty map.
    NewMap,
    /// Pushes a new empty set.
    NewSet,
    /// `map key value → map′` (builds map literals).
    MapInsert,
    /// `set value → set′` (builds set literals).
    SetInsert,
    /// `map key → value`; a missing key is a runtime error.
    MapGet,
    /// `map|set key → Bool`.
    Has,
    /// `map|set → List` of the keys/elements in ascending order.
    Keys,
    /// `map → List` of the values in ascending key order.
    Values,
    /// `key value →`: stores into the map held in local `n` (in place).
    MapSet(u32),
    /// `value →`: adds to the set held in local `n` (in place).
    SetAdd(u32),
    /// `key →`: removes from the map or set held in local `n` (in place; a
    /// missing key is not an error).
    Remove(u32),
    // Fused instructions produced by the optimizer; each behaves exactly like
    // the sequence it replaces (including its runtime errors).
    /// `local[slot] += delta` on an `Int` local
    /// (`LOAD_LOCAL s; PUSH_INT d; ADD; STORE_LOCAL s`).
    IncLocal(u32, i32),
    /// `PUSH_INT k; ADD`
    AddImm(i64),
    /// `PUSH_INT k; SUB`
    SubImm(i64),
    /// `PUSH_INT k; MUL`
    MulImm(i64),
    /// `PUSH_INT k; DIV` with `k != 0`
    DivImm(i64),
    /// `PUSH_INT k; REM` with `k != 0`
    RemImm(i64),
    /// `LT; JUMP_IF_FALSE t`: pops two `Int`s, jumps unless `a < b`.
    JumpIfNotLt(u32),
    /// `LE; JUMP_IF_FALSE t`
    JumpIfNotLe(u32),
    /// `GT; JUMP_IF_FALSE t`
    JumpIfNotGt(u32),
    /// `GE; JUMP_IF_FALSE t`
    JumpIfNotGe(u32),
    /// Operand: constant-pool index of the message. Raises a run-time
    /// `AssertionFailed` error with that message; emitted by `assert(..)` on its
    /// failing path, so execution never continues past it.
    AssertFail(u32),
    /// A string library function: pops its arguments (first argument deepest)
    /// and pushes the result.
    Str(brique_types::StrFn),
    /// A list library function; same stack convention as `Str`.
    ListFn(brique_types::ListFn),
    /// A math function; same stack convention as `Str`.
    Math(brique_types::MathFn),
    /// An operation on the other numeric types; same stack convention as `Str`.
    Num(brique_types::NumFn),
    /// An input/output function; same stack convention as `Str`.
    Io(brique_types::IoFn),
    /// Like `Io`, for a function that waits: pushes the task that will end
    /// with its result.
    IoStart(brique_types::IoFn),
    /// A function about JSON; same stack convention as `Str`. The operand is the
    /// definition of the enum `Json`.
    Json(brique_types::JsonFn, u32),
    /// Call the foreign function `externs[i]`: pops its parameters, pushes
    /// its result (`Unit` for `void`).
    CallExtern(u32),
    /// Create a task running function `i` with the popped arguments; push its
    /// handle. The task starts when another task waits or yields.
    Spawn(u32),
    /// Pop a task handle; suspend until it finishes; push its result.
    Await,
    /// Pop a task handle; push what the function says of it.
    Task(brique_types::TaskFn),
    /// Pop a closure that takes nothing and call it; push its value in an `Ok`, or
    /// the message of the run-time error that stopped it in an `Err`.
    Attempt,
    /// Let other tasks run, then push `Unit`.
    Yield,
    Halt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeOpError {
    UnknownOpcode(u8),
    Truncated,
    BadBool(u8),
    BadStrFn(u8),
    BadListFn(u8),
    BadMathFn(u8),
    BadTaskFn(u8),
    BadJsonFn(u8),
    BadNumFn(u8),
    BadIoFn(u8),
}

impl fmt::Display for DecodeOpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeOpError::UnknownOpcode(b) => write!(f, "unknown opcode 0x{b:02X}"),
            DecodeOpError::Truncated => write!(f, "instruction operand is truncated"),
            DecodeOpError::BadBool(b) => write!(f, "invalid boolean operand {b}"),
            DecodeOpError::BadStrFn(b) => write!(f, "invalid string function code {b}"),
            DecodeOpError::BadListFn(b) => write!(f, "invalid list function code {b}"),
            DecodeOpError::BadJsonFn(b) => write!(f, "invalid JSON function code {b}"),
            DecodeOpError::BadMathFn(b) => write!(f, "invalid math function code {b}"),
            DecodeOpError::BadTaskFn(b) => write!(f, "invalid task function code {b}"),
            DecodeOpError::BadNumFn(b) => write!(f, "invalid numeric function code {b}"),
            DecodeOpError::BadIoFn(b) => write!(f, "invalid io function code {b}"),
        }
    }
}

impl std::error::Error for DecodeOpError {}

fn i64_at(code: &[u8], at: usize) -> Result<i64, DecodeOpError> {
    let bytes = code
        .get(at..at.checked_add(8).ok_or(DecodeOpError::Truncated)?)
        .ok_or(DecodeOpError::Truncated)?;
    Ok(i64::from_le_bytes(bytes.try_into().expect("slice of 8")))
}

fn u32_at(code: &[u8], at: usize) -> Result<u32, DecodeOpError> {
    let bytes = code
        .get(at..at.checked_add(4).ok_or(DecodeOpError::Truncated)?)
        .ok_or(DecodeOpError::Truncated)?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("slice of 4")))
}

impl Op {
    /// Encoded size in bytes.
    pub fn len(&self) -> usize {
        match self {
            Op::PushInt(_)
            | Op::PushFloat(_)
            | Op::PushUInt(_)
            | Op::IncLocal(..)
            | Op::AddImm(_)
            | Op::SubImm(_)
            | Op::MulImm(_)
            | Op::DivImm(_)
            | Op::RemImm(_) => 9,
            Op::PushBool(_) => 2,
            Op::PushString(_)
            | Op::AssertFail(_)
            | Op::LoadLocal(_)
            | Op::StoreLocal(_)
            | Op::LoadGlobal(_)
            | Op::StoreGlobal(_)
            | Op::Jump(_)
            | Op::JumpIfFalse(_)
            | Op::JumpIfTrue(_)
            | Op::JumpIfNotLt(_)
            | Op::JumpIfNotLe(_)
            | Op::JumpIfNotGt(_)
            | Op::JumpIfNotGe(_)
            | Op::ListPush(_)
            | Op::ListSet(_)
            | Op::MapSet(_)
            | Op::SetAdd(_)
            | Op::Remove(_)
            | Op::Call(_)
            | Op::CallExtern(_)
            | Op::Spawn(_) => 5,
            Op::MakeTuple(_)
            | Op::CallValue(_)
            | Op::TupleGet(_)
            | Op::Str(_)
            | Op::ListFn(_)
            | Op::Math(_)
            | Op::Task(_)
            | Op::Num(_)
            | Op::Io(_)
            | Op::IoStart(_) => 2,
            Op::MakeStruct(..) | Op::MakeClosure(..) | Op::FieldSet(..) | Op::Json(..) => 6,
            Op::SwapGlobal(..) => 9,
            Op::MakeVariant(..) => 7,
            Op::IsVariant(_) => 2,
            _ => 1,
        }
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        use opcode::*;
        let simple = |out: &mut Vec<u8>, b: u8| out.push(b);
        let with_u32 = |out: &mut Vec<u8>, b: u8, v: u32| {
            out.push(b);
            out.extend_from_slice(&v.to_le_bytes());
        };
        let imm = |out: &mut Vec<u8>, b: u8, v: i64| {
            out.push(b);
            out.extend_from_slice(&v.to_le_bytes());
        };
        match *self {
            Op::PushInt(v) => {
                out.push(PUSH_INT);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Op::PushBool(v) => {
                out.push(PUSH_BOOL);
                out.push(u8::from(v));
            }
            Op::PushString(i) => with_u32(out, PUSH_STRING, i),
            Op::LoadLocal(i) => with_u32(out, LOAD_LOCAL, i),
            Op::StoreLocal(i) => with_u32(out, STORE_LOCAL, i),
            Op::LoadGlobal(i) => with_u32(out, LOAD_GLOBAL, i),
            Op::StoreGlobal(i) => with_u32(out, STORE_GLOBAL, i),
            Op::SwapGlobal(global, local) => {
                out.push(SWAP_GLOBAL);
                out.extend_from_slice(&global.to_le_bytes());
                out.extend_from_slice(&local.to_le_bytes());
            }
            Op::Jump(t) => with_u32(out, JUMP, t),
            Op::JumpIfFalse(t) => with_u32(out, JUMP_IF_FALSE, t),
            Op::JumpIfTrue(t) => with_u32(out, JUMP_IF_TRUE, t),
            Op::Call(i) => with_u32(out, CALL, i),
            Op::MakeClosure(f, n) => {
                with_u32(out, MAKE_CLOSURE, f);
                out.push(n);
            }
            Op::CallValue(n) => {
                out.push(CALL_VALUE);
                out.push(n);
            }
            Op::CallExtern(i) => with_u32(out, CALL_EXTERN, i),
            Op::Spawn(i) => with_u32(out, SPAWN, i),
            Op::Await => out.push(AWAIT),
            Op::Task(f) => {
                out.push(TASK);
                out.push(f.code());
            }
            Op::Yield => out.push(YIELD),
            Op::Attempt => out.push(ATTEMPT),
            Op::ListPush(i) => with_u32(out, LIST_PUSH, i),
            Op::ListSet(i) => with_u32(out, LIST_SET, i),
            Op::MakeTuple(n) => {
                out.push(MAKE_TUPLE);
                out.push(n);
            }
            Op::Str(f) => {
                out.push(STR);
                out.push(f.code());
            }
            Op::ListFn(f) => {
                out.push(LIST_FN);
                out.push(f.code());
            }
            Op::Num(f) => {
                out.push(NUM);
                out.push(f.code());
            }
            Op::PushUInt(v) => {
                out.push(PUSH_UINT);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Op::Math(f) => {
                out.push(MATH);
                out.push(f.code());
            }
            Op::Io(f) => {
                out.push(IO);
                out.push(f.code());
            }
            Op::Json(f, def) => {
                out.push(JSON);
                out.push(f.code());
                out.extend_from_slice(&def.to_le_bytes());
            }
            Op::IoStart(f) => {
                out.push(IO_START);
                out.push(f.code());
            }
            Op::TupleGet(n) => {
                out.push(TUPLE_GET);
                out.push(n);
            }
            Op::MakeStruct(def, n) => {
                out.push(MAKE_STRUCT);
                out.extend_from_slice(&def.to_le_bytes());
                out.push(n);
            }
            Op::FieldSet(slot, k) => {
                out.push(FIELD_SET);
                out.extend_from_slice(&slot.to_le_bytes());
                out.push(k);
            }
            Op::MakeVariant(def, variant, n) => {
                out.push(MAKE_VARIANT);
                out.extend_from_slice(&def.to_le_bytes());
                out.push(variant);
                out.push(n);
            }
            Op::Unwrap => simple(out, UNWRAP),
            Op::Show => simple(out, SHOW),
            Op::IsVariant(v) => {
                out.push(IS_VARIANT);
                out.push(v);
            }
            Op::MapSet(i) => with_u32(out, MAP_SET, i),
            Op::IncLocal(slot, d) => {
                out.push(INC_LOCAL);
                out.extend_from_slice(&slot.to_le_bytes());
                out.extend_from_slice(&d.to_le_bytes());
            }
            Op::AddImm(k) => imm(out, ADD_IMM, k),
            Op::SubImm(k) => imm(out, SUB_IMM, k),
            Op::MulImm(k) => imm(out, MUL_IMM, k),
            Op::DivImm(k) => imm(out, DIV_IMM, k),
            Op::RemImm(k) => imm(out, REM_IMM, k),
            Op::JumpIfNotLt(t) => with_u32(out, JUMP_IF_NOT_LT, t),
            Op::JumpIfNotLe(t) => with_u32(out, JUMP_IF_NOT_LE, t),
            Op::JumpIfNotGt(t) => with_u32(out, JUMP_IF_NOT_GT, t),
            Op::JumpIfNotGe(t) => with_u32(out, JUMP_IF_NOT_GE, t),
            Op::AssertFail(i) => with_u32(out, ASSERT_FAIL, i),
            Op::SetAdd(i) => with_u32(out, SET_ADD, i),
            Op::Remove(i) => with_u32(out, REMOVE, i),
            Op::NewMap => simple(out, NEW_MAP),
            Op::NewSet => simple(out, NEW_SET),
            Op::MapInsert => simple(out, MAP_INSERT),
            Op::SetInsert => simple(out, SET_INSERT),
            Op::MapGet => simple(out, MAP_GET),
            Op::Has => simple(out, HAS),
            Op::Keys => simple(out, KEYS),
            Op::Values => simple(out, VALUES),
            Op::NewList => simple(out, NEW_LIST),
            Op::ListAppend => simple(out, LIST_APPEND),
            Op::ListGet => simple(out, LIST_GET),
            Op::ListLen => simple(out, LIST_LEN),
            Op::PushFloat(v) => {
                out.push(PUSH_FLOAT);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Op::FAdd => simple(out, FADD),
            Op::FSub => simple(out, FSUB),
            Op::FMul => simple(out, FMUL),
            Op::FDiv => simple(out, FDIV),
            Op::FRem => simple(out, FREM),
            Op::FNeg => simple(out, FNEG),
            Op::FLt => simple(out, FLT),
            Op::FLe => simple(out, FLE),
            Op::FGt => simple(out, FGT),
            Op::FGe => simple(out, FGE),
            Op::IntToFloat => simple(out, INT_TO_FLOAT),
            Op::FloatToInt => simple(out, FLOAT_TO_INT),
            Op::PushUnit => simple(out, PUSH_UNIT),
            Op::Return => simple(out, RETURN),
            Op::Trap => simple(out, TRAP),
            Op::Dup => simple(out, DUP),
            Op::Pop => simple(out, POP),
            Op::Add => simple(out, ADD),
            Op::Sub => simple(out, SUB),
            Op::Mul => simple(out, MUL),
            Op::Div => simple(out, DIV),
            Op::Rem => simple(out, REM),
            Op::Neg => simple(out, NEG),
            Op::Concat => simple(out, CONCAT),
            Op::Eq => simple(out, EQ),
            Op::Ne => simple(out, NE),
            Op::Lt => simple(out, LT),
            Op::Le => simple(out, LE),
            Op::Gt => simple(out, GT),
            Op::Ge => simple(out, GE),
            Op::Not => simple(out, NOT),
            Op::Print => simple(out, PRINT),
            Op::Halt => simple(out, HALT),
        }
    }

    /// Decode the instruction at `pc`. Never panics on malformed input.
    pub fn decode(code: &[u8], pc: usize) -> Result<Op, DecodeOpError> {
        use opcode::*;
        let b = *code.get(pc).ok_or(DecodeOpError::Truncated)?;
        Ok(match b {
            PUSH_INT => {
                let s = code.get(pc + 1..pc + 9).ok_or(DecodeOpError::Truncated)?;
                Op::PushInt(i64::from_le_bytes(s.try_into().expect("slice of 8")))
            }
            PUSH_BOOL => match *code.get(pc + 1).ok_or(DecodeOpError::Truncated)? {
                0 => Op::PushBool(false),
                1 => Op::PushBool(true),
                other => return Err(DecodeOpError::BadBool(other)),
            },
            PUSH_STRING => Op::PushString(u32_at(code, pc + 1)?),
            LOAD_LOCAL => Op::LoadLocal(u32_at(code, pc + 1)?),
            STORE_LOCAL => Op::StoreLocal(u32_at(code, pc + 1)?),
            LOAD_GLOBAL => Op::LoadGlobal(u32_at(code, pc + 1)?),
            STORE_GLOBAL => Op::StoreGlobal(u32_at(code, pc + 1)?),
            SWAP_GLOBAL => Op::SwapGlobal(u32_at(code, pc + 1)?, u32_at(code, pc + 5)?),
            JUMP => Op::Jump(u32_at(code, pc + 1)?),
            JUMP_IF_FALSE => Op::JumpIfFalse(u32_at(code, pc + 1)?),
            JUMP_IF_TRUE => Op::JumpIfTrue(u32_at(code, pc + 1)?),
            CALL => Op::Call(u32_at(code, pc + 1)?),
            MAKE_CLOSURE => Op::MakeClosure(
                u32_at(code, pc + 1)?,
                *code.get(pc + 5).ok_or(DecodeOpError::Truncated)?,
            ),
            CALL_VALUE => Op::CallValue(*code.get(pc + 1).ok_or(DecodeOpError::Truncated)?),
            CALL_EXTERN => Op::CallExtern(u32_at(code, pc + 1)?),
            SPAWN => Op::Spawn(u32_at(code, pc + 1)?),
            AWAIT => Op::Await,
            TASK => {
                let c = *code.get(pc + 1).ok_or(DecodeOpError::Truncated)?;
                Op::Task(brique_types::TaskFn::from_code(c).ok_or(DecodeOpError::BadTaskFn(c))?)
            }
            YIELD => Op::Yield,
            ATTEMPT => Op::Attempt,
            LIST_PUSH => Op::ListPush(u32_at(code, pc + 1)?),
            LIST_SET => Op::ListSet(u32_at(code, pc + 1)?),
            MAKE_TUPLE => Op::MakeTuple(*code.get(pc + 1).ok_or(DecodeOpError::Truncated)?),
            IO => {
                let c = *code.get(pc + 1).ok_or(DecodeOpError::Truncated)?;
                Op::Io(brique_types::IoFn::from_code(c).ok_or(DecodeOpError::BadIoFn(c))?)
            }
            JSON => {
                let c = *code.get(pc + 1).ok_or(DecodeOpError::Truncated)?;
                let f = brique_types::JsonFn::from_code(c).ok_or(DecodeOpError::BadJsonFn(c))?;
                Op::Json(f, u32_at(code, pc + 2)?)
            }
            IO_START => {
                let c = *code.get(pc + 1).ok_or(DecodeOpError::Truncated)?;
                let f = brique_types::IoFn::from_code(c).filter(|f| f.can_wait());
                Op::IoStart(f.ok_or(DecodeOpError::BadIoFn(c))?)
            }
            MATH => {
                let c = *code.get(pc + 1).ok_or(DecodeOpError::Truncated)?;
                Op::Math(brique_types::MathFn::from_code(c).ok_or(DecodeOpError::BadMathFn(c))?)
            }
            NUM => {
                let c = *code.get(pc + 1).ok_or(DecodeOpError::Truncated)?;
                Op::Num(brique_types::NumFn::from_code(c).ok_or(DecodeOpError::BadNumFn(c))?)
            }
            PUSH_UINT => {
                let s = code.get(pc + 1..pc + 9).ok_or(DecodeOpError::Truncated)?;
                Op::PushUInt(u64::from_le_bytes(s.try_into().expect("slice of 8")))
            }
            LIST_FN => {
                let c = *code.get(pc + 1).ok_or(DecodeOpError::Truncated)?;
                Op::ListFn(brique_types::ListFn::from_code(c).ok_or(DecodeOpError::BadListFn(c))?)
            }
            STR => {
                let c = *code.get(pc + 1).ok_or(DecodeOpError::Truncated)?;
                Op::Str(brique_types::StrFn::from_code(c).ok_or(DecodeOpError::BadStrFn(c))?)
            }
            TUPLE_GET => Op::TupleGet(*code.get(pc + 1).ok_or(DecodeOpError::Truncated)?),
            MAKE_STRUCT => Op::MakeStruct(
                u32_at(code, pc + 1)?,
                *code.get(pc + 5).ok_or(DecodeOpError::Truncated)?,
            ),
            FIELD_SET => Op::FieldSet(
                u32_at(code, pc + 1)?,
                *code.get(pc + 5).ok_or(DecodeOpError::Truncated)?,
            ),
            MAKE_VARIANT => Op::MakeVariant(
                u32_at(code, pc + 1)?,
                *code.get(pc + 5).ok_or(DecodeOpError::Truncated)?,
                *code.get(pc + 6).ok_or(DecodeOpError::Truncated)?,
            ),
            UNWRAP => Op::Unwrap,
            SHOW => Op::Show,
            IS_VARIANT => Op::IsVariant(*code.get(pc + 1).ok_or(DecodeOpError::Truncated)?),
            MAP_SET => Op::MapSet(u32_at(code, pc + 1)?),
            INC_LOCAL => Op::IncLocal(u32_at(code, pc + 1)?, u32_at(code, pc + 5)? as i32),
            ADD_IMM => Op::AddImm(i64_at(code, pc + 1)?),
            SUB_IMM => Op::SubImm(i64_at(code, pc + 1)?),
            MUL_IMM => Op::MulImm(i64_at(code, pc + 1)?),
            DIV_IMM => Op::DivImm(i64_at(code, pc + 1)?),
            REM_IMM => Op::RemImm(i64_at(code, pc + 1)?),
            JUMP_IF_NOT_LT => Op::JumpIfNotLt(u32_at(code, pc + 1)?),
            JUMP_IF_NOT_LE => Op::JumpIfNotLe(u32_at(code, pc + 1)?),
            JUMP_IF_NOT_GT => Op::JumpIfNotGt(u32_at(code, pc + 1)?),
            JUMP_IF_NOT_GE => Op::JumpIfNotGe(u32_at(code, pc + 1)?),
            ASSERT_FAIL => Op::AssertFail(u32_at(code, pc + 1)?),
            SET_ADD => Op::SetAdd(u32_at(code, pc + 1)?),
            REMOVE => Op::Remove(u32_at(code, pc + 1)?),
            NEW_MAP => Op::NewMap,
            NEW_SET => Op::NewSet,
            MAP_INSERT => Op::MapInsert,
            SET_INSERT => Op::SetInsert,
            MAP_GET => Op::MapGet,
            HAS => Op::Has,
            KEYS => Op::Keys,
            VALUES => Op::Values,
            NEW_LIST => Op::NewList,
            LIST_APPEND => Op::ListAppend,
            LIST_GET => Op::ListGet,
            LIST_LEN => Op::ListLen,
            PUSH_FLOAT => {
                let s = code.get(pc + 1..pc + 9).ok_or(DecodeOpError::Truncated)?;
                Op::PushFloat(f64::from_le_bytes(s.try_into().expect("slice of 8")))
            }
            FADD => Op::FAdd,
            FSUB => Op::FSub,
            FMUL => Op::FMul,
            FDIV => Op::FDiv,
            FREM => Op::FRem,
            FNEG => Op::FNeg,
            FLT => Op::FLt,
            FLE => Op::FLe,
            FGT => Op::FGt,
            FGE => Op::FGe,
            INT_TO_FLOAT => Op::IntToFloat,
            FLOAT_TO_INT => Op::FloatToInt,
            PUSH_UNIT => Op::PushUnit,
            RETURN => Op::Return,
            TRAP => Op::Trap,
            DUP => Op::Dup,
            POP => Op::Pop,
            ADD => Op::Add,
            SUB => Op::Sub,
            MUL => Op::Mul,
            DIV => Op::Div,
            REM => Op::Rem,
            NEG => Op::Neg,
            CONCAT => Op::Concat,
            EQ => Op::Eq,
            NE => Op::Ne,
            LT => Op::Lt,
            LE => Op::Le,
            GT => Op::Gt,
            GE => Op::Ge,
            NOT => Op::Not,
            PRINT => Op::Print,
            HALT => Op::Halt,
            other => return Err(DecodeOpError::UnknownOpcode(other)),
        })
    }

    /// `(values popped, values pushed)`.
    ///
    /// `Call` depends on the callee's arity, which only the module knows, so
    /// it reports `(0, 1)` here and the verifier/emitter add the arguments.
    /// `Return` reports `(1, 0)`.
    pub fn stack_effect(&self) -> (u32, u32) {
        match self {
            Op::PushInt(_)
            | Op::PushBool(_)
            | Op::PushString(_)
            | Op::PushUnit
            | Op::PushFloat(_)
            | Op::PushUInt(_)
            | Op::LoadLocal(_)
            | Op::LoadGlobal(_)
            | Op::NewList
            | Op::NewMap
            | Op::NewSet
            | Op::Call(_)
            | Op::CallExtern(_)
            | Op::Spawn(_)
            | Op::Yield => (0, 1),
            Op::Attempt => (1, 1),
            Op::Await | Op::Task(_) => (1, 1),
            Op::StoreLocal(_)
            | Op::StoreGlobal(_)
            | Op::Pop
            | Op::Print
            | Op::Return
            | Op::ListPush(_) => (1, 0),
            Op::SwapGlobal(..) => (0, 0),
            Op::ListSet(_) | Op::MapSet(_) => (2, 0),
            Op::SetAdd(_) | Op::Remove(_) => (1, 0),
            Op::MapInsert => (3, 1),
            Op::SetInsert | Op::MapGet | Op::Has => (2, 1),
            Op::Keys | Op::Values => (1, 1),
            Op::ListAppend | Op::ListGet => (2, 1),
            Op::MakeTuple(n) | Op::MakeStruct(_, n) | Op::MakeClosure(_, n) => (*n as u32, 1),
            Op::CallValue(n) => (*n as u32 + 1, 1),
            Op::Str(f) => (f.arity(), 1),
            Op::ListFn(f) => (f.arity(), 1),
            Op::Math(f) => (f.arity(), 1),
            Op::Json(f, _) => (f.arity(), 1),
            Op::Num(f) => (f.arity(), 1),
            Op::Io(f) | Op::IoStart(f) => (f.arity(), 1),
            Op::FieldSet(..) => (1, 0),
            Op::MakeVariant(_, _, n) => (*n as u32, 1),
            Op::IsVariant(_) | Op::Unwrap | Op::Show => (1, 1),
            Op::TupleGet(_) | Op::ListLen => (1, 1),
            Op::Dup => (1, 2),
            Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Rem
            | Op::Concat
            | Op::FAdd
            | Op::FSub
            | Op::FMul
            | Op::FDiv
            | Op::FRem
            | Op::FLt
            | Op::FLe
            | Op::FGt
            | Op::FGe
            | Op::Eq
            | Op::Ne
            | Op::Lt
            | Op::Le
            | Op::Gt
            | Op::Ge => (2, 1),
            Op::Neg | Op::Not | Op::FNeg | Op::IntToFloat | Op::FloatToInt => (1, 1),
            Op::Jump(_) | Op::Halt | Op::Trap | Op::AssertFail(_) => (0, 0),
            Op::JumpIfFalse(_) | Op::JumpIfTrue(_) => (1, 0),
            Op::JumpIfNotLt(_) | Op::JumpIfNotLe(_) | Op::JumpIfNotGt(_) | Op::JumpIfNotGe(_) => {
                (2, 0)
            }
            Op::IncLocal(..) => (0, 0),
            Op::AddImm(_) | Op::SubImm(_) | Op::MulImm(_) | Op::DivImm(_) | Op::RemImm(_) => (1, 1),
        }
    }
}

/// Appends instructions and supports forward-jump patching.
#[derive(Debug, Default)]
pub struct CodeBuilder {
    code: Vec<u8>,
}

impl CodeBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Current end-of-code offset.
    pub fn here(&self) -> usize {
        self.code.len()
    }

    /// Emit an instruction; returns its offset.
    pub fn emit(&mut self, op: Op) -> usize {
        let at = self.code.len();
        op.encode(&mut self.code);
        at
    }

    /// Point the jump instruction at `jump_at` to `target`.
    ///
    /// # Panics
    /// Panics if `jump_at` is not the offset of a jump emitted by this builder
    /// (a compiler bug, never caused by user input).
    pub fn patch_jump(&mut self, jump_at: usize, target: usize) {
        let target = u32::try_from(target).expect("code size checked by caller");
        match self.code[jump_at] {
            opcode::JUMP | opcode::JUMP_IF_FALSE | opcode::JUMP_IF_TRUE => {
                self.code[jump_at + 1..jump_at + 5].copy_from_slice(&target.to_le_bytes());
            }
            other => panic!("patch_jump on non-jump opcode 0x{other:02X}"),
        }
    }

    pub fn finish(self) -> Vec<u8> {
        self.code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_ops() -> Vec<Op> {
        vec![
            Op::PushInt(i64::MIN),
            Op::PushInt(42),
            Op::PushFloat(-2.5),
            Op::PushUInt(u64::MAX),
            Op::Num(brique_types::NumFn::Fit(brique_types::Small::U32)),
            Op::Num(brique_types::NumFn::Char(brique_types::Operator::Ge)),
            Op::PushFloat(f64::INFINITY),
            Op::FAdd,
            Op::FSub,
            Op::FMul,
            Op::FDiv,
            Op::FRem,
            Op::FNeg,
            Op::FLt,
            Op::FLe,
            Op::FGt,
            Op::FGe,
            Op::IntToFloat,
            Op::FloatToInt,
            Op::PushBool(true),
            Op::PushBool(false),
            Op::PushString(7),
            Op::PushUnit,
            Op::Call(2),
            Op::MakeClosure(3, 2),
            Op::CallValue(1),
            Op::CallExtern(1),
            Op::Spawn(3),
            Op::Await,
            Op::Task(brique_types::TaskFn::Cancel),
            Op::Task(brique_types::TaskFn::IsCancelled),
            Op::Yield,
            Op::Attempt,
            Op::Return,
            Op::Trap,
            Op::NewList,
            Op::ListAppend,
            Op::MakeTuple(2),
            Op::MakeTuple(255),
            Op::Str(brique_types::StrFn::Len),
            Op::ListFn(brique_types::ListFn::Sort),
            Op::Math(brique_types::MathFn::Pow),
            Op::Io(brique_types::IoFn::ReadLine),
            Op::Io(brique_types::IoFn::WriteFile),
            Op::IoStart(brique_types::IoFn::HttpRead),
            Op::Json(brique_types::JsonFn::List, 7),
            Op::Math(brique_types::MathFn::Exp),
            Op::ListFn(brique_types::ListFn::Slice),
            Op::Str(brique_types::StrFn::Replace),
            Op::Str(brique_types::StrFn::IsInt),
            Op::ListGet,
            Op::TupleGet(0),
            Op::TupleGet(254),
            Op::ListLen,
            Op::ListPush(4),
            Op::ListSet(5),
            Op::MakeStruct(7, 3),
            Op::MakeVariant(9, 2, 4),
            Op::IsVariant(1),
            Op::Unwrap,
            Op::NewMap,
            Op::NewSet,
            Op::MapInsert,
            Op::SetInsert,
            Op::MapGet,
            Op::Has,
            Op::Keys,
            Op::Values,
            Op::MapSet(3),
            Op::SetAdd(4),
            Op::Remove(5),
            Op::IncLocal(2, -7),
            Op::AddImm(-3),
            Op::SubImm(4),
            Op::MulImm(i64::MAX),
            Op::DivImm(5),
            Op::RemImm(i64::MIN),
            Op::JumpIfNotLt(8),
            Op::JumpIfNotLe(9),
            Op::JumpIfNotGt(10),
            Op::JumpIfNotGe(11),
            Op::AssertFail(3),
            Op::FieldSet(2, 1),
            Op::LoadLocal(3),
            Op::StoreLocal(9),
            Op::LoadGlobal(2),
            Op::StoreGlobal(3),
            Op::SwapGlobal(4, 5),
            Op::Dup,
            Op::Pop,
            Op::Add,
            Op::Sub,
            Op::Mul,
            Op::Div,
            Op::Rem,
            Op::Neg,
            Op::Concat,
            Op::Eq,
            Op::Ne,
            Op::Lt,
            Op::Le,
            Op::Gt,
            Op::Ge,
            Op::Not,
            Op::Jump(12),
            Op::JumpIfFalse(34),
            Op::JumpIfTrue(56),
            Op::Print,
            Op::Halt,
        ]
    }

    #[test]
    fn every_op_round_trips_with_correct_length() {
        for op in all_ops() {
            let mut buf = Vec::new();
            op.encode(&mut buf);
            assert_eq!(buf.len(), op.len(), "{op:?}");
            assert_eq!(Op::decode(&buf, 0), Ok(op));
        }
    }

    #[test]
    fn truncated_operands_are_errors_not_panics() {
        for op in all_ops() {
            let mut buf = Vec::new();
            op.encode(&mut buf);
            for cut in 1..buf.len() {
                assert_eq!(
                    Op::decode(&buf[..cut], 0),
                    Err(DecodeOpError::Truncated),
                    "{op:?} cut at {cut}"
                );
            }
        }
        assert_eq!(Op::decode(&[], 0), Err(DecodeOpError::Truncated));
    }

    #[test]
    fn unknown_opcode_and_bad_bool() {
        assert_eq!(
            Op::decode(&[0xEE], 0),
            Err(DecodeOpError::UnknownOpcode(0xEE))
        );
        assert_eq!(
            Op::decode(&[opcode::PUSH_BOOL, 2], 0),
            Err(DecodeOpError::BadBool(2))
        );
    }

    #[test]
    fn builder_patches_jumps() {
        let mut b = CodeBuilder::new();
        let j = b.emit(Op::Jump(0));
        b.emit(Op::Halt);
        let target = b.here();
        b.emit(Op::Halt);
        b.patch_jump(j, target);
        let code = b.finish();
        assert_eq!(Op::decode(&code, 0), Ok(Op::Jump(6)));
    }
}
