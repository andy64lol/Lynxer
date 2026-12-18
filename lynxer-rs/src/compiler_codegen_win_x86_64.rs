use crate::compiler_ir::{IrModule, IrOp, IrValue};
use std::collections::HashMap;
use std::fs;

pub struct CodegenResult {
    pub ok: bool,
    pub error: String,
}

fn e8(c: &mut Vec<u8>, v: u8) {
    c.push(v);
}
fn e32(c: &mut Vec<u8>, v: u32) {
    c.extend_from_slice(&v.to_le_bytes());
}
fn e64(c: &mut Vec<u8>, v: u64) {
    c.extend_from_slice(&v.to_le_bytes());
}
fn p32(c: &mut [u8], o: usize, v: u32) {
    c[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn p64(c: &mut [u8], o: usize, v: u64) {
    c[o..o + 8].copy_from_slice(&v.to_le_bytes());
}
fn rexw(c: &mut Vec<u8>) {
    e8(c, 0x48);
}
fn mov_rax_imm64(c: &mut Vec<u8>, v: u64) {
    rexw(c);
    e8(c, 0xB8);
    e64(c, v);
}
fn mov_rcx_imm64(c: &mut Vec<u8>, v: u64) {
    rexw(c);
    e8(c, 0xB9);
    e64(c, v);
}
fn mov_r8_imm64(c: &mut Vec<u8>, v: u64) {
    e8(c, 0x49);
    e8(c, 0xB8);
    e64(c, v);
}
fn push_rbp(c: &mut Vec<u8>) {
    e8(c, 0x55);
}
fn mov_rbp_rsp(c: &mut Vec<u8>) {
    rexw(c);
    e8(c, 0x89);
    e8(c, 0xE5);
}
fn sub_rsp(c: &mut Vec<u8>, n: u32) {
    rexw(c);
    e8(c, 0x81);
    e8(c, 0xEC);
    e32(c, n);
}
fn add_rsp(c: &mut Vec<u8>, n: u32) {
    rexw(c);
    e8(c, 0x81);
    e8(c, 0xC4);
    e32(c, n);
}
fn ret(c: &mut Vec<u8>) {
    e8(c, 0xC3);
}
fn store_rax(c: &mut Vec<u8>, disp: i32) {
    rexw(c);
    e8(c, 0x89);
    e8(c, 0x85);
    e32(c, disp as u32);
}
fn load_rax(c: &mut Vec<u8>, disp: i32) {
    rexw(c);
    e8(c, 0x8B);
    e8(c, 0x85);
    e32(c, disp as u32);
}
fn slot_disp(r: i32) -> i32 {
    -((r + 1) * 8)
}

#[derive(Clone, Debug)]
struct RegAlloc {
    home: HashMap<i32, i32>,
    spill: HashMap<i32, i32>,
    used: Vec<i32>,
}
const PH_R12: i32 = 0;
const PH_R13: i32 = 1;
const PH_R14: i32 = 2;
const PH_R15: i32 = 3;
const PH_RBX: i32 = 4;
fn alloc_regs(f: &crate::compiler_ir::IrFunction) -> RegAlloc {
    let mut v: Vec<i32> = (0..f.params.len() as i32).collect();
    for b in &f.blocks {
        for ins in &b.instructions {
            if let Some(d) = ins.dst {
                v.push(d);
            }
        }
    }
    v.sort();
    v.dedup();
    let mut a = RegAlloc {
        home: HashMap::new(),
        spill: HashMap::new(),
        used: Vec::new(),
    };
    let mut np = 0;
    let mut si = f.next_register + 16;
    for r in v {
        if np < 5 {
            a.home.insert(r, np);
            a.used.push(np);
            np += 1;
        } else {
            a.home.insert(r, -1);
            a.spill.insert(r, -((si + 1) * 8));
            si += 1;
        }
    }
    a.used.sort();
    a.used.dedup();
    a
}
fn mov_reg_to_rax(c: &mut Vec<u8>, p: i32) {
    match p {
        PH_R12 => {
            e8(c, 0x4C);
            e8(c, 0x89);
            e8(c, 0xE0);
        }
        PH_R13 => {
            e8(c, 0x4C);
            e8(c, 0x89);
            e8(c, 0xE8);
        }
        PH_R14 => {
            e8(c, 0x4C);
            e8(c, 0x89);
            e8(c, 0xF0);
        }
        PH_R15 => {
            e8(c, 0x4C);
            e8(c, 0x89);
            e8(c, 0xF8);
        }
        PH_RBX => {
            rexw(c);
            e8(c, 0x89);
            e8(c, 0xD8);
        }
        _ => {}
    }
}
fn mov_rax_to_reg(c: &mut Vec<u8>, p: i32) {
    match p {
        PH_R12 => {
            e8(c, 0x49);
            e8(c, 0x89);
            e8(c, 0xC4);
        }
        PH_R13 => {
            e8(c, 0x49);
            e8(c, 0x89);
            e8(c, 0xC5);
        }
        PH_R14 => {
            e8(c, 0x49);
            e8(c, 0x89);
            e8(c, 0xC6);
        }
        PH_R15 => {
            e8(c, 0x49);
            e8(c, 0x89);
            e8(c, 0xC7);
        }
        PH_RBX => {
            rexw(c);
            e8(c, 0x89);
            e8(c, 0xC3);
        }
        _ => {}
    }
}
fn load_vreg(c: &mut Vec<u8>, a: &RegAlloc, r: i32) {
    if let Some(&p) = a.home.get(&r) {
        if p >= 0 {
            mov_reg_to_rax(c, p);
            return;
        }
    }
    let d = a.spill.get(&r).copied().unwrap_or_else(|| slot_disp(r));
    load_rax(c, d);
}
fn store_vreg(c: &mut Vec<u8>, a: &RegAlloc, r: i32) {
    if let Some(&p) = a.home.get(&r) {
        if p >= 0 {
            mov_rax_to_reg(c, p);
            return;
        }
    }
    let d = a.spill.get(&r).copied().unwrap_or_else(|| slot_disp(r));
    store_rax(c, d);
}

#[derive(Clone)]
struct Fixup {
    pos: usize,
    target: String,
    _is_call: bool,
}

fn align_up(v: u64, a: u64) -> u64 {
    (v + a - 1) & !(a - 1)
}

pub fn emit_win_x64_pe(module: &IrModule, output_path: &str) -> CodegenResult {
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

    // _start
    bind("_start", &code, &mut labels);
    sub_rsp(&mut code, 40);
    e8(&mut code, 0xE8);
    fixups.push(Fixup {
        pos: code.len(),
        target: "fn.main".into(),
        _is_call: true,
    });
    e32(&mut code, 0);
    mov_rcx_imm64(&mut code, 0);
    e8(&mut code, 0xFF);
    e8(&mut code, 0x15);
    fixups.push(Fixup {
        pos: code.len(),
        target: "__imp_ExitProcess".into(),
        _is_call: false,
    });
    e32(&mut code, 0);
    add_rsp(&mut code, 40);
    ret(&mut code);

    for f in &module.functions {
        bind(&format!("fn.{}", f.name), &code, &mut labels);
        let a = alloc_regs(f);
        push_rbp(&mut code);
        mov_rbp_rsp(&mut code);
        for &p in &a.used {
            match p {
                PH_RBX => {
                    e8(&mut code, 0x53);
                }
                PH_R12 => {
                    e8(&mut code, 0x41);
                    e8(&mut code, 0x54);
                }
                PH_R13 => {
                    e8(&mut code, 0x41);
                    e8(&mut code, 0x55);
                }
                PH_R14 => {
                    e8(&mut code, 0x41);
                    e8(&mut code, 0x56);
                }
                PH_R15 => {
                    e8(&mut code, 0x41);
                    e8(&mut code, 0x57);
                }
                _ => {}
            }
        }
        let mut frame_slots = f.next_register + 32;
        for d in a.spill.values() {
            frame_slots = frame_slots.max(((-d) / 8) + 2);
        }
        let mut frame_bytes = (((frame_slots * 8) + 15) & !15) as u32;
        if frame_bytes < 48 {
            frame_bytes = 48;
        }
        if frame_bytes > 0 {
            sub_rsp(&mut code, frame_bytes);
        }
        // Windows args rcx,rdx,r8,r9
        for pi in 0..f.params.len().min(4) {
            match pi {
                0 => {
                    rexw(&mut code);
                    e8(&mut code, 0x89);
                    e8(&mut code, 0xC8);
                }
                1 => {
                    rexw(&mut code);
                    e8(&mut code, 0x89);
                    e8(&mut code, 0xD0);
                }
                2 => {
                    e8(&mut code, 0x4C);
                    e8(&mut code, 0x89);
                    e8(&mut code, 0xC0);
                }
                3 => {
                    e8(&mut code, 0x4C);
                    e8(&mut code, 0x89);
                    e8(&mut code, 0xC8);
                }
                _ => {}
            }
            store_vreg(&mut code, &a, pi as i32);
        }

        let mut block_pos: HashMap<String, usize> = HashMap::new();
        let mut bfix: Vec<(usize, String, bool, bool)> = Vec::new();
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
                        mov_rax_imm64(&mut code, string_offsets[ins.string_index as usize]);
                        fixups.push(Fixup {
                            pos: code.len() - 8,
                            target: format!(
                                "__rodata__:{}",
                                string_offsets[ins.string_index as usize]
                            ),
                            _is_call: false,
                        });
                        store_vreg(&mut code, &a, dst);
                    }
                    IrOp::ConstI64 => {
                        let Some(dst) = ins.dst else { continue };
                        let v = match ins.args.first() {
                            Some(IrValue::ImmI64(v)) => *v as u64,
                            _ => 0,
                        };
                        mov_rax_imm64(&mut code, v);
                        store_vreg(&mut code, &a, dst);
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
                        mov_rax_imm64(&mut code, v);
                        store_vreg(&mut code, &a, dst);
                    }
                    IrOp::Move => {
                        let (Some(dst), Some(srcv)) = (ins.dst, ins.args.first()) else {
                            continue;
                        };
                        match srcv {
                            IrValue::Reg(r) => load_vreg(&mut code, &a, *r),
                            IrValue::ImmI64(v) => mov_rax_imm64(&mut code, *v as u64),
                            _ => mov_rax_imm64(&mut code, 0),
                        }
                        store_vreg(&mut code, &a, dst);
                    }
                    IrOp::Add | IrOp::Sub | IrOp::Mul | IrOp::Div | IrOp::Mod => {
                        let Some(dst) = ins.dst else { continue };
                        match ins.args.get(1) {
                            Some(IrValue::Reg(r)) => {
                                load_vreg(&mut code, &a, *r);
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xC1);
                            }
                            Some(IrValue::ImmI64(v)) => {
                                rexw(&mut code);
                                e8(&mut code, 0xB9);
                                e64(&mut code, *v as u64);
                            }
                            _ => {}
                        }
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r),
                            Some(IrValue::ImmI64(v)) => mov_rax_imm64(&mut code, *v as u64),
                            _ => {}
                        }
                        match ins.op {
                            IrOp::Add => {
                                rexw(&mut code);
                                e8(&mut code, 0x01);
                                e8(&mut code, 0xC8);
                            }
                            IrOp::Sub => {
                                rexw(&mut code);
                                e8(&mut code, 0x29);
                                e8(&mut code, 0xC8);
                            }
                            IrOp::Mul => {
                                rexw(&mut code);
                                e8(&mut code, 0x0F);
                                e8(&mut code, 0xAF);
                                e8(&mut code, 0xC1);
                            }
                            _ => {
                                rexw(&mut code);
                                e8(&mut code, 0x99);
                                rexw(&mut code);
                                e8(&mut code, 0xF7);
                                e8(&mut code, 0xF9);
                                if ins.op == IrOp::Mod {
                                    rexw(&mut code);
                                    e8(&mut code, 0x89);
                                    e8(&mut code, 0xD0);
                                }
                            }
                        }
                        store_vreg(&mut code, &a, dst);
                    }
                    IrOp::Neg => {
                        let Some(dst) = ins.dst else { continue };
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r),
                            Some(IrValue::ImmI64(v)) => mov_rax_imm64(&mut code, *v as u64),
                            _ => {}
                        }
                        rexw(&mut code);
                        e8(&mut code, 0xF7);
                        e8(&mut code, 0xD8);
                        store_vreg(&mut code, &a, dst);
                    }
                    IrOp::CmpEq
                    | IrOp::CmpNe
                    | IrOp::CmpLt
                    | IrOp::CmpLe
                    | IrOp::CmpGt
                    | IrOp::CmpGe => {
                        let Some(dst) = ins.dst else { continue };
                        match ins.args.get(1) {
                            Some(IrValue::Reg(r)) => {
                                load_vreg(&mut code, &a, *r);
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xC1);
                            }
                            Some(IrValue::ImmI64(v)) => {
                                rexw(&mut code);
                                e8(&mut code, 0xB9);
                                e64(&mut code, *v as u64);
                            }
                            _ => {}
                        }
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg(&mut code, &a, *r),
                            Some(IrValue::ImmI64(v)) => mov_rax_imm64(&mut code, *v as u64),
                            _ => {}
                        }
                        rexw(&mut code);
                        e8(&mut code, 0x39);
                        e8(&mut code, 0xC8);
                        let cc = match ins.op {
                            IrOp::CmpNe => 0x95,
                            IrOp::CmpLt => 0x9C,
                            IrOp::CmpLe => 0x9E,
                            IrOp::CmpGt => 0x9F,
                            IrOp::CmpGe => 0x9D,
                            _ => 0x94,
                        };
                        e8(&mut code, 0x0F);
                        e8(&mut code, cc);
                        e8(&mut code, 0xC0);
                        rexw(&mut code);
                        e8(&mut code, 0x0F);
                        e8(&mut code, 0xB6);
                        e8(&mut code, 0xC0);
                        store_vreg(&mut code, &a, dst);
                    }
                    IrOp::Call => {
                        if ins.symbol == "lynx_rt_print_value" && ins.args.len() == 1 {
                            if let IrValue::Reg(r) = ins.args[0] {
                                load_vreg(&mut code, &a, r);
                                rexw(&mut code);
                                e8(&mut code, 0x8B);
                                e8(&mut code, 0x10); // mov rdx,[rax]
                                rexw(&mut code);
                                e8(&mut code, 0x8D);
                                e8(&mut code, 0x70);
                                e8(&mut code, 0x08); // lea rsi,[rax+8]
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xB5);
                                e32(&mut code, (-0x78i32) as u32);
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0x95);
                                e32(&mut code, (-0x80i32) as u32);
                                mov_rcx_imm64(&mut code, (-11i64) as u64);
                                sub_rsp(&mut code, 40);
                                e8(&mut code, 0xFF);
                                e8(&mut code, 0x15);
                                fixups.push(Fixup {
                                    pos: code.len(),
                                    target: "__imp_GetStdHandle".into(),
                                    _is_call: false,
                                });
                                e32(&mut code, 0);
                                add_rsp(&mut code, 40);
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xC1); // mov rcx,rax
                                rexw(&mut code);
                                e8(&mut code, 0x8B);
                                e8(&mut code, 0xB5);
                                e32(&mut code, (-0x78i32) as u32); // rsi buf
                                rexw(&mut code);
                                e8(&mut code, 0x8B);
                                e8(&mut code, 0x85);
                                e32(&mut code, (-0x80i32) as u32); // rax len
                                e8(&mut code, 0x49);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xC0); // mov r8,rax
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xF2); // mov rdx,rsi
                                e8(&mut code, 0x4C);
                                e8(&mut code, 0x8D);
                                e8(&mut code, 0x8D);
                                e32(&mut code, (-0x70i32) as u32); // lea r9,[rbp-0x70]
                                sub_rsp(&mut code, 48);
                                e8(&mut code, 0x48);
                                e8(&mut code, 0xC7);
                                e8(&mut code, 0x44);
                                e8(&mut code, 0x24);
                                e8(&mut code, 0x20);
                                e32(&mut code, 0);
                                e8(&mut code, 0xFF);
                                e8(&mut code, 0x15);
                                fixups.push(Fixup {
                                    pos: code.len(),
                                    target: "__imp_WriteFile".into(),
                                    _is_call: false,
                                });
                                e32(&mut code, 0);
                                add_rsp(&mut code, 48);
                            }
                        } else if ins.symbol == "lynx_rt_print_newline" {
                            mov_rax_imm64(&mut code, newline_offset);
                            fixups.push(Fixup {
                                pos: code.len() - 8,
                                target: format!("__rodata__:{}", newline_offset),
                                _is_call: false,
                            });
                            rexw(&mut code);
                            e8(&mut code, 0x8D);
                            e8(&mut code, 0x70);
                            e8(&mut code, 0x08);
                            rexw(&mut code);
                            e8(&mut code, 0x89);
                            e8(&mut code, 0xB5);
                            e32(&mut code, (-0x78i32) as u32);
                            mov_rcx_imm64(&mut code, (-11i64) as u64);
                            sub_rsp(&mut code, 40);
                            e8(&mut code, 0xFF);
                            e8(&mut code, 0x15);
                            fixups.push(Fixup {
                                pos: code.len(),
                                target: "__imp_GetStdHandle".into(),
                                _is_call: false,
                            });
                            e32(&mut code, 0);
                            add_rsp(&mut code, 40);
                            rexw(&mut code);
                            e8(&mut code, 0x89);
                            e8(&mut code, 0xC1);
                            rexw(&mut code);
                            e8(&mut code, 0x8B);
                            e8(&mut code, 0xB5);
                            e32(&mut code, (-0x78i32) as u32);
                            rexw(&mut code);
                            e8(&mut code, 0x89);
                            e8(&mut code, 0xF2);
                            mov_r8_imm64(&mut code, 1);
                            e8(&mut code, 0x4C);
                            e8(&mut code, 0x8D);
                            e8(&mut code, 0x8D);
                            e32(&mut code, (-0x70i32) as u32);
                            sub_rsp(&mut code, 48);
                            e8(&mut code, 0x48);
                            e8(&mut code, 0xC7);
                            e8(&mut code, 0x44);
                            e8(&mut code, 0x24);
                            e8(&mut code, 0x20);
                            e32(&mut code, 0);
                            e8(&mut code, 0xFF);
                            e8(&mut code, 0x15);
                            fixups.push(Fixup {
                                pos: code.len(),
                                target: "__imp_WriteFile".into(),
                                _is_call: false,
                            });
                            e32(&mut code, 0);
                            add_rsp(&mut code, 48);
                        } else if (ins.symbol == "lynx_rt_print_i64"
                            || ins.symbol == "lynx_rt_print_bool")
                            && ins.args.len() == 1
                        {
                            if let IrValue::Reg(r) = ins.args[0] {
                                load_vreg(&mut code, &a, r);
                                // build decimal in stack buffer [rbp-0x60 .. rbp-0x41]
                                rexw(&mut code);
                                e8(&mut code, 0x8D);
                                e8(&mut code, 0xB5);
                                e32(&mut code, (-0x60i32) as u32); // lea rsi,[rbp-0x60]
                                e8(&mut code, 0x49);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xF3); // mov r11,rsi
                                e8(&mut code, 0x49);
                                e8(&mut code, 0x83);
                                e8(&mut code, 0xC3);
                                e8(&mut code, 0x1F); // add r11,31
                                e8(&mut code, 0x41);
                                e8(&mut code, 0xB8);
                                e32(&mut code, 0); // mov r8d,0
                                rexw(&mut code);
                                e8(&mut code, 0x83);
                                e8(&mut code, 0xF8);
                                e8(&mut code, 0x00); // cmp rax,0
                                e8(&mut code, 0x7D);
                                e8(&mut code, 0x09);
                                rexw(&mut code);
                                e8(&mut code, 0xF7);
                                e8(&mut code, 0xD8); // neg rax
                                e8(&mut code, 0x41);
                                e8(&mut code, 0xB8);
                                e32(&mut code, 1);
                                let loop_pos = code.len();
                                e8(&mut code, 0xBA);
                                e32(&mut code, 0);
                                rexw(&mut code);
                                e8(&mut code, 0xB9);
                                e64(&mut code, 10);
                                rexw(&mut code);
                                e8(&mut code, 0xF7);
                                e8(&mut code, 0xF1); // div rcx
                                e8(&mut code, 0x80);
                                e8(&mut code, 0xC2);
                                e8(&mut code, b'0');
                                e8(&mut code, 0x41);
                                e8(&mut code, 0x88);
                                e8(&mut code, 0x13); // mov [r11],dl
                                e8(&mut code, 0x49);
                                e8(&mut code, 0x83);
                                e8(&mut code, 0xEB);
                                e8(&mut code, 0x01);
                                rexw(&mut code);
                                e8(&mut code, 0x83);
                                e8(&mut code, 0xF8);
                                e8(&mut code, 0x00);
                                e8(&mut code, 0x0F);
                                e8(&mut code, 0x85);
                                let rel = (loop_pos as i64 - (code.len() as i64 + 4)) as i32;
                                e32(&mut code, rel as u32);
                                e8(&mut code, 0x41);
                                e8(&mut code, 0x83);
                                e8(&mut code, 0xF8);
                                e8(&mut code, 0x00);
                                e8(&mut code, 0x74);
                                e8(&mut code, 0x08);
                                e8(&mut code, 0x41);
                                e8(&mut code, 0xC6);
                                e8(&mut code, 0x03);
                                e8(&mut code, b'-');
                                e8(&mut code, 0x49);
                                e8(&mut code, 0x83);
                                e8(&mut code, 0xEB);
                                e8(&mut code, 0x01);
                                e8(&mut code, 0x49);
                                e8(&mut code, 0x8D);
                                e8(&mut code, 0x73);
                                e8(&mut code, 0x01); // lea rsi,[r11+1]
                                rexw(&mut code);
                                e8(&mut code, 0x8D);
                                e8(&mut code, 0x85);
                                e32(&mut code, (-0x60i32 + 31) as u32); // lea rax,[rbp-0x60+31]
                                rexw(&mut code);
                                e8(&mut code, 0x29);
                                e8(&mut code, 0xF0); // sub rax,rsi
                                rexw(&mut code);
                                e8(&mut code, 0x83);
                                e8(&mut code, 0xC0);
                                e8(&mut code, 0x01); // add rax,1
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0x85);
                                e32(&mut code, (-0x80i32) as u32); // save len
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xB5);
                                e32(&mut code, (-0x78i32) as u32); // save buf
                                mov_rcx_imm64(&mut code, (-11i64) as u64);
                                sub_rsp(&mut code, 40);
                                e8(&mut code, 0xFF);
                                e8(&mut code, 0x15);
                                fixups.push(Fixup {
                                    pos: code.len(),
                                    target: "__imp_GetStdHandle".into(),
                                    _is_call: false,
                                });
                                e32(&mut code, 0);
                                add_rsp(&mut code, 40);
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xC1); // rcx=handle
                                rexw(&mut code);
                                e8(&mut code, 0x8B);
                                e8(&mut code, 0xB5);
                                e32(&mut code, (-0x78i32) as u32);
                                rexw(&mut code);
                                e8(&mut code, 0x8B);
                                e8(&mut code, 0x85);
                                e32(&mut code, (-0x80i32) as u32);
                                e8(&mut code, 0x49);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xC0); // r8=len
                                rexw(&mut code);
                                e8(&mut code, 0x89);
                                e8(&mut code, 0xF2); // rdx=buf
                                e8(&mut code, 0x4C);
                                e8(&mut code, 0x8D);
                                e8(&mut code, 0x8D);
                                e32(&mut code, (-0x70i32) as u32);
                                sub_rsp(&mut code, 48);
                                e8(&mut code, 0x48);
                                e8(&mut code, 0xC7);
                                e8(&mut code, 0x44);
                                e8(&mut code, 0x24);
                                e8(&mut code, 0x20);
                                e32(&mut code, 0);
                                e8(&mut code, 0xFF);
                                e8(&mut code, 0x15);
                                fixups.push(Fixup {
                                    pos: code.len(),
                                    target: "__imp_WriteFile".into(),
                                    _is_call: false,
                                });
                                e32(&mut code, 0);
                                add_rsp(&mut code, 48);
                            }
                        } else {
                            for (ai, arg) in ins.args.iter().enumerate().take(4) {
                                match arg {
                                    IrValue::Reg(r) => load_vreg(&mut code, &a, *r),
                                    IrValue::ImmI64(v) => mov_rax_imm64(&mut code, *v as u64),
                                    IrValue::ImmBool(b) => {
                                        mov_rax_imm64(&mut code, if *b { 1 } else { 0 })
                                    }
                                    _ => mov_rax_imm64(&mut code, 0),
                                }
                                match ai {
                                    0 => {
                                        rexw(&mut code);
                                        e8(&mut code, 0x89);
                                        e8(&mut code, 0xC1);
                                    }
                                    1 => {
                                        rexw(&mut code);
                                        e8(&mut code, 0x89);
                                        e8(&mut code, 0xC2);
                                    }
                                    2 => {
                                        e8(&mut code, 0x49);
                                        e8(&mut code, 0x89);
                                        e8(&mut code, 0xC0);
                                    }
                                    3 => {
                                        e8(&mut code, 0x49);
                                        e8(&mut code, 0x89);
                                        e8(&mut code, 0xC1);
                                    }
                                    _ => {}
                                }
                            }
                            sub_rsp(&mut code, 32);
                            e8(&mut code, 0xE8);
                            fixups.push(Fixup {
                                pos: code.len(),
                                target: format!("fn.{}", ins.symbol),
                                _is_call: true,
                            });
                            e32(&mut code, 0);
                            add_rsp(&mut code, 32);
                            if let Some(dst) = ins.dst {
                                store_vreg(&mut code, &a, dst);
                            }
                        }
                    }
                    IrOp::Ret => {
                        if let Some(v) = ins.args.first() {
                            match v {
                                IrValue::Reg(r) => load_vreg(&mut code, &a, *r),
                                IrValue::ImmI64(v) => mov_rax_imm64(&mut code, *v as u64),
                                IrValue::ImmBool(b) => {
                                    mov_rax_imm64(&mut code, if *b { 1 } else { 0 })
                                }
                                _ => {}
                            }
                        }
                        if frame_bytes > 0 {
                            add_rsp(&mut code, frame_bytes);
                        }
                        for &p in a.used.iter().rev() {
                            match p {
                                PH_RBX => {
                                    e8(&mut code, 0x5B);
                                }
                                PH_R12 => {
                                    e8(&mut code, 0x41);
                                    e8(&mut code, 0x5C);
                                }
                                PH_R13 => {
                                    e8(&mut code, 0x41);
                                    e8(&mut code, 0x5D);
                                }
                                PH_R14 => {
                                    e8(&mut code, 0x41);
                                    e8(&mut code, 0x5E);
                                }
                                PH_R15 => {
                                    e8(&mut code, 0x41);
                                    e8(&mut code, 0x5F);
                                }
                                _ => {}
                            }
                        }
                        e8(&mut code, 0x5D);
                        ret(&mut code);
                    }
                    IrOp::Br => {
                        e8(&mut code, 0xE9);
                        bfix.push((code.len(), ins.label.clone(), true, false));
                        e32(&mut code, 0);
                    }
                    IrOp::CBr => {
                        if let Some(arg) = ins.args.first() {
                            match arg {
                                IrValue::Reg(r) => load_vreg(&mut code, &a, *r),
                                IrValue::ImmBool(b) => {
                                    mov_rax_imm64(&mut code, if *b { 1 } else { 0 })
                                }
                                _ => mov_rax_imm64(&mut code, 0),
                            }
                        } else {
                            mov_rax_imm64(&mut code, 0);
                        }
                        rexw(&mut code);
                        e8(&mut code, 0x83);
                        e8(&mut code, 0xF8);
                        e8(&mut code, 0x00);
                        e8(&mut code, 0x0F);
                        e8(&mut code, 0x85);
                        bfix.push((code.len(), ins.label.clone(), false, true));
                        e32(&mut code, 0);
                        e8(&mut code, 0xE9);
                        bfix.push((code.len(), ins.label_false.clone(), true, false));
                        e32(&mut code, 0);
                    }
                    _ => {}
                }
            }
        }
        for (pos, target, is_jmp, _is_jne) in &bfix {
            if let Some(&t) = block_pos.get(target) {
                let rel = (t as i64 - (*pos as i64 + 4)) as i32;
                p32(&mut code, *pos, rel as u32);
                let _ = is_jmp;
            }
        }
        if code.last().copied() != Some(0xC3) {
            if frame_bytes > 0 {
                add_rsp(&mut code, frame_bytes);
            }
            for &p in a.used.iter().rev() {
                match p {
                    PH_RBX => {
                        e8(&mut code, 0x5B);
                    }
                    PH_R12 => {
                        e8(&mut code, 0x41);
                        e8(&mut code, 0x5C);
                    }
                    PH_R13 => {
                        e8(&mut code, 0x41);
                        e8(&mut code, 0x5D);
                    }
                    PH_R14 => {
                        e8(&mut code, 0x41);
                        e8(&mut code, 0x5E);
                    }
                    PH_R15 => {
                        e8(&mut code, 0x41);
                        e8(&mut code, 0x5F);
                    }
                    _ => {}
                }
            }
            e8(&mut code, 0x5D);
            ret(&mut code);
        }
    }
    if !labels.contains_key("fn.main") {
        bind("fn.main", &code, &mut labels);
        ret(&mut code);
    }

    // Build PE64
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
    // idata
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
            let va = image_base + text_rva + rodata_off_in_text as u64 + off;
            p64(&mut text, fx.pos, va);
        } else if let Some(nm) = fx.target.strip_prefix("__imp_") {
            let iat = iat_for(nm);
            if iat == 0 {
                return CodegenResult {
                    ok: false,
                    error: format!("native compiler: unknown import '{}'", nm),
                };
            }
            let next_rva = text_rva as i64 + fx.pos as i64 + 4;
            let disp = (iat as i64 - next_rva) as i32;
            p32(&mut text, fx.pos, disp as u32);
        } else if let Some(&t) = labels.get(&fx.target) {
            let disp = (t as i64 - (fx.pos as i64 + 4)) as i32;
            p32(&mut text, fx.pos, disp as u32);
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
    // COFF
    p32(&mut out, peoff + 4, 0); // clear
    out[peoff + 4] = 0x64;
    out[peoff + 5] = 0x86; // machine 0x8664
    out[peoff + 6] = 2;
    out[peoff + 7] = 0; // sections
    p32(&mut out, peoff + 8, 0);
    p32(&mut out, peoff + 12, 0);
    p32(&mut out, peoff + 16, 0);
    out[peoff + 20] = 240;
    out[peoff + 21] = 0; // optional header size
    out[peoff + 22] = 0x22;
    out[peoff + 23] = 0; // characteristics
                         // Optional header
    let oh = peoff + 24;
    out[oh] = 0x0b;
    out[oh + 1] = 0x02; // PE32+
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
    out[oh + 41] = 0;
    out[oh + 42] = 0;
    out[oh + 43] = 0;
    out[oh + 44] = 0;
    out[oh + 45] = 0;
    out[oh + 46] = 0;
    out[oh + 47] = 0;
    out[oh + 48] = 6;
    out[oh + 49] = 0;
    out[oh + 50] = 0;
    out[oh + 51] = 0;
    p32(&mut out, oh + 52, 0);
    p32(&mut out, oh + 56, size_of_image);
    p32(&mut out, oh + 60, headers_size as u32);
    p32(&mut out, oh + 64, 0);
    out[oh + 68] = 3;
    out[oh + 69] = 0; // subsystem console
    out[oh + 70] = 0;
    out[oh + 71] = 0;
    p64(&mut out, oh + 72, 0x100000);
    p64(&mut out, oh + 80, 0x1000);
    p64(&mut out, oh + 88, 0x100000);
    p64(&mut out, oh + 96, 0x1000);
    p32(&mut out, oh + 104, 0);
    p32(&mut out, oh + 108, 16);
    let dd = oh + 112;
    p32(&mut out, dd + 8, rdata_rva as u32);
    p32(&mut out, dd + 8 + 4, idata_virt_size as u32);
    p32(&mut out, dd + 12 * 8, iat_rva);
    p32(&mut out, dd + 12 * 8 + 4, (imp_names.len() * 8 + 8) as u32);
    // sections
    let sh = oh + 240;
    let name1 = b".text\0\0\0";
    out[sh..sh + 8].copy_from_slice(name1);
    p32(&mut out, sh + 8, text_virt_size as u32);
    p32(&mut out, sh + 12, text_rva as u32);
    p32(&mut out, sh + 16, text_raw_size as u32);
    p32(&mut out, sh + 20, headers_size as u32);
    p32(&mut out, sh + 36, 0x60000020);
    let sh2 = sh + 40;
    let name2 = b".rdata\0\0";
    out[sh2..sh2 + 8].copy_from_slice(name2);
    p32(&mut out, sh2 + 8, idata_virt_size as u32);
    p32(&mut out, sh2 + 12, rdata_rva as u32);
    p32(&mut out, sh2 + 16, idata_raw_size as u32);
    p32(
        &mut out,
        sh2 + 20,
        (headers_size as u32) + text_raw_size as u32,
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
