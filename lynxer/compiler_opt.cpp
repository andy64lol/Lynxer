#include "compiler_opt.hpp"

#include <algorithm>
#include <unordered_map>
#include <unordered_set>

namespace lynxer {
namespace compiler {

namespace {

bool isPure(const IrInstr& ins) {
    switch (ins.op) {
        case IrOp::ConstI64:
        case IrOp::ConstF64:
        case IrOp::ConstBool:
        case IrOp::ConstStr:
        case IrOp::Move:
        case IrOp::Add:
        case IrOp::Sub:
        case IrOp::Mul:
        case IrOp::Div:
        case IrOp::Mod:
        case IrOp::Neg:
        case IrOp::CmpEq:
        case IrOp::CmpNe:
        case IrOp::CmpLt:
        case IrOp::CmpLe:
        case IrOp::CmpGt:
        case IrOp::CmpGe:
            return true;
        default:
            return false;
    }
}

struct ConstVal {
    IrType type = IrType::Void;
    std::int64_t i64 = 0;
    double f64 = 0.0;
    bool b = false;
    int strIndex = -1;
};

bool getConst(const std::unordered_map<int, ConstVal>& env, const IrValue& v, ConstVal& out) {
    if (v.kind == IrValue::Kind::ImmI64) { out.type = IrType::I64; out.i64 = v.i64; return true; }
    if (v.kind == IrValue::Kind::ImmF64) { out.type = IrType::F64; out.f64 = v.f64; return true; }
    if (v.kind == IrValue::Kind::ImmBool) { out.type = IrType::Bool; out.b = v.b; return true; }
    if (v.kind == IrValue::Kind::Reg) {
        auto it = env.find(v.reg);
        if (it == env.end()) return false;
        out = it->second;
        return true;
    }
    return false;
}

void setConst(std::unordered_map<int, ConstVal>& env, int reg, const ConstVal& v) {
    env[reg] = v;
}

bool foldInstruction(IrInstr& ins, const std::unordered_map<int, ConstVal>& env, IrOptStats& stats) {
    auto makeI64 = [&](std::int64_t v) {
        ins.op = IrOp::ConstI64; ins.args.clear(); ins.args.push_back(IrValue::immI64(v)); ins.type = IrType::I64; ins.symbol.clear(); ins.label.clear(); ins.labelFalse.clear();
    };
    auto makeBool = [&](bool v) {
        ins.op = IrOp::ConstBool; ins.args.clear(); ins.args.push_back(IrValue::immBool(v)); ins.type = IrType::Bool; ins.symbol.clear(); ins.label.clear(); ins.labelFalse.clear();
    };
    auto makeF64 = [&](double v) {
        ins.op = IrOp::ConstF64; ins.args.clear(); ins.args.push_back(IrValue::immF64(v)); ins.type = IrType::F64; ins.symbol.clear(); ins.label.clear(); ins.labelFalse.clear();
    };

    if (ins.op == IrOp::Move && ins.args.size() == 1) {
        ConstVal a;
        if (getConst(env, ins.args[0], a)) {
            if (a.type == IrType::I64) { makeI64(a.i64); stats.constFolded++; return true; }
            if (a.type == IrType::Bool) { makeBool(a.b); stats.constFolded++; return true; }
            if (a.type == IrType::F64) { makeF64(a.f64); stats.constFolded++; return true; }
        }
        return false;
    }

    if (ins.op == IrOp::Neg && ins.args.size() == 1) {
        ConstVal a;
        if (getConst(env, ins.args[0], a)) {
            if (a.type == IrType::I64) { makeI64(-a.i64); stats.constFolded++; return true; }
            if (a.type == IrType::F64) { makeF64(-a.f64); stats.constFolded++; return true; }
        }
        return false;
    }

    if (ins.args.size() == 2) {
        ConstVal a, b;
        bool hasA = getConst(env, ins.args[0], a);
        bool hasB = getConst(env, ins.args[1], b);
        // identity / simple instruction selection
        if (hasB && b.type == IrType::I64) {
            if (ins.op == IrOp::Add && b.i64 == 0) { ins.op = IrOp::Move; ins.args = {ins.args[0]}; stats.constFolded++; return true; }
            if (ins.op == IrOp::Sub && b.i64 == 0) { ins.op = IrOp::Move; ins.args = {ins.args[0]}; stats.constFolded++; return true; }
            if (ins.op == IrOp::Mul && b.i64 == 1) { ins.op = IrOp::Move; ins.args = {ins.args[0]}; stats.constFolded++; return true; }
            if (ins.op == IrOp::Mul && b.i64 == 0) { makeI64(0); stats.constFolded++; return true; }
            if (ins.op == IrOp::Div && b.i64 == 1) { ins.op = IrOp::Move; ins.args = {ins.args[0]}; stats.constFolded++; return true; }
        }
        if (hasA && a.type == IrType::I64) {
            if (ins.op == IrOp::Add && a.i64 == 0) { ins.op = IrOp::Move; ins.args = {ins.args[1]}; stats.constFolded++; return true; }
            if (ins.op == IrOp::Mul && a.i64 == 1) { ins.op = IrOp::Move; ins.args = {ins.args[1]}; stats.constFolded++; return true; }
            if (ins.op == IrOp::Mul && a.i64 == 0) { makeI64(0); stats.constFolded++; return true; }
        }
        if (!hasA || !hasB) return false;
        if (a.type == IrType::I64 && b.type == IrType::I64) {
            switch (ins.op) {
                case IrOp::Add: makeI64(a.i64 + b.i64); stats.constFolded++; return true;
                case IrOp::Sub: makeI64(a.i64 - b.i64); stats.constFolded++; return true;
                case IrOp::Mul: makeI64(a.i64 * b.i64); stats.constFolded++; return true;
                case IrOp::Div: if (b.i64 == 0) return false; makeI64(a.i64 / b.i64); stats.constFolded++; return true;
                case IrOp::Mod: if (b.i64 == 0) return false; makeI64(a.i64 % b.i64); stats.constFolded++; return true;
                case IrOp::CmpEq: makeBool(a.i64 == b.i64); stats.constFolded++; return true;
                case IrOp::CmpNe: makeBool(a.i64 != b.i64); stats.constFolded++; return true;
                case IrOp::CmpLt: makeBool(a.i64 < b.i64); stats.constFolded++; return true;
                case IrOp::CmpLe: makeBool(a.i64 <= b.i64); stats.constFolded++; return true;
                case IrOp::CmpGt: makeBool(a.i64 > b.i64); stats.constFolded++; return true;
                case IrOp::CmpGe: makeBool(a.i64 >= b.i64); stats.constFolded++; return true;
                default: return false;
            }
        }
        if (a.type == IrType::F64 && b.type == IrType::F64) {
            switch (ins.op) {
                case IrOp::Add: makeF64(a.f64 + b.f64); stats.constFolded++; return true;
                case IrOp::Sub: makeF64(a.f64 - b.f64); stats.constFolded++; return true;
                case IrOp::Mul: makeF64(a.f64 * b.f64); stats.constFolded++; return true;
                case IrOp::Div: makeF64(a.f64 / b.f64); stats.constFolded++; return true;
                case IrOp::CmpEq: makeBool(a.f64 == b.f64); stats.constFolded++; return true;
                case IrOp::CmpNe: makeBool(a.f64 != b.f64); stats.constFolded++; return true;
                case IrOp::CmpLt: makeBool(a.f64 < b.f64); stats.constFolded++; return true;
                case IrOp::CmpLe: makeBool(a.f64 <= b.f64); stats.constFolded++; return true;
                case IrOp::CmpGt: makeBool(a.f64 > b.f64); stats.constFolded++; return true;
                case IrOp::CmpGe: makeBool(a.f64 >= b.f64); stats.constFolded++; return true;
                default: return false;
            }
        }
        if (a.type == IrType::Bool && b.type == IrType::Bool) {
            switch (ins.op) {
                case IrOp::CmpEq: makeBool(a.b == b.b); stats.constFolded++; return true;
                case IrOp::CmpNe: makeBool(a.b != b.b); stats.constFolded++; return true;
                default: return false;
            }
        }
    }
    return false;
}

void collectUses(const IrInstr& ins, std::unordered_set<int>& used) {
    for (const auto& a : ins.args) {
        if (a.kind == IrValue::Kind::Reg) used.insert(a.reg);
    }
}

void simplifyBlocks(IrFunction& fn, IrOptStats& stats) {
    // Remove instructions after a terminator within a block.
    for (auto& block : fn.blocks) {
        bool terminated = false;
        std::vector<IrInstr> kept;
        kept.reserve(block.instructions.size());
        for (auto& ins : block.instructions) {
            if (terminated) { stats.blocksSimplified++; continue; }
            kept.push_back(std::move(ins));
            IrOp op = kept.back().op;
            if (op == IrOp::Ret || op == IrOp::Br || op == IrOp::CBr) terminated = true;
        }
        block.instructions = std::move(kept);
    }

    // Fold cbr with constant condition.
    for (auto& block : fn.blocks) {
        if (block.instructions.empty()) continue;
        auto& last = block.instructions.back();
        if (last.op == IrOp::CBr && last.args.size() == 1) {
            const IrValue& cond = last.args[0];
            if (cond.kind == IrValue::Kind::ImmBool) {
                IrInstr br; br.op = IrOp::Br; br.label = cond.b ? last.label : last.labelFalse;
                last = std::move(br);
                stats.blocksSimplified++;
            }
        }
    }

    // Remove empty blocks that just branch to next? keep simple: drop blocks
    // with no instructions (except keep first/entry-like).
    std::vector<IrBlock> nonEmpty;
    nonEmpty.reserve(fn.blocks.size());
    for (std::size_t i = 0; i < fn.blocks.size(); ++i) {
        if (!fn.blocks[i].instructions.empty() || i == 0) {
            nonEmpty.push_back(std::move(fn.blocks[i]));
        } else {
            stats.blocksSimplified++;
        }
    }
    fn.blocks = std::move(nonEmpty);

    // Remove unreachable blocks (not entry and no predecessor branch points to them).
    if (fn.blocks.size() <= 1) return;
    std::unordered_set<std::string> referenced;
    for (const auto& block : fn.blocks) {
        for (const auto& ins : block.instructions) {
            if ((ins.op == IrOp::Br || ins.op == IrOp::CBr) && !ins.label.empty()) referenced.insert(ins.label);
            if (ins.op == IrOp::CBr && !ins.labelFalse.empty()) referenced.insert(ins.labelFalse);
        }
    }
    std::vector<IrBlock> reachable;
    reachable.reserve(fn.blocks.size());
    for (std::size_t i = 0; i < fn.blocks.size(); ++i) {
        if (i == 0 || referenced.count(fn.blocks[i].label)) {
            reachable.push_back(std::move(fn.blocks[i]));
        } else {
            stats.blocksSimplified++;
        }
    }
    fn.blocks = std::move(reachable);
}

void optimizeFunction(IrFunction& fn, IrOptStats& stats) {
    // Constant folding pass (single pass, local per block).
    for (auto& block : fn.blocks) {
        std::unordered_map<int, ConstVal> env;
        for (auto& ins : block.instructions) {
            foldInstruction(ins, env, stats);
            if (ins.dst.has_value()) {
                ConstVal c;
                if (ins.op == IrOp::ConstI64 && !ins.args.empty() && ins.args[0].kind == IrValue::Kind::ImmI64) {
                    c.type = IrType::I64; c.i64 = ins.args[0].i64; setConst(env, *ins.dst, c);
                } else if (ins.op == IrOp::ConstF64 && !ins.args.empty() && ins.args[0].kind == IrValue::Kind::ImmF64) {
                    c.type = IrType::F64; c.f64 = ins.args[0].f64; setConst(env, *ins.dst, c);
                } else if (ins.op == IrOp::ConstBool && !ins.args.empty() && ins.args[0].kind == IrValue::Kind::ImmBool) {
                    c.type = IrType::Bool; c.b = ins.args[0].b; setConst(env, *ins.dst, c);
                } else if (ins.op == IrOp::ConstStr) {
                    c.type = IrType::Ptr; c.strIndex = ins.stringIndex; setConst(env, *ins.dst, c);
                } else {
                    env.erase(*ins.dst);
                }
            }
        }
    }

    simplifyBlocks(fn, stats);

    // Dead instruction elimination (pure defs with unused dst).
    // Iterate to fixpoint.
    bool changed = true;
    while (changed) {
        changed = false;
        std::unordered_set<int> used;
        for (const auto& block : fn.blocks) {
            for (const auto& ins : block.instructions) collectUses(ins, used);
        }
        for (auto& block : fn.blocks) {
            std::vector<IrInstr> kept;
            kept.reserve(block.instructions.size());
            for (auto& ins : block.instructions) {
                if (ins.dst.has_value() && isPure(ins) && used.count(*ins.dst) == 0) {
                    stats.deadInstructionsRemoved++;
                    changed = true;
                    continue;
                }
                kept.push_back(std::move(ins));
            }
            block.instructions = std::move(kept);
        }
    }

    simplifyBlocks(fn, stats);
}

} // namespace

static bool tryGetConstReturn(const IrFunction& fn, IrInstr& outConst, IrValue& outRet) {
    if (!fn.params.empty()) return false;
    if (fn.blocks.size() != 1) return false;
    const auto& insns = fn.blocks[0].instructions;
    if (insns.size() != 2) return false;
    const auto& c = insns[0];
    const auto& r = insns[1];
    if (!(c.op == IrOp::ConstI64 || c.op == IrOp::ConstF64 || c.op == IrOp::ConstBool || c.op == IrOp::ConstStr)) return false;
    if (!c.dst.has_value() || c.args.empty()) return false;
    if (r.op != IrOp::Ret || r.args.size() != 1) return false;
    if (r.args[0].kind != IrValue::Kind::Reg || r.args[0].reg != *c.dst) return false;
    outConst = c;
    outRet = r.args[0];
    return true;
}

IrOptStats optimizeIrModule(IrModule& module) {
    IrOptStats stats;
    // Tiny inlining: zero-arg functions that return a constant.
    std::unordered_map<std::string, IrInstr> constReturns;
    for (const auto& fn : module.functions) {
        IrInstr c; IrValue rv;
        if (tryGetConstReturn(fn, c, rv)) constReturns[fn.name] = c;
    }
    if (!constReturns.empty()) {
        for (auto& fn : module.functions) {
            for (auto& block : fn.blocks) {
                std::vector<IrInstr> rewritten;
                rewritten.reserve(block.instructions.size());
                for (auto& ins : block.instructions) {
                    if (ins.op == IrOp::Call && ins.args.empty()) {
                        auto it = constReturns.find(ins.symbol);
                        if (it != constReturns.end() && ins.dst.has_value()) {
                            IrInstr c = it->second;
                            c.dst = ins.dst;
                            rewritten.push_back(std::move(c));
                            stats.constFolded++; // count as optimization
                            continue;
                        }
                    }
                    rewritten.push_back(std::move(ins));
                }
                block.instructions = std::move(rewritten);
            }
        }
    }
    for (auto& fn : module.functions) {
        optimizeFunction(fn, stats);
    }
    return stats;
}

} // namespace compiler
} // namespace lynxer
