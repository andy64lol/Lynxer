#include "compiler_codegen_x86_64.hpp"

#include "compiler_elf.hpp"

#include <algorithm>
#include <cstring>
#include <sys/stat.h>
#include <unordered_map>

namespace lynxer {
namespace compiler {

namespace {

void emit8(std::vector<uint8_t>& c, uint8_t v) { c.push_back(v); }
void emit32(std::vector<uint8_t>& c, uint32_t v) { for(int i=0;i<4;i++) c.push_back((uint8_t)((v>>(8*i))&0xff)); }
void emit64(std::vector<uint8_t>& c, uint64_t v) { for(int i=0;i<8;i++) c.push_back((uint8_t)((v>>(8*i))&0xff)); }
void emit32At(std::vector<uint8_t>& c, size_t off, uint32_t v) { for(int i=0;i<4;i++) c[off+i]=(uint8_t)((v>>(8*i))&0xff); }

void emitRexW(std::vector<uint8_t>& c) { emit8(c, 0x48); } // REX.W
void emitMovRaxImm64(std::vector<uint8_t>& c, uint64_t v) { emitRexW(c); emit8(c, 0xB8); emit64(c, v); }
void emitMovRdiImm64(std::vector<uint8_t>& c, uint64_t v) { emitRexW(c); emit8(c, 0xBF); emit64(c, v); }
void emitMovRdxImm64(std::vector<uint8_t>& c, uint64_t v) { emitRexW(c); emit8(c, 0xBA); emit64(c, v); }
void emitMovRsiImm64(std::vector<uint8_t>& c, uint64_t v) { emit8(c,0x48); emit8(c,0xBE); emit64(c, v); }
void emitMovR10Imm64(std::vector<uint8_t>& c, uint64_t v) { emit8(c,0x49); emit8(c,0xBA); emit64(c, v); }
void emitMovR8Imm64(std::vector<uint8_t>& c, uint64_t v)  { emit8(c,0x49); emit8(c,0xB8); emit64(c, v); }
void emitMovR9Imm64(std::vector<uint8_t>& c, uint64_t v)  { emit8(c,0x49); emit8(c,0xB9); emit64(c, v); }
void emitSyscall(std::vector<uint8_t>& c) { emit8(c, 0x0F); emit8(c, 0x05); }
void emitRet(std::vector<uint8_t>& c) { emit8(c, 0xC3); }
void emitPushRbp(std::vector<uint8_t>& c) { emit8(c, 0x55); }
void emitMovRbpRsp(std::vector<uint8_t>& c) { emitRexW(c); emit8(c, 0x89); emit8(c, 0xE5); } // mov rbp,rsp
void emitSubRspImm32(std::vector<uint8_t>& c, uint32_t n) { emitRexW(c); emit8(c, 0x81); emit8(c, 0xEC); emit32(c, n); }
void emitAddRspImm32(std::vector<uint8_t>& c, uint32_t n) { emitRexW(c); emit8(c, 0x81); emit8(c, 0xC4); emit32(c, n); }

// mov [rbp-disp], rax
void emitStoreRaxToStack(std::vector<uint8_t>& c, int32_t disp) {
    emitRexW(c); emit8(c, 0x89); emit8(c, 0x85); emit32(c, (uint32_t)disp); // mov [rbp+disp], rax (disp negative)
}
// mov rax, [rbp-disp]
void emitLoadRaxFromStack(std::vector<uint8_t>& c, int32_t disp) {
    emitRexW(c); emit8(c, 0x8B); emit8(c, 0x85); emit32(c, (uint32_t)disp);
}
// mov rsi, [rbp-disp]

// mov rdi, [rbp-disp]


// cmp rax, imm32 (sign-extended) ; actually cmp rax, rdx etc.
void emitXorRdiRdi(std::vector<uint8_t>& c) { emitRexW(c); emit8(c, 0x31); emit8(c, 0xFF); }

struct Fixup {
    size_t pos;          // where rel32 is
    std::string target;  // label name
    bool isCall = false;
};

int32_t slotDisp(int reg) {
    // [rbp - (reg+1)*8]
    return -((reg + 1) * 8);
}

// --- simple register allocator (M3) --------------------------------------
// Allocates vregs to a small physical-register pool; spills to stack slots.
// Caller-saved scratch (rax,rcx,rdx,rsi,rdi,r8,r9) are reserved for ops/ABI.
// Allocatable: r12,r13,r14,r15,rbx (callee-saved, survive calls). r10/r11 reserved as scratch.
struct RegAlloc {
    std::unordered_map<int,int> home; // vreg -> phys id, -1 = spill
    std::unordered_map<int,int32_t> spill;
    std::vector<int> usedCalleeSaved;
};

enum Phys { PH_R12=0, PH_R13=1, PH_R14=2, PH_R15=3, PH_RBX=4 };

static bool isCalleeSaved(int phys) { return phys >= PH_R12; }

RegAlloc allocateRegs(const IrFunction& fn) {
    RegAlloc a;
    std::vector<int> vregs;
    // collect vregs (params first, then dst regs)
    for (int i=0;i<(int)fn.params.size();++i) vregs.push_back(i);
    for (const auto& b : fn.blocks) for (const auto& ins : b.instructions) if (ins.dst.has_value()) vregs.push_back(*ins.dst);
    std::sort(vregs.begin(), vregs.end()); vregs.erase(std::unique(vregs.begin(), vregs.end()), vregs.end());
    const int poolSize = 5;
    int nextPhys = 0;
    int spillIndex = fn.nextRegister + 16;
    for (int v : vregs) {
        if (nextPhys < poolSize) {
            a.home[v] = nextPhys;
            a.usedCalleeSaved.push_back(nextPhys);
            nextPhys++;
        } else {
            a.home[v] = -1;
            a.spill[v] = -((spillIndex + 1) * 8);
            spillIndex++;
        }
    }
    std::sort(a.usedCalleeSaved.begin(), a.usedCalleeSaved.end());
    a.usedCalleeSaved.erase(std::unique(a.usedCalleeSaved.begin(), a.usedCalleeSaved.end()), a.usedCalleeSaved.end());
    return a;
}

static void emitMovRegToRax(std::vector<uint8_t>& c, int phys) {
    switch (phys) {
        case PH_R12: emit8(c,0x4C); emit8(c,0x89); emit8(c,0xE0); break; // mov rax,r12
        case PH_R13: emit8(c,0x4C); emit8(c,0x89); emit8(c,0xE8); break; // mov rax,r13
        case PH_R14: emit8(c,0x4C); emit8(c,0x89); emit8(c,0xF0); break; // mov rax,r14
        case PH_R15: emit8(c,0x4C); emit8(c,0x89); emit8(c,0xF8); break; // mov rax,r15
        case PH_RBX: emitRexW(c); emit8(c,0x89); emit8(c,0xD8); break;    // mov rax,rbx
    }
}
static void emitMovRaxToReg(std::vector<uint8_t>& c, int phys) {
    switch (phys) {
        case PH_R12: emit8(c,0x49); emit8(c,0x89); emit8(c,0xC4); break; // mov r12,rax
        case PH_R13: emit8(c,0x49); emit8(c,0x89); emit8(c,0xC5); break; // mov r13,rax
        case PH_R14: emit8(c,0x49); emit8(c,0x89); emit8(c,0xC6); break; // mov r14,rax
        case PH_R15: emit8(c,0x49); emit8(c,0x89); emit8(c,0xC7); break; // mov r15,rax
        case PH_RBX: emitRexW(c); emit8(c,0x89); emit8(c,0xC3); break;    // mov rbx,rax
    }
}

static void loadVRegToRax(std::vector<uint8_t>& c, const RegAlloc& a, int vreg) {
    auto it = a.home.find(vreg);
    if (it != a.home.end() && it->second >= 0) { emitMovRegToRax(c, it->second); return; }
    auto is = a.spill.find(vreg);
    int32_t disp = (is != a.spill.end()) ? is->second : slotDisp(vreg);
    emitLoadRaxFromStack(c, disp);
}
static void storeRaxToVReg(std::vector<uint8_t>& c, const RegAlloc& a, int vreg) {
    auto it = a.home.find(vreg);
    if (it != a.home.end() && it->second >= 0) { emitMovRaxToReg(c, it->second); return; }
    auto is = a.spill.find(vreg);
    int32_t disp = (is != a.spill.end()) ? is->second : slotDisp(vreg);
    emitStoreRaxToStack(c, disp);
}

} // namespace

CodegenResult emitX86_64Elf(const IrModule& module, const std::string& outputPath) {
    CodegenResult result;

    // Build rodata: for each string, store u64 length + bytes + NUL padding
    std::vector<uint8_t> rodata;
    std::vector<uint64_t> stringOffsets;
    for (const auto& s : module.strings) {
        // align to 8
        while (rodata.size() % 8 != 0) rodata.push_back(0);
        stringOffsets.push_back(rodata.size());
        uint64_t len = s.size();
        for (int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff));
        for (unsigned char ch : s) rodata.push_back(ch);
        rodata.push_back(0); // NUL terminator (convenience)
    }
    // newline string
    while (rodata.size() % 8 != 0) rodata.push_back(0);
    uint64_t newlineOffset = rodata.size();
    { uint64_t len = 1; for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff)); rodata.push_back('\n'); rodata.push_back(0); }
    // bool strings
    while (rodata.size() % 8 != 0) rodata.push_back(0);
    uint64_t trueOffset = rodata.size();
    { const std::string ts = "true"; uint64_t len = ts.size(); for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff)); rodata.insert(rodata.end(), ts.begin(), ts.end()); rodata.push_back(0); }
    while (rodata.size() % 8 != 0) rodata.push_back(0);
    uint64_t falseOffset = rodata.size();
    { const std::string fs = "false"; uint64_t len = fs.size(); for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff)); rodata.insert(rodata.end(), fs.begin(), fs.end()); rodata.push_back(0); }

    std::vector<uint8_t> code;
    std::unordered_map<std::string, size_t> labels;
    std::vector<Fixup> fixups;

    auto bindLabel = [&](const std::string& name) { labels[name] = code.size(); };
    auto addFixup = [&](const std::string& target, bool isCall) {
        Fixup f; f.pos = code.size(); f.target = target; f.isCall = isCall;
        fixups.push_back(f);
        emit32(code, 0); // placeholder
    };

    // _start
    bindLabel("_start");
    // call main
    emit8(code, 0xE8);
    addFixup("fn.main", true);
    // exit(0)
    emitMovRaxImm64(code, 60);
    emitXorRdiRdi(code);
    emitSyscall(code);

    // If no main, also provide fallback: exit(0)
    // (call above would fail to resolve; we ensure main exists below)

    for (const auto& fn : module.functions) {
        bindLabel("fn." + fn.name);
        RegAlloc alloc = allocateRegs(fn);
        // prologue
        emitPushRbp(code);
        emitMovRbpRsp(code);
        // save callee-saved regs used by allocator
        for (int phys : alloc.usedCalleeSaved) {
            if (phys == PH_RBX) { emit8(code,0x53); } // push rbx
            else if (phys == PH_R12) { emit8(code,0x41); emit8(code,0x54); }
            else if (phys == PH_R13) { emit8(code,0x41); emit8(code,0x55); }
            else if (phys == PH_R14) { emit8(code,0x41); emit8(code,0x56); }
            else if (phys == PH_R15) { emit8(code,0x41); emit8(code,0x57); }
        }
        int frameSlots = fn.nextRegister + 32;
        // add spill slots
        for (const auto& kv : alloc.spill) frameSlots = std::max(frameSlots, (-kv.second/8) + 2);
        uint32_t frameBytes = (uint32_t)((frameSlots * 8 + 15) & ~15);
        if (frameBytes > 0) emitSubRspImm32(code, frameBytes);
        // ABI arg regs -> param vregs
        for (size_t pi = 0; pi < fn.params.size() && pi < 6; ++pi) {
            // load arg into rax then store to vreg home
            switch (pi) {
                case 0: emitRexW(code); emit8(code,0x89); emit8(code,0xF8); break; // mov rax,rdi
                case 1: emitRexW(code); emit8(code,0x89); emit8(code,0xF0); break; // mov rax,rsi
                case 2: emitRexW(code); emit8(code,0x89); emit8(code,0xD0); break; // mov rax,rdx
                case 3: emitRexW(code); emit8(code,0x89); emit8(code,0xC8); break; // mov rax,rcx
                case 4: emit8(code,0x4C); emit8(code,0x89); emit8(code,0xC0); break; // mov rax,r8
                case 5: emit8(code,0x4C); emit8(code,0x89); emit8(code,0xC8); break; // mov rax,r9
            }
            storeRaxToVReg(code, alloc, (int)pi);
        }

        // Map blocks by label (we emit in order, but need jumps)
        // First pass: record block positions as we emit.
        std::unordered_map<std::string, size_t> blockPos;
        struct BlockFixup { size_t pos; std::string target; enum Kind { Jmp, Je, Jne } kind; };
        std::vector<BlockFixup> blockFixups;

        auto emitBlockJmp = [&](const std::string& target) {
            emit8(code, 0xE9);
            BlockFixup bf; bf.pos = code.size(); bf.target = target; bf.kind = BlockFixup::Jmp;
            blockFixups.push_back(bf); emit32(code, 0);
        };
        auto emitBlockJe = [&](const std::string& target) {
            emit8(code, 0x0F); emit8(code, 0x84);
            BlockFixup bf; bf.pos = code.size(); bf.target = target; bf.kind = BlockFixup::Je;
            blockFixups.push_back(bf); emit32(code, 0);
        };
        auto emitBlockJne = [&](const std::string& target) {
            emit8(code, 0x0F); emit8(code, 0x85);
            BlockFixup bf; bf.pos = code.size(); bf.target = target; bf.kind = BlockFixup::Jne;
            blockFixups.push_back(bf); emit32(code, 0);
        };

        for (const auto& block : fn.blocks) {
            blockPos[block.label] = code.size();
            for (const auto& ins : block.instructions) {
                switch (ins.op) {
                    case IrOp::ConstStr: {
                        if (!ins.dst.has_value() || ins.stringIndex < 0 || (size_t)ins.stringIndex >= stringOffsets.size()) break;
                        // rax = rodataAddr + stringOffsets[idx]  (patched later)
                        emitRexW(code); emit8(code, 0xB8); // movabs rax, imm64
                        // store relocation marker: absolute address to patch
                        size_t immPos = code.size();
                        emit64(code, stringOffsets[(size_t)ins.stringIndex]); // temp: offset, patched to addr
                        // mark as rodata address patch
                        fixups.push_back(Fixup{immPos, "__rodata__:" + std::to_string(stringOffsets[(size_t)ins.stringIndex]), false});
                        storeRaxToVReg(code, alloc, *ins.dst);
                        break;
                    }
                    case IrOp::ConstI64: {
                        if (!ins.dst.has_value() || ins.args.empty()) break;
                        int64_t v = (ins.args[0].kind == IrValue::Kind::ImmI64) ? ins.args[0].i64 : 0;
                        emitMovRaxImm64(code, (uint64_t)v);
                        storeRaxToVReg(code, alloc, *ins.dst);
                        break;
                    }
                    case IrOp::ConstBool: {
                        if (!ins.dst.has_value() || ins.args.empty()) break;
                        uint64_t v = (ins.args[0].kind == IrValue::Kind::ImmBool && ins.args[0].b) ? 1 : 0;
                        emitMovRaxImm64(code, v);
                        storeRaxToVReg(code, alloc, *ins.dst);
                        break;
                    }
                    case IrOp::Move: {
                        if (!ins.dst.has_value() || ins.args.empty()) break;
                        if (ins.args[0].kind == IrValue::Kind::Reg) {
                            loadVRegToRax(code, alloc, ins.args[0].reg);
                            storeRaxToVReg(code, alloc, *ins.dst);
                        }
                        break;
                    }
                    case IrOp::Call: {
                        if (ins.symbol == "lynx_rt_print_bool" && ins.args.size() == 1 && ins.args[0].kind == IrValue::Kind::Reg) {
                            loadVRegToRax(code, alloc, ins.args[0].reg);
                            // rsi = false blob by default
                            emit8(code,0x48); emit8(code,0xBE); // movabs rsi, imm64
                            fixups.push_back(Fixup{code.size(), "__rodata__:" + std::to_string(falseOffset), false});
                            emit64(code, 0);
                            emitRexW(code); emit8(code,0x83); emit8(code,0xF8); emit8(code,0x00); // cmp rax,0
                            emit8(code,0x74); emit8(code,0x0A); // je skip (over movabs rsi,true)
                            emit8(code,0x48); emit8(code,0xBE); // movabs rsi, imm64 true
                            fixups.push_back(Fixup{code.size(), "__rodata__:" + std::to_string(trueOffset), false});
                            emit64(code, 0);
                            // skip label here
                            emitRexW(code); emit8(code, 0x8B); emit8(code, 0x16); // mov rdx,[rsi]
                            emitRexW(code); emit8(code, 0x83); emit8(code, 0xC6); emit8(code, 0x08); // add rsi,8
                            emitMovRaxImm64(code, 1);
                            emitMovRdiImm64(code, 1);
                            emitSyscall(code);
                        } else if (ins.symbol == "lynx_rt_print_i64" && ins.args.size() == 1 && ins.args[0].kind == IrValue::Kind::Reg) {
                            emit8(code,0x53); // push rbx (callee-saved)
                            loadVRegToRax(code, alloc, ins.args[0].reg);
                            // build decimal string on stack
                            emitRexW(code); emit8(code,0x89); emit8(code,0xE6); // mov rsi, rsp
                            emitRexW(code); emit8(code,0x83); emit8(code,0xEE); emit8(code,0x20); // sub rsi, 32
                            emitRexW(code); emit8(code,0x89); emit8(code,0xF3); // mov rbx, rsi
                            emitRexW(code); emit8(code,0x83); emit8(code,0xC3); emit8(code,0x1F); // add rbx, 31
                            emit8(code,0x41); emit8(code,0xB8); emit32(code,0); // mov r8d,0
                            emitRexW(code); emit8(code,0x83); emit8(code,0xF8); emit8(code,0x00); // cmp rax,0
                            emit8(code,0x7D); emit8(code,0x09); // jge skip neg
                            emitRexW(code); emit8(code,0xF7); emit8(code,0xD8); // neg rax
                            emit8(code,0x41); emit8(code,0xB8); emit32(code,1); // mov r8d,1
                            size_t loopPos = code.size();
                            emit8(code,0xBA); emit32(code,0); // mov edx,0
                            emitRexW(code); emit8(code,0xB9); emit64(code,10); // mov rcx,10
                            emitRexW(code); emit8(code,0xF7); emit8(code,0xF1); // div rcx
                            emit8(code,0x80); emit8(code,0xC2); emit8(code,(uint8_t)'0'); // add dl,'0'
                            emit8(code,0x88); emit8(code,0x13); // mov [rbx],dl
                            emitRexW(code); emit8(code,0x83); emit8(code,0xEB); emit8(code,0x01); // sub rbx,1
                            emitRexW(code); emit8(code,0x83); emit8(code,0xF8); emit8(code,0x00); // cmp rax,0
                            emit8(code,0x0F); emit8(code,0x85); int32_t rel = (int32_t)((int64_t)loopPos - (int64_t)(code.size()+4)); emit32(code,(uint32_t)rel);
                            emit8(code,0x41); emit8(code,0x83); emit8(code,0xF8); emit8(code,0x00); // cmp r8d,0
                            emit8(code,0x74); emit8(code,0x07); // je skip minus
                            emit8(code,0xC6); emit8(code,0x03); emit8(code,(uint8_t)'-'); // mov byte [rbx],'-'
                            emitRexW(code); emit8(code,0x83); emit8(code,0xEB); emit8(code,0x01); // sub rbx,1
                            emitRexW(code); emit8(code,0x8D); emit8(code,0x73); emit8(code,0x01); // lea rsi,[rbx+1]
                            emitRexW(code); emit8(code,0x89); emit8(code,0xE2); // mov rdx,rsp
                            emitRexW(code); emit8(code,0x29); emit8(code,0xF2); // sub rdx,rsi
                            emitMovRaxImm64(code, 1); emitMovRdiImm64(code, 1); emitSyscall(code);
                            emit8(code,0x5B); // pop rbx
                        } else if (ins.symbol == "lynx_rt_print_value" && ins.args.size() == 1 && ins.args[0].kind == IrValue::Kind::Reg) {
                            loadVRegToRax(code, alloc, ins.args[0].reg); emitRexW(code); emit8(code,0x89); emit8(code,0xC6); /* mov rsi,rax */
                            emitRexW(code); emit8(code, 0x8B); emit8(code, 0x16); // mov rdx,[rsi]
                            emitRexW(code); emit8(code, 0x83); emit8(code, 0xC6); emit8(code, 0x08); // add rsi,8
                            emitMovRaxImm64(code, 1);
                            emitMovRdiImm64(code, 1);
                            emitSyscall(code);
                        } else if (ins.symbol == "lynx_rt_print_newline") {
                            emitMovRaxImm64(code, 1);
                            emitMovRdiImm64(code, 1);
                            emitRexW(code); emit8(code, 0xBE);
                            size_t immPos = code.size();
                            emit64(code, newlineOffset);
                            fixups.push_back(Fixup{immPos, "__rodata__:" + std::to_string(newlineOffset), false});
                            emitRexW(code); emit8(code, 0x83); emit8(code, 0xC6); emit8(code, 0x08);
                            emitMovRdxImm64(code, 1);
                            emitSyscall(code);
                        } else {
                            // generic call (SysV ABI)
                            for (size_t ai = 0; ai < ins.args.size() && ai < 6; ++ai) {
                                const auto& v = ins.args[ai];
                                if (v.kind == IrValue::Kind::Reg) loadVRegToRax(code, alloc, v.reg);
                                else if (v.kind == IrValue::Kind::ImmI64) emitMovRaxImm64(code, (uint64_t)v.i64);
                                else if (v.kind == IrValue::Kind::ImmBool) emitMovRaxImm64(code, v.b?1:0);
                                else emitMovRaxImm64(code, 0);
                                switch (ai) {
                                    case 0: emitRexW(code); emit8(code,0x89); emit8(code,0xC7); break; // mov rdi,rax
                                    case 1: emitRexW(code); emit8(code,0x89); emit8(code,0xC6); break; // mov rsi,rax
                                    case 2: emitRexW(code); emit8(code,0x89); emit8(code,0xC2); break; // mov rdx,rax
                                    case 3: emitRexW(code); emit8(code,0x89); emit8(code,0xC1); break; // mov rcx,rax
                                    case 4: emit8(code,0x49); emit8(code,0x89); emit8(code,0xC0); break; // mov r8,rax
                                    case 5: emit8(code,0x49); emit8(code,0x89); emit8(code,0xC1); break; // mov r9,rax
                                }
                            }
                            emit8(code, 0xE8);
                            fixups.push_back(Fixup{code.size(), "fn." + ins.symbol, true});
                            emit32(code, 0);
                            if (ins.dst.has_value()) storeRaxToVReg(code, alloc, *ins.dst);
                        }
                        break;
                    }
                    case IrOp::Add:
                    case IrOp::Sub:
                    case IrOp::Mul: {
                        if (!ins.dst.has_value() || ins.args.size() < 2) break;
                        // load arg1 -> rcx, then arg0 -> rax (avoid clobber)
                        if (ins.args[1].kind == IrValue::Kind::Reg) { loadVRegToRax(code, alloc, ins.args[1].reg); emitRexW(code); emit8(code,0x89); emit8(code,0xC1); } /* mov rcx,rax */
                        else if (ins.args[1].kind == IrValue::Kind::ImmI64) { emitRexW(code); emit8(code,0xB9); emit64(code,(uint64_t)ins.args[1].i64); }
                        if (ins.args[0].kind == IrValue::Kind::Reg) loadVRegToRax(code, alloc, ins.args[0].reg);
                        else if (ins.args[0].kind == IrValue::Kind::ImmI64) emitMovRaxImm64(code, (uint64_t)ins.args[0].i64);
                        if (ins.op == IrOp::Add) { emitRexW(code); emit8(code,0x01); emit8(code,0xC8); } // add rax,rcx
                        else if (ins.op == IrOp::Sub) { emitRexW(code); emit8(code,0x29); emit8(code,0xC8); } // sub rax,rcx
                        else { emitRexW(code); emit8(code,0x0F); emit8(code,0xAF); emit8(code,0xC1); } // imul rax,rcx
                        storeRaxToVReg(code, alloc, *ins.dst);
                        break;
                    }
                    case IrOp::Div:
                    case IrOp::Mod: {
                        if (!ins.dst.has_value() || ins.args.size() < 2) break;
                        // load arg1 -> rcx, then arg0 -> rax (avoid clobber)
                        if (ins.args[1].kind == IrValue::Kind::Reg) { loadVRegToRax(code, alloc, ins.args[1].reg); emitRexW(code); emit8(code,0x89); emit8(code,0xC1); } /* mov rcx,rax */
                        else if (ins.args[1].kind == IrValue::Kind::ImmI64) { emitRexW(code); emit8(code,0xB9); emit64(code,(uint64_t)ins.args[1].i64); }
                        if (ins.args[0].kind == IrValue::Kind::Reg) loadVRegToRax(code, alloc, ins.args[0].reg);
                        else if (ins.args[0].kind == IrValue::Kind::ImmI64) emitMovRaxImm64(code, (uint64_t)ins.args[0].i64);
                        emitRexW(code); emit8(code,0x99); // cqo
                        emitRexW(code); emit8(code,0xF7); emit8(code,0xF9); // idiv rcx
                        if (ins.op == IrOp::Mod) { emitRexW(code); emit8(code,0x89); emit8(code,0xD0); } // mov rax,rdx
                        storeRaxToVReg(code, alloc, *ins.dst);
                        break;
                    }
                    case IrOp::Neg: {
                        if (!ins.dst.has_value() || ins.args.empty()) break;
                        if (ins.args[0].kind == IrValue::Kind::Reg) loadVRegToRax(code, alloc, ins.args[0].reg);
                        else if (ins.args[0].kind == IrValue::Kind::ImmI64) emitMovRaxImm64(code, (uint64_t)ins.args[0].i64);
                        emitRexW(code); emit8(code,0xF7); emit8(code,0xD8); // neg rax
                        storeRaxToVReg(code, alloc, *ins.dst);
                        break;
                    }
                    case IrOp::CmpEq:
                    case IrOp::CmpNe:
                    case IrOp::CmpLt:
                    case IrOp::CmpLe:
                    case IrOp::CmpGt:
                    case IrOp::CmpGe: {
                        if (!ins.dst.has_value() || ins.args.size() < 2) break;
                        // load arg1 -> rcx, then arg0 -> rax (avoid clobber)
                        if (ins.args[1].kind == IrValue::Kind::Reg) { loadVRegToRax(code, alloc, ins.args[1].reg); emitRexW(code); emit8(code,0x89); emit8(code,0xC1); } /* mov rcx,rax */
                        else if (ins.args[1].kind == IrValue::Kind::ImmI64) { emitRexW(code); emit8(code,0xB9); emit64(code,(uint64_t)ins.args[1].i64); }
                        if (ins.args[0].kind == IrValue::Kind::Reg) loadVRegToRax(code, alloc, ins.args[0].reg);
                        else if (ins.args[0].kind == IrValue::Kind::ImmI64) emitMovRaxImm64(code, (uint64_t)ins.args[0].i64);
                        emitRexW(code); emit8(code,0x39); emit8(code,0xC8); // cmp rax,rcx
                        uint8_t cc = 0x94; // sete
                        if (ins.op == IrOp::CmpNe) cc = 0x95;
                        else if (ins.op == IrOp::CmpLt) cc = 0x9C;
                        else if (ins.op == IrOp::CmpLe) cc = 0x9E;
                        else if (ins.op == IrOp::CmpGt) cc = 0x9F;
                        else if (ins.op == IrOp::CmpGe) cc = 0x9D;
                        emit8(code,0x0F); emit8(code,cc); emit8(code,0xC0); // setcc al
                        emitRexW(code); emit8(code,0x0F); emit8(code,0xB6); emit8(code,0xC0); // movzx rax,al
                        storeRaxToVReg(code, alloc, *ins.dst);
                        break;
                    }
                    case IrOp::Ret: {
                        if (!ins.args.empty()) {
                            const auto& v = ins.args[0];
                            if (v.kind == IrValue::Kind::Reg) loadVRegToRax(code, alloc, v.reg);
                            else if (v.kind == IrValue::Kind::ImmI64) emitMovRaxImm64(code, (uint64_t)v.i64);
                            else if (v.kind == IrValue::Kind::ImmBool) emitMovRaxImm64(code, v.b?1:0);
                        }
                        // epilogue: restore callee-saved then leave
                        if (frameBytes > 0) emitAddRspImm32(code, frameBytes);
                        for (auto it = alloc.usedCalleeSaved.rbegin(); it != alloc.usedCalleeSaved.rend(); ++it) {
                            int phys = *it;
                            if (phys == PH_RBX) { emit8(code,0x5B); }
                            else if (phys == PH_R12) { emit8(code,0x41); emit8(code,0x5C); }
                            else if (phys == PH_R13) { emit8(code,0x41); emit8(code,0x5D); }
                            else if (phys == PH_R14) { emit8(code,0x41); emit8(code,0x5E); }
                            else if (phys == PH_R15) { emit8(code,0x41); emit8(code,0x5F); }
                        }
                        emit8(code,0x5D); // pop rbp
                        emitRet(code);
                        break;
                    }
                    case IrOp::Br: {
                        emitBlockJmp(ins.label);
                        break;
                    }
                    case IrOp::CBr: {
                        if (ins.args.empty()) break;
                        // load cond
                        if (ins.args[0].kind == IrValue::Kind::Reg) {
                            loadVRegToRax(code, alloc, ins.args[0].reg);
                        } else if (ins.args[0].kind == IrValue::Kind::ImmBool) {
                            emitMovRaxImm64(code, ins.args[0].b ? 1 : 0);
                        }
                        // cmp rax, 0
                        emitRexW(code); emit8(code, 0x83); emit8(code, 0xF8); emit8(code, 0x00); // cmp rax, 0
                        emitBlockJne(ins.label); // if true jump to true label
                        emitBlockJmp(ins.labelFalse);
                        break;
                    }
                    default:
                        // unsupported op in M1 codegen - skip
                        break;
                }
            }
        }

        // patch block fixups
        for (const auto& bf : blockFixups) {
            auto it = blockPos.find(bf.target);
            if (it == blockPos.end()) continue;
            size_t target = it->second;
            size_t insnEnd = bf.pos + 4;
            if (bf.kind == BlockFixup::Je || bf.kind == BlockFixup::Jne) insnEnd = bf.pos + 4; // rel32 is at pos, insn is 2 bytes opcode before? wait
            // we emitted: for jmp: E9 <rel32> so rel32 at pos, next insn at pos+4
            // for je/jne: 0F 84/85 <rel32> so rel32 at pos, next at pos+4
            int32_t rel = (int32_t)((int64_t)target - (int64_t)insnEnd);
            emit32At(code, bf.pos, (uint32_t)rel);
        }

        // ensure function ends with ret
        if (code.empty() || code.back() != 0xC3) { emit8(code, 0xC9); emitRet(code); }
    }

    // --- M5 runtime helpers (Linux x86-64) ---
    {
        uint64_t panicMsgOff = (uint64_t)rodata.size();
        const std::string panicMsg = "native runtime error\n";
        uint64_t panicLen = panicMsg.size();
        // store as blob: [len:u64][bytes][0]
        for (int i=0;i<8;i++) rodata.push_back((uint8_t)((panicLen>>(8*i))&0xff));
        rodata.insert(rodata.end(), panicMsg.begin(), panicMsg.end());
        rodata.push_back(0);

        // __lynx_panic: write fixed message to stderr and exit(1)
        bindLabel("__lynx_panic");
        emitMovRaxImm64(code, 1);            // sys_write
        emitMovRdiImm64(code, 2);            // fd=stderr
        emit8(code,0x48); emit8(code,0xBE); // movabs rsi, imm64
        fixups.push_back({code.size(), "__rodata__:" + std::to_string(panicMsgOff + 8), false});
        emit64(code, 0);
        emitMovRdxImm64(code, panicLen);
        emitSyscall(code);
        emitMovRaxImm64(code, 60);           // sys_exit
        emitMovRdiImm64(code, 1);
        emitSyscall(code);
        emitRet(code);

        // __lynx_alloc: rdi=size -> rax=ptr (mmap anonymous RW)
        bindLabel("__lynx_alloc");
        emit8(code,0x48); emit8(code,0x89); emit8(code,0xFE); // mov rsi, rdi (len)
        emitMovRdiImm64(code, 0);                              // addr=NULL
        emitMovRdxImm64(code, 3);                              // PROT_READ|PROT_WRITE
        emitMovR10Imm64(code, 0x22);                           // MAP_PRIVATE|MAP_ANONYMOUS
        emitMovR8Imm64(code, (uint64_t)-1);                    // fd=-1
        emitMovR9Imm64(code, 0);                               // offset=0
        emitMovRaxImm64(code, 9);                              // sys_mmap
        emitSyscall(code);
        emitRet(code);

        // fn.memoryAllocate(size=rdi) -> rax
        bindLabel("fn.memoryAllocate");
        emit8(code,0x48); emit8(code,0x89); emit8(code,0xFE); // mov rsi,rdi (len)
        emitMovRdiImm64(code,0);                              // addr=NULL
        emitMovRdxImm64(code,3);                              // PROT_READ|PROT_WRITE
        emitMovR10Imm64(code,0x22);                           // MAP_PRIVATE|MAP_ANONYMOUS
        emitMovR8Imm64(code,(uint64_t)-1);                    // fd=-1
        emitMovR9Imm64(code,0);                               // offset=0
        emitMovRaxImm64(code,9); emitSyscall(code); emitRet(code);

        // fn.memoryAllocateZeroed(count=rdi,size=rsi) -> rax
        bindLabel("fn.memoryAllocateZeroed");
        emitRexW(code); emit8(code,0x89); emit8(code,0xF8); // mov rax,rdi
        emitRexW(code); emit8(code,0x0F); emit8(code,0xAF); emit8(code,0xC6); // imul rax,rsi
        emit8(code,0x48); emit8(code,0x89); emit8(code,0xC6); // mov rsi,rax (len)
        emitMovRdiImm64(code,0);
        emitMovRdxImm64(code,3);
        emitMovR10Imm64(code,0x22);
        emitMovR8Imm64(code,(uint64_t)-1);
        emitMovR9Imm64(code,0);
        emitMovRaxImm64(code,9); emitSyscall(code); emitRet(code);

        // fn.memoryFree(addr=rdi) -> 0 (no-op for M1)
        bindLabel("fn.memoryFree");
        emitMovRaxImm64(code,0); emitRet(code);

        // fn.memoryReallocate(addr=rdi,newSize=rsi) -> allocate new
        bindLabel("fn.memoryReallocate");
        emit8(code,0x48); emit8(code,0x89); emit8(code,0xF7); // mov rdi,rsi
        emit8(code,0x48); emit8(code,0x89); emit8(code,0xFE); // mov rsi,rdi
        emitMovRdiImm64(code,0); emitMovRdxImm64(code,3); emitMovR10Imm64(code,0x22); emitMovR8Imm64(code,(uint64_t)-1); emitMovR9Imm64(code,0);
        emitMovRaxImm64(code,9); emitSyscall(code); emitRet(code);

        // fn.memoryCopy(dst=rdi,src=rsi,n=rdx)
        bindLabel("fn.memoryCopy");
        emit8(code,0x48); emit8(code,0x89); emit8(code,0xD1); // mov rcx,rdx
        emit8(code,0xF3); emit8(code,0xA4); // rep movsb
        emitMovRaxImm64(code,0); emitRet(code);

        // fn.memorySet(dst=rdi,byte=rsi,n=rdx)
        bindLabel("fn.memorySet");
        emit8(code,0x48); emit8(code,0x89); emit8(code,0xF0); // mov rax,rsi
        emit8(code,0x48); emit8(code,0x89); emit8(code,0xD1); // mov rcx,rdx
        emit8(code,0xF3); emit8(code,0xAA); // rep stosb
        emitMovRaxImm64(code,0); emitRet(code);

        // read helpers: (addr=rdi, offset=rsi) -> rax
        bindLabel("fn.memoryReadInt64");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); // add rdi,rsi
        emit8(code,0x48); emit8(code,0x8B); emit8(code,0x07); // mov rax,[rdi]
        emitRet(code);
        bindLabel("fn.memoryReadUInt64");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x48); emit8(code,0x8B); emit8(code,0x07); emitRet(code);
        bindLabel("fn.memoryReadInt32");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x48); emit8(code,0x63); emit8(code,0x07); emitRet(code); // movsxd rax,[rdi]
        bindLabel("fn.memoryReadUInt32");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x8B); emit8(code,0x07); emitRet(code); // mov eax,[rdi]
        bindLabel("fn.memoryReadInt16");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x48); emit8(code,0x0F); emit8(code,0xBF); emit8(code,0x07); emitRet(code); // movsx rax,word [rdi]
        bindLabel("fn.memoryReadUInt16");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x48); emit8(code,0x0F); emit8(code,0xB7); emit8(code,0x07); emitRet(code); // movzx rax,word [rdi]
        bindLabel("fn.memoryReadInt8");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x48); emit8(code,0x0F); emit8(code,0xBE); emit8(code,0x07); emitRet(code); // movsx rax,byte [rdi]
        bindLabel("fn.memoryReadUInt8");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x48); emit8(code,0x0F); emit8(code,0xB6); emit8(code,0x07); emitRet(code); // movzx rax,byte [rdi]

        // write helpers: (addr=rdi, offset=rsi, value=rdx) -> 0
        bindLabel("fn.memoryWriteInt64");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x48); emit8(code,0x89); emit8(code,0x17); emitMovRaxImm64(code,0); emitRet(code);
        bindLabel("fn.memoryWriteUInt64");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x48); emit8(code,0x89); emit8(code,0x17); emitMovRaxImm64(code,0); emitRet(code);
        bindLabel("fn.memoryWriteInt32");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x89); emit8(code,0x17); emitMovRaxImm64(code,0); emitRet(code);
        bindLabel("fn.memoryWriteUInt32");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x89); emit8(code,0x17); emitMovRaxImm64(code,0); emitRet(code);
        bindLabel("fn.memoryWriteInt16");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x66); emit8(code,0x89); emit8(code,0x17); emitMovRaxImm64(code,0); emitRet(code);
        bindLabel("fn.memoryWriteUInt16");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x66); emit8(code,0x89); emit8(code,0x17); emitMovRaxImm64(code,0); emitRet(code);
        bindLabel("fn.memoryWriteInt8");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x88); emit8(code,0x17); emitMovRaxImm64(code,0); emitRet(code);
        bindLabel("fn.memoryWriteUInt8");
        emit8(code,0x48); emit8(code,0x01); emit8(code,0xF7); emit8(code,0x88); emit8(code,0x17); emitMovRaxImm64(code,0); emitRet(code);

        // SIMD load/store helpers (unrolled, constant-shape by name)
        auto emitCallFn = [&](const std::string& name){
            emit8(code,0xE8); fixups.push_back(Fixup{code.size(), "fn."+name, true}); emit32(code,0);
        };
        auto emitPush = [&](uint8_t b){ emit8(code,b); };
        auto emitPop = [&](uint8_t b){ emit8(code,b); };
        // fn.lynx_rt_simdLoadInt32x4(addr=rdi, offset=rsi) -> rax ptr
        bindLabel("fn.lynx_rt_simdLoadInt32x4");
        emitPush(0x53); emitPush(0x41); emitPush(0x54); emitPush(0x41); emitPush(0x55); emitPush(0x41); emitPush(0x56); // push rbx,r12,r13,r14
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xFC); // mov r12,rdi
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xF5); // mov r13,rsi
        emitMovRdiImm64(code,48); emitCallFn("memoryAllocate");
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xC6); // mov r14,rax
        // lanes=4 at [r14]
        emit8(code,0x49); emit8(code,0xC7); emit8(code,0x06); emit32(code,4); // mov qword [r14],4
        // kind=0 at [r14+8]
        emit8(code,0x49); emit8(code,0xC7); emit8(code,0x46); emit8(code,0x08); emit32(code,0); // mov qword [r14+8],0
        for(int i=0;i<4;i++){
            // rdi = r12 + r13 + i*4
            emit8(code,0x4C); emit8(code,0x89); emit8(code,0xE7); // mov rdi,r12
            emit8(code,0x4C); emit8(code,0x01); emit8(code,0xEF); // add rdi,r13
            if(i>0){ emit8(code,0x48); emit8(code,0x83); emit8(code,0xC7); emit8(code,(uint8_t)(i*4)); } // add rdi,imm8
            // movsxd rax, [rdi]
            emit8(code,0x48); emit8(code,0x63); emit8(code,0x07);
            // mov [r14 + 16 + i*8], rax
            emit8(code,0x49); emit8(code,0x89); emit8(code,0x46); emit8(code,(uint8_t)(16+i*8));
        }
        emit8(code,0x4C); emit8(code,0x89); emit8(code,0xF0); // mov rax,r14
        emitPop(0x41); emitPop(0x5E); emitPop(0x41); emitPop(0x5D); emitPop(0x41); emitPop(0x5C); emitPop(0x5B); // pop r14,r13,r12,rbx
        emitRet(code);

        // fn.lynx_rt_simdLoadInt64x2(addr=rdi, offset=rsi) -> rax ptr
        bindLabel("fn.lynx_rt_simdLoadInt64x2");
        emitPush(0x53); emitPush(0x41); emitPush(0x54); emitPush(0x41); emitPush(0x55); emitPush(0x41); emitPush(0x56);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xFC);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xF5);
        emitMovRdiImm64(code,32); emitCallFn("memoryAllocate");
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xC6);
        emit8(code,0x49); emit8(code,0xC7); emit8(code,0x06); emit32(code,2);
        emit8(code,0x49); emit8(code,0xC7); emit8(code,0x46); emit8(code,0x08); emit32(code,1);
        for(int i=0;i<2;i++){
            emit8(code,0x4C); emit8(code,0x89); emit8(code,0xE7);
            emit8(code,0x4C); emit8(code,0x01); emit8(code,0xEF);
            if(i>0){ emit8(code,0x48); emit8(code,0x83); emit8(code,0xC7); emit8(code,(uint8_t)(i*8)); }
            emit8(code,0x48); emit8(code,0x8B); emit8(code,0x07); // mov rax,[rdi]
            emit8(code,0x49); emit8(code,0x89); emit8(code,0x46); emit8(code,(uint8_t)(16+i*8));
        }
        emit8(code,0x4C); emit8(code,0x89); emit8(code,0xF0);
        emitPop(0x41); emitPop(0x5E); emitPop(0x41); emitPop(0x5D); emitPop(0x41); emitPop(0x5C); emitPop(0x5B);
        emitRet(code);

        // fn.lynx_rt_simdStoreInt32x4(addr=rdi, offset=rsi, vec=rdx) -> rax 0
        bindLabel("fn.lynx_rt_simdStoreInt32x4");
        emitPush(0x53); emitPush(0x41); emitPush(0x54); emitPush(0x41); emitPush(0x55); emitPush(0x41); emitPush(0x56);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xFC); // r12=addr
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xF5); // r13=offset
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xD6); // r14=vec
        for(int i=0;i<4;i++){
            // rax = [r14 + 16 + i*8] (lane value)
            emit8(code,0x49); emit8(code,0x8B); emit8(code,0x46); emit8(code,(uint8_t)(16+i*8));
            // rdi = r12 + r13 + i*4
            emit8(code,0x4C); emit8(code,0x89); emit8(code,0xE7);
            emit8(code,0x4C); emit8(code,0x01); emit8(code,0xEF);
            if(i>0){ emit8(code,0x48); emit8(code,0x83); emit8(code,0xC7); emit8(code,(uint8_t)(i*4)); }
            // mov [rdi], eax
            emit8(code,0x89); emit8(code,0x07);
        }
        emitMovRaxImm64(code,0);
        emitPop(0x41); emitPop(0x5E); emitPop(0x41); emitPop(0x5D); emitPop(0x41); emitPop(0x5C); emitPop(0x5B);
        emitRet(code);

        // fn.lynx_rt_simdStoreInt64x2(addr=rdi, offset=rsi, vec=rdx) -> rax 0
        bindLabel("fn.lynx_rt_simdStoreInt64x2");
        emitPush(0x53); emitPush(0x41); emitPush(0x54); emitPush(0x41); emitPush(0x55); emitPush(0x41); emitPush(0x56);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xFC);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xF5);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xD6);
        for(int i=0;i<2;i++){
            emit8(code,0x49); emit8(code,0x8B); emit8(code,0x46); emit8(code,(uint8_t)(16+i*8));
            emit8(code,0x4C); emit8(code,0x89); emit8(code,0xE7);
            emit8(code,0x4C); emit8(code,0x01); emit8(code,0xEF);
            if(i>0){ emit8(code,0x48); emit8(code,0x83); emit8(code,0xC7); emit8(code,(uint8_t)(i*8)); }
            emit8(code,0x48); emit8(code,0x89); emit8(code,0x07);
        }
        emitMovRaxImm64(code,0);
        emitPop(0x41); emitPop(0x5E); emitPop(0x41); emitPop(0x5D); emitPop(0x41); emitPop(0x5C); emitPop(0x5B);
        emitRet(code);

        // fn.lynx_rt_simdLoadFloat32x4(addr=rdi, offset=rsi) -> rax ptr
        bindLabel("fn.lynx_rt_simdLoadFloat32x4");
        emitPush(0x53); emitPush(0x41); emitPush(0x54); emitPush(0x41); emitPush(0x55); emitPush(0x41); emitPush(0x56);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xFC);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xF5);
        emitMovRdiImm64(code,48); emitCallFn("memoryAllocate");
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xC6);
        emit8(code,0x49); emit8(code,0xC7); emit8(code,0x06); emit32(code,4);
        emit8(code,0x49); emit8(code,0xC7); emit8(code,0x46); emit8(code,0x08); emit32(code,2);
        for(int i=0;i<4;i++){
            emit8(code,0x4C); emit8(code,0x89); emit8(code,0xE7);
            emit8(code,0x4C); emit8(code,0x01); emit8(code,0xEF);
            if(i>0){ emit8(code,0x48); emit8(code,0x83); emit8(code,0xC7); emit8(code,(uint8_t)(i*4)); }
            emit8(code,0x8B); emit8(code,0x07); // mov eax,[rdi] (zero-extend to rax)
            emit8(code,0x49); emit8(code,0x89); emit8(code,0x46); emit8(code,(uint8_t)(16+i*8));
        }
        emit8(code,0x4C); emit8(code,0x89); emit8(code,0xF0);
        emitPop(0x41); emitPop(0x5E); emitPop(0x41); emitPop(0x5D); emitPop(0x41); emitPop(0x5C); emitPop(0x5B);
        emitRet(code);

        // fn.lynx_rt_simdLoadFloat64x2(addr=rdi, offset=rsi) -> rax ptr
        bindLabel("fn.lynx_rt_simdLoadFloat64x2");
        emitPush(0x53); emitPush(0x41); emitPush(0x54); emitPush(0x41); emitPush(0x55); emitPush(0x41); emitPush(0x56);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xFC);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xF5);
        emitMovRdiImm64(code,32); emitCallFn("memoryAllocate");
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xC6);
        emit8(code,0x49); emit8(code,0xC7); emit8(code,0x06); emit32(code,2);
        emit8(code,0x49); emit8(code,0xC7); emit8(code,0x46); emit8(code,0x08); emit32(code,3);
        for(int i=0;i<2;i++){
            emit8(code,0x4C); emit8(code,0x89); emit8(code,0xE7);
            emit8(code,0x4C); emit8(code,0x01); emit8(code,0xEF);
            if(i>0){ emit8(code,0x48); emit8(code,0x83); emit8(code,0xC7); emit8(code,(uint8_t)(i*8)); }
            emit8(code,0x48); emit8(code,0x8B); emit8(code,0x07);
            emit8(code,0x49); emit8(code,0x89); emit8(code,0x46); emit8(code,(uint8_t)(16+i*8));
        }
        emit8(code,0x4C); emit8(code,0x89); emit8(code,0xF0);
        emitPop(0x41); emitPop(0x5E); emitPop(0x41); emitPop(0x5D); emitPop(0x41); emitPop(0x5C); emitPop(0x5B);
        emitRet(code);

        // fn.lynx_rt_simdStoreFloat32x4(addr=rdi, offset=rsi, vec=rdx) -> rax 0
        bindLabel("fn.lynx_rt_simdStoreFloat32x4");
        emitPush(0x53); emitPush(0x41); emitPush(0x54); emitPush(0x41); emitPush(0x55); emitPush(0x41); emitPush(0x56);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xFC);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xF5);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xD6);
        for(int i=0;i<4;i++){
            emit8(code,0x49); emit8(code,0x8B); emit8(code,0x46); emit8(code,(uint8_t)(16+i*8));
            emit8(code,0x4C); emit8(code,0x89); emit8(code,0xE7);
            emit8(code,0x4C); emit8(code,0x01); emit8(code,0xEF);
            if(i>0){ emit8(code,0x48); emit8(code,0x83); emit8(code,0xC7); emit8(code,(uint8_t)(i*4)); }
            emit8(code,0x89); emit8(code,0x07);
        }
        emitMovRaxImm64(code,0);
        emitPop(0x41); emitPop(0x5E); emitPop(0x41); emitPop(0x5D); emitPop(0x41); emitPop(0x5C); emitPop(0x5B);
        emitRet(code);

        // fn.lynx_rt_simdStoreFloat64x2(addr=rdi, offset=rsi, vec=rdx) -> rax 0
        bindLabel("fn.lynx_rt_simdStoreFloat64x2");
        emitPush(0x53); emitPush(0x41); emitPush(0x54); emitPush(0x41); emitPush(0x55); emitPush(0x41); emitPush(0x56);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xFC);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xF5);
        emit8(code,0x49); emit8(code,0x89); emit8(code,0xD6);
        for(int i=0;i<2;i++){
            emit8(code,0x49); emit8(code,0x8B); emit8(code,0x46); emit8(code,(uint8_t)(16+i*8));
            emit8(code,0x4C); emit8(code,0x89); emit8(code,0xE7);
            emit8(code,0x4C); emit8(code,0x01); emit8(code,0xEF);
            if(i>0){ emit8(code,0x48); emit8(code,0x83); emit8(code,0xC7); emit8(code,(uint8_t)(i*8)); }
            emit8(code,0x48); emit8(code,0x89); emit8(code,0x07);
        }
        emitMovRaxImm64(code,0);
        emitPop(0x41); emitPop(0x5E); emitPop(0x41); emitPop(0x5D); emitPop(0x41); emitPop(0x5C); emitPop(0x5B);
        emitRet(code);

        bindLabel("fn.lynx_rt_abort");
        emitMovRdiImm64(code,1);
        emitMovRaxImm64(code,60);
        emitSyscall(code);
        emitRet(code);
    }

    // ensure main exists
    if (labels.find("fn.main") == labels.end()) {
        // create empty main
        bindLabel("fn.main");
        emitPushRbp(code); emitMovRbpRsp(code); emit8(code, 0xC9); emitRet(code);
    }

    // Layout for patching: must match writeElf64Executable (single RX segment).
    const uint64_t ehsize = 64;
    const uint64_t phentsize = 56;
    const uint64_t phnum = 1;
    const uint64_t headersSize = ehsize + phentsize * phnum;
    const uint64_t codeFileOff = (headersSize + 15) & ~uint64_t(15);
    const uint64_t rodataFileOff = (codeFileOff + code.size() + 15) & ~uint64_t(15);
    const uint64_t rodataAddr = 0x400000 + rodataFileOff;

    // Patch call fixups and rodata address fixups
    for (const auto& fx : fixups) {
        if (fx.target.rfind("__rodata__:", 0) == 0) {
            uint64_t off = std::stoull(fx.target.substr(std::string("__rodata__:").size()));
            uint64_t addr = rodataAddr + off;
            // patch imm64 at fx.pos
            for (int i=0;i<8;i++) code[fx.pos+i] = (uint8_t)((addr>>(8*i))&0xff);
            continue;
        }
        auto it = labels.find(fx.target);
        if (it == labels.end()) continue;
        int32_t rel = (int32_t)((int64_t)it->second - (int64_t)(fx.pos + 4));
        emit32At(code, fx.pos, (uint32_t)rel);
    }

    ElfWriteResult wr = writeElf64Executable(outputPath, 62 /*EM_X86_64*/, code, labels["_start"], rodata);
    if (!wr.ok) { result.error = wr.error; return result; }
    // chmod +x
    std::string chmodErr;
    // best effort
    ::chmod(outputPath.c_str(), 0755); // needs sys/stat.h
    result.ok = true;
    return result;
}

} // namespace compiler
} // namespace lynxer
