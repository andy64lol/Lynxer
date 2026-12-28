#include "compiler_codegen_win_x86_64.hpp"
#include <algorithm>
#include <cstdint>
#include <cstring>
#include <fstream>
#include <unordered_map>
#include <vector>

namespace lynxer { namespace compiler { namespace {

void emit8(std::vector<uint8_t>& c,uint8_t v){c.push_back(v);} 
void emit32(std::vector<uint8_t>& c,uint32_t v){for(int i=0;i<4;i++)c.push_back((uint8_t)((v>>(8*i))&0xff));}
void emit64(std::vector<uint8_t>& c,uint64_t v){for(int i=0;i<8;i++)c.push_back((uint8_t)((v>>(8*i))&0xff));}
void emit32At(std::vector<uint8_t>& c,size_t off,uint32_t v){for(int i=0;i<4;i++)c[off+i]=(uint8_t)((v>>(8*i))&0xff);}
void emit64At(std::vector<uint8_t>& c,size_t off,uint64_t v){for(int i=0;i<8;i++)c[off+i]=(uint8_t)((v>>(8*i))&0xff);}
void rexW(std::vector<uint8_t>& c){emit8(c,0x48);} 
void movRaxImm64(std::vector<uint8_t>& c,uint64_t v){rexW(c);emit8(c,0xB8);emit64(c,v);} 
void movRegImm64(std::vector<uint8_t>& c,int reg,uint64_t v){ // reg: 0=rax,1=rcx,2=rdx,3=rbx,7=rdi,6=rsi,8=r8,9=r9
    // use REX.W + B8+regid
    uint8_t rex=0x48; uint8_t regcode=0;
    switch(reg){case 0:regcode=0;break;case 1:regcode=1;break;case 2:regcode=2;break;case 3:regcode=3;break;case 6:regcode=6;break;case 7:regcode=7;break;case 8:rex=0x49;regcode=0;break;case 9:rex=0x49;regcode=1;break;default:regcode=0;break;}
    emit8(c,rex); emit8(c,(uint8_t)(0xB8+regcode)); emit64(c,v);
}
void pushRbp(std::vector<uint8_t>& c){emit8(c,0x55);} 
void movRbpRsp(std::vector<uint8_t>& c){rexW(c);emit8(c,0x89);emit8(c,0xE5);} 
void subRspImm32(std::vector<uint8_t>& c,uint32_t n){rexW(c);emit8(c,0x81);emit8(c,0xEC);emit32(c,n);} 
void addRspImm32(std::vector<uint8_t>& c,uint32_t n){rexW(c);emit8(c,0x81);emit8(c,0xC4);emit32(c,n);} 
void ret(std::vector<uint8_t>& c){emit8(c,0xC3);} 
void storeRaxToStack(std::vector<uint8_t>& c,int32_t disp){rexW(c);emit8(c,0x89);emit8(c,0x85);emit32(c,(uint32_t)disp);} 
void loadRaxFromStack(std::vector<uint8_t>& c,int32_t disp){rexW(c);emit8(c,0x8B);emit8(c,0x85);emit32(c,(uint32_t)disp);} 

int32_t slotDisp(int reg){return -((reg+1)*8);} 

// simple allocator (same as x86-64 elf): r12,r13,r14,r15,rbx
struct RegAlloc { std::unordered_map<int,int> home; std::unordered_map<int,int32_t> spill; std::vector<int> usedCalleeSaved; };
enum Phys { PH_R12=0, PH_R13=1, PH_R14=2, PH_R15=3, PH_RBX=4 };
RegAlloc allocateRegs(const IrFunction& fn){
    RegAlloc a; std::vector<int> vregs; for(int i=0;i<(int)fn.params.size();++i) vregs.push_back(i);
    for(const auto& b:fn.blocks) for(const auto& ins:b.instructions) if(ins.dst.has_value()) vregs.push_back(*ins.dst);
    std::sort(vregs.begin(),vregs.end()); vregs.erase(std::unique(vregs.begin(),vregs.end()), vregs.end());
    const int poolSize=5; int nextPhys=0; int spillIndex=fn.nextRegister+16;
    for(int v: vregs){ if(nextPhys<poolSize){ a.home[v]=nextPhys; a.usedCalleeSaved.push_back(nextPhys); nextPhys++; } else { a.home[v]=-1; a.spill[v]=-((spillIndex+1)*8); spillIndex++; } }
    std::sort(a.usedCalleeSaved.begin(),a.usedCalleeSaved.end()); a.usedCalleeSaved.erase(std::unique(a.usedCalleeSaved.begin(),a.usedCalleeSaved.end()), a.usedCalleeSaved.end());
    return a;
}
static void movRegToRax(std::vector<uint8_t>& c,int phys){ switch(phys){case PH_R12:emit8(c,0x4C);emit8(c,0x89);emit8(c,0xE0);break;case PH_R13:emit8(c,0x4C);emit8(c,0x89);emit8(c,0xE8);break;case PH_R14:emit8(c,0x4C);emit8(c,0x89);emit8(c,0xF0);break;case PH_R15:emit8(c,0x4C);emit8(c,0x89);emit8(c,0xF8);break;case PH_RBX:rexW(c);emit8(c,0x89);emit8(c,0xD8);break;} }
static void movRaxToPhys(std::vector<uint8_t>& c,int phys){ switch(phys){case PH_R12:emit8(c,0x49);emit8(c,0x89);emit8(c,0xC4);break;case PH_R13:emit8(c,0x49);emit8(c,0x89);emit8(c,0xC5);break;case PH_R14:emit8(c,0x49);emit8(c,0x89);emit8(c,0xC6);break;case PH_R15:emit8(c,0x49);emit8(c,0x89);emit8(c,0xC7);break;case PH_RBX:rexW(c);emit8(c,0x89);emit8(c,0xC3);break;} }
static void loadVReg(std::vector<uint8_t>& c,const RegAlloc& a,int vreg){ auto it=a.home.find(vreg); if(it!=a.home.end()&&it->second>=0){movRegToRax(c,it->second);return;} auto is=a.spill.find(vreg); int32_t disp=(is!=a.spill.end())?is->second:slotDisp(vreg); loadRaxFromStack(c,disp); }
static void storeVReg(std::vector<uint8_t>& c,const RegAlloc& a,int vreg){ auto it=a.home.find(vreg); if(it!=a.home.end()&&it->second>=0){movRaxToPhys(c,it->second);return;} auto is=a.spill.find(vreg); int32_t disp=(is!=a.spill.end())?is->second:slotDisp(vreg); storeRaxToStack(c,disp); }

struct Fixup { size_t pos; std::string target; bool isCall; };

static uint64_t alignUp(uint64_t v,uint64_t a){ return (v+a-1)&~(a-1); }
static void put16(std::vector<uint8_t>& b,size_t o,uint16_t v){ b[o]=(uint8_t)(v&0xff); b[o+1]=(uint8_t)((v>>8)&0xff);} 
static void put32b(std::vector<uint8_t>& b,size_t o,uint32_t v){ for(int i=0;i<4;i++) b[o+i]=(uint8_t)((v>>(8*i))&0xff);} 
static void put64b(std::vector<uint8_t>& b,size_t o,uint64_t v){ for(int i=0;i<8;i++) b[o+i]=(uint8_t)((v>>(8*i))&0xff);} 

} // namespace

WinX64CodegenResult emitWinX64Pe(const IrModule& module, const std::string& outputPath) {
    WinX64CodegenResult result;
    // rodata
    std::vector<uint8_t> rodata; std::vector<uint64_t> stringOffsets;
    for(const auto& s: module.strings){ while(rodata.size()%8!=0) rodata.push_back(0); stringOffsets.push_back((uint64_t)rodata.size()); uint64_t len=s.size(); for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff)); rodata.insert(rodata.end(), s.begin(), s.end()); rodata.push_back(0); }
    while(rodata.size()%8!=0) rodata.push_back(0);
    uint64_t newlineOffset = rodata.size(); { uint64_t len=1; for(int i=0;i<8;i++) rodata.push_back((uint8_t)((len>>(8*i))&0xff)); rodata.push_back('\n'); rodata.push_back(0); }

    std::vector<uint8_t> code; std::unordered_map<std::string,size_t> labels; std::vector<Fixup> fixups;
    auto bindLabel=[&](const std::string& n){ labels[n]=code.size(); };

    // _start: sub rsp,40; call main; mov ecx,eax; call ExitProcess (patched)
    bindLabel("_start");
    subRspImm32(code, 40);
    emit8(code,0xE8); fixups.push_back({code.size(), "fn.main", true}); emit32(code,0);
    // exit code 0
    movRegImm64(code,1,0); // rcx = 0
    // call [rip+disp32] ExitProcess
    emit8(code,0xFF); emit8(code,0x15); fixups.push_back({code.size(), "__imp_ExitProcess", false}); emit32(code,0);
    // should not return, but just in case
    addRspImm32(code,40); ret(code);

    for (const auto& fn : module.functions) {
        bindLabel("fn."+fn.name);
        RegAlloc a = allocateRegs(fn);
        pushRbp(code); movRbpRsp(code);
        // save callee-saved
        for(int phys : a.usedCalleeSaved){ if(phys==PH_RBX){emit8(code,0x53);} else if(phys==PH_R12){emit8(code,0x41);emit8(code,0x54);} else if(phys==PH_R13){emit8(code,0x41);emit8(code,0x55);} else if(phys==PH_R14){emit8(code,0x41);emit8(code,0x56);} else if(phys==PH_R15){emit8(code,0x41);emit8(code,0x57);} }
        int frameSlots = fn.nextRegister + 32; for(const auto& kv:a.spill) frameSlots = std::max(frameSlots, (-kv.second/8)+2);
        uint32_t frameBytes = (uint32_t)((frameSlots*8 + 15) & ~15);
        // Windows x64 requires shadow space (32) for calls we make; reserve it plus locals.
        if(frameBytes < 40) frameBytes = 48;
        if(frameBytes>0) subRspImm32(code, frameBytes);
        // args: RCX,RDX,R8,R9
        for(size_t pi=0; pi<fn.params.size() && pi<4; ++pi){ switch(pi){case 0: rexW(code);emit8(code,0x89);emit8(code,0xC8);break; /*mov rax,rcx*/ case 1: rexW(code);emit8(code,0x89);emit8(code,0xD0);break; /*mov rax,rdx*/ case 2: emit8(code,0x4C);emit8(code,0x89);emit8(code,0xC0);break; /*mov rax,r8*/ case 3: emit8(code,0x4C);emit8(code,0x89);emit8(code,0xC8);break; /*mov rax,r9*/ } storeVReg(code,a,(int)pi); }

        std::unordered_map<std::string,size_t> blockPos; struct BF{size_t pos;std::string target; bool isJmp; bool isJne;}; std::vector<BF> bfix;
        auto emitJmp=[&](const std::string& t){ emit8(code,0xE9); bfix.push_back({code.size(),t,true,false}); emit32(code,0); };
        auto emitJne=[&](const std::string& t){ emit8(code,0x0F); emit8(code,0x85); bfix.push_back({code.size(),t,false,true}); emit32(code,0); };

        for(const auto& block: fn.blocks){ blockPos[block.label]=code.size(); for(const auto& ins: block.instructions){
            switch(ins.op){
                case IrOp::ConstStr:{ if(!ins.dst.has_value()) break; if(ins.stringIndex<0||(size_t)ins.stringIndex>=stringOffsets.size()) break; movRaxImm64(code,stringOffsets[(size_t)ins.stringIndex]); fixups.push_back({code.size()-8, "__rodata__:"+std::to_string(stringOffsets[(size_t)ins.stringIndex]), false}); storeVReg(code,a,*ins.dst); break; }
                case IrOp::ConstI64:{ if(!ins.dst.has_value()) break; int64_t v=0; if(!ins.args.empty()&&ins.args[0].kind==IrValue::Kind::ImmI64) v=ins.args[0].i64; movRaxImm64(code,(uint64_t)v); storeVReg(code,a,*ins.dst); break; }
                case IrOp::ConstBool:{ if(!ins.dst.has_value()) break; bool v=false; if(!ins.args.empty()&&ins.args[0].kind==IrValue::Kind::ImmBool) v=ins.args[0].b; movRaxImm64(code,v?1:0); storeVReg(code,a,*ins.dst); break; }
                case IrOp::Move:{ if(!ins.dst.has_value()||ins.args.empty()) break; if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg); else if(ins.args[0].kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)ins.args[0].i64); storeVReg(code,a,*ins.dst); break; }
                case IrOp::Add: case IrOp::Sub: case IrOp::Mul: case IrOp::Div: case IrOp::Mod: {
                    if(!ins.dst.has_value()||ins.args.size()<2) break;
                    if(ins.args[1].kind==IrValue::Kind::Reg){ loadVReg(code,a,ins.args[1].reg); rexW(code);emit8(code,0x89);emit8(code,0xC1);} else if(ins.args[1].kind==IrValue::Kind::ImmI64){ rexW(code);emit8(code,0xB9);emit64(code,(uint64_t)ins.args[1].i64); }
                    if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg); else if(ins.args[0].kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)ins.args[0].i64);
                    if(ins.op==IrOp::Add){rexW(code);emit8(code,0x01);emit8(code,0xC8);} else if(ins.op==IrOp::Sub){rexW(code);emit8(code,0x29);emit8(code,0xC8);} else if(ins.op==IrOp::Mul){rexW(code);emit8(code,0x0F);emit8(code,0xAF);emit8(code,0xC1);} else { rexW(code);emit8(code,0x99); rexW(code);emit8(code,0xF7);emit8(code,0xF9); if(ins.op==IrOp::Mod){rexW(code);emit8(code,0x89);emit8(code,0xD0);} }
                    storeVReg(code,a,*ins.dst); break; }
                case IrOp::Neg:{ if(!ins.dst.has_value()||ins.args.empty()) break; if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg); else if(ins.args[0].kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)ins.args[0].i64); rexW(code);emit8(code,0xF7);emit8(code,0xD8); storeVReg(code,a,*ins.dst); break; }
                case IrOp::CmpEq: case IrOp::CmpNe: case IrOp::CmpLt: case IrOp::CmpLe: case IrOp::CmpGt: case IrOp::CmpGe: {
                    if(!ins.dst.has_value()||ins.args.size()<2) break;
                    if(ins.args[1].kind==IrValue::Kind::Reg){ loadVReg(code,a,ins.args[1].reg); rexW(code);emit8(code,0x89);emit8(code,0xC1);} else if(ins.args[1].kind==IrValue::Kind::ImmI64){ rexW(code);emit8(code,0xB9);emit64(code,(uint64_t)ins.args[1].i64); }
                    if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg); else if(ins.args[0].kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)ins.args[0].i64);
                    rexW(code);emit8(code,0x39);emit8(code,0xC8); uint8_t cc=0x94; if(ins.op==IrOp::CmpNe)cc=0x95; else if(ins.op==IrOp::CmpLt)cc=0x9C; else if(ins.op==IrOp::CmpLe)cc=0x9E; else if(ins.op==IrOp::CmpGt)cc=0x9F; else if(ins.op==IrOp::CmpGe)cc=0x9D; emit8(code,0x0F);emit8(code,cc);emit8(code,0xC0); rexW(code);emit8(code,0x0F);emit8(code,0xB6);emit8(code,0xC0); storeVReg(code,a,*ins.dst); break; }
                case IrOp::Call: {
                    if ((ins.symbol=="lynx_rt_print_i64"||ins.symbol=="lynx_rt_print_bool") && ins.args.size()==1 && ins.args[0].kind==IrValue::Kind::Reg) {
                        loadVReg(code,a,ins.args[0].reg);
                        // build decimal string on stack (use local area). We'll use [rbp-0x80] buffer.
                        rexW(code);emit8(code,0x8D);emit8(code,0xB5);emit32(code,(uint32_t)(-0x60)); // lea rsi,[rbp-0x60]
                        emit8(code,0x49);emit8(code,0x89);emit8(code,0xF3); // mov r11,rsi
                        emit8(code,0x49);emit8(code,0x83);emit8(code,0xC3);emit8(code,0x1F); // add r11,31
                        emit8(code,0x41);emit8(code,0xB8);emit32(code,0); // mov r8d,0
                        rexW(code);emit8(code,0x83);emit8(code,0xF8);emit8(code,0x00); // cmp rax,0
                        emit8(code,0x7D);emit8(code,0x09); // jge
                        rexW(code);emit8(code,0xF7);emit8(code,0xD8); // neg rax
                        emit8(code,0x41);emit8(code,0xB8);emit32(code,1);
                        size_t loopPos=code.size();
                        emit8(code,0xBA);emit32(code,0); // mov edx,0
                        rexW(code);emit8(code,0xB9);emit64(code,10); // mov rcx,10
                        rexW(code);emit8(code,0xF7);emit8(code,0xF1); // div rcx
                        emit8(code,0x80);emit8(code,0xC2);emit8(code,(uint8_t)'0');
                        emit8(code,0x41);emit8(code,0x88);emit8(code,0x13); // mov [r11],dl
                        emit8(code,0x49);emit8(code,0x83);emit8(code,0xEB);emit8(code,0x01); // sub r11,1
                        rexW(code);emit8(code,0x83);emit8(code,0xF8);emit8(code,0x00);
                        emit8(code,0x0F);emit8(code,0x85); int32_t rel=(int32_t)((int64_t)loopPos - (int64_t)(code.size()+4)); emit32(code,(uint32_t)rel);
                        emit8(code,0x41);emit8(code,0x83);emit8(code,0xF8);emit8(code,0x00);
                        emit8(code,0x74);emit8(code,0x08);
                        emit8(code,0x41);emit8(code,0xC6);emit8(code,0x03);emit8(code,(uint8_t)'-'); // mov byte [r11],'-'
                        emit8(code,0x49);emit8(code,0x83);emit8(code,0xEB);emit8(code,0x01); // sub r11,1
                        emit8(code,0x49);emit8(code,0x8D);emit8(code,0x73);emit8(code,0x01); // lea rsi,[r11+1]
                        rexW(code);emit8(code,0x89);emit8(code,0xF2); // mov rdx,rsi (save start) - wait
                        // compute len = (rbp-0x60+31) - rsi + 1
                        rexW(code);emit8(code,0x8D);emit8(code,0x85);emit32(code,(uint32_t)(-0x60+31)); // lea rax,[rbp-0x60+31]
                        rexW(code);emit8(code,0x29);emit8(code,0xF0); // sub rax,rsi
                        rexW(code);emit8(code,0x83);emit8(code,0xC0);emit8(code,0x01); // add rax,1
                        // r8 = len, rdx = buf, rcx = handle (stdout) - but we need stdout handle
                        // save len/buf, then GetStdHandle, then WriteFile
                        rexW(code);emit8(code,0x89);emit8(code,0x85);emit32(code,(uint32_t)(-0x80)); // mov [rbp-0x80],rax (len)
                        rexW(code);emit8(code,0x89);emit8(code,0xB5);emit32(code,(uint32_t)(-0x78)); // mov [rbp-0x78],rsi (buf)
                        movRegImm64(code,1,(uint64_t)(int64_t)-11); // rcx = -11
                        subRspImm32(code,40); // shadow
                        emit8(code,0xFF);emit8(code,0x15); fixups.push_back({code.size(),"__imp_GetStdHandle",false}); emit32(code,0);
                        addRspImm32(code,40);
                        // WriteFile(handle=rax, buf, len, &written, NULL)
                        rexW(code);emit8(code,0x89);emit8(code,0xC1); // mov rcx,rax (handle)
                        rexW(code);emit8(code,0x8B);emit8(code,0xB5);emit32(code,(uint32_t)(-0x78)); // mov rsi,[rbp-0x78]
                        rexW(code);emit8(code,0x8B);emit8(code,0x85);emit32(code,(uint32_t)(-0x80)); // mov rax,[rbp-0x80]
                        emit8(code,0x49);emit8(code,0x89);emit8(code,0xC0); // mov r8,rax (len)
                        rexW(code);emit8(code,0x89);emit8(code,0xF2); // mov rdx,rsi (buf)
                        emit8(code,0x4C);emit8(code,0x8D);emit8(code,0x8D);emit32(code,(uint32_t)(-0x70)); // lea r9,[rbp-0x70]
                        subRspImm32(code,48);
                        emit8(code,0x48);emit8(code,0xC7);emit8(code,0x44);emit8(code,0x24);emit8(code,0x20);emit32(code,0); // mov qword [rsp+0x20],0
                        emit8(code,0xFF);emit8(code,0x15); fixups.push_back({code.size(),"__imp_WriteFile",false}); emit32(code,0);
                        addRspImm32(code,48);
                    } else if (ins.symbol=="lynx_rt_print_value" && ins.args.size()==1 && ins.args[0].kind==IrValue::Kind::Reg) {
                        loadVReg(code,a,ins.args[0].reg); // rax = blob ptr
                        rexW(code);emit8(code,0x8B);emit8(code,0x10); // mov rdx,[rax] (len)
                        rexW(code);emit8(code,0x8D);emit8(code,0x70);emit8(code,0x08); // lea rsi,[rax+8] (data)
                        // save buf/len
                        rexW(code);emit8(code,0x89);emit8(code,0xB5);emit32(code,(uint32_t)(-0x78)); // mov [rbp-0x78],rsi
                        rexW(code);emit8(code,0x89);emit8(code,0x95);emit32(code,(uint32_t)(-0x80)); // mov [rbp-0x80],rdx
                        // GetStdHandle(-11)
                        movRegImm64(code,1,(uint64_t)(int64_t)-11); subRspImm32(code,40);
                        emit8(code,0xFF);emit8(code,0x15); fixups.push_back({code.size(),"__imp_GetStdHandle",false}); emit32(code,0);
                        addRspImm32(code,40);
                        rexW(code);emit8(code,0x89);emit8(code,0xC1); // mov rcx,rax (handle)
                        rexW(code);emit8(code,0x8B);emit8(code,0x95);emit32(code,(uint32_t)(-0x80)); // mov rdx,[rbp-0x80] len? no wait
                        // rdx should be buf, r8 len
                        rexW(code);emit8(code,0x8B);emit8(code,0xB5);emit32(code,(uint32_t)(-0x78)); // mov rsi,[rbp-0x78] buf
                        rexW(code);emit8(code,0x8B);emit8(code,0x85);emit32(code,(uint32_t)(-0x80)); // mov rax,[rbp-0x80] len
                        emit8(code,0x49);emit8(code,0x89);emit8(code,0xC0); // mov r8,rax (len)
                        rexW(code);emit8(code,0x89);emit8(code,0xF2); // mov rdx,rsi (buf)
                        emit8(code,0x4C);emit8(code,0x8D);emit8(code,0x8D);emit32(code,(uint32_t)(-0x70)); // lea r9,[rbp-0x70]
                        subRspImm32(code,48);
                        emit8(code,0x48);emit8(code,0xC7);emit8(code,0x44);emit8(code,0x24);emit8(code,0x20);emit32(code,0); // [rsp+20]=0
                        emit8(code,0xFF);emit8(code,0x15); fixups.push_back({code.size(),"__imp_WriteFile",false}); emit32(code,0);
                        addRspImm32(code,48);
                    } else if (ins.symbol=="lynx_rt_print_newline") {
                        movRaxImm64(code,newlineOffset); fixups.push_back({code.size()-8, "__rodata__:"+std::to_string(newlineOffset), false});
                        rexW(code);emit8(code,0x8D);emit8(code,0x70);emit8(code,0x08); // lea rsi,[rax+8]
                        rexW(code);emit8(code,0x89);emit8(code,0xB5);emit32(code,(uint32_t)(-0x78)); // save buf
                        movRegImm64(code,1,(uint64_t)(int64_t)-11); subRspImm32(code,40);
                        emit8(code,0xFF);emit8(code,0x15); fixups.push_back({code.size(),"__imp_GetStdHandle",false}); emit32(code,0);
                        addRspImm32(code,40);
                        rexW(code);emit8(code,0x89);emit8(code,0xC1); // rcx=handle
                        rexW(code);emit8(code,0x8B);emit8(code,0xB5);emit32(code,(uint32_t)(-0x78)); // rsi=buf
                        rexW(code);emit8(code,0x89);emit8(code,0xF2); // rdx=buf
                        movRegImm64(code,8,1); // r8=1
                        emit8(code,0x4C);emit8(code,0x8D);emit8(code,0x8D);emit32(code,(uint32_t)(-0x70)); // r9=&written
                        subRspImm32(code,48);
                        emit8(code,0x48);emit8(code,0xC7);emit8(code,0x44);emit8(code,0x24);emit8(code,0x20);emit32(code,0);
                        emit8(code,0xFF);emit8(code,0x15); fixups.push_back({code.size(),"__imp_WriteFile",false}); emit32(code,0);
                        addRspImm32(code,48);
                    } else {
                        // generic call (Win64: rcx,rdx,r8,r9, stack...)
                        size_t stackArgs = ins.args.size() > 4 ? (ins.args.size() - 4) : 0;
                        size_t shadow = 32 + stackArgs * 8;
                        if (shadow % 16 != 0) shadow += 8; // keep alignment
                        // push extra args right-to-left so 5th arg ends up at [rsp+0x20] after sub
                        for (size_t i = ins.args.size(); i > 4; --i) {
                            const auto& v = ins.args[i-1];
                            if(v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg);
                            else if(v.kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)v.i64);
                            else if(v.kind==IrValue::Kind::ImmBool) movRaxImm64(code,v.b?1:0);
                            else movRaxImm64(code,0);
                            emit8(code,0x50); // push rax
                        }
                        // load first 4 args
                        // Save them to temp stack slots to avoid clobbering; simple approach: evaluate into r11.. then move
                        // but easier: load in reverse and push/pop. For simplicity handle common <=4.
                        // Load arg3..0 into r9,r8,rdx,rcx (reverse to avoid clobber)
                        if (ins.args.size() >= 4) { const auto& v=ins.args[3]; if(v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg); else if(v.kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)v.i64); else if(v.kind==IrValue::Kind::ImmBool) movRaxImm64(code,v.b?1:0); else movRaxImm64(code,0); emit8(code,0x49);emit8(code,0x89);emit8(code,0xC1); }
                        if (ins.args.size() >= 3) { const auto& v=ins.args[2]; if(v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg); else if(v.kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)v.i64); else if(v.kind==IrValue::Kind::ImmBool) movRaxImm64(code,v.b?1:0); else movRaxImm64(code,0); emit8(code,0x49);emit8(code,0x89);emit8(code,0xC0); }
                        if (ins.args.size() >= 2) { const auto& v=ins.args[1]; if(v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg); else if(v.kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)v.i64); else if(v.kind==IrValue::Kind::ImmBool) movRaxImm64(code,v.b?1:0); else movRaxImm64(code,0); rexW(code);emit8(code,0x89);emit8(code,0xC2); }
                        if (ins.args.size() >= 1) { const auto& v=ins.args[0]; if(v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg); else if(v.kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)v.i64); else if(v.kind==IrValue::Kind::ImmBool) movRaxImm64(code,v.b?1:0); else movRaxImm64(code,0); rexW(code);emit8(code,0x89);emit8(code,0xC1); }
                        subRspImm32(code,32); // shadow space
                        emit8(code,0xE8); fixups.push_back({code.size(), "fn."+ins.symbol, true}); emit32(code,0);
                        addRspImm32(code,(int32_t)(32 + stackArgs*8));
                        if(ins.dst.has_value()) storeVReg(code,a,*ins.dst);
                    }
                    break; }
                case IrOp::Ret: {
                    if(!ins.args.empty()){ const auto& v=ins.args[0]; if(v.kind==IrValue::Kind::Reg) loadVReg(code,a,v.reg); else if(v.kind==IrValue::Kind::ImmI64) movRaxImm64(code,(uint64_t)v.i64); else if(v.kind==IrValue::Kind::ImmBool) movRaxImm64(code,v.b?1:0); }
                    if(frameBytes>0) addRspImm32(code,frameBytes);
                    for(auto it=a.usedCalleeSaved.rbegin(); it!=a.usedCalleeSaved.rend(); ++it){ int phys=*it; if(phys==PH_RBX){emit8(code,0x5B);} else if(phys==PH_R12){emit8(code,0x41);emit8(code,0x5C);} else if(phys==PH_R13){emit8(code,0x41);emit8(code,0x5D);} else if(phys==PH_R14){emit8(code,0x41);emit8(code,0x5E);} else if(phys==PH_R15){emit8(code,0x41);emit8(code,0x5F);} }
                    emit8(code,0x5D); ret(code); break; }
                case IrOp::Br: emitJmp(ins.label); break;
                case IrOp::CBr: { if(!ins.args.empty()){ if(ins.args[0].kind==IrValue::Kind::Reg) loadVReg(code,a,ins.args[0].reg); else if(ins.args[0].kind==IrValue::Kind::ImmBool) movRaxImm64(code,ins.args[0].b?1:0); } else movRaxImm64(code,0); rexW(code);emit8(code,0x83);emit8(code,0xF8);emit8(code,0x00); emitJne(ins.label); emitJmp(ins.labelFalse); break; }
                default: break;
            }
        }}
        for(const auto& bf: bfix){ auto it=blockPos.find(bf.target); if(it==blockPos.end()) continue; int32_t rel=(int32_t)((int64_t)it->second - (int64_t)(bf.pos+4)); emit32At(code,bf.pos,(uint32_t)rel); }
        // fallback epilogue
        if(code.empty() || code.back()!=0xC3){ if(frameBytes>0) addRspImm32(code,frameBytes); for(auto it=a.usedCalleeSaved.rbegin(); it!=a.usedCalleeSaved.rend(); ++it){ int phys=*it; if(phys==PH_RBX){emit8(code,0x5B);} else if(phys==PH_R12){emit8(code,0x41);emit8(code,0x5C);} else if(phys==PH_R13){emit8(code,0x41);emit8(code,0x5D);} else if(phys==PH_R14){emit8(code,0x41);emit8(code,0x5E);} else if(phys==PH_R15){emit8(code,0x41);emit8(code,0x5F);} } emit8(code,0x5D); ret(code); }
    }

    // --- memory helpers (Win64 internal ABI: rcx,rdx,r8,r9; rax return) ---
    auto emitCallImport=[&](const std::string& nm){
        emit8(code,0xFF); emit8(code,0x15); fixups.push_back({code.size(), "__imp_"+nm, false}); emit32(code,0);
    };
    auto emitPushRcx=[&](){ emit8(code,0x51); };
    auto emitPopRcx =[&](){ emit8(code,0x59); };
    auto emitPopR8  =[&](){ emit8(code,0x41); emit8(code,0x58); };
    auto emitPopRdx =[&](){ emit8(code,0x5A); };
    auto emitPopR9  =[&](){ emit8(code,0x41); emit8(code,0x59); };
    auto emitPushRdx=[&](){ emit8(code,0x52); };
    auto emitPushR8 =[&](){ emit8(code,0x41); emit8(code,0x50); };
    auto emitXorEdxEdx=[&](){ emit8(code,0x31); emit8(code,0xD2); };
    auto emitMovRcxRax=[&](){ rexW(code);emit8(code,0x89);emit8(code,0xC1); };
    auto emitMovR8Rcx=[&](){ emit8(code,0x49);emit8(code,0x89);emit8(code,0xC8); };
    auto emitMovR8Rdx=[&](){ emit8(code,0x49);emit8(code,0x89);emit8(code,0xD0); };
    auto emitMovR9Rcx=[&](){ emit8(code,0x49);emit8(code,0x89);emit8(code,0xC9); };
    auto emitMovRdxRax=[&](){ rexW(code);emit8(code,0x89);emit8(code,0xC2); };
    auto emitAddRcxRdx=[&](){ rexW(code);emit8(code,0x01);emit8(code,0xD1); };
    auto emitMovRaxMemRcx=[&](){ rexW(code);emit8(code,0x8B);emit8(code,0x01); }; // mov rax,[rcx]
    auto emitMovMemRcxR8=[&](){ emit8(code,0x4C);emit8(code,0x89);emit8(code,0x01); }; // mov [rcx],r8
    auto emitMovEaxMemRcx=[&](){ emit8(code,0x8B);emit8(code,0x01); }; // mov eax,[rcx]
    auto emitMovMemRcxR8d=[&](){ emit8(code,0x44);emit8(code,0x89);emit8(code,0x01); }; // mov [rcx],r8d

    // memoryAllocate(size=rcx) -> rax
    bindLabel("fn.memoryAllocate");
    emitPushRcx();
    subRspImm32(code,32); emitCallImport("GetProcessHeap"); addRspImm32(code,32);
    emitPopR8();               // r8 = size
    emitMovRcxRax();           // rcx = heap
    emitXorEdxEdx();           // rdx = 0
    subRspImm32(code,32); emitCallImport("HeapAlloc"); addRspImm32(code,32);
    ret(code);

    // memoryAllocateZeroed(count=rcx, size=rdx) -> rax
    bindLabel("fn.memoryAllocateZeroed");
    rexW(code);emit8(code,0x89);emit8(code,0xC8); // mov rax, rcx
    rexW(code);emit8(code,0xF7);emit8(code,0xE2); // mul rdx
    emit8(code,0x50); // push rax (total size)
    subRspImm32(code,32); emitCallImport("GetProcessHeap"); addRspImm32(code,32);
    emitPopR8();               // r8 = total
    emitMovRcxRax();           // rcx = heap
    movRegImm64(code,2,8);     // rdx = HEAP_ZERO_MEMORY
    subRspImm32(code,32); emitCallImport("HeapAlloc"); addRspImm32(code,32);
    ret(code);

    // memoryReallocate(ptr=rcx, newSize=rdx) -> rax
    bindLabel("fn.memoryReallocate");
    emitPushRdx();             // save newSize
    emitPushRcx();             // save ptr
    subRspImm32(code,40); emitCallImport("GetProcessHeap"); addRspImm32(code,40);
    emitPopRcx();              // ptr
    emitPopRdx();              // newSize
    emitMovR9Rcx();            // r9 = ptr
    emitMovR8Rdx();            // r8 = size
    emitMovRcxRax();           // rcx = heap
    emitXorEdxEdx();           // flags 0
    subRspImm32(code,40); emitCallImport("HeapReAlloc"); addRspImm32(code,40);
    ret(code);

    // memoryFree(ptr=rcx) -> rax
    bindLabel("fn.memoryFree");
    emitPushRcx();
    subRspImm32(code,32); emitCallImport("GetProcessHeap"); addRspImm32(code,32);
    emitPopR8();               // r8 = ptr
    emitMovRcxRax();           // rcx = heap
    emitXorEdxEdx();
    subRspImm32(code,32); emitCallImport("HeapFree"); addRspImm32(code,32);
    movRaxImm64(code,0); ret(code);

    // memoryReadInt64(ptr=rcx, offset=rdx) -> rax
    bindLabel("fn.memoryReadInt64");
    emitAddRcxRdx(); emitMovRaxMemRcx(); ret(code);

    // memoryWriteInt64(ptr=rcx, offset=rdx, value=r8) -> rax
    bindLabel("fn.memoryWriteInt64");
    emitAddRcxRdx(); emitMovMemRcxR8(); movRaxImm64(code,0); ret(code);

    // memoryReadInt32(ptr=rcx, offset=rdx) -> rax
    bindLabel("fn.memoryReadInt32");
    emitAddRcxRdx(); emitMovEaxMemRcx(); ret(code);

    // memoryWriteInt32(ptr=rcx, offset=rdx, value=r8) -> rax
    bindLabel("fn.memoryWriteInt32");
    emitAddRcxRdx(); emitMovMemRcxR8d(); movRaxImm64(code,0); ret(code);

    // memoryReadDouble(ptr=rcx, offset=rdx) -> rax (bits)
    bindLabel("fn.memoryReadDouble");
    emitAddRcxRdx(); emitMovRaxMemRcx(); ret(code);

    // memoryWriteDouble(ptr=rcx, offset=rdx, value=r8) -> rax
    bindLabel("fn.memoryWriteDouble");
    emitAddRcxRdx(); emitMovMemRcxR8(); movRaxImm64(code,0); ret(code);

    // memoryCopy(dst=rcx,dstOff=rdx,src=r8,srcOff=r9,size=[rsp+0x28]) -> rax
    bindLabel("fn.memoryCopy");
    // r10 = dst+dstOff
    emit8(code,0x4C);emit8(code,0x8D);emit8(code,0x14);emit8(code,0x11); // lea r10,[rcx+rdx]
    // r11 = src+srcOff
    emit8(code,0x4F);emit8(code,0x8D);emit8(code,0x1C);emit8(code,0x08); // lea r11,[r8+r9]
    // rcx = size (5th arg at [rsp+0x28] on entry; but we are at entry so [rsp+0x28])
    rexW(code);emit8(code,0x8B);emit8(code,0x4C);emit8(code,0x24);emit8(code,0x28); // mov rcx,[rsp+0x28]
    // loop: test rcx,rcx; jz done; mov al,[r11]; mov [r10],al; inc r10; inc r11; dec rcx; jmp loop
    { size_t loop = code.size();
      rexW(code);emit8(code,0x85);emit8(code,0xC9); // test rcx,rcx
      emit8(code,0x74);emit8(code,0x12); // jz done (+18 bytes ahead)
      emit8(code,0x41);emit8(code,0x8A);emit8(code,0x03); // mov al,[r11]
      emit8(code,0x41);emit8(code,0x88);emit8(code,0x02); // mov [r10],al
      emit8(code,0x49);emit8(code,0xFF);emit8(code,0xC2); // inc r10
      emit8(code,0x49);emit8(code,0xFF);emit8(code,0xC3); // inc r11
      rexW(code);emit8(code,0xFF);emit8(code,0xC9); // dec rcx
      // jmp loop
      int32_t rel = (int32_t)((int64_t)loop - (int64_t)(code.size()+5));
      emit8(code,0xE9); emit32(code,(uint32_t)rel);
    }
    movRaxImm64(code,0); ret(code);

    // memoryFill(dst=rcx,dstOff=rdx,size=r8,value=r9) -> rax
    bindLabel("fn.memoryFill");
    // r10 = dst+dstOff
    emit8(code,0x4C);emit8(code,0x8D);emit8(code,0x14);emit8(code,0x11); // lea r10,[rcx+rdx]
    // rcx = size (r8)
    emit8(code,0x4C);emit8(code,0x89);emit8(code,0xC1); // mov rcx, r8
    // al = value (r9b)
    emit8(code,0x44);emit8(code,0x88);emit8(code,0xC8); // mov al,r9b? wait: 44 88 C8 is mov al,r9b (needs REX)
    // actually: 44 88 C8 => mov al,r9b (REX.R + mov r/m8,r8) - yes
    { size_t loop = code.size();
      rexW(code);emit8(code,0x85);emit8(code,0xC9); // test rcx,rcx
      emit8(code,0x74);emit8(code,0x0D); // jz done
      emit8(code,0x41);emit8(code,0x88);emit8(code,0x02); // mov [r10],al
      emit8(code,0x49);emit8(code,0xFF);emit8(code,0xC2); // inc r10
      rexW(code);emit8(code,0xFF);emit8(code,0xC9); // dec rcx
      int32_t rel = (int32_t)((int64_t)loop - (int64_t)(code.size()+5));
      emit8(code,0xE9); emit32(code,(uint32_t)rel);
    }
    movRaxImm64(code,0); ret(code);

    if(labels.find("fn.main")==labels.end()){ bindLabel("fn.main"); ret(code); }

    // Build PE64
    const uint64_t imageBase = 0x140000000ULL;
    const uint32_t fileAlign = 0x200;
    const uint32_t sectAlign = 0x1000;
    // layout: headers (0x400) | .text (code+rodata) | .rdata (idata)
    uint32_t headersSize = 0x400;
    uint32_t textRVA = 0x1000;
    std::vector<uint8_t> text = code;
    size_t rodataOffInText = text.size();
    // align rodata
    while(text.size()%8!=0) text.push_back(0);
    rodataOffInText = text.size();
    text.insert(text.end(), rodata.begin(), rodata.end());
    uint32_t textRawSize = (uint32_t)alignUp(text.size(), fileAlign);
    uint32_t textVirtSize = (uint32_t)text.size();
    uint32_t rdataRVA = (uint32_t)alignUp(textRVA + textVirtSize, sectAlign);

    // Build idata
    // Imports: KERNEL32.dll
    struct Imp { std::string name; uint32_t iatRvaFieldOffset; };
    std::vector<std::string> impNames = {"ExitProcess","GetStdHandle","WriteFile","GetProcessHeap","HeapAlloc","HeapFree","HeapReAlloc"};
    // Layout idata: descriptor(20)*2 + ILT entries + IAT entries + hint/names + dll name
    std::vector<uint8_t> idata;
    auto idataPut16=[&](uint16_t v){ idata.push_back((uint8_t)(v&0xff)); idata.push_back((uint8_t)((v>>8)&0xff)); };
    auto idataPut64=[&](uint64_t v){ for(int i=0;i<8;i++) idata.push_back((uint8_t)((v>>(8*i))&0xff)); };
    // reserve descriptors: 2 entries (one real, one null) = 40 bytes
    idata.resize(40, 0);
    // ILT
    uint32_t iltRva = rdataRVA + (uint32_t)idata.size();
    std::vector<uint32_t> iltSlots;
    for(size_t i=0;i<impNames.size();++i){ iltSlots.push_back(rdataRVA + (uint32_t)idata.size()); idataPut64(0); /* placeholder */ }
    idataPut64(0); // null terminator
    // IAT
    uint32_t iatRva = rdataRVA + (uint32_t)idata.size();
    std::vector<uint32_t> iatSlots;
    for(size_t i=0;i<impNames.size();++i){ iatSlots.push_back(rdataRVA + (uint32_t)idata.size()); idataPut64(0); }
    idataPut64(0);
    // Hint/Name table
    std::vector<uint32_t> hintNameRVAs;
    for(const auto& nm: impNames){ uint32_t rva = rdataRVA + (uint32_t)idata.size(); hintNameRVAs.push_back(rva); idataPut16(0); for(char ch: nm) idata.push_back((uint8_t)ch); idata.push_back(0); if(idata.size()%2!=0) idata.push_back(0); }
    // DLL name
    uint32_t dllNameRVA = rdataRVA + (uint32_t)idata.size();
    const char* dll = "KERNEL32.dll"; for(const char* p=dll; *p; ++p) idata.push_back((uint8_t)*p); idata.push_back(0); if(idata.size()%2!=0) idata.push_back(0);

    // patch ILT/IAT with hint/name RVAs
    for(size_t i=0;i<impNames.size();++i){ put64b(idata, (size_t)(iltSlots[i]-rdataRVA), hintNameRVAs[i]); put64b(idata, (size_t)(iatSlots[i]-rdataRVA), hintNameRVAs[i]); }
    // descriptor
    put32b(idata, 0, iltRva); // OriginalFirstThunk
    put32b(idata, 12, dllNameRVA); // Name
    put32b(idata, 16, iatRva); // FirstThunk
    // second descriptor is already zero

    uint32_t idataRawSize = (uint32_t)alignUp(idata.size(), fileAlign);
    uint32_t idataVirtSize = (uint32_t)idata.size();

    // Now patch code fixups
    auto iatRvaFor=[&](const std::string& nm)->uint32_t{ for(size_t i=0;i<impNames.size();++i) if(impNames[i]==nm) return iatSlots[i]; return 0; };
    for(const auto& fx: fixups){
        if(fx.target.rfind("__rodata__:",0)==0){ uint64_t off = std::stoull(fx.target.substr(std::string("__rodata__:").size())); uint64_t va = imageBase + textRVA + (uint64_t)rodataOffInText + off; emit64At(text, fx.pos, va); }
        else if(fx.target.rfind("__imp_",0)==0){ std::string nm = fx.target.substr(6); uint32_t iat = iatRvaFor(nm); if(iat==0){ result.error="native compiler: unknown import '"+nm+"'"; return result; } // disp32 relative to next instruction (fx.pos+4)
            uint64_t nextRVA = (uint64_t)textRVA + fx.pos + 4;
            int32_t disp = (int32_t)((int64_t)iat - (int64_t)nextRVA);
            emit32At(text, fx.pos, (uint32_t)disp);
        } else { auto it=labels.find(fx.target); if(it==labels.end()) continue; int64_t target = (int64_t)it->second; int64_t next = (int64_t)fx.pos + 4; int32_t disp=(int32_t)(target-next); emit32At(text, fx.pos, (uint32_t)disp); }
    }

    // Pad sections
    while(text.size() < textRawSize) text.push_back(0);
    while(idata.size() < idataRawSize) idata.push_back(0);

    uint32_t sizeOfImage = (uint32_t)alignUp(rdataRVA + idataVirtSize, sectAlign);

    // Build headers
    std::vector<uint8_t> out(headersSize, 0);
    // DOS
    out[0]='M'; out[1]='Z'; put16(out,0x3C,0x80);
    // PE sig at 0x80
    size_t pe=0x80; out[pe]='P'; out[pe+1]='E'; out[pe+2]=0; out[pe+3]=0;
    // COFF
    put16(out, pe+4, 0x8664); // Machine x64
    put16(out, pe+6, 2); // sections
    put32b(out, pe+8, 0); // timestamp
    put32b(out, pe+12, 0); // sym ptr
    put32b(out, pe+16, 0); // sym count
    put16(out, pe+20, 240); // optional header size
    put16(out, pe+22, 0x22); // characteristics: executable | large address aware
    // Optional header (PE32+)
    size_t oh = pe + 24;
    put16(out, oh+0, 0x20b); // PE32+
    out[oh+2]=1; out[oh+3]=0; // linker version
    put32b(out, oh+4, textRawSize); // SizeOfCode
    put32b(out, oh+8, idataRawSize); // SizeOfInitializedData
    put32b(out, oh+12, 0); // SizeOfUninitializedData
    uint32_t entryRVA = textRVA + (uint32_t)(labels.count("_start")?labels["_start"]:0);
    put32b(out, oh+16, entryRVA);
    put32b(out, oh+20, textRVA); // BaseOfCode
    put64b(out, oh+24, imageBase);
    put32b(out, oh+32, sectAlign);
    put32b(out, oh+36, fileAlign);
    put16(out, oh+40, 6); put16(out, oh+42, 0); // OS version
    put16(out, oh+44, 0); put16(out, oh+46, 0); // image version
    put16(out, oh+48, 6); put16(out, oh+50, 0); // subsystem version
    put32b(out, oh+52, 0); // win32 version
    put32b(out, oh+56, sizeOfImage);
    put32b(out, oh+60, headersSize);
    put32b(out, oh+64, 0); // checksum
    put16(out, oh+68, 3); // subsystem console
    put16(out, oh+70, 0); // dll characteristics
    put64b(out, oh+72, 0x100000); // stack reserve
    put64b(out, oh+80, 0x1000); // stack commit
    put64b(out, oh+88, 0x100000); // heap reserve
    put64b(out, oh+96, 0x1000); // heap commit
    put32b(out, oh+104, 0); // loader flags
    put32b(out, oh+108, 16); // number of RVA and sizes
    // data directories (16*8 bytes)
    size_t dd = oh + 112;
    // [1] import directory
    put32b(out, dd + 1*8, rdataRVA);
    put32b(out, dd + 1*8 + 4, idataVirtSize);
    // [12] IAT
    put32b(out, dd + 12*8, iatRva);
    put32b(out, dd + 12*8 + 4, (uint32_t)(impNames.size()*8 + 8));

    // Section headers
    size_t sh = oh + 240; // after optional header
    // .text
    std::memcpy(&out[sh], ".text\0\0\0", 8);
    put32b(out, sh+8, textVirtSize);
    put32b(out, sh+12, textRVA);
    put32b(out, sh+16, textRawSize);
    put32b(out, sh+20, headersSize);
    put32b(out, sh+36, 0x60000020); // code|execute|read
    // .rdata
    size_t sh2 = sh + 40;
    std::memcpy(&out[sh2], ".rdata\0\0", 8);
    put32b(out, sh2+8, idataVirtSize);
    put32b(out, sh2+12, rdataRVA);
    put32b(out, sh2+16, idataRawSize);
    put32b(out, sh2+20, headersSize + textRawSize);
    put32b(out, sh2+36, 0x40000040); // initialized data | read

    std::ofstream f(outputPath, std::ios::binary | std::ios::trunc);
    if(!f){ result.error="native compiler: cannot write '"+outputPath+"'"; return result; }
    f.write(reinterpret_cast<const char*>(out.data()), (std::streamsize)out.size());
    f.write(reinterpret_cast<const char*>(text.data()), (std::streamsize)text.size());
    f.write(reinterpret_cast<const char*>(idata.data()), (std::streamsize)idata.size());
    if(!f){ result.error="native compiler: failed writing '"+outputPath+"'"; return result; }
    result.ok=true; return result;
}

}} // namespace
