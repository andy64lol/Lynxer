#include "compiler_codegen_aarch64.hpp"
#include "compiler_elf.hpp"

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <sstream>
#include <unordered_map>
#include <vector>

namespace lynxer {
namespace compiler {
namespace {

void emit32(std::vector<uint8_t>& c, uint32_t v) {
    c.push_back((uint8_t)(v & 0xff)); c.push_back((uint8_t)((v>>8)&0xff));
    c.push_back((uint8_t)((v>>16)&0xff)); c.push_back((uint8_t)((v>>24)&0xff));
}
void patch32(std::vector<uint8_t>& c, size_t pos, uint32_t v) {
    c[pos]=(uint8_t)(v&0xff); c[pos+1]=(uint8_t)((v>>8)&0xff);
    c[pos+2]=(uint8_t)((v>>16)&0xff); c[pos+3]=(uint8_t)((v>>24)&0xff);
}
uint32_t rd(int r){return (uint32_t)(r&31);} 
uint32_t rn(int r){return (uint32_t)((r&31)<<5);} 
uint32_t rm(int r){return (uint32_t)((r&31)<<16);} 
uint32_t rt(int r){return (uint32_t)(r&31);} 
uint32_t rt2(int r){return (uint32_t)((r&31)<<10);} 

// basic instructions
uint32_t movz(int d,int imm16,int hw){ return 0xD2800000u | ((uint32_t)(hw&3)<<21) | ((uint32_t)(imm16&0xffff)<<5) | rd(d); }
uint32_t movk(int d,int imm16,int hw){ return 0xF2800000u | ((uint32_t)(hw&3)<<21) | ((uint32_t)(imm16&0xffff)<<5) | rd(d); }
uint32_t movn(int d,int imm16,int hw){ return 0x92800000u | ((uint32_t)(hw&3)<<21) | ((uint32_t)(imm16&0xffff)<<5) | rd(d); }
uint32_t orr_mov(int d,int n){ return 0xAA0003E0u | rm(n) | rd(d); } // mov d,n (ORR Xd,XZR,Xn)
uint32_t add_rr(int d,int n,int m){ return 0x8B000000u | rm(m) | rn(n) | rd(d); }
uint32_t sub_rr(int d,int n,int m){ return 0xCB000000u | rm(m) | rn(n) | rd(d); }
uint32_t add_imm(int d,int n,int imm12){ return 0x91000000u | ((uint32_t)(imm12&0xfff)<<10) | rn(n) | rd(d); }
uint32_t sub_imm(int d,int n,int imm12){ return 0xD1000000u | ((uint32_t)(imm12&0xfff)<<10) | rn(n) | rd(d); }
uint32_t mul_rr(int d,int n,int m){ return 0x9B007C00u | rm(m) | rn(n) | rd(d); }
uint32_t sdiv_rr(int d,int n,int m){ return 0x9AC00C00u | rm(m) | rn(n) | rd(d); }
uint32_t msub_rr(int d,int n,int m,int a){ return 0x9B008000u | rm(m) | ((uint32_t)(a&31)<<10) | rn(n) | rd(d); }
uint32_t subs_rr(int d,int n,int m){ return 0xEB000000u | rm(m) | rn(n) | rd(d); } // SUBS
uint32_t cmp_rr(int n,int m){ return subs_rr(31,n,m); }
uint32_t cset(int d,int cond){ // cond is AArch64 cond; CSET = CSINC d,xzr,xzr,invert(cond)
    uint32_t inv = (uint32_t)((cond^1)&0xf);
    return 0x9A9F07E0u | (inv<<12) | rd(d);
}
uint32_t b(int32_t imm26){ return 0x14000000u | ((uint32_t)imm26 & 0x03FFFFFFu); }
uint32_t bl(int32_t imm26){ return 0x94000000u | ((uint32_t)imm26 & 0x03FFFFFFu); }
uint32_t bcond(int cond,int32_t imm19){ return 0x54000000u | (((uint32_t)imm19 & 0x7FFFFu)<<5) | ((uint32_t)cond&0xf); }
uint32_t cbz(int t,int32_t imm19){ return 0xB4000000u | (((uint32_t)imm19 & 0x7FFFFu)<<5) | rt(t); }
uint32_t cbnz(int t,int32_t imm19){ return 0xB5000000u | (((uint32_t)imm19 & 0x7FFFFu)<<5) | rt(t); }
uint32_t ldr_uoff(int t,int n,int imm12_scaled){ return 0xF9400000u | ((uint32_t)(imm12_scaled&0xfff)<<10) | rn(n) | rt(t); }
uint32_t str_uoff(int t,int n,int imm12_scaled){ return 0xF9000000u | ((uint32_t)(imm12_scaled&0xfff)<<10) | rn(n) | rt(t); }
uint32_t ldp_so(int t1,int t2,int n,int imm7_scaled){ return 0xA9400000u | (((uint32_t)imm7_scaled&0x7f)<<15) | rt2(t2) | rn(n) | rt(t1); }
uint32_t stp_so(int t1,int t2,int n,int imm7_scaled){ return 0xA9000000u | (((uint32_t)imm7_scaled&0x7f)<<15) | rt2(t2) | rn(n) | rt(t1); }
uint32_t ret_instr(){ return 0xD65F03C0u; }
uint32_t svc0(){ return 0xD4000001u; }
uint32_t adr(int d,int32_t imm){ uint32_t immlo=(uint32_t)imm&3; uint32_t immhi=((uint32_t)imm>>2)&0x7ffff; return 0x10000000u | (immlo<<29) | (immhi<<5) | rd(d); }

void emit_mov_imm64(std::vector<uint8_t>& c,int d,uint64_t v){
    // movz/movk sequence
    bool first=true;
    for(int hw=0; hw<4; ++hw){
        uint16_t chunk = (uint16_t)((v>>(16*hw)) & 0xffff);
        if(chunk==0 && !(!first && hw==3)) { /* may skip zeros except ensure at least one */ }
        if(first){ emit32(c, movz(d, chunk, hw)); first=false; }
        else if(chunk!=0){ emit32(c, movk(d, chunk, hw)); }
    }
    if(first) emit32(c, movz(d,0,0));
}

struct Fixup { size_t pos; std::string target; enum Kind{BR26, BL26, BCOND19, ADR19_2} kind; };
struct RegAlloc {
    std::unordered_map<int,int> home; // vreg -> xreg or -1
    std::unordered_map<int,int32_t> spill; // vreg -> sp offset bytes
    std::vector<int> usedCalleeSaved; // x19..x28
    int frameBytes = 0;
    int spillBase = 0;
};

// AArch64 callee-saved pool: x19-x28
static constexpr int kPool[] = {19,20,21,22,23,24,25,26,27,28};
static constexpr int kPoolSize = 10;

RegAlloc allocateRegs(const IrFunction& fn){
    RegAlloc a;
    std::vector<int> vregs;
    for(int i=0;i<(int)fn.params.size();++i) vregs.push_back(i);
    for(const auto& b: fn.blocks) for(const auto& ins: b.instructions) if(ins.dst.has_value()) vregs.push_back(*ins.dst);
    std::sort(vregs.begin(), vregs.end()); vregs.erase(std::unique(vregs.begin(),vregs.end()), vregs.end());
    int nextPhys=0; int spillIndex=0;
    for(int v: vregs){
        if(nextPhys < kPoolSize){ a.home[v]=kPool[nextPhys++]; a.usedCalleeSaved.push_back(a.home[v]); }
        else { a.home[v]=-1; a.spill[v]=spillIndex*8; spillIndex++; }
    }
    std::sort(a.usedCalleeSaved.begin(), a.usedCalleeSaved.end());
    a.usedCalleeSaved.erase(std::unique(a.usedCalleeSaved.begin(),a.usedCalleeSaved.end()), a.usedCalleeSaved.end());
    // frame layout: [spilled vregs ...][saved callee-saved regs ...] aligned 16
    a.spillBase = spillIndex*8;
    int saveArea = (int)a.usedCalleeSaved.size()*8;
    // also reserve space for vreg homes? no, homes are in registers.
    // but we need slots for all vregs when we spill on demand? no, allocator decided.
    // reserve slots for spilled vregs plus saved regs + LR + scratch.
    int total = a.spillBase + saveArea + 8 /*LR*/ + 32;
    a.frameBytes = (total + 15) & ~15;
    if(a.frameBytes==0) a.frameBytes=16;
    return a;
}

int32_t slotOff(const RegAlloc& a, int vreg){
    auto it=a.spill.find(vreg);
    if(it!=a.spill.end()) return it->second;
    // not spilled but need a slot address? shouldn't happen.
    return 0;
}

void loadVReg(std::vector<uint8_t>& c,const RegAlloc& a,int vreg,int dstReg){
    auto it=a.home.find(vreg);
    if(it!=a.home.end() && it->second>=0){ emit32(c, orr_mov(dstReg, it->second)); return; }
    int32_t off = slotOff(a,vreg);
    // ldr dstReg, [sp, #off] (scaled)
    if(off >=0 && off <= 32760 && (off%8)==0) emit32(c, ldr_uoff(dstReg, 31/*sp*/, off/8));
    else { emit_mov_imm64(c, dstReg, (uint64_t)(int64_t)off); emit32(c, add_rr(dstReg,31,dstReg)); emit32(c, ldr_uoff(dstReg,dstReg,0)); }
}
void storeVReg(std::vector<uint8_t>& c,const RegAlloc& a,int vreg,int srcReg){
    auto it=a.home.find(vreg);
    if(it!=a.home.end() && it->second>=0){ emit32(c, orr_mov(it->second, srcReg)); return; }
    int32_t off = slotOff(a,vreg);
    if(off >=0 && off <= 32760 && (off%8)==0) emit32(c, str_uoff(srcReg, 31/*sp*/, off/8));
    else { emit32(c, orr_mov(9,srcReg)); emit_mov_imm64(c,10,(uint64_t)(int64_t)off); emit32(c, add_rr(10,31,10)); emit32(c, str_uoff(9,10,0)); }
}

void emitStoreRegToStackSlot(std::vector<uint8_t>& c,int srcReg,int32_t off){
    if(off >=0 && off <= 32760 && (off%8)==0) emit32(c, str_uoff(srcReg, 31, off/8));
    else { emit_mov_imm64(c,10,(uint64_t)(int64_t)off); emit32(c, add_rr(10,31,10)); emit32(c, str_uoff(srcReg,10,0)); }
}
void emitLoadRegFromStackSlot(std::vector<uint8_t>& c,int dstReg,int32_t off){
    if(off >=0 && off <= 32760 && (off%8)==0) emit32(c, ldr_uoff(dstReg, 31, off/8));
    else { emit_mov_imm64(c,10,(uint64_t)(int64_t)off); emit32(c, add_rr(10,31,10)); emit32(c, ldr_uoff(dstReg,10,0)); }
}

} // namespace

AArch64CodegenResult emitAArch64Elf(const IrModule& module, const std::string& outputPath) {
    AArch64CodegenResult result;
    std::vector<uint8_t> rodata;
    std::vector<uint64_t> stringOffsets;
    for (const auto& s : module.strings) {
        while (rodata.size() % 8 != 0) rodata.push_back(0);
        stringOffsets.push_back((uint64_t)rodata.size());
        uint64_t len = (uint64_t)s.size();
        for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff));
        rodata.insert(rodata.end(), s.begin(), s.end());
        rodata.push_back(0);
    }
    while (rodata.size() % 8 != 0) rodata.push_back(0);
    uint64_t newlineOffset = (uint64_t)rodata.size();
    { uint64_t len=1; for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff)); rodata.push_back('\n'); rodata.push_back(0); }

    std::vector<uint8_t> code;
    std::unordered_map<std::string,size_t> labels;
    std::vector<Fixup> fixups;
    auto bindLabel=[&](const std::string& n){ labels[n]=code.size(); };

    // _start
    bindLabel("_start");
    // bl main
    fixups.push_back({code.size(), "fn.main", Fixup::BL26}); emit32(code, bl(0));
    // exit(0)
    emit_mov_imm64(code, 8, 93); // x8 = exit
    emit_mov_imm64(code, 0, 0);  // x0 = 0
    emit32(code, svc0());

    for (const auto& fn : module.functions) {
        bindLabel("fn."+fn.name);
        RegAlloc a = allocateRegs(fn);
        // prologue: allocate frame
        if (a.frameBytes > 0) {
            if (a.frameBytes <= 4095) emit32(code, sub_imm(31,31,(uint32_t)a.frameBytes));
            else { emit_mov_imm64(code,9,(uint64_t)a.frameBytes); emit32(code, sub_rr(31,31,9)); }
        }
        // save callee-saved regs + LR
        int saveOff = a.spillBase;
        for (int reg : a.usedCalleeSaved) { emitStoreRegToStackSlot(code, reg, saveOff); saveOff += 8; }
        int lrOff = saveOff;
        emitStoreRegToStackSlot(code, 30, lrOff);
        // move args into vreg homes
        for (size_t pi=0; pi<fn.params.size() && pi<8; ++pi) {
            storeVReg(code, a, (int)pi, (int)pi); // arg reg xN -> vreg N
        }

        std::unordered_map<std::string,size_t> blockPos;
        struct BlockFix { size_t pos; std::string target; bool cond; int condCode; };
        std::vector<BlockFix> bfix;
        auto emitBr=[&](const std::string& t){ fixups.push_back({code.size(), "block."+fn.name+"."+t, Fixup::BR26}); emit32(code,b(0)); };
        auto emitBCond=[&](int cond,const std::string& t){ fixups.push_back({code.size(), "block."+fn.name+"."+t, Fixup::BCOND19}); emit32(code,bcond(cond,0)); };

        for (const auto& block : fn.blocks) {
            labels["block."+fn.name+"."+block.label] = code.size();
            blockPos[block.label]=code.size();
            for (const auto& ins : block.instructions) {
                switch(ins.op) {
                    case IrOp::ConstStr: {
                        if(!ins.dst.has_value()) break;
                        if(ins.stringIndex < 0 || (size_t)ins.stringIndex >= stringOffsets.size()) break;
                        size_t adrpPos = code.size();
                        emit32(code, adr(9,0)); // patched to point to rodata+offset
                        fixups.push_back({adrpPos, "__rodata__:"+std::to_string(stringOffsets[(size_t)ins.stringIndex]), Fixup::ADR19_2});
                        storeVReg(code,a,*ins.dst,9);
                        break;
                    }
                    case IrOp::ConstI64: {
                        if(!ins.dst.has_value()) break;
                        int64_t v = 0; if(!ins.args.empty() && ins.args[0].kind==IrValue::Kind::ImmI64) v=ins.args[0].i64;
                        emit_mov_imm64(code,9,(uint64_t)v); storeVReg(code,a,*ins.dst,9); break;
                    }
                    case IrOp::ConstBool: {
                        if(!ins.dst.has_value()) break;
                        bool v=false; if(!ins.args.empty() && ins.args[0].kind==IrValue::Kind::ImmBool) v=ins.args[0].b;
                        emit_mov_imm64(code,9,v?1:0); storeVReg(code,a,*ins.dst,9); break;
                    }
                    case IrOp::Move: {
                        if(!ins.dst.has_value() || ins.args.empty()) break;
                        if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9);
                        else if(ins.args[0].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,9,(uint64_t)ins.args[0].i64);
                        storeVReg(code,a,*ins.dst,9); break;
                    }
                    case IrOp::Add: case IrOp::Sub: case IrOp::Mul: case IrOp::Div: case IrOp::Mod: {
                        if(!ins.dst.has_value() || ins.args.size()<2) break;
                        if(ins.args[1].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[1].reg,10);
                        else if(ins.args[1].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,10,(uint64_t)ins.args[1].i64);
                        if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9);
                        else if(ins.args[0].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,9,(uint64_t)ins.args[0].i64);
                        if(ins.op==IrOp::Add) emit32(code, add_rr(9,9,10));
                        else if(ins.op==IrOp::Sub) emit32(code, sub_rr(9,9,10));
                        else if(ins.op==IrOp::Mul) emit32(code, mul_rr(9,9,10));
                        else if(ins.op==IrOp::Div) emit32(code, sdiv_rr(9,9,10));
                        else { // mod: x9 = x9 - (sdiv(x9,x10)*x10)
                            emit32(code, sdiv_rr(11,9,10)); emit32(code, msub_rr(9,11,10,9)); }
                        storeVReg(code,a,*ins.dst,9); break;
                    }
                    case IrOp::Neg: {
                        if(!ins.dst.has_value() || ins.args.empty()) break;
                        if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9);
                        else if(ins.args[0].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,9,(uint64_t)ins.args[0].i64);
                        emit32(code, sub_rr(9,31,9)); storeVReg(code,a,*ins.dst,9); break;
                    }
                    case IrOp::CmpEq: case IrOp::CmpNe: case IrOp::CmpLt: case IrOp::CmpLe: case IrOp::CmpGt: case IrOp::CmpGe: {
                        if(!ins.dst.has_value() || ins.args.size()<2) break;
                        if(ins.args[1].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[1].reg,10);
                        else if(ins.args[1].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,10,(uint64_t)ins.args[1].i64);
                        if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9);
                        else if(ins.args[0].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,9,(uint64_t)ins.args[0].i64);
                        emit32(code, cmp_rr(9,10));
                        int cond = 0; // EQ
                        if(ins.op==IrOp::CmpNe) cond=1; // NE
                        else if(ins.op==IrOp::CmpLt) cond=11; // LT
                        else if(ins.op==IrOp::CmpLe) cond=13; // LE
                        else if(ins.op==IrOp::CmpGt) cond=12; // GT
                        else if(ins.op==IrOp::CmpGe) cond=10; // GE
                        emit32(code, cset(9, cond));
                        storeVReg(code,a,*ins.dst,9); break;
                    }
                    case IrOp::Call: {
                        if ((ins.symbol=="lynx_rt_print_i64" || ins.symbol=="lynx_rt_print_bool") && ins.args.size()==1 && ins.args[0].kind==IrValue::Kind::Reg) {
                            loadVReg(code,a,ins.args[0].reg,9);
                            // inline print i64 to stack buffer within frame (scratch at frameBytes-32)
                            int scratchEnd = a.frameBytes - 1;
                            if (scratchEnd >= 0 && scratchEnd <= 4095) emit32(code, add_imm(12,31,(uint32_t)scratchEnd));
                            else { emit_mov_imm64(code,12,(uint64_t)scratchEnd); emit32(code, add_rr(12,31,12)); }
                            emit32(code, orr_mov(14,12)); // x14 = end ptr
                            emit_mov_imm64(code,15,0); // negative flag
                            emit32(code, cmp_rr(9,31)); // cmp x9,xzr
                            emit32(code, bcond(10/*GE*/, 3)); // skip neg
                            emit32(code, sub_rr(9,31,9)); // neg
                            emit_mov_imm64(code,15,1);
                            // loop:
                            size_t loopPos = code.size();
                            emit_mov_imm64(code,10,10);
                            emit32(code, sdiv_rr(11,9,10)); // q = x9/10
                            emit32(code, msub_rr(13,11,10,9)); // rem = x9 - q*10
                            emit32(code, add_imm(13,13,(uint32_t)'0'));
                            emit32(code, 0x3900018Du | (12u<<5)); // strb w13,[x12]
                            emit32(code, sub_imm(12,12,1));
                            emit32(code, orr_mov(9,11)); // x9 = q
                            emit32(code, cmp_rr(9,31));
                            { int32_t rel = (int32_t)((int64_t)loopPos - (int64_t)code.size()) / 4; emit32(code, bcond(1/*NE*/, rel)); }
                            // if negative, store '-'
                            emit32(code, cmp_rr(15,31));
                            emit32(code, bcond(0/*EQ*/, 4)); // skip movz,strb,sub
                            emit_mov_imm64(code,13,(uint32_t)'-');
                            emit32(code, 0x3900018Du | (12u<<5)); // strb w13,[x12]
                            emit32(code, sub_imm(12,12,1));
                            // len = x14 - x12
                            emit32(code, add_imm(1,12,1)); // x1 = start
                            emit32(code, sub_rr(2,14,12)); // x2 = len
                            emit_mov_imm64(code,8,64); // write
                            emit_mov_imm64(code,0,1); // fd stdout
                            emit32(code, svc0());
                        } else if (ins.symbol=="lynx_rt_print_value" && ins.args.size()==1 && ins.args[0].kind==IrValue::Kind::Reg) {
                            loadVReg(code,a,ins.args[0].reg,1); // x1 = blob ptr
                            emit32(code, ldr_uoff(2,1,0)); // x2 = len
                            emit32(code, add_imm(1,1,8)); // x1 = data
                            emit_mov_imm64(code,8,64); // write
                            emit_mov_imm64(code,0,1);
                            emit32(code, svc0());
                        } else if (ins.symbol=="lynx_rt_print_newline") {
                            size_t adrpPos = code.size();
                            emit32(code, adr(1,0));
                            fixups.push_back({adrpPos, "__rodata__:"+std::to_string(newlineOffset), Fixup::ADR19_2});
                            emit32(code, add_imm(1,1,8));
                            emit_mov_imm64(code,2,1);
                            emit_mov_imm64(code,8,64);
                            emit_mov_imm64(code,0,1);
                            emit32(code, svc0());
                        } else {
                            // generic call
                            for (size_t ai=0; ai<ins.args.size() && ai<8; ++ai) {
                                const auto& v = ins.args[ai];
                                if (v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg,(int)ai);
                                else if (v.kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,(int)ai,(uint64_t)v.i64);
                                else if (v.kind==IrValue::Kind::ImmBool) emit_mov_imm64(code,(int)ai,v.b?1:0);
                                else emit_mov_imm64(code,(int)ai,0);
                            }
                            fixups.push_back({code.size(), "fn."+ins.symbol, Fixup::BL26}); emit32(code, bl(0));
                            if (ins.dst.has_value()) storeVReg(code,a,*ins.dst,0);
                        }
                        break;
                    }
                    case IrOp::Ret: {
                        if (!ins.args.empty()) {
                            const auto& v = ins.args[0];
                            if (v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg,0);
                            else if (v.kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,0,(uint64_t)v.i64);
                            else if (v.kind==IrValue::Kind::ImmBool) emit_mov_imm64(code,0,v.b?1:0);
                        }
                        // restore callee-saved + LR
                        { int so=a.spillBase; for(int reg: a.usedCalleeSaved){ emitLoadRegFromStackSlot(code,reg,so); so+=8; } emitLoadRegFromStackSlot(code,30,lrOff); }
                        if (a.frameBytes>0){ if(a.frameBytes<=4095) emit32(code, add_imm(31,31,(uint32_t)a.frameBytes)); else { emit_mov_imm64(code,9,(uint64_t)a.frameBytes); emit32(code, add_rr(31,31,9)); } }
                        emit32(code, ret_instr());
                        break;
                    }
                    case IrOp::Br: {
                        // unconditional branch to ins.label
                        fixups.push_back({code.size(), "block."+fn.name+"."+ins.label, Fixup::BR26}); emit32(code,b(0));
                        break;
                    }
                    case IrOp::CBr: {
                        if (!ins.args.empty()) {
                            if (ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9);
                            else if (ins.args[0].kind==IrValue::Kind::ImmBool) emit_mov_imm64(code,9,ins.args[0].b?1:0);
                            else emit_mov_imm64(code,9,0);
                        } else emit_mov_imm64(code,9,0);
                        emit32(code, cmp_rr(9,31));
                        // b.ne true label
                        fixups.push_back({code.size(), "block."+fn.name+"."+ins.label, Fixup::BCOND19}); emit32(code,bcond(1/*NE*/,0));
                        fixups.push_back({code.size(), "block."+fn.name+"."+ins.labelFalse, Fixup::BR26}); emit32(code,b(0));
                        break;
                    }
                    default: break;
                }
            }
        }
        // fallback epilogue
        if (code.size() < 4 || (code[code.size()-4]!=0xC0 || code[code.size()-3]!=0x03 || code[code.size()-2]!=0x5F || code[code.size()-1]!=0xD6)) {
            { int so=a.spillBase; for(int reg: a.usedCalleeSaved){ emitLoadRegFromStackSlot(code,reg,so); so+=8; } emitLoadRegFromStackSlot(code,30,lrOff); }
            if (a.frameBytes>0){ if(a.frameBytes<=4095) emit32(code, add_imm(31,31,(uint32_t)a.frameBytes)); else { emit_mov_imm64(code,9,(uint64_t)a.frameBytes); emit32(code, add_rr(31,31,9)); } }
            emit32(code, ret_instr());
        }
    }

    // Memory helpers (needed by SIMD lowering and memory builtins)
    bindLabel("fn.memoryAllocate");
    // size in x0 -> len in x1
    emit32(code, orr_mov(1,0)); // mov x1,x0
    emit_mov_imm64(code,0,0);   // x0 = NULL
    emit_mov_imm64(code,2,3);   // prot
    emit_mov_imm64(code,3,0x22);// flags MAP_PRIVATE|MAP_ANONYMOUS
    emit_mov_imm64(code,4,(uint64_t)-1); // fd
    emit_mov_imm64(code,5,0);   // offset
    emit_mov_imm64(code,8,222); // mmap
    emit32(code, svc0());
    emit32(code, ret_instr());

    bindLabel("fn.memoryAllocateZeroed");
    // count x0, size x1
    emit32(code, mul_rr(0,0,1)); // x0 = count*size
    emit32(code, orr_mov(1,0));
    emit_mov_imm64(code,0,0);
    emit_mov_imm64(code,2,3);
    emit_mov_imm64(code,3,0x22);
    emit_mov_imm64(code,4,(uint64_t)-1);
    emit_mov_imm64(code,5,0);
    emit_mov_imm64(code,8,222);
    emit32(code, svc0());
    emit32(code, ret_instr());

    bindLabel("fn.memoryFree");
    emit_mov_imm64(code,0,0);
    emit32(code, ret_instr());

    bindLabel("fn.memoryReallocate");
    // (addr x0, newSize x1) -> allocate new
    emit32(code, orr_mov(0,1));
    emit32(code, orr_mov(1,0));
    emit_mov_imm64(code,0,0);
    emit_mov_imm64(code,2,3);
    emit_mov_imm64(code,3,0x22);
    emit_mov_imm64(code,4,(uint64_t)-1);
    emit_mov_imm64(code,5,0);
    emit_mov_imm64(code,8,222);
    emit32(code, svc0());
    emit32(code, ret_instr());

    bindLabel("fn.memoryCopy");
    // dst x0, src x1, n x2 (multiple of 8 in our use)
    {
        size_t loop = code.size();
        // cbz x2, done
        size_t cbzPos = code.size(); emit32(code, cbz(2,0));
        emit32(code, ldr_uoff(3,1,0)); // ldr x3,[x1]
        emit32(code, str_uoff(3,0,0)); // str x3,[x0]
        emit32(code, add_imm(0,0,8));
        emit32(code, add_imm(1,1,8));
        emit32(code, sub_imm(2,2,8));
        // b loop
        int32_t back = (int32_t)((int64_t)loop - (int64_t)code.size()) / 4;
        emit32(code, b(back));
        // patch cbz
        int32_t doneOff = (int32_t)((int64_t)code.size() - (int64_t)cbzPos) / 4;
        patch32(code, cbzPos, cbz(2, doneOff));
    }
    emit_mov_imm64(code,0,0);
    emit32(code, ret_instr());

    bindLabel("fn.memoryReadInt64");
    emit32(code, add_rr(0,0,1));
    emit32(code, ldr_uoff(0,0,0));
    emit32(code, ret_instr());

    bindLabel("fn.memoryWriteInt64");
    emit32(code, add_rr(0,0,1));
    emit32(code, str_uoff(2,0,0));
    emit_mov_imm64(code,0,0);
    emit32(code, ret_instr());

    bindLabel("fn.memoryReadInt32");
    emit32(code, add_rr(0,0,1));
    emit32(code, 0xB9400000u | rn(0) | rt(0)); // ldr w0,[x0]
    emit32(code, ret_instr());

    bindLabel("fn.memoryWriteInt32");
    emit32(code, add_rr(0,0,1));
    emit32(code, 0xB9000000u | rn(0) | rt(2)); // str w2,[x0]
    emit_mov_imm64(code,0,0);
    emit32(code, ret_instr());

    auto emitCallFnA = [&](const std::string& name){
        fixups.push_back({code.size(), "fn."+name, Fixup::BL26}); emit32(code, bl(0));
    };
    auto emitSubSp = [&](int imm){ emit32(code, sub_imm(31,31,(uint32_t)imm)); }; // sub sp,sp,imm
    auto emitAddSp = [&](int imm){ emit32(code, add_imm(31,31,(uint32_t)imm)); };
    // SIMD load/store helpers (AArch64)
    // fn.lynx_rt_simdLoadInt32x4(addr=x0, offset=x1) -> x0 ptr
    bindLabel("fn.lynx_rt_simdLoadInt32x4");
    emitSubSp(48);
    emit32(code, str_uoff(19,31,0)); emit32(code, str_uoff(20,31,1)); emit32(code, str_uoff(21,31,2)); emit32(code, str_uoff(22,31,3)); emit32(code, str_uoff(30,31,4));
    emit32(code, orr_mov(19,0)); // x19=addr
    emit32(code, orr_mov(20,1)); // x20=offset
    emit_mov_imm64(code,0,48);
    emitCallFnA("memoryAllocate");
    emit32(code, orr_mov(22,0)); // x22=result
    emit_mov_imm64(code,1,4); emit32(code, str_uoff(1,22,0));
    emit_mov_imm64(code,1,0); emit32(code, str_uoff(1,22,1));
    for(int i=0;i<4;i++){
        emit32(code, add_rr(9,19,20));
        if(i>0){ emit32(code, add_imm(9,9,(uint32_t)(i*4))); }
        emit32(code, 0xB9800120u | rn(9) | rt(0)); // ldrsw x0,[x9]
        emit32(code, str_uoff(0,22,(16+i*8)/8));
    }
    emit32(code, orr_mov(0,22));
    emit32(code, ldr_uoff(19,31,0)); emit32(code, ldr_uoff(20,31,1)); emit32(code, ldr_uoff(21,31,2)); emit32(code, ldr_uoff(22,31,3)); emit32(code, ldr_uoff(30,31,4));
    emitAddSp(48);
    emit32(code, ret_instr());

    bindLabel("fn.lynx_rt_simdLoadInt64x2");
    emitSubSp(48);
    emit32(code, str_uoff(19,31,0)); emit32(code, str_uoff(20,31,1)); emit32(code, str_uoff(21,31,2)); emit32(code, str_uoff(22,31,3)); emit32(code, str_uoff(30,31,4));
    emit32(code, orr_mov(19,0)); emit32(code, orr_mov(20,1));
    emit_mov_imm64(code,0,32);
    emitCallFnA("memoryAllocate");
    emit32(code, orr_mov(22,0));
    emit_mov_imm64(code,1,2); emit32(code, str_uoff(1,22,0));
    emit_mov_imm64(code,1,1); emit32(code, str_uoff(1,22,1));
    for(int i=0;i<2;i++){
        emit32(code, add_rr(9,19,20));
        if(i>0){ emit32(code, add_imm(9,9,(uint32_t)(i*8))); }
        emit32(code, ldr_uoff(0,9,0));
        emit32(code, str_uoff(0,22,(16+i*8)/8));
    }
    emit32(code, orr_mov(0,22));
    emit32(code, ldr_uoff(19,31,0)); emit32(code, ldr_uoff(20,31,1)); emit32(code, ldr_uoff(21,31,2)); emit32(code, ldr_uoff(22,31,3)); emit32(code, ldr_uoff(30,31,4));
    emitAddSp(48);
    emit32(code, ret_instr());

    bindLabel("fn.lynx_rt_simdStoreInt32x4");
    emitSubSp(48);
    emit32(code, str_uoff(19,31,0)); emit32(code, str_uoff(20,31,1)); emit32(code, str_uoff(21,31,2)); emit32(code, str_uoff(30,31,4));
    emit32(code, orr_mov(19,0)); emit32(code, orr_mov(20,1)); emit32(code, orr_mov(21,2));
    for(int i=0;i<4;i++){
        emit32(code, ldr_uoff(0,21,(16+i*8)/8));
        emit32(code, add_rr(9,19,20));
        if(i>0){ emit32(code, add_imm(9,9,(uint32_t)(i*4))); }
        emit32(code, 0xB9000120u | rn(9) | rt(0)); // str w0,[x9]
    }
    emit_mov_imm64(code,0,0);
    emit32(code, ldr_uoff(19,31,0)); emit32(code, ldr_uoff(20,31,1)); emit32(code, ldr_uoff(21,31,2)); emit32(code, ldr_uoff(30,31,4));
    emitAddSp(48);
    emit32(code, ret_instr());

    bindLabel("fn.lynx_rt_simdStoreInt64x2");
    emitSubSp(48);
    emit32(code, str_uoff(19,31,0)); emit32(code, str_uoff(20,31,1)); emit32(code, str_uoff(21,31,2)); emit32(code, str_uoff(30,31,4));
    emit32(code, orr_mov(19,0)); emit32(code, orr_mov(20,1)); emit32(code, orr_mov(21,2));
    for(int i=0;i<2;i++){
        emit32(code, ldr_uoff(0,21,(16+i*8)/8));
        emit32(code, add_rr(9,19,20));
        if(i>0){ emit32(code, add_imm(9,9,(uint32_t)(i*8))); }
        emit32(code, str_uoff(0,9,0));
    }
    emit_mov_imm64(code,0,0);
    emit32(code, ldr_uoff(19,31,0)); emit32(code, ldr_uoff(20,31,1)); emit32(code, ldr_uoff(21,31,2)); emit32(code, ldr_uoff(30,31,4));
    emitAddSp(48);
    emit32(code, ret_instr());

    bindLabel("fn.lynx_rt_simdLoadFloat32x4");
    emitSubSp(48);
    emit32(code, str_uoff(19,31,0)); emit32(code, str_uoff(20,31,1)); emit32(code, str_uoff(21,31,2)); emit32(code, str_uoff(22,31,3)); emit32(code, str_uoff(30,31,4));
    emit32(code, orr_mov(19,0)); emit32(code, orr_mov(20,1));
    emit_mov_imm64(code,0,48);
    emitCallFnA("memoryAllocate");
    emit32(code, orr_mov(22,0));
    emit_mov_imm64(code,1,4); emit32(code, str_uoff(1,22,0));
    emit_mov_imm64(code,1,2); emit32(code, str_uoff(1,22,1)); // kind=2 float32x4
    for(int i=0;i<4;i++){
        emit32(code, add_rr(9,19,20));
        if(i>0){ emit32(code, add_imm(9,9,(uint32_t)(i*4))); }
        emit32(code, 0xB9400120u | rn(9) | rt(0)); // ldr w0,[x9] (zero-extend)
        emit32(code, str_uoff(0,22,(16+i*8)/8));
    }
    emit32(code, orr_mov(0,22));
    emit32(code, ldr_uoff(19,31,0)); emit32(code, ldr_uoff(20,31,1)); emit32(code, ldr_uoff(21,31,2)); emit32(code, ldr_uoff(22,31,3)); emit32(code, ldr_uoff(30,31,4));
    emitAddSp(48);
    emit32(code, ret_instr());

    bindLabel("fn.lynx_rt_simdLoadFloat64x2");
    emitSubSp(48);
    emit32(code, str_uoff(19,31,0)); emit32(code, str_uoff(20,31,1)); emit32(code, str_uoff(21,31,2)); emit32(code, str_uoff(22,31,3)); emit32(code, str_uoff(30,31,4));
    emit32(code, orr_mov(19,0)); emit32(code, orr_mov(20,1));
    emit_mov_imm64(code,0,32);
    emitCallFnA("memoryAllocate");
    emit32(code, orr_mov(22,0));
    emit_mov_imm64(code,1,2); emit32(code, str_uoff(1,22,0));
    emit_mov_imm64(code,1,3); emit32(code, str_uoff(1,22,1)); // kind=3 float64x2
    for(int i=0;i<2;i++){
        emit32(code, add_rr(9,19,20));
        if(i>0){ emit32(code, add_imm(9,9,(uint32_t)(i*8))); }
        emit32(code, ldr_uoff(0,9,0));
        emit32(code, str_uoff(0,22,(16+i*8)/8));
    }
    emit32(code, orr_mov(0,22));
    emit32(code, ldr_uoff(19,31,0)); emit32(code, ldr_uoff(20,31,1)); emit32(code, ldr_uoff(21,31,2)); emit32(code, ldr_uoff(22,31,3)); emit32(code, ldr_uoff(30,31,4));
    emitAddSp(48);
    emit32(code, ret_instr());

    bindLabel("fn.lynx_rt_simdStoreFloat32x4");
    emitSubSp(48);
    emit32(code, str_uoff(19,31,0)); emit32(code, str_uoff(20,31,1)); emit32(code, str_uoff(21,31,2)); emit32(code, str_uoff(30,31,4));
    emit32(code, orr_mov(19,0)); emit32(code, orr_mov(20,1)); emit32(code, orr_mov(21,2));
    for(int i=0;i<4;i++){
        emit32(code, ldr_uoff(0,21,(16+i*8)/8));
        emit32(code, add_rr(9,19,20));
        if(i>0){ emit32(code, add_imm(9,9,(uint32_t)(i*4))); }
        emit32(code, 0xB9000120u | rn(9) | rt(0)); // str w0,[x9]
    }
    emit_mov_imm64(code,0,0);
    emit32(code, ldr_uoff(19,31,0)); emit32(code, ldr_uoff(20,31,1)); emit32(code, ldr_uoff(21,31,2)); emit32(code, ldr_uoff(30,31,4));
    emitAddSp(48);
    emit32(code, ret_instr());

    bindLabel("fn.lynx_rt_simdStoreFloat64x2");
    emitSubSp(48);
    emit32(code, str_uoff(19,31,0)); emit32(code, str_uoff(20,31,1)); emit32(code, str_uoff(21,31,2)); emit32(code, str_uoff(30,31,4));
    emit32(code, orr_mov(19,0)); emit32(code, orr_mov(20,1)); emit32(code, orr_mov(21,2));
    for(int i=0;i<2;i++){
        emit32(code, ldr_uoff(0,21,(16+i*8)/8));
        emit32(code, add_rr(9,19,20));
        if(i>0){ emit32(code, add_imm(9,9,(uint32_t)(i*8))); }
        emit32(code, str_uoff(0,9,0));
    }
    emit_mov_imm64(code,0,0);
    emit32(code, ldr_uoff(19,31,0)); emit32(code, ldr_uoff(20,31,1)); emit32(code, ldr_uoff(21,31,2)); emit32(code, ldr_uoff(30,31,4));
    emitAddSp(48);
    emit32(code, ret_instr());

    bindLabel("fn.lynx_rt_abort");
    emit_mov_imm64(code,0,1);
    emit_mov_imm64(code,8,93); // exit
    emit32(code, svc0());
    emit32(code, ret_instr());

    if (labels.find("fn.main") == labels.end()) {
        bindLabel("fn.main"); emit32(code, ret_instr());
    }

    // layout and patch
    const uint64_t ehsize=64, phentsize=56, phnum=1;
    uint64_t headersSize = ehsize + phentsize*phnum;
    auto alignUp=[](uint64_t v,uint64_t a){ return (v+a-1)&~(a-1); };
    uint64_t codeFileOff = alignUp(headersSize,16);
    uint64_t rodataFileOff = alignUp(codeFileOff + code.size(), 16);
    uint64_t base = 0x400000;
    uint64_t codeAddr = base + codeFileOff;
    uint64_t rodataAddr = base + rodataFileOff;

    for (const auto& fx : fixups) {
        if (fx.target.rfind("__rodata__:",0)==0) {
            uint64_t off = std::stoull(fx.target.substr(std::string("__rodata__:").size()));
            uint64_t target = rodataAddr + off;
            uint64_t pc = codeAddr + (uint64_t)fx.pos;
            int64_t delta = (int64_t)target - (int64_t)pc;
            if (fx.kind == Fixup::ADR19_2) {
                // ADR: immlo bits[1:0], immhi bits[20:2]
                uint32_t immlo = (uint32_t)delta & 0x3;
                uint32_t immhi = ((uint32_t)(delta>>2)) & 0x7ffff;
                uint32_t orig=0; std::memcpy(&orig, &code[fx.pos], 4);
                uint32_t rdreg = orig & 0x1fu;
                uint32_t ins = 0x10000000u | (immlo<<29) | (immhi<<5) | rdreg;
                patch32(code, fx.pos, ins);
            }
        } else {
            auto it = labels.find(fx.target);
            if (it == labels.end()) continue;
            uint64_t target = codeAddr + (uint64_t)it->second;
            uint64_t pc = codeAddr + (uint64_t)fx.pos;
            int64_t delta = (int64_t)target - (int64_t)pc;
            if (fx.kind == Fixup::BR26 || fx.kind == Fixup::BL26) {
                int32_t imm26 = (int32_t)(delta / 4);
                uint32_t ins = (fx.kind==Fixup::BL26 ? 0x94000000u : 0x14000000u) | ((uint32_t)imm26 & 0x03FFFFFFu);
                patch32(code, fx.pos, ins);
            } else if (fx.kind == Fixup::BCOND19) {
                int32_t imm19 = (int32_t)(delta / 4);
                uint32_t orig = 0;
                std::memcpy(&orig, &code[fx.pos], 4);
                uint32_t cond = orig & 0xf;
                uint32_t ins = 0x54000000u | (((uint32_t)imm19 & 0x7FFFFu)<<5) | cond;
                patch32(code, fx.pos, ins);
            }
        }
    }

    auto wr = writeElf64Executable(outputPath, 183 /*EM_AARCH64*/, code, labels.count("_start")?labels["_start"]:0, rodata);
    if (!wr.ok) { result.error = wr.error; return result; }
    result.ok = true;
    return result;
}

} // namespace compiler
} // namespace lynxer
