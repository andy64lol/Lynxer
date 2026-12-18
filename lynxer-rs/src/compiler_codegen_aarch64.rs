use std::collections::HashMap;

use crate::compiler_elf::write_elf64_executable;
use crate::compiler_ir::{IrModule, IrOp, IrValue};

pub struct CodegenResult {
    pub ok: bool,
    pub error: String,
}

fn emit32(c: &mut Vec<u8>, v: u32) {
    c.extend_from_slice(&v.to_le_bytes());
}
fn patch32(c: &mut [u8], pos: usize, v: u32) {
    c[pos..pos + 4].copy_from_slice(&v.to_le_bytes());
}
fn rd(r: i32) -> u32 {
    (r as u32) & 31
}
fn rn(r: i32) -> u32 {
    ((r as u32) & 31) << 5
}
fn rm(r: i32) -> u32 {
    ((r as u32) & 31) << 16
}
fn rt(r: i32) -> u32 {
    (r as u32) & 31
}

fn movz(d: i32, imm16: u16, hw: i32) -> u32 {
    0xD2800000u32 | (((hw as u32) & 3) << 21) | (((imm16 as u32) & 0xffff) << 5) | rd(d)
}
fn movk(d: i32, imm16: u16, hw: i32) -> u32 {
    0xF2800000u32 | (((hw as u32) & 3) << 21) | (((imm16 as u32) & 0xffff) << 5) | rd(d)
}
fn orr_mov(d: i32, n: i32) -> u32 {
    0xAA0003E0u32 | rm(n) | rd(d)
}
fn add_rr(d: i32, n: i32, m: i32) -> u32 {
    0x8B000000u32 | rm(m) | rn(n) | rd(d)
}
fn sub_rr(d: i32, n: i32, m: i32) -> u32 {
    0xCB000000u32 | rm(m) | rn(n) | rd(d)
}
fn add_imm(d: i32, n: i32, imm12: u32) -> u32 {
    0x91000000u32 | ((imm12 & 0xfff) << 10) | rn(n) | rd(d)
}
fn sub_imm(d: i32, n: i32, imm12: u32) -> u32 {
    0xD1000000u32 | ((imm12 & 0xfff) << 10) | rn(n) | rd(d)
}
fn mul_rr(d: i32, n: i32, m: i32) -> u32 {
    0x9B007C00u32 | rm(m) | rn(n) | rd(d)
}
fn sdiv_rr(d: i32, n: i32, m: i32) -> u32 {
    0x9AC00C00u32 | rm(m) | rn(n) | rd(d)
}
fn msub_rr(d: i32, n: i32, m: i32, a: i32) -> u32 {
    0x9B008000u32 | rm(m) | (((a as u32) & 31) << 10) | rn(n) | rd(d)
}
fn subs_rr(d: i32, n: i32, m: i32) -> u32 {
    0xEB000000u32 | rm(m) | rn(n) | rd(d)
}
fn cmp_rr(n: i32, m: i32) -> u32 {
    subs_rr(31, n, m)
}
fn cset(d: i32, cond: u32) -> u32 {
    let inv = (cond ^ 1) & 0xf;
    0x9A9F07E0u32 | (inv << 12) | rd(d)
}
fn b(imm26: i32) -> u32 {
    0x14000000u32 | ((imm26 as u32) & 0x03FFFFFFu32)
}
fn bl(imm26: i32) -> u32 {
    0x94000000u32 | ((imm26 as u32) & 0x03FFFFFFu32)
}
fn bcond(cond: u32, imm19: i32) -> u32 {
    0x54000000u32 | (((imm19 as u32) & 0x7FFFFu32) << 5) | (cond & 0xf)
}
fn ldr_uoff(t: i32, n: i32, imm12_scaled: u32) -> u32 {
    0xF9400000u32 | ((imm12_scaled & 0xfff) << 10) | rn(n) | rt(t)
}
fn str_uoff(t: i32, n: i32, imm12_scaled: u32) -> u32 {
    0xF9000000u32 | ((imm12_scaled & 0xfff) << 10) | rn(n) | rt(t)
}
fn ret_instr() -> u32 {
    0xD65F03C0u32
}
fn svc0() -> u32 {
    0xD4000001u32
}
fn adr(d: i32, imm: i32) -> u32 {
    let immlo = (imm as u32) & 3;
    let immhi = ((imm as u32) >> 2) & 0x7ffff;
    0x10000000u32 | (immlo << 29) | (immhi << 5) | rd(d)
}

fn emit_mov_imm64(c: &mut Vec<u8>, d: i32, v: u64) {
    let mut first = true;
    for hw in 0..4i32 {
        let chunk = ((v >> (16 * hw)) & 0xffff) as u16;
        if first {
            emit32(c, movz(d, chunk, hw));
            first = false;
        } else if chunk != 0 {
            emit32(c, movk(d, chunk, hw));
        }
    }
    if first {
        emit32(c, movz(d, 0, 0));
    }
}

#[derive(Clone)]
struct Fixup {
    pos: usize,
    target: String,
    kind: u8,
} // 0=BR26 1=BL26 2=BCOND19 3=ADR

#[derive(Clone, Debug)]
struct RegAlloc {
    home: HashMap<i32, i32>,
    spill: HashMap<i32, i32>,
    used_callee_saved: Vec<i32>,
    spill_base: i32,
    frame_bytes: i32,
}
const K_POOL: [i32; 10] = [19, 20, 21, 22, 23, 24, 25, 26, 27, 28];

fn allocate_regs(f: &crate::compiler_ir::IrFunction) -> RegAlloc {
    let mut vregs: Vec<i32> = (0..(f.params.len() as i32)).collect();
    for b in &f.blocks {
        for ins in &b.instructions {
            if let Some(d) = ins.dst {
                vregs.push(d);
            }
        }
    }
    vregs.sort();
    vregs.dedup();
    let mut a = RegAlloc {
        home: HashMap::new(),
        spill: HashMap::new(),
        used_callee_saved: Vec::new(),
        spill_base: 0,
        frame_bytes: 0,
    };
    let mut next_phys = 0usize;
    let mut spill_index = 0i32;
    for v in vregs {
        if next_phys < K_POOL.len() {
            let p = K_POOL[next_phys];
            a.home.insert(v, p);
            a.used_callee_saved.push(p);
            next_phys += 1;
        } else {
            a.home.insert(v, -1);
            a.spill.insert(v, spill_index * 8);
            spill_index += 1;
        }
    }
    a.used_callee_saved.sort();
    a.used_callee_saved.dedup();
    a.spill_base = spill_index * 8;
    let save_area = (a.used_callee_saved.len() as i32) * 8;
    let total = a.spill_base + save_area + 8 /*LR*/ + 32;
    a.frame_bytes = ((total + 15) & !15).max(16);
    a
}
fn slot_off(a: &RegAlloc, vreg: i32) -> i32 {
    a.spill.get(&vreg).copied().unwrap_or(0)
}

fn emit_store_reg_to_stack_slot(c: &mut Vec<u8>, src: i32, off: i32) {
    if (0..=32760).contains(&off) && off % 8 == 0 {
        emit32(c, str_uoff(src, 31, (off / 8) as u32));
    } else {
        emit_mov_imm64(c, 10, off as i64 as u64);
        emit32(c, add_rr(10, 31, 10));
        emit32(c, str_uoff(src, 10, 0));
    }
}
fn emit_load_reg_from_stack_slot(c: &mut Vec<u8>, dst: i32, off: i32) {
    if (0..=32760).contains(&off) && off % 8 == 0 {
        emit32(c, ldr_uoff(dst, 31, (off / 8) as u32));
    } else {
        emit_mov_imm64(c, 10, off as i64 as u64);
        emit32(c, add_rr(10, 31, 10));
        emit32(c, ldr_uoff(dst, 10, 0));
    }
}
fn load_vreg(c: &mut Vec<u8>, a: &RegAlloc, vreg: i32, dst: i32) {
    if let Some(&p) = a.home.get(&vreg) {
        if p >= 0 {
            emit32(c, orr_mov(dst, p));
            return;
        }
    }
    let off = slot_off(a, vreg);
    emit_load_reg_from_stack_slot(c, dst, off);
}
fn store_vreg(c: &mut Vec<u8>, a: &RegAlloc, vreg: i32, src: i32) {
    if let Some(&p) = a.home.get(&vreg) {
        if p >= 0 {
            emit32(c, orr_mov(p, src));
            return;
        }
    }
    let off = slot_off(a, vreg);
    emit_store_reg_to_stack_slot(c, src, off);
}

pub fn emit_aarch64_elf(module: &IrModule, output_path: &str) -> CodegenResult {
    let mut rodata: Vec<u8> = Vec::new();
    let mut string_offsets: Vec<u64> = Vec::new();
    for s in &module.strings {
        while !rodata.len().is_multiple_of(8) {
            rodata.push(0);
        }
        string_offsets.push(rodata.len() as u64);
        let len = s.len() as u64;
        rodata.extend_from_slice(&len.to_le_bytes());
        rodata.extend_from_slice(s.as_bytes());
        rodata.push(0);
    }
    while !rodata.len().is_multiple_of(8) {
        rodata.push(0);
    }
    let newline_offset = rodata.len() as u64;
    let len: u64 = 1;
    rodata.extend_from_slice(&len.to_le_bytes());
    rodata.push(b'\n');
    rodata.push(0);

    let mut code: Vec<u8> = Vec::new();
    let mut labels: HashMap<String, usize> = HashMap::new();
    let mut fixups: Vec<Fixup> = Vec::new();
    let bind = |name: &str, code: &Vec<u8>, labels: &mut HashMap<String, usize>| {
        labels.insert(name.to_string(), code.len());
    };

    // _start
    bind("_start", &code, &mut labels);
    fixups.push(Fixup {
        pos: code.len(),
        target: "fn.main".into(),
        kind: 1,
    });
    emit32(&mut code, bl(0));
    emit_mov_imm64(&mut code, 8, 93);
    emit_mov_imm64(&mut code, 0, 0);
    emit32(&mut code, svc0());

    for f in &module.functions {
        bind(&format!("fn.{}", f.name), &code, &mut labels);
        let a = allocate_regs(f);
        if a.frame_bytes > 0 {
            if a.frame_bytes <= 4095 {
                emit32(&mut code, sub_imm(31, 31, a.frame_bytes as u32));
            } else {
                emit_mov_imm64(&mut code, 9, a.frame_bytes as u64);
                emit32(&mut code, sub_rr(31, 31, 9));
            }
        }
        let mut save_off = a.spill_base;
        for &reg in &a.used_callee_saved {
            emit_store_reg_to_stack_slot(&mut code, reg, save_off);
            save_off += 8;
        }
        let lr_off = save_off;
        emit_store_reg_to_stack_slot(&mut code, 30, lr_off);
        for pi in 0..f.params.len().min(8) {
            store_vreg(&mut code, &a, pi as i32, pi as i32);
        }

        let mut block_pos: HashMap<String, usize> = HashMap::new();
        let mut block_fixups: Vec<(usize, String, bool, u32)> = Vec::new(); // (pos,label,is_cond,cond)
        for block in &f.blocks {
            block_pos.insert(block.label.clone(), code.len());
            for ins in &block.instructions {
                match ins.op {
                    IrOp::ConstStr => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        if ins.string_index < 0
                            || (ins.string_index as usize) >= string_offsets.len()
                        {
                            continue;
                        }
                        let adrp_pos = code.len();
                        emit32(&mut code, adr(9, 0));
                        fixups.push(Fixup {
                            pos: adrp_pos,
                            target: format!(
                                "__rodata__:{}",
                                string_offsets[ins.string_index as usize]
                            ),
                            kind: 3,
                        });
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::ConstI64 => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        let v = match ins.args.first() {
                            Some(IrValue::ImmI64(v)) => *v as u64,
                            _ => 0,
                        };
                        emit_mov_imm64(&mut code, 9, v);
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::ConstBool => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        let v = match ins.args.first() {
                            Some(IrValue::ImmBool(v))
                                if *v => {
                                    1u64
                                }
                            _ => 0,
                        };
                        emit_mov_imm64(&mut code, 9, v);
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::Move => {
                        let (Some(dst), Some(srcv)) = (ins.dst, ins.args.first()) else {
                            continue;
                        };
                        match srcv {
                            IrValue::Reg(r) => load_vreg(&mut code, &a, *r, 9),
                            IrValue::ImmI64(v) => emit_mov_imm64(&mut code, 9, *v as u64),
                            _ => emit_mov_imm64(&mut code, 9, 0),
                        }
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::Add | IrOp::Sub | IrOp::Mul | IrOp::Div | IrOp::Mod => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        match ins.args.get(1) {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r, 10),
                            Some(IrValue::ImmI64(v)) => emit_mov_imm64(&mut code, 10, *v as u64),
                            _ => emit_mov_imm64(&mut code, 10, 0),
                        }
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r, 9),
                            Some(IrValue::ImmI64(v)) => emit_mov_imm64(&mut code, 9, *v as u64),
                            _ => emit_mov_imm64(&mut code, 9, 0),
                        }
                        match ins.op {
                            IrOp::Add => emit32(&mut code, add_rr(9, 9, 10)),
                            IrOp::Sub => emit32(&mut code, sub_rr(9, 9, 10)),
                            IrOp::Mul => emit32(&mut code, mul_rr(9, 9, 10)),
                            IrOp::Div => emit32(&mut code, sdiv_rr(9, 9, 10)),
                            _ => {
                                emit32(&mut code, sdiv_rr(11, 9, 10));
                                emit32(&mut code, msub_rr(9, 11, 10, 9));
                            }
                        }
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::Neg => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r, 9),
                            Some(IrValue::ImmI64(v)) => emit_mov_imm64(&mut code, 9, *v as u64),
                            _ => emit_mov_imm64(&mut code, 9, 0),
                        }
                        emit32(&mut code, sub_rr(9, 31, 9));
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::CmpEq
                    | IrOp::CmpNe
                    | IrOp::CmpLt
                    | IrOp::CmpLe
                    | IrOp::CmpGt
                    | IrOp::CmpGe => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        match ins.args.get(1) {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r, 10),
                            Some(IrValue::ImmI64(v)) => emit_mov_imm64(&mut code, 10, *v as u64),
                            _ => emit_mov_imm64(&mut code, 10, 0),
                        }
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r, 9),
                            Some(IrValue::ImmI64(v)) => emit_mov_imm64(&mut code, 9, *v as u64),
                            _ => emit_mov_imm64(&mut code, 9, 0),
                        }
                        emit32(&mut code, cmp_rr(9, 10));
                        let cond = match ins.op {
                            IrOp::CmpNe => 1,
                            IrOp::CmpLt => 11,
                            IrOp::CmpLe => 13,
                            IrOp::CmpGt => 12,
                            IrOp::CmpGe => 10,
                            _ => 0,
                        };
                        emit32(&mut code, cset(9, cond));
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::Call => {
                        if (ins.symbol == "lynx_rt_print_i64" || ins.symbol == "lynx_rt_print_bool")
                            && ins.args.len() == 1
                        {
                            if let IrValue::Reg(reg) = ins.args[0] {
                                load_vreg(&mut code, &a, reg, 9);
                                let scratch_end = a.frame_bytes - 1;
                                if (0..=4095).contains(&scratch_end) {
                                    emit32(&mut code, add_imm(12, 31, scratch_end as u32));
                                } else {
                                    emit_mov_imm64(&mut code, 12, scratch_end as u64);
                                    emit32(&mut code, add_rr(12, 31, 12));
                                }
                                emit32(&mut code, orr_mov(14, 12));
                                emit_mov_imm64(&mut code, 15, 0);
                                emit32(&mut code, cmp_rr(9, 31));
                                emit32(&mut code, bcond(10, 3)); // b.ge skip
                                emit32(&mut code, sub_rr(9, 31, 9));
                                emit_mov_imm64(&mut code, 15, 1);
                                let loop_pos = code.len();
                                emit_mov_imm64(&mut code, 10, 10);
                                emit32(&mut code, sdiv_rr(11, 9, 10));
                                emit32(&mut code, msub_rr(13, 11, 10, 9));
                                emit32(&mut code, add_imm(13, 13, b'0' as u32));
                                emit32(&mut code, 0x3900018Du32 | (12u32 << 5)); // strb w13,[x12]
                                emit32(&mut code, sub_imm(12, 12, 1));
                                emit32(&mut code, orr_mov(9, 11));
                                emit32(&mut code, cmp_rr(9, 31));
                                let rel = ((loop_pos as i64 - code.len() as i64) / 4) as i32;
                                emit32(&mut code, bcond(1, rel)); // b.ne
                                emit32(&mut code, cmp_rr(15, 31));
                                emit32(&mut code, bcond(0, 4));
                                emit_mov_imm64(&mut code, 13, b'-' as u64);
                                emit32(&mut code, 0x3900018Du32 | (12u32 << 5));
                                emit32(&mut code, sub_imm(12, 12, 1));
                                emit32(&mut code, add_imm(1, 12, 1));
                                emit32(&mut code, sub_rr(2, 14, 12));
                                emit_mov_imm64(&mut code, 8, 64);
                                emit_mov_imm64(&mut code, 0, 1);
                                emit32(&mut code, svc0());
                            }
                        } else if ins.symbol == "lynx_rt_print_value" && ins.args.len() == 1 {
                            if let IrValue::Reg(reg) = ins.args[0] {
                                load_vreg(&mut code, &a, reg, 1);
                                emit32(&mut code, ldr_uoff(2, 1, 0));
                                emit32(&mut code, add_imm(1, 1, 8));
                                emit_mov_imm64(&mut code, 8, 64);
                                emit_mov_imm64(&mut code, 0, 1);
                                emit32(&mut code, svc0());
                            }
                        } else if ins.symbol == "lynx_rt_print_newline" {
                            let adrp_pos = code.len();
                            emit32(&mut code, adr(1, 0));
                            fixups.push(Fixup {
                                pos: adrp_pos,
                                target: format!("__rodata__:{}", newline_offset),
                                kind: 3,
                            });
                            emit32(&mut code, add_imm(1, 1, 8));
                            emit_mov_imm64(&mut code, 2, 1);
                            emit_mov_imm64(&mut code, 8, 64);
                            emit_mov_imm64(&mut code, 0, 1);
                            emit32(&mut code, svc0());
                        } else {
                            for (ai, arg) in ins.args.iter().enumerate().take(8) {
                                match arg {
                                    IrValue::Reg(r) => load_vreg(&mut code, &a, *r, ai as i32),
                                    IrValue::ImmI64(v) => {
                                        emit_mov_imm64(&mut code, ai as i32, *v as u64)
                                    }
                                    IrValue::ImmBool(b) => {
                                        emit_mov_imm64(&mut code, ai as i32, if *b { 1 } else { 0 })
                                    }
                                    _ => emit_mov_imm64(&mut code, ai as i32, 0),
                                }
                            }
                            fixups.push(Fixup {
                                pos: code.len(),
                                target: format!("fn.{}", ins.symbol),
                                kind: 1,
                            });
                            emit32(&mut code, bl(0));
                            if let Some(dst) = ins.dst {
                                store_vreg(&mut code, &a, dst, 0);
                            }
                        }
                    }
                    IrOp::Ret => {
                        if let Some(v) = ins.args.first() {
                            match v {
                                IrValue::Reg(r) => load_vreg(&mut code, &a, *r, 0),
                                IrValue::ImmI64(v) => emit_mov_imm64(&mut code, 0, *v as u64),
                                IrValue::ImmBool(b) => {
                                    emit_mov_imm64(&mut code, 0, if *b { 1 } else { 0 })
                                }
                                _ => {}
                            }
                        }
                        let mut so = a.spill_base;
                        for &reg in &a.used_callee_saved {
                            emit_load_reg_from_stack_slot(&mut code, reg, so);
                            so += 8;
                        }
                        emit_load_reg_from_stack_slot(&mut code, 30, lr_off);
                        if a.frame_bytes > 0 {
                            if a.frame_bytes <= 4095 {
                                emit32(&mut code, add_imm(31, 31, a.frame_bytes as u32));
                            } else {
                                emit_mov_imm64(&mut code, 9, a.frame_bytes as u64);
                                emit32(&mut code, add_rr(31, 31, 9));
                            }
                        }
                        emit32(&mut code, ret_instr());
                    }
                    IrOp::Br => {
                        block_fixups.push((code.len(), ins.label.clone(), false, 0));
                        emit32(&mut code, b(0));
                    }
                    IrOp::CBr => {
                        if let Some(arg) = ins.args.first() {
                            match arg {
                                IrValue::Reg(r) => load_vreg(&mut code, &a, *r, 9),
                                IrValue::ImmBool(b) => {
                                    emit_mov_imm64(&mut code, 9, if *b { 1 } else { 0 })
                                }
                                _ => emit_mov_imm64(&mut code, 9, 0),
                            }
                        } else {
                            emit_mov_imm64(&mut code, 9, 0);
                        }
                        emit32(&mut code, cmp_rr(9, 31));
                        block_fixups.push((code.len(), ins.label.clone(), true, 1));
                        emit32(&mut code, bcond(1, 0));
                        block_fixups.push((code.len(), ins.label_false.clone(), false, 0));
                        emit32(&mut code, b(0));
                    }
                    _ => {}
                }
            }
        }
        for (pos, label, is_cond, cond) in &block_fixups {
            if let Some(&target) = block_pos.get(label) {
                let rel = ((target as i64 - *pos as i64) / 4) as i32;
                if *is_cond {
                    let ins = bcond(*cond, rel);
                    patch32(&mut code, *pos, ins);
                } else {
                    let ins = b(rel);
                    patch32(&mut code, *pos, ins);
                }
            }
        }
        // fallback epilogue
        if code.len() < 4 || code[code.len() - 4..] != ret_instr().to_le_bytes() {
            let mut so = a.spill_base;
            for &reg in &a.used_callee_saved {
                emit_load_reg_from_stack_slot(&mut code, reg, so);
                so += 8;
            }
            emit_load_reg_from_stack_slot(&mut code, 30, lr_off);
            if a.frame_bytes > 0 {
                if a.frame_bytes <= 4095 {
                    emit32(&mut code, add_imm(31, 31, a.frame_bytes as u32));
                } else {
                    emit_mov_imm64(&mut code, 9, a.frame_bytes as u64);
                    emit32(&mut code, add_rr(31, 31, 9));
                }
            }
            emit32(&mut code, ret_instr());
        }
    }

    if !labels.contains_key("fn.main") {
        bind("fn.main", &code, &mut labels);
        emit32(&mut code, ret_instr());
    }

    let ehsize: u64 = 64;
    let phentsize: u64 = 56;
    let phnum: u64 = 1;
    let headers_size = ehsize + phentsize * phnum;
    let align_up = |v: u64, a: u64| (v + a - 1) & !(a - 1);
    let code_file_off = align_up(headers_size, 16);
    let rodata_file_off = align_up(code_file_off + code.len() as u64, 16);
    let base = 0x400000u64;
    let code_addr = base + code_file_off;
    let rodata_addr = base + rodata_file_off;
    for fx in &fixups {
        if let Some(off_str) = fx.target.strip_prefix("__rodata__:") {
            if let Ok(off) = off_str.parse::<u64>() {
                let target = rodata_addr + off;
                let pc = code_addr + fx.pos as u64;
                let delta = target as i64 - pc as i64;
                if fx.kind == 3 {
                    let orig = u32::from_le_bytes(code[fx.pos..fx.pos + 4].try_into().unwrap());
                    let rdreg = orig & 0x1f;
                    let immlo = ((delta as u32) & 0x3) << 29;
                    let immhi = (((delta as u32) >> 2) & 0x7ffff) << 5;
                    let ins = 0x10000000u32 | immlo | immhi | rdreg;
                    patch32(&mut code, fx.pos, ins);
                }
            }
        } else if let Some(&target_pc) = labels.get(&fx.target) {
            let target = code_addr + target_pc as u64;
            let pc = code_addr + fx.pos as u64;
            let delta = ((target as i64 - pc as i64) / 4) as i32;
            if fx.kind == 1 {
                patch32(&mut code, fx.pos, bl(delta));
            } else if fx.kind == 0 {
                patch32(&mut code, fx.pos, b(delta));
            } else if fx.kind == 2 {
                let orig = u32::from_le_bytes(code[fx.pos..fx.pos + 4].try_into().unwrap());
                let cond = orig & 0xf;
                patch32(&mut code, fx.pos, bcond(cond, delta));
            }
        }
    }

    let entry = labels.get("_start").copied().unwrap_or(0) as u64;
    let wr = write_elf64_executable(output_path, 183, &code, entry, &rodata);
    if !wr.ok {
        return CodegenResult {
            ok: false,
            error: wr.error,
        };
    }
    CodegenResult {
        ok: true,
        error: String::new(),
    }
}
