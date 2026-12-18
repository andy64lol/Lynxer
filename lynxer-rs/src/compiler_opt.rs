use std::collections::{HashMap, HashSet};

use crate::compiler_ir::{IrInstr, IrModule, IrOp, IrType, IrValue};

#[derive(Debug, Default, Clone, Copy)]
pub struct IrOptStats {
    pub const_folded: i32,
    pub dead_instructions_removed: i32,
    pub blocks_simplified: i32,
}

#[derive(Debug, Clone, Copy)]
struct ConstVal {
    ty: IrType,
    i64: i64,
    f64: f64,
    b: bool,
}

fn is_pure(op: IrOp) -> bool {
    matches!(
        op,
        IrOp::ConstI64
            | IrOp::ConstF64
            | IrOp::ConstBool
            | IrOp::ConstStr
            | IrOp::Move
            | IrOp::Add
            | IrOp::Sub
            | IrOp::Mul
            | IrOp::Div
            | IrOp::Mod
            | IrOp::Neg
            | IrOp::CmpEq
            | IrOp::CmpNe
            | IrOp::CmpLt
            | IrOp::CmpLe
            | IrOp::CmpGt
            | IrOp::CmpGe
    )
}

fn get_const(env: &HashMap<i32, ConstVal>, v: &IrValue) -> Option<ConstVal> {
    match v {
        IrValue::ImmI64(n) => Some(ConstVal {
            ty: IrType::I64,
            i64: *n,
            f64: 0.0,
            b: false,
        }),
        IrValue::ImmF64(n) => Some(ConstVal {
            ty: IrType::F64,
            i64: 0,
            f64: *n,
            b: false,
        }),
        IrValue::ImmBool(n) => Some(ConstVal {
            ty: IrType::Bool,
            i64: 0,
            f64: 0.0,
            b: *n,
        }),
        IrValue::Reg(r) => env.get(r).copied(),
        IrValue::Null => None,
    }
}

fn set_i64(ins: &mut IrInstr, v: i64) {
    ins.op = IrOp::ConstI64;
    ins.args = vec![IrValue::ImmI64(v)];
    ins.ty = IrType::I64;
    ins.symbol.clear();
    ins.label.clear();
    ins.label_false.clear();
}
fn set_bool(ins: &mut IrInstr, v: bool) {
    ins.op = IrOp::ConstBool;
    ins.args = vec![IrValue::ImmBool(v)];
    ins.ty = IrType::Bool;
    ins.symbol.clear();
    ins.label.clear();
    ins.label_false.clear();
}
fn set_f64(ins: &mut IrInstr, v: f64) {
    ins.op = IrOp::ConstF64;
    ins.args = vec![IrValue::ImmF64(v)];
    ins.ty = IrType::F64;
    ins.symbol.clear();
    ins.label.clear();
    ins.label_false.clear();
}

fn fold(ins: &mut IrInstr, env: &HashMap<i32, ConstVal>, stats: &mut IrOptStats) {
    if ins.op == IrOp::Move && ins.args.len() == 1 {
        if let Some(a) = get_const(env, &ins.args[0]) {
            match a.ty {
                IrType::I64 => {
                    set_i64(ins, a.i64);
                    stats.const_folded += 1;
                }
                IrType::Bool => {
                    set_bool(ins, a.b);
                    stats.const_folded += 1;
                }
                IrType::F64 => {
                    set_f64(ins, a.f64);
                    stats.const_folded += 1;
                }
                _ => {}
            }
        }
        return;
    }
    if ins.op == IrOp::Neg && ins.args.len() == 1 {
        if let Some(a) = get_const(env, &ins.args[0]) {
            match a.ty {
                IrType::I64 => {
                    set_i64(ins, -a.i64);
                    stats.const_folded += 1;
                }
                IrType::F64 => {
                    set_f64(ins, -a.f64);
                    stats.const_folded += 1;
                }
                _ => {}
            }
        }
        return;
    }
    if ins.args.len() == 2 {
        let (Some(a), Some(b)) = (get_const(env, &ins.args[0]), get_const(env, &ins.args[1]))
        else {
            return;
        };
        if a.ty == IrType::I64 && b.ty == IrType::I64 {
            match ins.op {
                IrOp::Add => {
                    set_i64(ins, a.i64 + b.i64);
                    stats.const_folded += 1;
                }
                IrOp::Sub => {
                    set_i64(ins, a.i64 - b.i64);
                    stats.const_folded += 1;
                }
                IrOp::Mul => {
                    set_i64(ins, a.i64 * b.i64);
                    stats.const_folded += 1;
                }
                IrOp::Div => {
                    if b.i64 != 0 {
                        set_i64(ins, a.i64 / b.i64);
                        stats.const_folded += 1;
                    }
                }
                IrOp::Mod => {
                    if b.i64 != 0 {
                        set_i64(ins, a.i64 % b.i64);
                        stats.const_folded += 1;
                    }
                }
                IrOp::CmpEq => {
                    set_bool(ins, a.i64 == b.i64);
                    stats.const_folded += 1;
                }
                IrOp::CmpNe => {
                    set_bool(ins, a.i64 != b.i64);
                    stats.const_folded += 1;
                }
                IrOp::CmpLt => {
                    set_bool(ins, a.i64 < b.i64);
                    stats.const_folded += 1;
                }
                IrOp::CmpLe => {
                    set_bool(ins, a.i64 <= b.i64);
                    stats.const_folded += 1;
                }
                IrOp::CmpGt => {
                    set_bool(ins, a.i64 > b.i64);
                    stats.const_folded += 1;
                }
                IrOp::CmpGe => {
                    set_bool(ins, a.i64 >= b.i64);
                    stats.const_folded += 1;
                }
                _ => {}
            }
        } else if a.ty == IrType::Bool && b.ty == IrType::Bool {
            match ins.op {
                IrOp::CmpEq => {
                    set_bool(ins, a.b == b.b);
                    stats.const_folded += 1;
                }
                IrOp::CmpNe => {
                    set_bool(ins, a.b != b.b);
                    stats.const_folded += 1;
                }
                _ => {}
            }
        }
    }
}

fn simplify_blocks(f: &mut crate::compiler_ir::IrFunction, stats: &mut IrOptStats) {
    for b in &mut f.blocks {
        let mut terminated = false;
        let mut kept = Vec::with_capacity(b.instructions.len());
        for ins in b.instructions.drain(..) {
            if terminated {
                stats.blocks_simplified += 1;
                continue;
            }
            let is_term = matches!(ins.op, IrOp::Ret | IrOp::Br | IrOp::CBr);
            kept.push(ins);
            if is_term {
                terminated = true;
            }
        }
        b.instructions = kept;
    }
    for b in &mut f.blocks {
        if let Some(last) = b.instructions.last_mut() {
            if last.op == IrOp::CBr && last.args.len() == 1 {
                if let IrValue::ImmBool(v) = last.args[0] {
                    let target = if v {
                        last.label.clone()
                    } else {
                        last.label_false.clone()
                    };
                    *last = IrInstr::simple(IrOp::Br);
                    last.label = target;
                    stats.blocks_simplified += 1;
                }
            }
        }
    }
    // remove unreachable
    if f.blocks.len() > 1 {
        let mut referenced: HashSet<String> = HashSet::new();
        for b in &f.blocks {
            for ins in &b.instructions {
                if matches!(ins.op, IrOp::Br | IrOp::CBr) && !ins.label.is_empty() {
                    referenced.insert(ins.label.clone());
                }
                if ins.op == IrOp::CBr && !ins.label_false.is_empty() {
                    referenced.insert(ins.label_false.clone());
                }
            }
        }
        let mut kept = Vec::new();
        for (i, b) in f.blocks.drain(..).enumerate() {
            if i == 0 || referenced.contains(&b.label) {
                kept.push(b);
            } else {
                stats.blocks_simplified += 1;
            }
        }
        f.blocks = kept;
    }
}

pub fn optimize_ir_module(module: &mut IrModule) -> IrOptStats {
    let mut stats = IrOptStats::default();
    for f in &mut module.functions {
        // const fold
        for b in &mut f.blocks {
            let mut env: HashMap<i32, ConstVal> = HashMap::new();
            for ins in &mut b.instructions {
                fold(ins, &env, &mut stats);
                if let Some(dst) = ins.dst {
                    match ins.op {
                        IrOp::ConstI64 => {
                            if let Some(IrValue::ImmI64(v)) = ins.args.first() {
                                env.insert(
                                    dst,
                                    ConstVal {
                                        ty: IrType::I64,
                                        i64: *v,
                                        f64: 0.0,
                                        b: false,
                                    },
                                );
                            } else {
                                env.remove(&dst);
                            }
                        }
                        IrOp::ConstF64 => {
                            if let Some(IrValue::ImmF64(v)) = ins.args.first() {
                                env.insert(
                                    dst,
                                    ConstVal {
                                        ty: IrType::F64,
                                        i64: 0,
                                        f64: *v,
                                        b: false,
                                    },
                                );
                            } else {
                                env.remove(&dst);
                            }
                        }
                        IrOp::ConstBool => {
                            if let Some(IrValue::ImmBool(v)) = ins.args.first() {
                                env.insert(
                                    dst,
                                    ConstVal {
                                        ty: IrType::Bool,
                                        i64: 0,
                                        f64: 0.0,
                                        b: *v,
                                    },
                                );
                            } else {
                                env.remove(&dst);
                            }
                        }
                        _ => {
                            env.remove(&dst);
                        }
                    }
                }
            }
        }
        simplify_blocks(f, &mut stats);
        // DCE fixpoint
        let mut changed = true;
        while changed {
            changed = false;
            let mut used: HashSet<i32> = HashSet::new();
            for b in &f.blocks {
                for ins in &b.instructions {
                    for a in &ins.args {
                        if let IrValue::Reg(r) = a {
                            used.insert(*r);
                        }
                    }
                }
            }
            for b in &mut f.blocks {
                let mut kept = Vec::with_capacity(b.instructions.len());
                for ins in b.instructions.drain(..) {
                    if let Some(dst) = ins.dst {
                        if is_pure(ins.op) && !used.contains(&dst) {
                            stats.dead_instructions_removed += 1;
                            changed = true;
                            continue;
                        }
                    }
                    kept.push(ins);
                }
                b.instructions = kept;
            }
        }
        simplify_blocks(f, &mut stats);
    }
    stats
}
