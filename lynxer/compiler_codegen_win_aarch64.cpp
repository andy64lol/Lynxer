#include "compiler_codegen_win_aarch64.hpp"
#include <algorithm>
#include <cstdint>
#include <cstring>
#include <fstream>
#include <unordered_map>
#include <vector>

namespace lynxer { namespace compiler { namespace {
void emit32(std::vector<uint8_t>& c,uint32_t v){ c.push_back((uint8_t)(v&0xff));c.push_back((uint8_t)((v>>8)&0xff));c.push_back((uint8_t)((v>>16)&0xff));c.push_back((uint8_t)((v>>24)&0xff)); }
void patch32(std::vector<uint8_t>& c,size_t pos,uint32_t v){ c[pos]=(uint8_t)(v&0xff);c[pos+1]=(uint8_t)((v>>8)&0xff);c[pos+2]=(uint8_t)((v>>16)&0xff);c[pos+3]=(uint8_t)((v>>24)&0xff); }
uint32_t rd(int r){return (uint32_t)(r&31);} uint32_t rn(int r){return (uint32_t)((r&31)<<5);} uint32_t rm(int r){return (uint32_t)((r&31)<<16);} uint32_t rt(int r){return (uint32_t)(r&31);} 
uint32_t movz(int d,int imm16,int hw){ return 0xD2800000u | ((uint32_t)(hw&3)<<21) | ((uint32_t)(imm16&0xffff)<<5) | rd(d); }
uint32_t movk(int d,int imm16,int hw){ return 0xF2800000u | ((uint32_t)(hw&3)<<21) | ((uint32_t)(imm16&0xffff)<<5) | rd(d); }
uint32_t orr_mov(int d,int n){ return 0xAA0003E0u | rm(n) | rd(d); }
uint32_t add_rr(int d,int n,int m){ return 0x8B000000u | rm(m) | rn(n) | rd(d); }
uint32_t sub_rr(int d,int n,int m){ return 0xCB000000u | rm(m) | rn(n) | rd(d); }
uint32_t add_imm(int d,int n,int imm12){ return 0x91000000u | ((uint32_t)(imm12&0xfff)<<10) | rn(n) | rd(d); }
uint32_t sub_imm(int d,int n,int imm12){ return 0xD1000000u | ((uint32_t)(imm12&0xfff)<<10) | rn(n) | rd(d); }
uint32_t mul_rr(int d,int n,int m){ return 0x9B007C00u | rm(m) | rn(n) | rd(d); }
uint32_t sdiv_rr(int d,int n,int m){ return 0x9AC00C00u | rm(m) | rn(n) | rd(d); }
uint32_t msub_rr(int d,int n,int m,int a){ return 0x9B008000u | rm(m) | ((uint32_t)(a&31)<<10) | rn(n) | rd(d); }
uint32_t subs_rr(int d,int n,int m){ return 0xEB000000u | rm(m) | rn(n) | rd(d); }
uint32_t cmp_rr(int n,int m){ return subs_rr(31,n,m); }
uint32_t cset(int d,int cond){ uint32_t inv=(uint32_t)((cond^1)&0xf); return 0x9A9F07E0u | (inv<<12) | rd(d); }
uint32_t b(int32_t imm26){ return 0x14000000u | ((uint32_t)imm26 & 0x03FFFFFFu); }
uint32_t bl(int32_t imm26){ return 0x94000000u | ((uint32_t)imm26 & 0x03FFFFFFu); }
uint32_t bcond(int cond,int32_t imm19){ return 0x54000000u | (((uint32_t)imm19 & 0x7FFFFu)<<5) | ((uint32_t)cond&0xf); }
uint32_t ldr_uoff(int t,int n,int imm12_scaled){ return 0xF9400000u | ((uint32_t)(imm12_scaled&0xfff)<<10) | rn(n) | rt(t); }
uint32_t str_uoff(int t,int n,int imm12_scaled){ return 0xF9000000u | ((uint32_t)(imm12_scaled&0xfff)<<10) | rn(n) | rt(t); }
uint32_t ldr_reg(int t,int n){ return ldr_uoff(t,n,0); }
uint32_t strb_imm(int t,int n,int imm12){ return 0x39000000u | ((uint32_t)(imm12&0xfff)<<10) | rn(n) | rt(t); }
uint32_t ret_instr(){ return 0xD65F03C0u; }
uint32_t blr(int n){ return 0xD63F0000u | rn(n); }
uint32_t adr(int d,int32_t imm){ uint32_t immlo=(uint32_t)imm&3; uint32_t immhi=((uint32_t)imm>>2)&0x7ffff; return 0x10000000u | (immlo<<29) | (immhi<<5) | rd(d); }
void emit_mov_imm64(std::vector<uint8_t>& c,int d,uint64_t v){ for(int hw=0;hw<4;++hw){ uint16_t chunk=(uint16_t)((v>>(16*hw))&0xffff); if(hw==0) emit32(c,movz(d,chunk,hw)); else emit32(c,movk(d,chunk,hw)); } }

struct Fixup { size_t pos; std::string target; enum Kind{BR26,BL26,BCOND19,ADR_IMM,ABS64} kind; };
struct RegAlloc { std::unordered_map<int,int> home; std::unordered_map<int,int32_t> spill; std::vector<int> usedCalleeSaved; int frameBytes=0; int spillBase=0; };
static constexpr int kPool[] = {19,20,21,22,23,24,25,26,27,28}; static constexpr int kPoolSize=10;
RegAlloc allocateRegs(const IrFunction& fn){ RegAlloc a; std::vector<int> vregs; for(int i=0;i<(int)fn.params.size();++i) vregs.push_back(i); for(const auto& b:fn.blocks) for(const auto& ins:b.instructions) if(ins.dst.has_value()) vregs.push_back(*ins.dst); std::sort(vregs.begin(),vregs.end()); vregs.erase(std::unique(vregs.begin(),vregs.end()), vregs.end()); int nextPhys=0; int spillIndex=0; for(int v: vregs){ if(nextPhys<kPoolSize){ a.home[v]=kPool[nextPhys++]; a.usedCalleeSaved.push_back(a.home[v]); } else { a.home[v]=-1; a.spill[v]=spillIndex*8; spillIndex++; } } std::sort(a.usedCalleeSaved.begin(),a.usedCalleeSaved.end()); a.usedCalleeSaved.erase(std::unique(a.usedCalleeSaved.begin(),a.usedCalleeSaved.end()), a.usedCalleeSaved.end()); a.spillBase = spillIndex*8; int saveArea=(int)a.usedCalleeSaved.size()*8; int total=a.spillBase + saveArea + 8 + 96; a.frameBytes=(total+15)&~15; if(a.frameBytes==0) a.frameBytes=16; return a; }
int32_t slotOff(const RegAlloc& a,int vreg){ auto it=a.spill.find(vreg); if(it!=a.spill.end()) return it->second; return 0; }
void emitStoreRegToStackSlot(std::vector<uint8_t>& c,int srcReg,int32_t off){ if(off>=0&&off<=32760&&(off%8)==0) emit32(c,str_uoff(srcReg,31,off/8)); else { emit_mov_imm64(c,10,(uint64_t)(int64_t)off); emit32(c,add_rr(10,31,10)); emit32(c,str_uoff(srcReg,10,0)); } }
void emitLoadRegFromStackSlot(std::vector<uint8_t>& c,int dstReg,int32_t off){ if(off>=0&&off<=32760&&(off%8)==0) emit32(c,ldr_uoff(dstReg,31,off/8)); else { emit_mov_imm64(c,10,(uint64_t)(int64_t)off); emit32(c,add_rr(10,31,10)); emit32(c,ldr_uoff(dstReg,10,0)); } }
void loadVReg(std::vector<uint8_t>& c,const RegAlloc& a,int vreg,int dstReg){ auto it=a.home.find(vreg); if(it!=a.home.end()&&it->second>=0){ emit32(c,orr_mov(dstReg,it->second)); return; } emitLoadRegFromStackSlot(c,dstReg,slotOff(a,vreg)); }
void storeVReg(std::vector<uint8_t>& c,const RegAlloc& a,int vreg,int srcReg){ auto it=a.home.find(vreg); if(it!=a.home.end()&&it->second>=0){ emit32(c,orr_mov(it->second,srcReg)); return; } emitStoreRegToStackSlot(c,srcReg,slotOff(a,vreg)); }

static uint64_t alignUp(uint64_t v,uint64_t a){ return (v+a-1)&~(a-1); }
static void put16(std::vector<uint8_t>& b,size_t o,uint16_t v){ b[o]=(uint8_t)(v&0xff); b[o+1]=(uint8_t)((v>>8)&0xff);} 
static void put32b(std::vector<uint8_t>& b,size_t o,uint32_t v){ for(int i=0;i<4;i++) b[o+i]=(uint8_t)((v>>(8*i))&0xff);} 
static void put64b(std::vector<uint8_t>& b,size_t o,uint64_t v){ for(int i=0;i<8;i++) b[o+i]=(uint8_t)((v>>(8*i))&0xff);} 

void emitCallImport(std::vector<uint8_t>& code, std::vector<Fixup>& fixups, const std::string& name){
    // mov x16, #imm64 (patched) ; ldr x16,[x16] ; blr x16
    size_t pos = code.size();
    emit_mov_imm64(code,16,0);
    fixups.push_back({pos, "__imp64__:"+name, Fixup::ABS64});
    emit32(code, 0xF9400210u); // ldr x16,[x16]
    emit32(code, 0xD63F0200u); // blr x16
}

} // namespace

WinA64CodegenResult emitWinA64Pe(const IrModule& module, const std::string& outputPath) {
    WinA64CodegenResult result;
    std::vector<uint8_t> rodata; std::vector<uint64_t> stringOffsets;
    for(const auto& s: module.strings){ while(rodata.size()%8!=0) rodata.push_back(0); stringOffsets.push_back((uint64_t)rodata.size()); uint64_t len=s.size(); for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff)); rodata.insert(rodata.end(), s.begin(), s.end()); rodata.push_back(0); }
    while(rodata.size()%8!=0) rodata.push_back(0); uint64_t newlineOffset=rodata.size(); { uint64_t len=1; for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff)); rodata.push_back('\n'); rodata.push_back(0); }

    std::vector<uint8_t> code; std::unordered_map<std::string,size_t> labels; std::vector<Fixup> fixups;
    auto bindLabel=[&](const std::string& n){ labels[n]=code.size(); };

    bindLabel("_start");
    // bl main
    fixups.push_back({code.size(), "fn.main", Fixup::BL26}); emit32(code, bl(0));
    // ExitProcess(0)
    emit_mov_imm64(code,0,0);
    emitCallImport(code, fixups, "ExitProcess");
    emit32(code, ret_instr());

    for(const auto& fn : module.functions){
        bindLabel("fn."+fn.name);
        RegAlloc a = allocateRegs(fn);
        if(a.frameBytes>0){ if(a.frameBytes<=4095) emit32(code, sub_imm(31,31,(uint32_t)a.frameBytes)); else { emit_mov_imm64(code,9,(uint64_t)a.frameBytes); emit32(code, sub_rr(31,31,9)); } }
        int saveOff=a.spillBase; for(int reg: a.usedCalleeSaved){ emitStoreRegToStackSlot(code,reg,saveOff); saveOff+=8; } int lrOff=saveOff; emitStoreRegToStackSlot(code,30,lrOff);
        for(size_t pi=0; pi<fn.params.size() && pi<8; ++pi){ storeVReg(code,a,(int)pi,(int)pi); }
        std::unordered_map<std::string,size_t> blockPos; std::vector<std::tuple<size_t,std::string,bool,int>> bfix;
        for(const auto& block: fn.blocks){ blockPos[block.label]=code.size(); for(const auto& ins: block.instructions){
            switch(ins.op){
                case IrOp::ConstStr: { if(!ins.dst.has_value()) break; if(ins.stringIndex<0||(size_t)ins.stringIndex>=stringOffsets.size()) break; size_t adrpPos=code.size(); emit32(code, adr(9,0)); fixups.push_back({adrpPos,"__rodata__:"+std::to_string(stringOffsets[(size_t)ins.stringIndex]), Fixup::ADR_IMM}); storeVReg(code,a,*ins.dst,9); break; }
                case IrOp::ConstI64: { if(!ins.dst.has_value()) break; int64_t v=0; if(!ins.args.empty()&&ins.args[0].kind==IrValue::Kind::ImmI64) v=ins.args[0].i64; emit_mov_imm64(code,9,(uint64_t)v); storeVReg(code,a,*ins.dst,9); break; }
                case IrOp::ConstBool: { if(!ins.dst.has_value()) break; bool v=false; if(!ins.args.empty()&&ins.args[0].kind==IrValue::Kind::ImmBool) v=ins.args[0].b; emit_mov_imm64(code,9,v?1:0); storeVReg(code,a,*ins.dst,9); break; }
                case IrOp::Move: { if(!ins.dst.has_value()||ins.args.empty()) break; if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9); else if(ins.args[0].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,9,(uint64_t)ins.args[0].i64); storeVReg(code,a,*ins.dst,9); break; }
                case IrOp::Add: case IrOp::Sub: case IrOp::Mul: case IrOp::Div: case IrOp::Mod: { if(!ins.dst.has_value()||ins.args.size()<2) break; if(ins.args[1].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[1].reg,10); else if(ins.args[1].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,10,(uint64_t)ins.args[1].i64); if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9); else if(ins.args[0].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,9,(uint64_t)ins.args[0].i64); if(ins.op==IrOp::Add) emit32(code,add_rr(9,9,10)); else if(ins.op==IrOp::Sub) emit32(code,sub_rr(9,9,10)); else if(ins.op==IrOp::Mul) emit32(code,mul_rr(9,9,10)); else if(ins.op==IrOp::Div) emit32(code,sdiv_rr(9,9,10)); else { emit32(code,sdiv_rr(11,9,10)); emit32(code,msub_rr(9,11,10,9)); } storeVReg(code,a,*ins.dst,9); break; }
                case IrOp::Neg: { if(!ins.dst.has_value()||ins.args.empty()) break; if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9); else if(ins.args[0].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,9,(uint64_t)ins.args[0].i64); emit32(code,sub_rr(9,31,9)); storeVReg(code,a,*ins.dst,9); break; }
                case IrOp::CmpEq: case IrOp::CmpNe: case IrOp::CmpLt: case IrOp::CmpLe: case IrOp::CmpGt: case IrOp::CmpGe: { if(!ins.dst.has_value()||ins.args.size()<2) break; if(ins.args[1].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[1].reg,10); else if(ins.args[1].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,10,(uint64_t)ins.args[1].i64); if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9); else if(ins.args[0].kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,9,(uint64_t)ins.args[0].i64); emit32(code,cmp_rr(9,10)); int cond=0; if(ins.op==IrOp::CmpNe)cond=1; else if(ins.op==IrOp::CmpLt)cond=11; else if(ins.op==IrOp::CmpLe)cond=13; else if(ins.op==IrOp::CmpGt)cond=12; else if(ins.op==IrOp::CmpGe)cond=10; emit32(code,cset(9,cond)); storeVReg(code,a,*ins.dst,9); break; }
                case IrOp::Call: {
                    if ((ins.symbol=="lynx_rt_print_i64"||ins.symbol=="lynx_rt_print_bool") && ins.args.size()==1 && ins.args[0].kind==IrValue::Kind::Reg) {
                        loadVReg(code,a,ins.args[0].reg,9);
                        int tempBase = lrOff + 8;
                        int scratchEnd = tempBase + 56;
                        emit32(code, add_imm(12,31,(uint32_t)scratchEnd));
                        emit32(code,orr_mov(14,12)); emit_mov_imm64(code,15,0); emit32(code,cmp_rr(9,31)); emit32(code,bcond(10,3)); emit32(code,sub_rr(9,31,9)); emit_mov_imm64(code,15,1);
                        size_t loopPos=code.size(); emit_mov_imm64(code,10,10); emit32(code,sdiv_rr(11,9,10)); emit32(code,msub_rr(13,11,10,9)); emit32(code,add_imm(13,13,(uint32_t)'0')); emit32(code, strb_imm(13,12,0)); emit32(code,sub_imm(12,12,1)); emit32(code,orr_mov(9,11)); emit32(code,cmp_rr(9,31)); { int32_t rel=(int32_t)((int64_t)loopPos-(int64_t)code.size())/4; emit32(code,bcond(1,rel)); }
                        emit32(code,cmp_rr(15,31)); emit32(code,bcond(0,4)); emit_mov_imm64(code,13,(uint32_t)'-'); emit32(code,strb_imm(13,12,0)); emit32(code,sub_imm(12,12,1));
                        emit32(code,add_imm(1,12,1)); emit32(code,sub_rr(2,14,12)); // x1=start, x2=len
                        emit32(code, str_uoff(1,31, (uint32_t)(tempBase/8))); emit32(code, str_uoff(2,31,(uint32_t)((tempBase+8)/8))); // buf,len
                        emit_mov_imm64(code,0,(uint64_t)(int64_t)-11); emitCallImport(code,fixups,"GetStdHandle");
                        emit32(code, orr_mov(9,0)); // save handle
                        emit32(code, ldr_uoff(1,31,(uint32_t)(tempBase/8))); emit32(code, ldr_uoff(2,31,(uint32_t)((tempBase+8)/8)));
                        emit32(code, orr_mov(0,9)); // rcx=x0 handle
                        emit32(code, add_imm(3,31,(uint32_t)(tempBase+16))); // &written
                        emit_mov_imm64(code,4,0); // overlapped
                        emitCallImport(code,fixups,"WriteFile");
                    } else if (ins.symbol=="lynx_rt_print_value" && ins.args.size()==1 && ins.args[0].kind==IrValue::Kind::Reg) {
                        int tempBase = lrOff + 8;
                        loadVReg(code,a,ins.args[0].reg,1); // x1 = blob
                        emit32(code, ldr_uoff(2,1,0)); // len
                        emit32(code, add_imm(1,1,8)); // data
                        emit32(code, str_uoff(1,31,(uint32_t)(tempBase/8))); emit32(code, str_uoff(2,31,(uint32_t)((tempBase+8)/8)));
                        emit_mov_imm64(code,0,(uint64_t)(int64_t)-11); emitCallImport(code,fixups,"GetStdHandle");
                        emit32(code, orr_mov(9,0)); emit32(code, ldr_uoff(1,31,(uint32_t)(tempBase/8))); emit32(code, ldr_uoff(2,31,(uint32_t)((tempBase+8)/8))); emit32(code, orr_mov(0,9)); emit32(code, add_imm(3,31,(uint32_t)(tempBase+16))); emit_mov_imm64(code,4,0); emitCallImport(code,fixups,"WriteFile");
                    } else if (ins.symbol=="lynx_rt_print_newline") {
                        int tempBase = lrOff + 8;
                        size_t adrpPos=code.size(); emit32(code, adr(1,0)); fixups.push_back({adrpPos,"__rodata__:"+std::to_string(newlineOffset), Fixup::ADR_IMM});
                        emit32(code, add_imm(1,1,8)); emit_mov_imm64(code,2,1);
                        emit32(code, str_uoff(1,31,(uint32_t)(tempBase/8))); emit32(code, str_uoff(2,31,(uint32_t)((tempBase+8)/8)));
                        emit_mov_imm64(code,0,(uint64_t)(int64_t)-11); emitCallImport(code,fixups,"GetStdHandle");
                        emit32(code, orr_mov(9,0)); emit32(code, ldr_uoff(1,31,(uint32_t)(tempBase/8))); emit32(code, ldr_uoff(2,31,(uint32_t)((tempBase+8)/8))); emit32(code, orr_mov(0,9)); emit32(code, add_imm(3,31,(uint32_t)(tempBase+16))); emit_mov_imm64(code,4,0); emitCallImport(code,fixups,"WriteFile");
                    } else {
                        for(size_t ai=0; ai<ins.args.size() && ai<8; ++ai){ const auto& v=ins.args[ai]; if(v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg,(int)ai); else if(v.kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,(int)ai,(uint64_t)v.i64); else if(v.kind==IrValue::Kind::ImmBool) emit_mov_imm64(code,(int)ai,v.b?1:0); else emit_mov_imm64(code,(int)ai,0); }
                        fixups.push_back({code.size(), "fn."+ins.symbol, Fixup::BL26}); emit32(code, bl(0));
                        if(ins.dst.has_value()) storeVReg(code,a,*ins.dst,0);
                    }
                    break; }
                case IrOp::Ret: { if(!ins.args.empty()){ const auto& v=ins.args[0]; if(v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg,0); else if(v.kind==IrValue::Kind::ImmI64) emit_mov_imm64(code,0,(uint64_t)v.i64); else if(v.kind==IrValue::Kind::ImmBool) emit_mov_imm64(code,0,v.b?1:0); } { int so=a.spillBase; for(int reg: a.usedCalleeSaved){ emitLoadRegFromStackSlot(code,reg,so); so+=8; } emitLoadRegFromStackSlot(code,30,lrOff); } if(a.frameBytes>0){ if(a.frameBytes<=4095) emit32(code,add_imm(31,31,(uint32_t)a.frameBytes)); else { emit_mov_imm64(code,9,(uint64_t)a.frameBytes); emit32(code,add_rr(31,31,9)); } } emit32(code,ret_instr()); break; }
                case IrOp::Br: bfix.emplace_back(code.size(), ins.label, false, 0); emit32(code,b(0)); break;
                case IrOp::CBr: { if(!ins.args.empty()){ if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg,9); else if(ins.args[0].kind==IrValue::Kind::ImmBool) emit_mov_imm64(code,9,ins.args[0].b?1:0); else emit_mov_imm64(code,9,0); } else emit_mov_imm64(code,9,0); emit32(code,cmp_rr(9,31)); bfix.emplace_back(code.size(), ins.label, true, 1); emit32(code,bcond(1,0)); bfix.emplace_back(code.size(), ins.labelFalse, false, 0); emit32(code,b(0)); break; }
                default: break;
            }
        }}
        for(const auto& bf: bfix){ size_t pos; std::string target; bool isCond; int cond; std::tie(pos,target,isCond,cond)=bf; auto it=blockPos.find(target); if(it==blockPos.end()) continue; int32_t rel=(int32_t)((int64_t)it->second - (int64_t)pos) / 4; if(isCond) patch32(code,pos,bcond((uint32_t)cond,rel)); else patch32(code,pos,b(rel)); }
        if(code.size()<4 || code[code.size()-4]!=0xC0 || code[code.size()-3]!=0x03 || code[code.size()-2]!=0x5F || code[code.size()-1]!=0xD6){ { int so=a.spillBase; for(int reg: a.usedCalleeSaved){ emitLoadRegFromStackSlot(code,reg,so); so+=8; } emitLoadRegFromStackSlot(code,30,lrOff); } if(a.frameBytes>0){ if(a.frameBytes<=4095) emit32(code,add_imm(31,31,(uint32_t)a.frameBytes)); else { emit_mov_imm64(code,9,(uint64_t)a.frameBytes); emit32(code,add_rr(31,31,9)); } } emit32(code,ret_instr()); }
    }
    if(labels.find("fn.main")==labels.end()){ bindLabel("fn.main"); emit32(code,ret_instr()); }

    // Build PE64 (AArch64)
    const uint64_t imageBase=0x140000000ULL; const uint32_t fileAlign=0x200; const uint32_t sectAlign=0x1000; uint32_t headersSize=0x400; uint32_t textRVA=0x1000;
    std::vector<uint8_t> text=code; while(text.size()%8!=0) text.push_back(0); size_t rodataOffInText=text.size(); text.insert(text.end(), rodata.begin(), rodata.end());
    uint32_t textRawSize=(uint32_t)alignUp(text.size(),fileAlign); uint32_t textVirtSize=(uint32_t)text.size(); uint32_t rdataRVA=(uint32_t)alignUp(textRVA+textVirtSize,sectAlign);
    // idata
    std::vector<std::string> impNames={"ExitProcess","GetStdHandle","WriteFile"};
    std::vector<uint8_t> idata; idata.resize(40,0);
    auto idataPut16=[&](uint16_t v){ idata.push_back((uint8_t)(v&0xff)); idata.push_back((uint8_t)((v>>8)&0xff)); };
    auto idataPut32=[&](uint32_t v){ for(int i=0;i<4;i++) idata.push_back((uint8_t)((v>>(8*i))&0xff)); };
    auto idataPut64=[&](uint64_t v){ for(int i=0;i<8;i++) idata.push_back((uint8_t)((v>>(8*i))&0xff)); };
    uint32_t iltRva=rdataRVA+(uint32_t)idata.size(); std::vector<uint32_t> iltSlots; for(size_t i=0;i<impNames.size();++i){ iltSlots.push_back(rdataRVA+(uint32_t)idata.size()); idataPut64(0);} idataPut64(0);
    uint32_t iatRva=rdataRVA+(uint32_t)idata.size(); std::vector<uint32_t> iatSlots; for(size_t i=0;i<impNames.size();++i){ iatSlots.push_back(rdataRVA+(uint32_t)idata.size()); idataPut64(0);} idataPut64(0);
    std::vector<uint32_t> hintNameRVAs; for(const auto& nm: impNames){ hintNameRVAs.push_back(rdataRVA+(uint32_t)idata.size()); idataPut16(0); for(char ch:nm) idata.push_back((uint8_t)ch); idata.push_back(0); if(idata.size()%2!=0) idata.push_back(0);} 
    uint32_t dllNameRVA=rdataRVA+(uint32_t)idata.size(); const char* dll="KERNEL32.dll"; for(const char* p=dll;*p;++p) idata.push_back((uint8_t)*p); idata.push_back(0); if(idata.size()%2!=0) idata.push_back(0);
    for(size_t i=0;i<impNames.size();++i){ put64b(idata,(size_t)(iltSlots[i]-rdataRVA),hintNameRVAs[i]); put64b(idata,(size_t)(iatSlots[i]-rdataRVA),hintNameRVAs[i]); }
    put32b(idata,0,iltRva); put32b(idata,12,dllNameRVA); put32b(idata,16,iatRva);
    uint32_t idataRawSize=(uint32_t)alignUp(idata.size(),fileAlign); uint32_t idataVirtSize=(uint32_t)idata.size();
    auto iatRvaFor=[&](const std::string& nm)->uint32_t{ for(size_t i=0;i<impNames.size();++i) if(impNames[i]==nm) return iatSlots[i]; return 0; };

    // patch fixups
    for(const auto& fx: fixups){
        if(fx.target.rfind("__rodata__:",0)==0){ uint64_t off=std::stoull(fx.target.substr(std::string("__rodata__:").size())); uint64_t target=imageBase+textRVA+(uint64_t)rodataOffInText+off; uint64_t pc=imageBase+textRVA+(uint64_t)fx.pos; int64_t delta=(int64_t)target-(int64_t)pc; uint32_t immlo=(uint32_t)delta&3; uint32_t immhi=((uint32_t)(delta>>2))&0x7ffff; uint32_t orig=0; std::memcpy(&orig,&text[fx.pos],4); uint32_t rdreg=orig&0x1f; uint32_t insn=0x10000000u | (immlo<<29) | (immhi<<5) | rdreg; patch32(text,fx.pos,insn); }
        else if(fx.target.rfind("__imp64__:",0)==0){ std::string nm=fx.target.substr(std::string("__imp64__:").size()); uint32_t iat=iatRvaFor(nm); if(iat==0){ result.error="native compiler: unknown import '"+nm+"'"; return result; } uint64_t va=imageBase+iat; // patch movz/movk sequence (4 instructions)
            for(int hw=0;hw<4;++hw){ uint16_t chunk=(uint16_t)((va>>(16*hw))&0xffff); uint32_t insn = (hw==0? movz(16,chunk,hw) : movk(16,chunk,hw)); patch32(text, fx.pos + (size_t)hw*4, insn); }
        }
        else { auto it=labels.find(fx.target); if(it==labels.end()) continue; uint64_t target=imageBase+textRVA+(uint64_t)it->second; uint64_t pc=imageBase+textRVA+(uint64_t)fx.pos; int64_t delta=(int64_t)target-(int64_t)pc; int32_t imm26=(int32_t)(delta/4); if(fx.kind==Fixup::BL26) patch32(text,fx.pos,bl(imm26)); else if(fx.kind==Fixup::BR26) patch32(text,fx.pos,b(imm26)); else if(fx.kind==Fixup::BCOND19){ uint32_t orig=0; std::memcpy(&orig,&text[fx.pos],4); uint32_t cond=orig&0xf; patch32(text,fx.pos,bcond(cond,(int32_t)(delta/4))); } }
    }

    while(text.size()<textRawSize) text.push_back(0); while(idata.size()<idataRawSize) idata.push_back(0);
    uint32_t sizeOfImage=(uint32_t)alignUp(rdataRVA+idataVirtSize,sectAlign);
    std::vector<uint8_t> out(headersSize,0);
    out[0]='M'; out[1]='Z'; put32b(out,0x3C,0x80);
    size_t pe=0x80; out[pe]='P'; out[pe+1]='E'; out[pe+2]=0; out[pe+3]=0;
    put16(out, pe+4, 0xAA64); // AArch64
    put16(out, pe+6, 2);
    put32b(out, pe+8, 0); put32b(out, pe+12, 0); put32b(out, pe+16, 0);
    put16(out, pe+20, 240); put16(out, pe+22, 0x22);
    size_t oh=pe+24; put16(out,oh,0x20b); out[oh+2]=1; out[oh+3]=0;
    put32b(out, oh+4, textRawSize); put32b(out, oh+8, idataRawSize); put32b(out, oh+12, 0);
    uint32_t entryRVA = textRVA + (uint32_t)(labels.count("_start")?labels["_start"]:0);
    put32b(out, oh+16, entryRVA); put32b(out, oh+20, textRVA); put64b(out, oh+24, imageBase);
    put32b(out, oh+32, sectAlign); put32b(out, oh+36, fileAlign);
    put16(out, oh+40, 6); put16(out, oh+48, 6); put32b(out, oh+56, sizeOfImage); put32b(out, oh+60, headersSize);
    put16(out, oh+68, 3); // console
    put64b(out, oh+72, 0x100000); put64b(out, oh+80, 0x1000); put64b(out, oh+88, 0x100000); put64b(out, oh+96, 0x1000);
    put32b(out, oh+108, 16);
    size_t dd=oh+112; put32b(out, dd+1*8, rdataRVA); put32b(out, dd+1*8+4, idataVirtSize); put32b(out, dd+12*8, iatRva); put32b(out, dd+12*8+4, (uint32_t)(impNames.size()*8+8));
    size_t sh=oh+240; std::memcpy(&out[sh], ".text\0\0\0", 8); put32b(out,sh+8,textVirtSize); put32b(out,sh+12,textRVA); put32b(out,sh+16,textRawSize); put32b(out,sh+20,headersSize); put32b(out,sh+36,0x60000020);
    size_t sh2=sh+40; std::memcpy(&out[sh2], ".rdata\0\0", 8); put32b(out,sh2+8,idataVirtSize); put32b(out,sh2+12,rdataRVA); put32b(out,sh2+16,idataRawSize); put32b(out,sh2+20,headersSize+textRawSize); put32b(out,sh2+36,0x40000040);

    std::ofstream f(outputPath, std::ios::binary | std::ios::trunc); if(!f){ result.error="native compiler: cannot write '"+outputPath+"'"; return result; }
    f.write(reinterpret_cast<const char*>(out.data()), (std::streamsize)out.size()); f.write(reinterpret_cast<const char*>(text.data()), (std::streamsize)text.size()); f.write(reinterpret_cast<const char*>(idata.data()), (std::streamsize)idata.size());
    if(!f){ result.error="native compiler: failed writing '"+outputPath+"'"; return result; }
    result.ok=true; return result;
}

}} // namespace
