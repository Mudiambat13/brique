//! Bytecode optimizer: fuses common instruction sequences into single
//! instructions. It works on finished functions and never changes behaviour:
//! each fused instruction has exactly the semantics (and runtime errors) of
//! the sequence it replaces. A sequence is only fused when no jump lands in
//! the middle of it. The verifier still checks the optimized module.
//!
//! | sequence                                  | becomes            |
//! |-------------------------------------------|--------------------|
//! | `LOAD s; PUSH_INT k; ADD/SUB; STORE s`    | `INC_LOCAL s, ±k`  |
//! | `PUSH_INT k; ADD/SUB/MUL/DIV/REM`         | `*_IMM k`          |
//! | `LT/LE/GT/GE; JUMP_IF_FALSE t`           | `JUMP_IF_NOT_* t`  |
//!
//! Before fusing, constants are folded to a fixpoint: `PUSH_INT a; PUSH_INT b; op`
//! becomes one push, and `NEG` / `NOT` of a constant likewise. An operation that
//! would fail at run time (overflow, division by zero) is never folded, so the
//! error still happens, with the same message and line, when the code runs.

use brique_bytecode::{Function, LineEntry, Module, Op};
use std::collections::HashSet;

/// A rewrite rule: at op index `i`, return a replacement and how many ops it covers.
type Rule = fn(&[Op], usize, &dyn Fn(usize) -> bool) -> Option<(Op, usize)>;

/// Optimize every function of `module` in place.
pub fn optimize(module: &mut Module) {
    for f in &mut module.functions {
        // Each folding pass can expose a new constant (`1 + 2 + 3`).
        let mut guard = 0;
        while rewrite(f, fold as Rule) && guard < 64 {
            guard += 1;
        }
        rewrite(f, fuse as Rule);
    }
}

fn jump_target(op: &Op) -> Option<u32> {
    match *op {
        Op::Jump(t)
        | Op::JumpIfFalse(t)
        | Op::JumpIfTrue(t)
        | Op::JumpIfNotLt(t)
        | Op::JumpIfNotLe(t)
        | Op::JumpIfNotGt(t)
        | Op::JumpIfNotGe(t) => Some(t),
        _ => None,
    }
}

fn with_target(op: Op, t: u32) -> Op {
    match op {
        Op::Jump(_) => Op::Jump(t),
        Op::JumpIfFalse(_) => Op::JumpIfFalse(t),
        Op::JumpIfTrue(_) => Op::JumpIfTrue(t),
        Op::JumpIfNotLt(_) => Op::JumpIfNotLt(t),
        Op::JumpIfNotLe(_) => Op::JumpIfNotLe(t),
        Op::JumpIfNotGt(_) => Op::JumpIfNotGt(t),
        Op::JumpIfNotGe(_) => Op::JumpIfNotGe(t),
        other => other,
    }
}

/// Apply `rule` once over the whole function; true if anything changed.
fn rewrite(f: &mut Function, rule: Rule) -> bool {
    // Decode; leave malformed code for the verifier to reject.
    let mut ops: Vec<Op> = Vec::new();
    let mut offs: Vec<usize> = Vec::new();
    let mut at = 0;
    while at < f.code.len() {
        let Ok(op) = Op::decode(&f.code, at) else {
            return false;
        };
        offs.push(at);
        at += op.len();
        ops.push(op);
    }
    let targets: HashSet<usize> = ops
        .iter()
        .filter_map(jump_target)
        .map(|t| t as usize)
        .collect();
    let is_target = |i: usize| i < offs.len() && targets.contains(&offs[i]);

    // Fused sequence = (replacement op, number of old ops it covers).
    let mut out: Vec<(Op, usize)> = Vec::with_capacity(ops.len());
    let mut i = 0;
    while i < ops.len() {
        if let Some((op, n)) = rule(&ops, i, &is_target) {
            out.push((op, n));
            i += n;
        } else {
            out.push((ops[i], 1));
            i += 1;
        }
    }
    if out.len() == ops.len() {
        return false; // nothing changed
    }

    // New offsets: `new_off[g]` for each group, and old op index -> group.
    let mut new_off = Vec::with_capacity(out.len() + 1);
    let mut group_of_old = vec![0usize; ops.len()];
    let mut pos = 0;
    let mut old = 0;
    for (g, (op, n)) in out.iter().enumerate() {
        new_off.push(pos);
        pos += op.len();
        for slot in &mut group_of_old[old..old + n] {
            *slot = g;
        }
        old += n;
    }
    new_off.push(pos);
    let old_to_new = |byte: usize| -> Option<u32> {
        let idx = offs.binary_search(&byte).ok()?;
        u32::try_from(new_off[group_of_old[idx]]).ok()
    };

    let mut code = Vec::with_capacity(pos);
    for (op, _) in &out {
        let op = match jump_target(op) {
            Some(t) => match old_to_new(t as usize) {
                Some(nt) => with_target(*op, nt),
                None => return false, // not a boundary: leave it to the verifier
            },
            None => *op,
        };
        op.encode(&mut code);
    }

    // Line entries keep pointing at the instruction they described.
    let lines: Vec<LineEntry> = f
        .lines
        .iter()
        .map(|e| {
            let idx = offs.partition_point(|&o| o < e.offset as usize);
            let new = if idx < offs.len() {
                new_off[group_of_old[idx]]
            } else {
                pos
            };
            LineEntry {
                offset: new as u32,
                line: e.line,
            }
        })
        .collect();
    f.code = code;
    f.lines = lines;
    true
}

fn fold(ops: &[Op], i: usize, is_target: &dyn Fn(usize) -> bool) -> Option<(Op, usize)> {
    match ops.get(i..i + 3) {
        Some(&[Op::PushInt(a), Op::PushInt(b), op]) if !is_target(i + 1) && !is_target(i + 2) => {
            let int = |v: Option<i64>| v.map(|v| (Op::PushInt(v), 3));
            let boolean = |v: bool| Some((Op::PushBool(v), 3));
            return match op {
                Op::Add => int(a.checked_add(b)),
                Op::Sub => int(a.checked_sub(b)),
                Op::Mul => int(a.checked_mul(b)),
                Op::Div => int(a.checked_div(b)),
                Op::Rem => int(a.checked_rem(b)),
                Op::Eq => boolean(a == b),
                Op::Ne => boolean(a != b),
                Op::Lt => boolean(a < b),
                Op::Le => boolean(a <= b),
                Op::Gt => boolean(a > b),
                Op::Ge => boolean(a >= b),
                _ => None,
            };
        }
        _ => {}
    }
    match ops.get(i..i + 2) {
        Some(&[Op::PushInt(a), Op::Neg]) if !is_target(i + 1) => {
            a.checked_neg().map(|v| (Op::PushInt(v), 2))
        }
        Some(&[Op::PushBool(a), Op::Not]) if !is_target(i + 1) => Some((Op::PushBool(!a), 2)),
        _ => None,
    }
}

fn fuse(ops: &[Op], i: usize, is_target: &dyn Fn(usize) -> bool) -> Option<(Op, usize)> {
    // x += k / x -= k on a local
    if let [Op::LoadLocal(s), Op::PushInt(k), arith @ (Op::Add | Op::Sub), Op::StoreLocal(s2)] =
        ops.get(i..i + 4)?
    {
        let delta = i32::try_from(*k).ok().filter(|d| *d >= 0);
        if let Some(d) = delta {
            if s == s2 && !is_target(i + 1) && !is_target(i + 2) && !is_target(i + 3) {
                let d = if *arith == Op::Add { d } else { -d };
                return Some((Op::IncLocal(*s, d), 4));
            }
        }
    }
    // constant operand
    if let (Op::PushInt(k), Some(next)) = (ops[i], ops.get(i + 1)) {
        if !is_target(i + 1) {
            let fused = match next {
                Op::Add => Some(Op::AddImm(k)),
                Op::Sub => Some(Op::SubImm(k)),
                Op::Mul => Some(Op::MulImm(k)),
                Op::Div if k != 0 => Some(Op::DivImm(k)),
                Op::Rem if k != 0 => Some(Op::RemImm(k)),
                _ => None,
            };
            if let Some(op) = fused {
                return Some((op, 2));
            }
        }
    }
    // comparison feeding a branch
    if let (cmp @ (Op::Lt | Op::Le | Op::Gt | Op::Ge), Some(Op::JumpIfFalse(t))) =
        (ops[i], ops.get(i + 1))
    {
        if !is_target(i + 1) {
            let op = match cmp {
                Op::Lt => Op::JumpIfNotLt(*t),
                Op::Le => Op::JumpIfNotLe(*t),
                Op::Gt => Op::JumpIfNotGt(*t),
                _ => Op::JumpIfNotGe(*t),
            };
            return Some((op, 2));
        }
    }
    None
}
