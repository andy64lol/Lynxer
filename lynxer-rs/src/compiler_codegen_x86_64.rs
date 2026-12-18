use std::collections::HashMap;

use crate::compiler_elf::write_elf64_executable;
use crate::compiler_ir::{IrModule, IrOp, IrValue};

pub struct CodegenResult {
    pub ok: bool,
    pub error: String,
}

fn emit8(c: &mut Vec<u8>, v: u8) {
    c.push(v);
}
fn emit32(c: &mut Vec<u8>, v: u32) {
    for i in 0..4 {
        c.push(((v >> (8 * i)) & 0xff) as u8);
    }
}
fn emit64(c: &mut Vec<u8>, v: u64) {
    for i in 0..8 {
        c.push(((v >> (8 * i)) & 0xff) as u8);
    }
}
fn emit32_at(c: &mut [u8], off: usize, v: u32) {
    for i in 0..4 {
        c[off + i] = ((v >> (8 * i)) & 0xff) as u8;
    }
}
fn rex_w(c: &mut Vec<u8>) {
    emit8(c, 0x48);
}
fn mov_rax_imm64(c: &mut Vec<u8>, v: u64) {
    rex_w(c);
    emit8(c, 0xB8);
    emit64(c, v);
}
fn mov_rdi_imm64(c: &mut Vec<u8>, v: u64) {
    rex_w(c);
    emit8(c, 0xBF);
    emit64(c, v);
}
fn mov_rdx_imm64(c: &mut Vec<u8>, v: u64) {
    rex_w(c);
    emit8(c, 0xBA);
    emit64(c, v);
}
fn syscall(c: &mut Vec<u8>) {
    emit8(c, 0x0F);
    emit8(c, 0x05);
}
fn ret(c: &mut Vec<u8>) {
    emit8(c, 0xC3);
}
fn push_rbp(c: &mut Vec<u8>) {
    emit8(c, 0x55);
}
fn mov_rbp_rsp(c: &mut Vec<u8>) {
    rex_w(c);
    emit8(c, 0x89);
    emit8(c, 0xE5);
}
fn sub_rsp_imm32(c: &mut Vec<u8>, n: u32) {
    rex_w(c);
    emit8(c, 0x81);
    emit8(c, 0xEC);
    emit32(c, n);
}
fn store_rax_to_stack(c: &mut Vec<u8>, disp: i32) {
    rex_w(c);
    emit8(c, 0x89);
    emit8(c, 0x85);
    emit32(c, disp as u32);
}
fn load_rax_from_stack(c: &mut Vec<u8>, disp: i32) {
    rex_w(c);
    emit8(c, 0x8B);
    emit8(c, 0x85);
    emit32(c, disp as u32);
}
fn xor_rdi_rdi(c: &mut Vec<u8>) {
    rex_w(c);
    emit8(c, 0x31);
    emit8(c, 0xFF);
}

#[derive(Clone)]
struct Fixup {
    pos: usize,
    target: String,
}

fn add_rsp_imm32(c: &mut Vec<u8>, n: u32) {
    rex_w(c);
    emit8(c, 0x81);
    emit8(c, 0xC4);
    emit32(c, n);
}
fn slot_disp(reg: i32) -> i32 {
    -((reg + 1) * 8)
}

// --- simple register allocator (M3) --------------------------------------
// Allocatable callee-saved: r12,r13,r14,r15,rbx (survive calls). r10/r11 reserved as scratch.
#[derive(Clone, Debug)]
struct RegAlloc {
    home: HashMap<i32, i32>,  // vreg -> phys id, -1 = spill
    spill: HashMap<i32, i32>, // vreg -> disp
    used_callee_saved: Vec<i32>,
}
const PH_R12: i32 = 0;
const PH_R13: i32 = 1;
const PH_R14: i32 = 2;
const PH_R15: i32 = 3;
const PH_RBX: i32 = 4;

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
    };
    let pool_size = 5;
    let mut next_phys = 0i32;
    let mut spill_index = f.next_register + 16;
    for v in vregs {
        if next_phys < pool_size {
            a.home.insert(v, next_phys);
            a.used_callee_saved.push(next_phys);
            next_phys += 1;
        } else {
            a.home.insert(v, -1);
            a.spill.insert(v, -((spill_index + 1) * 8));
            spill_index += 1;
        }
    }
    a.used_callee_saved.sort();
    a.used_callee_saved.dedup();
    a
}
fn emit_mov_reg_to_rax(c: &mut Vec<u8>, phys: i32) {
    match phys {
        PH_R12 => {
            emit8(c, 0x4C);
            emit8(c, 0x89);
            emit8(c, 0xE0);
        } // mov rax,r12
        PH_R13 => {
            emit8(c, 0x4C);
            emit8(c, 0x89);
            emit8(c, 0xE8);
        }
        PH_R14 => {
            emit8(c, 0x4C);
            emit8(c, 0x89);
            emit8(c, 0xF0);
        }
        PH_R15 => {
            emit8(c, 0x4C);
            emit8(c, 0x89);
            emit8(c, 0xF8);
        }
        PH_RBX => {
            rex_w(c);
            emit8(c, 0x89);
            emit8(c, 0xD8);
        }
        _ => {}
    }
}
fn emit_mov_rax_to_reg(c: &mut Vec<u8>, phys: i32) {
    match phys {
        PH_R12 => {
            emit8(c, 0x49);
            emit8(c, 0x89);
            emit8(c, 0xC4);
        } // mov r12,rax
        PH_R13 => {
            emit8(c, 0x49);
            emit8(c, 0x89);
            emit8(c, 0xC5);
        }
        PH_R14 => {
            emit8(c, 0x49);
            emit8(c, 0x89);
            emit8(c, 0xC6);
        }
        PH_R15 => {
            emit8(c, 0x49);
            emit8(c, 0x89);
            emit8(c, 0xC7);
        }
        PH_RBX => {
            rex_w(c);
            emit8(c, 0x89);
            emit8(c, 0xC3);
        }
        _ => {}
    }
}
fn load_vreg_to_rax(c: &mut Vec<u8>, a: &RegAlloc, vreg: i32) {
    if let Some(&p) = a.home.get(&vreg) {
        if p >= 0 {
            emit_mov_reg_to_rax(c, p);
            return;
        }
    }
    let disp = a
        .spill
        .get(&vreg)
        .copied()
        .unwrap_or_else(|| slot_disp(vreg));
    load_rax_from_stack(c, disp);
}
fn store_rax_to_vreg(c: &mut Vec<u8>, a: &RegAlloc, vreg: i32) {
    if let Some(&p) = a.home.get(&vreg) {
        if p >= 0 {
            emit_mov_rax_to_reg(c, p);
            return;
        }
    }
    let disp = a
        .spill
        .get(&vreg)
        .copied()
        .unwrap_or_else(|| slot_disp(vreg));
    store_rax_to_stack(c, disp);
}

pub fn emit_x86_64_elf(module: &IrModule, output_path: &str) -> CodegenResult {
    let mut rodata: Vec<u8> = Vec::new();
    let mut string_offsets: Vec<u64> = Vec::new();
    for s in &module.strings {
        while !rodata.len().is_multiple_of(8) {
            rodata.push(0);
        }
        string_offsets.push(rodata.len() as u64);
        let len = s.len() as u64;
        for i in 0..8 {
            rodata.push(((len >> (8 * i)) & 0xff) as u8);
        }
        rodata.extend_from_slice(s.as_bytes());
        rodata.push(0);
    }
    while !rodata.len().is_multiple_of(8) {
        rodata.push(0);
    }
    let newline_offset = rodata.len() as u64;
    let len: u64 = 1;
    for i in 0..8 {
        rodata.push(((len >> (8 * i)) & 0xff) as u8);
    }
    rodata.push(b'\n');
    rodata.push(0);
    while !rodata.len().is_multiple_of(8) { rodata.push(0); }
    let true_offset = rodata.len() as u64;
    let tlen: u64 = 4; for i in 0..8 { rodata.push(((tlen >> (8*i)) & 0xff) as u8); } rodata.extend_from_slice(b"true"); rodata.push(0);
    while !rodata.len().is_multiple_of(8) { rodata.push(0); }
    let false_offset = rodata.len() as u64;
    let flen: u64 = 5; for i in 0..8 { rodata.push(((flen >> (8*i)) & 0xff) as u8); } rodata.extend_from_slice(b"false"); rodata.push(0);

    let mut code: Vec<u8> = Vec::new();
    let mut labels: HashMap<String, usize> = HashMap::new();
    let mut fixups: Vec<Fixup> = Vec::new();
    let bind = |name: &str, code: &Vec<u8>, labels: &mut HashMap<String, usize>| {
        labels.insert(name.to_string(), code.len());
    };

    // _start
    bind("_start", &code, &mut labels);
    emit8(&mut code, 0xE8);
    fixups.push(Fixup {
        pos: code.len(),
        target: "fn.main".into(),
    });
    emit32(&mut code, 0);
    mov_rax_imm64(&mut code, 60);
    xor_rdi_rdi(&mut code);
    syscall(&mut code);

    for f in &module.functions {
        bind(&format!("fn.{}", f.name), &code, &mut labels);
        let alloc = allocate_regs(f);
        push_rbp(&mut code);
        mov_rbp_rsp(&mut code);
        // save callee-saved regs used by allocator
        for &phys in &alloc.used_callee_saved {
            match phys {
                PH_RBX => {
                    emit8(&mut code, 0x53);
                }
                PH_R12 => {
                    emit8(&mut code, 0x41);
                    emit8(&mut code, 0x54);
                }
                PH_R13 => {
                    emit8(&mut code, 0x41);
                    emit8(&mut code, 0x55);
                }
                PH_R14 => {
                    emit8(&mut code, 0x41);
                    emit8(&mut code, 0x56);
                }
                PH_R15 => {
                    emit8(&mut code, 0x41);
                    emit8(&mut code, 0x57);
                }
                _ => {}
            }
        }
        let mut frame_slots = f.next_register + 32;
        for disp in alloc.spill.values() {
            frame_slots = frame_slots.max(((-disp) / 8) + 2);
        }
        let frame_bytes = (((frame_slots * 8) + 15) & !15) as u32;
        if frame_bytes > 0 {
            sub_rsp_imm32(&mut code, frame_bytes);
        }
        // ABI arg regs -> param vregs
        for pi in 0..f.params.len().min(6) {
            match pi {
                0 => {
                    rex_w(&mut code);
                    emit8(&mut code, 0x89);
                    emit8(&mut code, 0xF8);
                } // mov rax,rdi
                1 => {
                    rex_w(&mut code);
                    emit8(&mut code, 0x89);
                    emit8(&mut code, 0xF0);
                } // mov rax,rsi
                2 => {
                    rex_w(&mut code);
                    emit8(&mut code, 0x89);
                    emit8(&mut code, 0xD0);
                } // mov rax,rdx
                3 => {
                    rex_w(&mut code);
                    emit8(&mut code, 0x89);
                    emit8(&mut code, 0xC8);
                } // mov rax,rcx
                4 => {
                    emit8(&mut code, 0x4C);
                    emit8(&mut code, 0x89);
                    emit8(&mut code, 0xC0);
                } // mov rax,r8
                5 => {
                    emit8(&mut code, 0x4C);
                    emit8(&mut code, 0x89);
                    emit8(&mut code, 0xC8);
                } // mov rax,r9
                _ => {}
            }
            store_rax_to_vreg(&mut code, &alloc, pi as i32);
        }

        let mut block_pos: HashMap<String, usize> = HashMap::new();
        struct BlockFixup {
            pos: usize,
            target: String,
            _kind: u8,
        } // 0=jmp 1=je 2=jne
        let mut block_fixups: Vec<BlockFixup> = Vec::new();
        let emit_block_jmp =
            |code: &mut Vec<u8>, target: &str, block_fixups: &mut Vec<BlockFixup>| {
                emit8(code, 0xE9);
                block_fixups.push(BlockFixup {
                    pos: code.len(),
                    target: target.to_string(),
                    _kind: 0,
                });
                emit32(code, 0);
            };
        let emit_block_jne =
            |code: &mut Vec<u8>, target: &str, block_fixups: &mut Vec<BlockFixup>| {
                emit8(code, 0x0F);
                emit8(code, 0x85);
                block_fixups.push(BlockFixup {
                    pos: code.len(),
                    target: target.to_string(),
                    _kind: 2,
                });
                emit32(code, 0);
            };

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
                        rex_w(&mut code);
                        emit8(&mut code, 0xB8);
                        let imm_pos = code.len();
                        emit64(&mut code, string_offsets[ins.string_index as usize]);
                        fixups.push(Fixup {
                            pos: imm_pos,
                            target: format!(
                                "__rodata__:{}",
                                string_offsets[ins.string_index as usize]
                            ),
                        });
                        store_rax_to_vreg(&mut code, &alloc, dst);
                    }
                    IrOp::ConstI64 => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        let v = match ins.args.first() {
                            Some(IrValue::ImmI64(v)) => *v as u64,
                            _ => 0,
                        };
                        mov_rax_imm64(&mut code, v);
                        store_rax_to_vreg(&mut code, &alloc, dst);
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
                        mov_rax_imm64(&mut code, v);
                        store_rax_to_vreg(&mut code, &alloc, dst);
                    }
                    IrOp::Move => {
                        let (Some(dst), Some(IrValue::Reg(src))) = (ins.dst, ins.args.first())
                        else {
                            continue;
                        };
                        load_vreg_to_rax(&mut code, &alloc, *src);
                        store_rax_to_vreg(&mut code, &alloc, dst);
                    }
                    IrOp::Call => {
                        if ins.symbol == "lynx_rt_print_bool" && ins.args.len() == 1 {
                            if let IrValue::Reg(reg) = ins.args[0] {
                                load_vreg_to_rax(&mut code, &alloc, reg);
                                emit8(&mut code,0x48); emit8(&mut code,0xBE); fixups.push(Fixup { pos: code.len(), target: format!("__rodata__:{}", false_offset) }); emit64(&mut code,0);
                                rex_w(&mut code); emit8(&mut code,0x83); emit8(&mut code,0xF8); emit8(&mut code,0x00);
                                emit8(&mut code,0x74); emit8(&mut code,0x0A);
                                emit8(&mut code,0x48); emit8(&mut code,0xBE); fixups.push(Fixup { pos: code.len(), target: format!("__rodata__:{}", true_offset) }); emit64(&mut code,0);
                                rex_w(&mut code); emit8(&mut code,0x8B); emit8(&mut code,0x16);
                                rex_w(&mut code); emit8(&mut code,0x83); emit8(&mut code,0xC6); emit8(&mut code,0x08);
                                mov_rax_imm64(&mut code, 1); mov_rdi_imm64(&mut code, 1); syscall(&mut code);
                            }
                        } else if ins.symbol == "lynx_rt_print_i64" && ins.args.len() == 1 {
                            if let IrValue::Reg(reg) = ins.args[0] {
                                load_vreg_to_rax(&mut code, &alloc, reg);
                                // build decimal string on stack
                                rex_w(&mut code);
                                emit8(&mut code, 0x89);
                                emit8(&mut code, 0xE6); // mov rsi,rsp
                                rex_w(&mut code);
                                emit8(&mut code, 0x83);
                                emit8(&mut code, 0xEE);
                                emit8(&mut code, 0x20); // sub rsi,32
                                rex_w(&mut code);
                                emit8(&mut code, 0x89);
                                emit8(&mut code, 0xF3); // mov rbx,rsi
                                rex_w(&mut code);
                                emit8(&mut code, 0x83);
                                emit8(&mut code, 0xC3);
                                emit8(&mut code, 0x1F); // add rbx,31
                                emit8(&mut code, 0x41);
                                emit8(&mut code, 0xB8);
                                emit32(&mut code, 0); // mov r8d,0
                                rex_w(&mut code);
                                emit8(&mut code, 0x83);
                                emit8(&mut code, 0xF8);
                                emit8(&mut code, 0x00); // cmp rax,0
                                emit8(&mut code, 0x7D);
                                emit8(&mut code, 0x09); // jge
                                rex_w(&mut code);
                                emit8(&mut code, 0xF7);
                                emit8(&mut code, 0xD8); // neg rax
                                emit8(&mut code, 0x41);
                                emit8(&mut code, 0xB8);
                                emit32(&mut code, 1);
                                let loop_pos = code.len();
                                emit8(&mut code, 0xBA);
                                emit32(&mut code, 0); // mov edx,0
                                rex_w(&mut code);
                                emit8(&mut code, 0xB9);
                                emit64(&mut code, 10); // mov rcx,10
                                rex_w(&mut code);
                                emit8(&mut code, 0xF7);
                                emit8(&mut code, 0xF1); // div rcx
                                emit8(&mut code, 0x80);
                                emit8(&mut code, 0xC2);
                                emit8(&mut code, b'0');
                                emit8(&mut code, 0x88);
                                emit8(&mut code, 0x13); // mov [rbx],dl
                                rex_w(&mut code);
                                emit8(&mut code, 0x83);
                                emit8(&mut code, 0xEB);
                                emit8(&mut code, 0x01); // sub rbx,1
                                rex_w(&mut code);
                                emit8(&mut code, 0x83);
                                emit8(&mut code, 0xF8);
                                emit8(&mut code, 0x00); // cmp rax,0
                                emit8(&mut code, 0x0F);
                                emit8(&mut code, 0x85);
                                let rel = (loop_pos as i64 - (code.len() as i64 + 4)) as i32;
                                emit32(&mut code, rel as u32);
                                emit8(&mut code, 0x41);
                                emit8(&mut code, 0x83);
                                emit8(&mut code, 0xF8);
                                emit8(&mut code, 0x00);
                                emit8(&mut code, 0x74);
                                emit8(&mut code, 0x07);
                                emit8(&mut code, 0xC6);
                                emit8(&mut code, 0x03);
                                emit8(&mut code, b'-');
                                rex_w(&mut code);
                                emit8(&mut code, 0x83);
                                emit8(&mut code, 0xEB);
                                emit8(&mut code, 0x01);
                                rex_w(&mut code);
                                emit8(&mut code, 0x8D);
                                emit8(&mut code, 0x73);
                                emit8(&mut code, 0x01); // lea rsi,[rbx+1]
                                rex_w(&mut code);
                                emit8(&mut code, 0x89);
                                emit8(&mut code, 0xE2); // mov rdx,rsp
                                rex_w(&mut code);
                                emit8(&mut code, 0x29);
                                emit8(&mut code, 0xF2); // sub rdx,rsi
                                mov_rax_imm64(&mut code, 1);
                                mov_rdi_imm64(&mut code, 1);
                                syscall(&mut code);
                            }
                        } else if ins.symbol == "lynx_rt_print_value" && ins.args.len() == 1 {
                            if let IrValue::Reg(reg) = ins.args[0] {
                                load_vreg_to_rax(&mut code, &alloc, reg);
                                rex_w(&mut code);
                                emit8(&mut code, 0x89);
                                emit8(&mut code, 0xC6); // mov rsi,rax
                                rex_w(&mut code);
                                emit8(&mut code, 0x8B);
                                emit8(&mut code, 0x16); // mov rdx,[rsi]
                                rex_w(&mut code);
                                emit8(&mut code, 0x83);
                                emit8(&mut code, 0xC6);
                                emit8(&mut code, 0x08); // add rsi,8
                                mov_rax_imm64(&mut code, 1);
                                mov_rdi_imm64(&mut code, 1);
                                syscall(&mut code);
                            }
                        } else if ins.symbol == "lynx_rt_print_newline" {
                            mov_rax_imm64(&mut code, 1);
                            mov_rdi_imm64(&mut code, 1);
                            rex_w(&mut code);
                            emit8(&mut code, 0xBE);
                            let imm_pos = code.len();
                            emit64(&mut code, newline_offset);
                            fixups.push(Fixup {
                                pos: imm_pos,
                                target: format!("__rodata__:{}", newline_offset),
                            });
                            rex_w(&mut code);
                            emit8(&mut code, 0x83);
                            emit8(&mut code, 0xC6);
                            emit8(&mut code, 0x08);
                            mov_rdx_imm64(&mut code, 1);
                            syscall(&mut code);
                        } else {
                            for (ai, v) in ins.args.iter().enumerate().take(6) {
                                match v {
                                    IrValue::Reg(r) => load_vreg_to_rax(&mut code, &alloc, *r),
                                    IrValue::ImmI64(v) => mov_rax_imm64(&mut code, *v as u64),
                                    IrValue::ImmBool(b) => {
                                        mov_rax_imm64(&mut code, if *b { 1 } else { 0 })
                                    }
                                    _ => mov_rax_imm64(&mut code, 0),
                                }
                                match ai {
                                    0 => {
                                        rex_w(&mut code);
                                        emit8(&mut code, 0x89);
                                        emit8(&mut code, 0xC7);
                                    }
                                    1 => {
                                        rex_w(&mut code);
                                        emit8(&mut code, 0x89);
                                        emit8(&mut code, 0xC6);
                                    }
                                    2 => {
                                        rex_w(&mut code);
                                        emit8(&mut code, 0x89);
                                        emit8(&mut code, 0xC2);
                                    }
                                    3 => {
                                        rex_w(&mut code);
                                        emit8(&mut code, 0x89);
                                        emit8(&mut code, 0xC1);
                                    }
                                    4 => {
                                        emit8(&mut code, 0x49);
                                        emit8(&mut code, 0x89);
                                        emit8(&mut code, 0xC0);
                                    }
                                    5 => {
                                        emit8(&mut code, 0x49);
                                        emit8(&mut code, 0x89);
                                        emit8(&mut code, 0xC1);
                                    }
                                    _ => {}
                                }
                            }
                            emit8(&mut code, 0xE8);
                            fixups.push(Fixup {
                                pos: code.len(),
                                target: format!("fn.{}", ins.symbol),
                            });
                            emit32(&mut code, 0);
                            if let Some(dst) = ins.dst {
                                store_rax_to_vreg(&mut code, &alloc, dst);
                            }
                        }
                    }
                    IrOp::Add | IrOp::Sub | IrOp::Mul => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        // load arg1 -> rcx, then arg0 -> rax (avoid clobber)
                        match ins.args.get(1) {
                            Some(IrValue::Reg(r)) => {
                                load_vreg_to_rax(&mut code, &alloc, *r);
                                rex_w(&mut code);
                                emit8(&mut code, 0x89);
                                emit8(&mut code, 0xC1);
                            }
                            Some(IrValue::ImmI64(v)) => {
                                rex_w(&mut code);
                                emit8(&mut code, 0xB9);
                                emit64(&mut code, *v as u64);
                            }
                            _ => {}
                        }
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg_to_rax(&mut code, &alloc, *r),
                            Some(IrValue::ImmI64(v)) => mov_rax_imm64(&mut code, *v as u64),
                            _ => {}
                        }
                        match ins.op {
                            IrOp::Add => {
                                rex_w(&mut code);
                                emit8(&mut code, 0x01);
                                emit8(&mut code, 0xC8);
                            }
                            IrOp::Sub => {
                                rex_w(&mut code);
                                emit8(&mut code, 0x29);
                                emit8(&mut code, 0xC8);
                            }
                            _ => {
                                rex_w(&mut code);
                                emit8(&mut code, 0x0F);
                                emit8(&mut code, 0xAF);
                                emit8(&mut code, 0xC1);
                            }
                        }
                        store_rax_to_vreg(&mut code, &alloc, dst);
                    }
                    IrOp::Div | IrOp::Mod => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        // load arg1 -> rcx, then arg0 -> rax (avoid clobber)
                        match ins.args.get(1) {
                            Some(IrValue::Reg(r)) => {
                                load_vreg_to_rax(&mut code, &alloc, *r);
                                rex_w(&mut code);
                                emit8(&mut code, 0x89);
                                emit8(&mut code, 0xC1);
                            }
                            Some(IrValue::ImmI64(v)) => {
                                rex_w(&mut code);
                                emit8(&mut code, 0xB9);
                                emit64(&mut code, *v as u64);
                            }
                            _ => {}
                        }
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg_to_rax(&mut code, &alloc, *r),
                            Some(IrValue::ImmI64(v)) => mov_rax_imm64(&mut code, *v as u64),
                            _ => {}
                        }
                        rex_w(&mut code);
                        emit8(&mut code, 0x99); // cqo
                        rex_w(&mut code);
                        emit8(&mut code, 0xF7);
                        emit8(&mut code, 0xF9); // idiv rcx
                        if ins.op == IrOp::Mod {
                            rex_w(&mut code);
                            emit8(&mut code, 0x89);
                            emit8(&mut code, 0xD0);
                        } // mov rax,rdx
                        store_rax_to_vreg(&mut code, &alloc, dst);
                    }
                    IrOp::Neg => {
                        let Some(dst) = ins.dst else {
                            continue;
                        };
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg_to_rax(&mut code, &alloc, *r),
                            Some(IrValue::ImmI64(v)) => mov_rax_imm64(&mut code, *v as u64),
                            _ => {}
                        }
                        rex_w(&mut code);
                        emit8(&mut code, 0xF7);
                        emit8(&mut code, 0xD8);
                        store_rax_to_vreg(&mut code, &alloc, dst);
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
                        // load arg1 -> rcx, then arg0 -> rax (avoid clobber)
                        match ins.args.get(1) {
                            Some(IrValue::Reg(r)) => {
                                load_vreg_to_rax(&mut code, &alloc, *r);
                                rex_w(&mut code);
                                emit8(&mut code, 0x89);
                                emit8(&mut code, 0xC1);
                            }
                            Some(IrValue::ImmI64(v)) => {
                                rex_w(&mut code);
                                emit8(&mut code, 0xB9);
                                emit64(&mut code, *v as u64);
                            }
                            _ => {}
                        }
                        match ins.args.first() {
                            Some(IrValue::Reg(r)) => load_vreg_to_rax(&mut code, &alloc, *r),
                            Some(IrValue::ImmI64(v)) => mov_rax_imm64(&mut code, *v as u64),
                            _ => {}
                        }
                        rex_w(&mut code);
                        emit8(&mut code, 0x39);
                        emit8(&mut code, 0xC8); // cmp rax,rcx
                        let cc = match ins.op {
                            IrOp::CmpNe => 0x95,
                            IrOp::CmpLt => 0x9C,
                            IrOp::CmpLe => 0x9E,
                            IrOp::CmpGt => 0x9F,
                            IrOp::CmpGe => 0x9D,
                            _ => 0x94,
                        };
                        emit8(&mut code, 0x0F);
                        emit8(&mut code, cc);
                        emit8(&mut code, 0xC0); // setcc al
                        rex_w(&mut code);
                        emit8(&mut code, 0x0F);
                        emit8(&mut code, 0xB6);
                        emit8(&mut code, 0xC0); // movzx rax,al
                        store_rax_to_vreg(&mut code, &alloc, dst);
                    }
                    IrOp::Ret => {
                        if let Some(v) = ins.args.first() {
                            match v {
                                IrValue::Reg(r) => load_vreg_to_rax(&mut code, &alloc, *r),
                                IrValue::ImmI64(v) => mov_rax_imm64(&mut code, *v as u64),
                                IrValue::ImmBool(b) => {
                                    mov_rax_imm64(&mut code, if *b { 1 } else { 0 })
                                }
                                _ => {}
                            }
                        }
                        if frame_bytes > 0 {
                            add_rsp_imm32(&mut code, frame_bytes);
                        }
                        for &phys in alloc.used_callee_saved.iter().rev() {
                            match phys {
                                PH_RBX => {
                                    emit8(&mut code, 0x5B);
                                }
                                PH_R12 => {
                                    emit8(&mut code, 0x41);
                                    emit8(&mut code, 0x5C);
                                }
                                PH_R13 => {
                                    emit8(&mut code, 0x41);
                                    emit8(&mut code, 0x5D);
                                }
                                PH_R14 => {
                                    emit8(&mut code, 0x41);
                                    emit8(&mut code, 0x5E);
                                }
                                PH_R15 => {
                                    emit8(&mut code, 0x41);
                                    emit8(&mut code, 0x5F);
                                }
                                _ => {}
                            }
                        }
                        emit8(&mut code, 0x5D); // pop rbp
                        ret(&mut code);
                    }
                    IrOp::Br => {
                        emit_block_jmp(&mut code, &ins.label, &mut block_fixups);
                    }
                    IrOp::CBr => {
                        if let Some(arg) = ins.args.first() {
                            match arg {
                                IrValue::Reg(r) => load_vreg_to_rax(&mut code, &alloc, *r),
                                IrValue::ImmBool(b) => {
                                    mov_rax_imm64(&mut code, if *b { 1 } else { 0 })
                                }
                                _ => mov_rax_imm64(&mut code, 0),
                            }
                            rex_w(&mut code);
                            emit8(&mut code, 0x83);
                            emit8(&mut code, 0xF8);
                            emit8(&mut code, 0x00); // cmp rax,0
                            emit_block_jne(&mut code, &ins.label, &mut block_fixups);
                            emit_block_jmp(&mut code, &ins.label_false, &mut block_fixups);
                        }
                    }
                    _ => {}
                }
            }
        }
        for bf in &block_fixups {
            if let Some(&target) = block_pos.get(&bf.target) {
                let rel = (target as i64 - (bf.pos as i64 + 4)) as i32;
                emit32_at(&mut code, bf.pos, rel as u32);
            }
        }
        if code.last().copied() != Some(0xC3) {
            if frame_bytes > 0 {
                add_rsp_imm32(&mut code, frame_bytes);
            }
            for &phys in alloc.used_callee_saved.iter().rev() {
                match phys {
                    PH_RBX => emit8(&mut code, 0x5B),
                    PH_R12 => {
                        emit8(&mut code, 0x41);
                        emit8(&mut code, 0x5C);
                    }
                    PH_R13 => {
                        emit8(&mut code, 0x41);
                        emit8(&mut code, 0x5D);
                    }
                    PH_R14 => {
                        emit8(&mut code, 0x41);
                        emit8(&mut code, 0x5E);
                    }
                    PH_R15 => {
                        emit8(&mut code, 0x41);
                        emit8(&mut code, 0x5F);
                    }
                    _ => {}
                }
            }
            emit8(&mut code, 0x5D);
            ret(&mut code);
        }
    }

    // --- M5 runtime helpers (Linux x86-64) ---
    {
        let panic_msg_off = rodata.len() as u64;
        let panic_msg = b"native runtime error\n";
        let panic_len = panic_msg.len() as u64;
        rodata.extend_from_slice(&panic_len.to_le_bytes());
        rodata.extend_from_slice(panic_msg);
        rodata.push(0);

        bind("__lynx_panic", &code, &mut labels);
        mov_rax_imm64(&mut code, 1); // sys_write
        mov_rdi_imm64(&mut code, 2);
        emit8(&mut code, 0x48);
        emit8(&mut code, 0xBE); // movabs rsi, imm64
        fixups.push(Fixup {
            pos: code.len(),
            target: format!("__rodata__:{}", panic_msg_off + 8),
        });
        for b in 0u64.to_le_bytes() {
            emit8(&mut code, b);
        }
        mov_rdx_imm64(&mut code, panic_len);
        syscall(&mut code);
        mov_rax_imm64(&mut code, 60);
        mov_rdi_imm64(&mut code, 1);
        syscall(&mut code);
        ret(&mut code);

        bind("__lynx_alloc", &code, &mut labels);
        emit8(&mut code, 0x48);
        emit8(&mut code, 0x89);
        emit8(&mut code, 0xFE); // mov rsi,rdi
        mov_rdi_imm64(&mut code, 0);
        mov_rdx_imm64(&mut code, 3);
        emit8(&mut code, 0x49);
        emit8(&mut code, 0xBA);
        for b in 0x22u64.to_le_bytes() {
            emit8(&mut code, b);
        } // mov r10,0x22
        emit8(&mut code, 0x49);
        emit8(&mut code, 0xB8);
        for b in (-1i64 as u64).to_le_bytes() {
            emit8(&mut code, b);
        } // mov r8,-1
        emit8(&mut code, 0x49);
        emit8(&mut code, 0xB9);
        for b in 0u64.to_le_bytes() {
            emit8(&mut code, b);
        } // mov r9,0
        mov_rax_imm64(&mut code, 9);
        syscall(&mut code);
        ret(&mut code);

        // memory builtins (native runtime)
        let mut emit_mmap = |code: &mut Vec<u8>| {
            // expects len in rsi
            mov_rdi_imm64(code, 0);
            mov_rdx_imm64(code, 3);
            emit8(code, 0x49); emit8(code, 0xBA); for b in 0x22u64.to_le_bytes() { emit8(code,b); } // r10
            emit8(code, 0x49); emit8(code, 0xB8); for b in (-1i64 as u64).to_le_bytes() { emit8(code,b); } // r8
            emit8(code, 0x49); emit8(code, 0xB9); for b in 0u64.to_le_bytes() { emit8(code,b); } // r9
            mov_rax_imm64(code, 9); syscall(code); ret(code);
        };
        bind("fn.memoryAllocate", &code, &mut labels);
        emit8(&mut code,0x48); emit8(&mut code,0x89); emit8(&mut code,0xFE); // mov rsi,rdi
        emit_mmap(&mut code);

        bind("fn.memoryAllocateZeroed", &code, &mut labels);
        emit8(&mut code,0x48); emit8(&mut code,0x89); emit8(&mut code,0xF8); // mov rax,rdi
        emit8(&mut code,0x48); emit8(&mut code,0x0F); emit8(&mut code,0xAF); emit8(&mut code,0xC6); // imul rax,rsi
        emit8(&mut code,0x48); emit8(&mut code,0x89); emit8(&mut code,0xC6); // mov rsi,rax
        emit_mmap(&mut code);

        bind("fn.memoryFree", &code, &mut labels);
        mov_rax_imm64(&mut code,0); ret(&mut code);

        bind("fn.memoryReallocate", &code, &mut labels);
        emit8(&mut code,0x48); emit8(&mut code,0x89); emit8(&mut code,0xF7); // mov rdi,rsi
        emit8(&mut code,0x48); emit8(&mut code,0x89); emit8(&mut code,0xFE); // mov rsi,rdi
        emit_mmap(&mut code);

        bind("fn.memoryCopy", &code, &mut labels);
        emit8(&mut code,0x48); emit8(&mut code,0x89); emit8(&mut code,0xD1); // mov rcx,rdx
        emit8(&mut code,0xF3); emit8(&mut code,0xA4); // rep movsb
        mov_rax_imm64(&mut code,0); ret(&mut code);

        bind("fn.memorySet", &code, &mut labels);
        emit8(&mut code,0x48); emit8(&mut code,0x89); emit8(&mut code,0xF0); // mov rax,rsi
        emit8(&mut code,0x48); emit8(&mut code,0x89); emit8(&mut code,0xD1); // mov rcx,rdx
        emit8(&mut code,0xF3); emit8(&mut code,0xAA); // rep stosb
        mov_rax_imm64(&mut code,0); ret(&mut code);

        let read_stub = |name:&str, code:&mut Vec<u8>, labels:&mut HashMap<String,usize>, load:&[u8]| {
            bind(name, code, labels);
            emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); // add rdi,rsi
            for b in load { emit8(code,*b); }
            ret(code);
        };
        read_stub("fn.memoryReadInt64",&mut code,&mut labels,&[0x48,0x8B,0x07]);
        read_stub("fn.memoryReadUInt64",&mut code,&mut labels,&[0x48,0x8B,0x07]);
        read_stub("fn.memoryReadInt32",&mut code,&mut labels,&[0x48,0x63,0x07]);
        read_stub("fn.memoryReadUInt32",&mut code,&mut labels,&[0x8B,0x07]);
        read_stub("fn.memoryReadInt16",&mut code,&mut labels,&[0x48,0x0F,0xBF,0x07]);
        read_stub("fn.memoryReadUInt16",&mut code,&mut labels,&[0x48,0x0F,0xB7,0x07]);
        read_stub("fn.memoryReadInt8",&mut code,&mut labels,&[0x48,0x0F,0xBE,0x07]);
        read_stub("fn.memoryReadUInt8",&mut code,&mut labels,&[0x48,0x0F,0xB6,0x07]);

        let write_stub = |name:&str, code:&mut Vec<u8>, labels:&mut HashMap<String,usize>, store:&[u8]| {
            bind(name, code, labels);
            emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); // add rdi,rsi
            for b in store { emit8(code,*b); }
            mov_rax_imm64(code,0); ret(code);
        };
        write_stub("fn.memoryWriteInt64",&mut code,&mut labels,&[0x48,0x89,0x17]);
        write_stub("fn.memoryWriteUInt64",&mut code,&mut labels,&[0x48,0x89,0x17]);
        write_stub("fn.memoryWriteInt32",&mut code,&mut labels,&[0x89,0x17]);
        write_stub("fn.memoryWriteUInt32",&mut code,&mut labels,&[0x89,0x17]);
        write_stub("fn.memoryWriteInt16",&mut code,&mut labels,&[0x66,0x89,0x17]);
        write_stub("fn.memoryWriteUInt16",&mut code,&mut labels,&[0x66,0x89,0x17]);
        write_stub("fn.memoryWriteInt8",&mut code,&mut labels,&[0x88,0x17]);
        write_stub("fn.memoryWriteUInt8",&mut code,&mut labels,&[0x88,0x17]);
    }

    if !labels.contains_key("fn.main") {
        bind("fn.main", &code, &mut labels);
        push_rbp(&mut code);
        mov_rbp_rsp(&mut code);
        emit8(&mut code, 0xC9);
        ret(&mut code);
    }

    let ehsize: u64 = 64;
    let phentsize: u64 = 56;
    let phnum: u64 = 1;
    let headers_size = ehsize + phentsize * phnum;
    let align_up = |v: u64, a: u64| (v + a - 1) & !(a - 1);
    let code_file_off = align_up(headers_size, 16);
    let rodata_file_off = align_up(code_file_off + code.len() as u64, 16);
    let rodata_addr = 0x400000u64 + rodata_file_off;
    for fx in &fixups {
        if let Some(off_str) = fx.target.strip_prefix("__rodata__:") {
            if let Ok(off) = off_str.parse::<u64>() {
                let addr = rodata_addr + off;
                for i in 0..8 {
                    code[fx.pos + i] = ((addr >> (8 * i)) & 0xff) as u8;
                }
            }
        } else if let Some(&target) = labels.get(&fx.target) {
            let rel = (target as i64 - (fx.pos as i64 + 4)) as i32;
            emit32_at(&mut code, fx.pos, rel as u32);
        }
    }
    let entry = *labels.get("_start").unwrap_or(&0) as u64;
    let wr = write_elf64_executable(output_path, 62, &code, entry, &rodata);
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
