use crate::compiler_ir::{IrModule, IrOp, IrValue};
use std::collections::HashMap;
use std::fs;

pub struct CodegenResult {
    pub ok: bool,
    pub error: String,
}
fn e32(c: &mut Vec<u8>, v: u32) {
    c.extend_from_slice(&v.to_le_bytes());
}
fn p32(c: &mut [u8], o: usize, v: u32) {
    c[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn p64(c: &mut [u8], o: usize, v: u64) {
    c[o..o + 8].copy_from_slice(&v.to_le_bytes());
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
fn ldr_reg(t: i32, n: i32) -> u32 {
    ldr_uoff(t, n, 0)
}
fn strb_imm(t: i32, n: i32, imm12: u32) -> u32 {
    0x39000000u32 | ((imm12 & 0xfff) << 10) | rn(n) | rt(t)
}
fn ret_instr() -> u32 {
    0xD65F03C0u32
}
fn blr(n: i32) -> u32 {
    0xD63F0000u32 | rn(n)
}
fn adr(d: i32, imm: i32) -> u32 {
    let immlo = (imm as u32) & 3;
    let immhi = ((imm as u32) >> 2) & 0x7ffff;
    0x10000000u32 | (immlo << 29) | (immhi << 5) | rd(d)
}
fn emit_mov_imm64(c: &mut Vec<u8>, d: i32, v: u64) {
    for hw in 0..4i32 {
        let chunk = ((v >> (16 * hw)) & 0xffff) as u16;
        if hw == 0 {
            e32(c, movz(d, chunk, hw));
        } else {
            e32(c, movk(d, chunk, hw));
        }
    }
}

#[derive(Clone)]
struct Fixup {
    pos: usize,
    target: String,
    kind: u8,
} // 0=BR26 1=BL26 2=BCOND19 3=ADR 4=ABS64
#[derive(Clone, Debug)]
struct RegAlloc {
    home: HashMap<i32, i32>,
    spill: HashMap<i32, i32>,
    used: Vec<i32>,
    spill_base: i32,
    frame_bytes: i32,
}
const K_POOL: [i32; 10] = [19, 20, 21, 22, 23, 24, 25, 26, 27, 28];
fn alloc_regs(f: &crate::compiler_ir::IrFunction) -> RegAlloc {
    let mut vregs: Vec<i32> = (0..f.params.len() as i32).collect();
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
        used: Vec::new(),
        spill_base: 0,
        frame_bytes: 0,
    };
    let mut np = 0usize;
    let mut si = 0i32;
    for v in vregs {
        if np < K_POOL.len() {
            let p = K_POOL[np];
            a.home.insert(v, p);
            a.used.push(p);
            np += 1;
        } else {
            a.home.insert(v, -1);
            a.spill.insert(v, si * 8);
            si += 1;
        }
    }
    a.used.sort();
    a.used.dedup();
    a.spill_base = si * 8;
    let save_area = (a.used.len() as i32) * 8;
    let total = a.spill_base + save_area + 8 + 96;
    a.frame_bytes = ((total + 15) & !15).max(16);
    a
}
fn slot_off(a: &RegAlloc, v: i32) -> i32 {
    a.spill.get(&v).copied().unwrap_or(0)
}
fn store_slot(c: &mut Vec<u8>, src: i32, off: i32) {
    if (0..=32760).contains(&off) && off % 8 == 0 {
        e32(c, str_uoff(src, 31, (off / 8) as u32));
    } else {
        emit_mov_imm64(c, 10, off as i64 as u64);
        e32(c, add_rr(10, 31, 10));
        e32(c, str_uoff(src, 10, 0));
    }
}
fn load_slot(c: &mut Vec<u8>, dst: i32, off: i32) {
    if (0..=32760).contains(&off) && off % 8 == 0 {
        e32(c, ldr_uoff(dst, 31, (off / 8) as u32));
    } else {
        emit_mov_imm64(c, 10, off as i64 as u64);
        e32(c, add_rr(10, 31, 10));
        e32(c, ldr_uoff(dst, 10, 0));
    }
}
fn load_vreg(c: &mut Vec<u8>, a: &RegAlloc, v: i32, d: i32) {
    if let Some(&p) = a.home.get(&v) {
        if p >= 0 {
            e32(c, orr_mov(d, p));
            return;
        }
    }
    load_slot(c, d, slot_off(a, v));
}
fn store_vreg(c: &mut Vec<u8>, a: &RegAlloc, v: i32, s: i32) {
    if let Some(&p) = a.home.get(&v) {
        if p >= 0 {
            e32(c, orr_mov(p, s));
            return;
        }
    }
    store_slot(c, s, slot_off(a, v));
}
fn emit_call_import(c: &mut Vec<u8>, fixups: &mut Vec<Fixup>, name: &str) {
    let pos = c.len();
    emit_mov_imm64(c, 16, 0);
    fixups.push(Fixup {
        pos,
        target: format!("__imp64__:{}", name),
        kind: 4,
    });
    e32(c, ldr_reg(16, 16));
    e32(c, blr(16));
}
fn align_up(v: u64, a: u64) -> u64 {
    (v + a - 1) & !(a - 1)
}

pub fn emit_win_aarch64_pe(module: &IrModule, output_path: &str) -> CodegenResult {
    let mut rodata: Vec<u8> = Vec::new();
    let mut string_offsets: Vec<u64> = Vec::new();
    for s in &module.strings {
        while !rodata.len().is_multiple_of(8) {
            rodata.push(0);
        }
        string_offsets.push(rodata.len() as u64);
        rodata.extend_from_slice(&(s.len() as u64).to_le_bytes());
        rodata.extend_from_slice(s.as_bytes());
        rodata.push(0);
    }
    while !rodata.len().is_multiple_of(8) {
        rodata.push(0);
    }
    let newline_offset = rodata.len() as u64;
    rodata.extend_from_slice(&1u64.to_le_bytes());
    rodata.push(b'\n');
    rodata.push(0);

    let mut code: Vec<u8> = Vec::new();
    let mut labels: HashMap<String, usize> = HashMap::new();
    let mut fixups: Vec<Fixup> = Vec::new();
    let bind = |name: &str, code: &Vec<u8>, labels: &mut HashMap<String, usize>| {
        labels.insert(name.to_string(), code.len());
    };
    bind("_start", &code, &mut labels);
    fixups.push(Fixup {
        pos: code.len(),
        target: "fn.main".into(),
        kind: 1,
    });
    e32(&mut code, bl(0));
    emit_mov_imm64(&mut code, 0, 0);
    emit_call_import(&mut code, &mut fixups, "ExitProcess");
    e32(&mut code, ret_instr());

    for f in &module.functions {
        bind(&format!("fn.{}", f.name), &code, &mut labels);
        let a = alloc_regs(f);
        if a.frame_bytes > 0 {
            if a.frame_bytes <= 4095 {
                e32(&mut code, sub_imm(31, 31, a.frame_bytes as u32));
            } else {
                emit_mov_imm64(&mut code, 9, a.frame_bytes as u64);
                e32(&mut code, sub_rr(31, 31, 9));
            }
        }
        let mut save_off = a.spill_base;
        for &reg in &a.used {
            store_slot(&mut code, reg, save_off);
            save_off += 8;
        }
        let lr_off = save_off;
        store_slot(&mut code, 30, lr_off);
        for pi in 0..f.params.len().min(8) {
            store_vreg(&mut code, &a, pi as i32, pi as i32);
        }
        let mut block_pos: HashMap<String, usize> = HashMap::new();
        let mut bfix: Vec<(usize, String, bool, u32)> = Vec::new();
        for block in &f.blocks {
            block_pos.insert(block.label.clone(), code.len());
            for ins in &block.instructions {
                match ins.op {
                    IrOp::ConstStr => {
                        let Some(dst) = ins.dst else { continue };
                        if ins.string_index < 0
                            || (ins.string_index as usize) >= string_offsets.len()
                        {
                            continue;
                        }
                        let p = code.len();
                        e32(&mut code, adr(9, 0));
                        fixups.push(Fixup {
                            pos: p,
                            target: format!(
                                "__rodata__:{}",
                                string_offsets[ins.string_index as usize]
                            ),
                            kind: 3,
                        });
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::ConstI64 => {
                        let Some(dst) = ins.dst else { continue };
                        let v = match ins.args.first() {
                            Some(IrValue::ImmI64(v)) => *v as u64,
                            _ => 0,
                        };
                        emit_mov_imm64(&mut code, 9, v);
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::ConstBool => {
                        let Some(dst) = ins.dst else { continue };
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
                        let Some(dst) = ins.dst else { continue };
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
                            IrOp::Add => e32(&mut code, add_rr(9, 9, 10)),
                            IrOp::Sub => e32(&mut code, sub_rr(9, 9, 10)),
                            IrOp::Mul => e32(&mut code, mul_rr(9, 9, 10)),
                            IrOp::Div => e32(&mut code, sdiv_rr(9, 9, 10)),
                            _ => {
                                e32(&mut code, sdiv_rr(11, 9, 10));
                                e32(&mut code, msub_rr(9, 11, 10, 9));
                            }
                        }
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::Neg => {
                        let Some(dst) = ins.dst else { continue };
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r, 9),
                            Some(IrValue::ImmI64(v)) => emit_mov_imm64(&mut code, 9, *v as u64),
                            _ => {}
                        }
                        e32(&mut code, sub_rr(9, 31, 9));
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::CmpEq
                    | IrOp::CmpNe
                    | IrOp::CmpLt
                    | IrOp::CmpLe
                    | IrOp::CmpGt
                    | IrOp::CmpGe => {
                        let Some(dst) = ins.dst else { continue };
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
                        e32(&mut code, cmp_rr(9, 10));
                        let cond = match ins.op {
                            IrOp::CmpNe => 1,
                            IrOp::CmpLt => 11,
                            IrOp::CmpLe => 13,
                            IrOp::CmpGt => 12,
                            IrOp::CmpGe => 10,
                            _ => 0,
                        };
                        e32(&mut code, cset(9, cond));
                        store_vreg(&mut code, &a, dst, 9);
                    }
                    IrOp::Call => {
                        if (ins.symbol == "lynx_rt_print_i64" || ins.symbol == "lynx_rt_print_bool")
                            && ins.args.len() == 1
                        {
                            if let IrValue::Reg(reg) = ins.args[0] {
                                load_vreg(&mut code, &a, reg, 9);
                                let temp_base = lr_off + 8;
                                let scratch_end = temp_base + 56;
                                e32(&mut code, add_imm(12, 31, scratch_end as u32));
                                e32(&mut code, orr_mov(14, 12));
                                emit_mov_imm64(&mut code, 15, 0);
                                e32(&mut code, cmp_rr(9, 31));
                                e32(&mut code, bcond(10, 3));
                                e32(&mut code, sub_rr(9, 31, 9));
                                emit_mov_imm64(&mut code, 15, 1);
                                let loop_pos = code.len();
                                emit_mov_imm64(&mut code, 10, 10);
                                e32(&mut code, sdiv_rr(11, 9, 10));
                                e32(&mut code, msub_rr(13, 11, 10, 9));
                                e32(&mut code, add_imm(13, 13, b'0' as u32));
                                e32(&mut code, strb_imm(13, 12, 0));
                                e32(&mut code, sub_imm(12, 12, 1));
                                e32(&mut code, orr_mov(9, 11));
                                e32(&mut code, cmp_rr(9, 31));
                                let rel = ((loop_pos as i64 - code.len() as i64) / 4) as i32;
                                e32(&mut code, bcond(1, rel));
                                e32(&mut code, cmp_rr(15, 31));
                                e32(&mut code, bcond(0, 4));
                                emit_mov_imm64(&mut code, 13, b'-' as u64);
                                e32(&mut code, strb_imm(13, 12, 0));
                                e32(&mut code, sub_imm(12, 12, 1));
                                e32(&mut code, add_imm(1, 12, 1));
                                e32(&mut code, sub_rr(2, 14, 12));
                                e32(&mut code, str_uoff(1, 31, (temp_base / 8) as u32));
                                e32(&mut code, str_uoff(2, 31, ((temp_base + 8) / 8) as u32));
                                emit_mov_imm64(&mut code, 0, (-11i64) as u64);
                                emit_call_import(&mut code, &mut fixups, "GetStdHandle");
                                e32(&mut code, orr_mov(9, 0));
                                e32(&mut code, ldr_uoff(1, 31, (temp_base / 8) as u32));
                                e32(&mut code, ldr_uoff(2, 31, ((temp_base + 8) / 8) as u32));
                                e32(&mut code, orr_mov(0, 9));
                                e32(&mut code, add_imm(3, 31, (temp_base + 16) as u32));
                                emit_mov_imm64(&mut code, 4, 0);
                                emit_call_import(&mut code, &mut fixups, "WriteFile");
                            }
                        } else if ins.symbol == "lynx_rt_print_value" && ins.args.len() == 1 {
                            if let IrValue::Reg(reg) = ins.args[0] {
                                let temp_base = lr_off + 8;
                                load_vreg(&mut code, &a, reg, 1);
                                e32(&mut code, ldr_uoff(2, 1, 0));
                                e32(&mut code, add_imm(1, 1, 8));
                                e32(&mut code, str_uoff(1, 31, (temp_base / 8) as u32));
                                e32(&mut code, str_uoff(2, 31, ((temp_base + 8) / 8) as u32));
                                emit_mov_imm64(&mut code, 0, (-11i64) as u64);
                                emit_call_import(&mut code, &mut fixups, "GetStdHandle");
                                e32(&mut code, orr_mov(9, 0));
                                e32(&mut code, ldr_uoff(1, 31, (temp_base / 8) as u32));
                                e32(&mut code, ldr_uoff(2, 31, ((temp_base + 8) / 8) as u32));
                                e32(&mut code, orr_mov(0, 9));
                                e32(&mut code, add_imm(3, 31, (temp_base + 16) as u32));
                                emit_mov_imm64(&mut code, 4, 0);
                                emit_call_import(&mut code, &mut fixups, "WriteFile");
                            }
                        } else if ins.symbol == "lynx_rt_print_newline" {
                            let temp_base = lr_off + 8;
                            let p = code.len();
                            e32(&mut code, adr(1, 0));
                            fixups.push(Fixup {
                                pos: p,
                                target: format!("__rodata__:{}", newline_offset),
                                kind: 3,
                            });
                            e32(&mut code, add_imm(1, 1, 8));
                            emit_mov_imm64(&mut code, 2, 1);
                            e32(&mut code, str_uoff(1, 31, (temp_base / 8) as u32));
                            e32(&mut code, str_uoff(2, 31, ((temp_base + 8) / 8) as u32));
                            emit_mov_imm64(&mut code, 0, (-11i64) as u64);
                            emit_call_import(&mut code, &mut fixups, "GetStdHandle");
                            e32(&mut code, orr_mov(9, 0));
                            e32(&mut code, ldr_uoff(1, 31, (temp_base / 8) as u32));
                            e32(&mut code, ldr_uoff(2, 31, ((temp_base + 8) / 8) as u32));
                            e32(&mut code, orr_mov(0, 9));
                            e32(&mut code, add_imm(3, 31, (temp_base + 16) as u32));
                            emit_mov_imm64(&mut code, 4, 0);
                            emit_call_import(&mut code, &mut fixups, "WriteFile");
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
                            e32(&mut code, bl(0));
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
                        for &reg in &a.used {
                            load_slot(&mut code, reg, so);
                            so += 8;
                        }
                        load_slot(&mut code, 30, lr_off);
                        if a.frame_bytes > 0 {
                            if a.frame_bytes <= 4095 {
                                e32(&mut code, add_imm(31, 31, a.frame_bytes as u32));
                            } else {
                                emit_mov_imm64(&mut code, 9, a.frame_bytes as u64);
                                e32(&mut code, add_rr(31, 31, 9));
                            }
                        }
                        e32(&mut code, ret_instr());
                    }
                    IrOp::Br => {
                        bfix.push((code.len(), ins.label.clone(), false, 0));
                        e32(&mut code, b(0));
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
                        e32(&mut code, cmp_rr(9, 31));
                        bfix.push((code.len(), ins.label.clone(), true, 1));
                        e32(&mut code, bcond(1, 0));
                        bfix.push((code.len(), ins.label_false.clone(), false, 0));
                        e32(&mut code, b(0));
                    }
                    _ => {}
                }
            }
        }
        for (pos, label, is_cond, cond) in &bfix {
            if let Some(&target) = block_pos.get(label) {
                let rel = ((target as i64 - *pos as i64) / 4) as i32;
                if *is_cond {
                    let orig = u32::from_le_bytes(code[*pos..*pos + 4].try_into().unwrap());
                    let cnd = orig & 0xf;
                    p32(&mut code, *pos, bcond(cnd, rel));
                    let _ = cond;
                } else {
                    p32(&mut code, *pos, b(rel));
                }
            }
        }
        if code.len() < 4 || code[code.len() - 4..] != ret_instr().to_le_bytes() {
            let mut so = a.spill_base;
            for &reg in &a.used {
                load_slot(&mut code, reg, so);
                so += 8;
            }
            load_slot(&mut code, 30, lr_off);
            if a.frame_bytes > 0 {
                if a.frame_bytes <= 4095 {
                    e32(&mut code, add_imm(31, 31, a.frame_bytes as u32));
                } else {
                    emit_mov_imm64(&mut code, 9, a.frame_bytes as u64);
                    e32(&mut code, add_rr(31, 31, 9));
                }
            }
            e32(&mut code, ret_instr());
        }
    }
    if !labels.contains_key("fn.main") {
        bind("fn.main", &code, &mut labels);
        e32(&mut code, ret_instr());
    }

    // Build PE64 (AArch64)
    let image_base: u64 = 0x140000000;
    let file_align: u64 = 0x200;
    let sect_align: u64 = 0x1000;
    let headers_size: u64 = 0x400;
    let text_rva: u64 = 0x1000;
    let mut text = code.clone();
    while !text.len().is_multiple_of(8) {
        text.push(0);
    }
    let rodata_off_in_text = text.len();
    text.extend_from_slice(&rodata);
    let text_raw_size = align_up(text.len() as u64, file_align) as usize;
    let text_virt_size = text.len();
    let rdata_rva = align_up(text_rva + text_virt_size as u64, sect_align);
    let mut idata: Vec<u8> = vec![0u8; 40];
    let imp_names = ["ExitProcess", "GetStdHandle", "WriteFile"];
    let mut ilt_slots: Vec<u32> = Vec::new();
    let ilt_rva = rdata_rva as u32 + idata.len() as u32;
    for _ in &imp_names {
        ilt_slots.push(rdata_rva as u32 + idata.len() as u32);
        idata.extend_from_slice(&0u64.to_le_bytes());
    }
    idata.extend_from_slice(&0u64.to_le_bytes());
    let iat_rva = rdata_rva as u32 + idata.len() as u32;
    let mut iat_slots: Vec<u32> = Vec::new();
    for _ in &imp_names {
        iat_slots.push(rdata_rva as u32 + idata.len() as u32);
        idata.extend_from_slice(&0u64.to_le_bytes());
    }
    idata.extend_from_slice(&0u64.to_le_bytes());
    let mut hint_name_rvas: Vec<u32> = Vec::new();
    for nm in &imp_names {
        hint_name_rvas.push(rdata_rva as u32 + idata.len() as u32);
        idata.extend_from_slice(&0u16.to_le_bytes());
        idata.extend_from_slice(nm.as_bytes());
        idata.push(0);
        if !idata.len().is_multiple_of(2) {
            idata.push(0);
        }
    }
    let dll_name_rva = rdata_rva as u32 + idata.len() as u32;
    idata.extend_from_slice(b"KERNEL32.dll");
    idata.push(0);
    if !idata.len().is_multiple_of(2) {
        idata.push(0);
    }
    for i in 0..imp_names.len() {
        let v = hint_name_rvas[i] as u64;
        let ilt_off = (ilt_slots[i] - rdata_rva as u32) as usize;
        let iat_off = (iat_slots[i] - rdata_rva as u32) as usize;
        p64(&mut idata, ilt_off, v);
        p64(&mut idata, iat_off, v);
    }
    p32(&mut idata, 0, ilt_rva);
    p32(&mut idata, 12, dll_name_rva);
    p32(&mut idata, 16, iat_rva);
    let idata_raw_size = align_up(idata.len() as u64, file_align) as usize;
    let idata_virt_size = idata.len();
    let iat_for = |nm: &str| -> u32 {
        for (i, n) in imp_names.iter().enumerate() {
            if *n == nm {
                return iat_slots[i];
            }
        }
        0
    };
    for fx in &fixups {
        if let Some(off_str) = fx.target.strip_prefix("__rodata__:") {
            let off: u64 = off_str.parse().unwrap_or(0);
            let target = image_base + text_rva + rodata_off_in_text as u64 + off;
            let pc = image_base + text_rva + fx.pos as u64;
            let delta = (target as i64 - pc as i64) as i32;
            let immlo = ((delta as u32) & 3) << 29;
            let immhi = (((delta as u32) >> 2) & 0x7ffff) << 5;
            let orig = u32::from_le_bytes(text[fx.pos..fx.pos + 4].try_into().unwrap());
            let rdreg = orig & 0x1f;
            p32(&mut text, fx.pos, 0x10000000u32 | immlo | immhi | rdreg);
        } else if let Some(nm) = fx.target.strip_prefix("__imp64__:") {
            let iat = iat_for(nm);
            if iat == 0 {
                return CodegenResult {
                    ok: false,
                    error: format!("native compiler: unknown import '{}'", nm),
                };
            }
            let va = image_base + iat as u64;
            for hw in 0..4i32 {
                let chunk = ((va >> (16 * hw)) & 0xffff) as u16;
                let insn = if hw == 0 {
                    movz(16, chunk, hw)
                } else {
                    movk(16, chunk, hw)
                };
                p32(&mut text, fx.pos + (hw as usize) * 4, insn);
            }
        } else if let Some(&t) = labels.get(&fx.target) {
            let target = image_base + text_rva + t as u64;
            let pc = image_base + text_rva + fx.pos as u64;
            let delta = ((target as i64 - pc as i64) / 4) as i32;
            if fx.kind == 1 {
                p32(&mut text, fx.pos, bl(delta));
            } else if fx.kind == 0 {
                p32(&mut text, fx.pos, b(delta));
            } else if fx.kind == 2 {
                let orig = u32::from_le_bytes(text[fx.pos..fx.pos + 4].try_into().unwrap());
                let cond = orig & 0xf;
                p32(&mut text, fx.pos, bcond(cond, delta));
            }
        }
    }
    while text.len() < text_raw_size {
        text.push(0);
    }
    while idata.len() < idata_raw_size {
        idata.push(0);
    }
    let size_of_image = align_up(rdata_rva + idata_virt_size as u64, sect_align) as u32;
    let mut out = vec![0u8; headers_size as usize];
    out[0] = b'M';
    out[1] = b'Z';
    p32(&mut out, 0x3C, 0x80);
    let peoff = 0x80usize;
    out[peoff] = b'P';
    out[peoff + 1] = b'E';
    out[peoff + 2] = 0;
    out[peoff + 3] = 0;
    out[peoff + 4] = 0x64;
    out[peoff + 5] = 0xAA;
    out[peoff + 6] = 2;
    out[peoff + 7] = 0;
    p32(&mut out, peoff + 20, 240u32 | (0x22u32 << 16)); // opt hdr size + characteristics (packed little-endian into right bytes)
                                                         // fix: write separately
    out[peoff + 20] = 240;
    out[peoff + 21] = 0;
    out[peoff + 22] = 0x22;
    out[peoff + 23] = 0;
    let oh = peoff + 24;
    out[oh] = 0x0b;
    out[oh + 1] = 0x02;
    out[oh + 2] = 1;
    out[oh + 3] = 0;
    p32(&mut out, oh + 4, text_raw_size as u32);
    p32(&mut out, oh + 8, idata_raw_size as u32);
    p32(&mut out, oh + 12, 0);
    let entry_rva = text_rva as u32 + labels.get("_start").copied().unwrap_or(0) as u32;
    p32(&mut out, oh + 16, entry_rva);
    p32(&mut out, oh + 20, text_rva as u32);
    p64(&mut out, oh + 24, image_base);
    p32(&mut out, oh + 32, sect_align as u32);
    p32(&mut out, oh + 36, file_align as u32);
    out[oh + 40] = 6;
    out[oh + 48] = 6;
    p32(&mut out, oh + 56, size_of_image);
    p32(&mut out, oh + 60, headers_size as u32);
    out[oh + 68] = 3;
    p64(&mut out, oh + 72, 0x100000);
    p64(&mut out, oh + 80, 0x1000);
    p64(&mut out, oh + 88, 0x100000);
    p64(&mut out, oh + 96, 0x1000);
    p32(&mut out, oh + 108, 16);
    let dd = oh + 112;
    p32(&mut out, dd + 8, rdata_rva as u32);
    p32(&mut out, dd + 8 + 4, idata_virt_size as u32);
    p32(&mut out, dd + 12 * 8, iat_rva);
    p32(&mut out, dd + 12 * 8 + 4, (imp_names.len() * 8 + 8) as u32);
    let sh = oh + 240;
    out[sh..sh + 8].copy_from_slice(b".text\0\0\0");
    p32(&mut out, sh + 8, text_virt_size as u32);
    p32(&mut out, sh + 12, text_rva as u32);
    p32(&mut out, sh + 16, text_raw_size as u32);
    p32(&mut out, sh + 20, headers_size as u32);
    p32(&mut out, sh + 36, 0x60000020);
    let sh2 = sh + 40;
    out[sh2..sh2 + 8].copy_from_slice(b".rdata\0\0");
    p32(&mut out, sh2 + 8, idata_virt_size as u32);
    p32(&mut out, sh2 + 12, rdata_rva as u32);
    p32(&mut out, sh2 + 16, idata_raw_size as u32);
    p32(
        &mut out,
        sh2 + 20,
        (headers_size as u32) + (text_raw_size as u32),
    );
    p32(&mut out, sh2 + 36, 0x40000040);
    let mut file = match fs::File::create(output_path) {
        Ok(f) => f,
        Err(e) => {
            return CodegenResult {
                ok: false,
                error: format!("native compiler: cannot write '{}': {}", output_path, e),
            }
        }
    };
    use std::io::Write;
    if file.write_all(&out).is_err()
        || file.write_all(&text).is_err()
        || file.write_all(&idata).is_err()
    {
        return CodegenResult {
            ok: false,
            error: format!("native compiler: failed writing '{}'", output_path),
        };
    }
    CodegenResult {
        ok: true,
        error: String::new(),
    }
}
