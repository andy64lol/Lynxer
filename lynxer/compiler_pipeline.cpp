#include "compiler_pipeline.hpp"

#include "compiler_codegen_x86_64.hpp"
#include "compiler_codegen_aarch64.hpp"
#include "compiler_codegen_win_x86_64.hpp"
#include "compiler_codegen_win_aarch64.hpp"
#include "compiler_opt.hpp"
#include "error.hpp"
#include "lexer.hpp"
#include "parser.hpp"

#include <algorithm>
#include <sstream>
#include <typeinfo>
#include <unordered_map>

namespace lynxer {
namespace compiler {

namespace {

struct LoopCtx { std::string breakLabel; std::string continueLabel; };
struct Lowerer {
    IrModule module;
    std::unordered_map<std::string, int> locals;
    std::unordered_map<std::string, std::string> localTypeNames;
    std::unordered_map<int, IrType> regTypes;
    IrFunction* fn = nullptr;
    IrBlock* block = nullptr;
    int labelCounter = 0;
    std::string error;
    std::vector<LoopCtx> loopStack;

    int newReg() { return fn->nextRegister++; }
    std::string newLabel(const std::string& base) {
        return "." + base + "." + std::to_string(labelCounter++);
    }

    void emit(IrInstr ins) { block->instructions.push_back(std::move(ins)); }

    bool fail(const std::string& message) {
        if (error.empty()) error = message;
        return false;
    }

    std::optional<IrValue> lowerExpr(const Expression& expr) {
        if (const auto* lit = dynamic_cast<const LiteralExpression*>(&expr)) {
            return lowerLiteral(lit->value());
        }
        if (const auto* var = dynamic_cast<const VariableExpression*>(&expr)) {
            auto it = locals.find(var->name());
            if (it == locals.end()) {
                fail("native compiler: unknown variable '" + var->name() +
                     "' (M1 subset)");
                return std::nullopt;
            }
            return IrValue::regValue(it->second);
        }
        if (const auto* existsExpr = dynamic_cast<const ExistsExpression*>(&expr)) {
            auto it = locals.find(existsExpr->name());
            bool result = false;
            if (it != locals.end()) {
                if (existsExpr->typeName().empty()) {
                    result = true;
                } else {
                    auto tnIt = localTypeNames.find(existsExpr->name());
                    const std::string declared = (tnIt == localTypeNames.end()) ? "" : tnIt->second;
                    auto norm = [](std::string t) {
                        for (auto& c : t) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
                        if (t == "i64" || t == "long" || t == "long long" || t == "longlong") return std::string("int");
                        if (t == "f64" || t == "double") return std::string("float");
                        if (t == "bit" || t == "numbool" || t == "boolean") return std::string("bool");
                        if (t == "string") return std::string("str");
                        return t;
                    };
                    result = !declared.empty() && norm(declared) == norm(existsExpr->typeName());
                }
            }
            int r = newReg();
            IrInstr ins; ins.op = IrOp::ConstBool; ins.dst = r; ins.type = IrType::Bool;
            ins.args.push_back(IrValue::immBool(result));
            emit(std::move(ins));
            regTypes[r] = IrType::Bool;
            return IrValue::regValue(r);
        }
        if (const auto* bin = dynamic_cast<const BinaryExpression*>(&expr)) {
            return lowerBinary(*bin);
        }
        if (const auto* un = dynamic_cast<const UnaryExpression*>(&expr)) {
            return lowerUnary(*un);
        }
        if (const auto* call = dynamic_cast<const CallExpression*>(&expr)) {
            if (call->name() == "int32x4" || call->name() == "int64x2" || call->name() == "float32x4" || call->name() == "float64x2" ||
                call->name() == "simdGet" || call->name() == "simdSet" || call->name() == "simdLanes" ||
                call->name() == "simdSplatInt32" || call->name() == "simdSplatInt64" ||
                call->name() == "simdSplatFloat32" || call->name() == "simdSplatFloat64") {
                fail("native compiler: SIMD ('" + call->name() + "') is not supported by the native compiler yet");
                return std::nullopt;
            }
            // Compile-time fold for type size/alignment when arg is string literal.
            if ((call->name() == "memoryTypeSize" || call->name() == "memoryTypeAlignment" || call->name() == "sizeOf") && call->arguments().size() == 1) {
                if (const auto* lit = dynamic_cast<const LiteralExpression*>(call->arguments()[0].get())) {
                    if (const auto* sv = std::get_if<std::string>(&lit->value())) {
                        auto lower = *sv;
                        for (auto& c: lower) c = (char)std::tolower((unsigned char)c);
                        int64_t n = -1;
                        auto sz = [&](const std::string& t)->int64_t{
                            if(t=="int8"||t=="uint8"||t=="char"||t=="bool"||t=="byte") return 1;
                            if(t=="int16"||t=="uint16"||t=="short") return 2;
                            if(t=="int32"||t=="uint32"||t=="int"||t=="float"||t=="float32") return 4;
                            if(t=="int64"||t=="uint64"||t=="long"||t=="long long"||t=="longlong"||t=="double"||t=="float64"||t=="size_t"||t=="uintptr_t"||t=="intptr_t"||t=="void*"||t=="ptr"||t=="pointer") return 8;
                            return -1;
                        };
                        if (call->name() == "memoryTypeSize" || call->name() == "sizeOf") n = sz(lower);
                        else { // alignment
                            int64_t szz = sz(lower); n = szz;
                        }
                        if (n >= 0) {
                            int r = newReg(); IrInstr ins; ins.op=IrOp::ConstI64; ins.dst=r; ins.type=IrType::I64; ins.args.push_back(IrValue::immI64(n)); emit(std::move(ins)); regTypes[r]=IrType::I64; return IrValue::regValue(r);
                        }
                    }
                }
            }
            std::vector<IrValue> args;
            for (const auto& arg : call->arguments()) {
                auto v = lowerExpr(*arg);
                if (!v) return std::nullopt;
                args.push_back(*v);
            }
            int r = newReg();
            IrInstr ins; ins.op = IrOp::Call; ins.dst = r; ins.type = IrType::I64;
            ins.symbol = call->name(); ins.args = std::move(args);
            emit(std::move(ins));
            regTypes[r] = IrType::I64;
            return IrValue::regValue(r);
        }
        fail("native compiler: unsupported expression kind in M1 lowering");
        return std::nullopt;
    }

    std::optional<IrValue> lowerLiteral(const Value& value) {
        if (const auto* i = std::get_if<std::int64_t>(&value)) {
            int r = newReg();
            IrInstr ins; ins.op = IrOp::ConstI64; ins.dst = r; ins.type = IrType::I64;
            ins.args.push_back(IrValue::immI64(*i)); emit(std::move(ins));
            regTypes[r] = IrType::I64;
            return IrValue::regValue(r);
        }
        if (const auto* b = std::get_if<bool>(&value)) {
            int r = newReg();
            IrInstr ins; ins.op = IrOp::ConstBool; ins.dst = r; ins.type = IrType::Bool;
            ins.args.push_back(IrValue::immBool(*b)); emit(std::move(ins));
            regTypes[r] = IrType::Bool;
            return IrValue::regValue(r);
        }
        if (const auto* d = std::get_if<double>(&value)) {
            int r = newReg();
            IrInstr ins; ins.op = IrOp::ConstF64; ins.dst = r; ins.type = IrType::F64;
            ins.args.push_back(IrValue::immF64(*d)); emit(std::move(ins));
            regTypes[r] = IrType::F64;
            return IrValue::regValue(r);
        }
        if (const auto* s = std::get_if<std::string>(&value)) {
            int idx = module.addString(*s);
            int r = newReg();
            IrInstr ins; ins.op = IrOp::ConstStr; ins.dst = r; ins.type = IrType::Ptr;
            ins.stringIndex = idx; emit(std::move(ins));
            regTypes[r] = IrType::Ptr;
            return IrValue::regValue(r);
        }
        if (std::holds_alternative<std::monostate>(value)) {
            int r = newReg();
            IrInstr ins; ins.op = IrOp::ConstI64; ins.dst = r; ins.type = IrType::Ptr;
            ins.args.push_back(IrValue::immI64(0)); emit(std::move(ins));
            regTypes[r] = IrType::Ptr;
            return IrValue::regValue(r);
        }
        fail("native compiler: unsupported literal type in M1 lowering");
        return std::nullopt;
    }

    std::optional<IrValue> lowerBinary(const BinaryExpression& bin) {
        auto left = lowerExpr(bin.leftExpr());
        auto right = lowerExpr(bin.rightExpr());
        if (!left || !right) return std::nullopt;
        const std::string& op = bin.operation();
        IrOp irOp = IrOp::Add;
        IrType type = IrType::I64;
        if (op == "+") irOp = IrOp::Add;
        else if (op == "-") irOp = IrOp::Sub;
        else if (op == "*") irOp = IrOp::Mul;
        else if (op == "/") irOp = IrOp::Div;
        else if (op == "%") irOp = IrOp::Mod;
        else if (op == "==" || op == "is") { irOp = IrOp::CmpEq; type = IrType::Bool; }
        else if (op == "!=" || op == "isnt") { irOp = IrOp::CmpNe; type = IrType::Bool; }
        else if (op == "<") { irOp = IrOp::CmpLt; type = IrType::Bool; }
        else if (op == "<=") { irOp = IrOp::CmpLe; type = IrType::Bool; }
        else if (op == ">") { irOp = IrOp::CmpGt; type = IrType::Bool; }
        else if (op == ">=") { irOp = IrOp::CmpGe; type = IrType::Bool; }
        else { fail("native compiler: unsupported binary operator '" + op + "' in M1 lowering"); return std::nullopt; }
        int r = newReg();
        IrInstr ins; ins.op = irOp; ins.dst = r; ins.type = type;
        ins.args.push_back(*left); ins.args.push_back(*right);
        emit(std::move(ins));
        regTypes[r] = type;
        return IrValue::regValue(r);
    }

    std::optional<IrValue> lowerUnary(const UnaryExpression& un) {
        auto operand = lowerExpr(un.operandExpr());
        if (!operand) return std::nullopt;
        if (un.operation() == "-") {
            int r = newReg();
            IrInstr ins; ins.op = IrOp::Neg; ins.dst = r; ins.type = IrType::I64;
            ins.args.push_back(*operand); emit(std::move(ins));
            regTypes[r] = IrType::I64;
            return IrValue::regValue(r);
        }
        fail("native compiler: unsupported unary operator '" + un.operation() + "' in M1 lowering");
        return std::nullopt;
    }

    bool lowerStatement(const Statement& stmt) {
        if (const auto* exprStmt = dynamic_cast<const ExpressionStatement*>(&stmt)) {
            return lowerExpressionStatement(*exprStmt);
        }
        if (const auto* ret = dynamic_cast<const ReturnStatement*>(&stmt)) {
            return lowerReturn(*ret);
        }
        if (const auto* decl = dynamic_cast<const DeclarationStatement*>(&stmt)) {
            return lowerVarDecl(*decl);
        }
        if (const auto* assign = dynamic_cast<const AssignmentStatement*>(&stmt)) {
            return lowerAssign(*assign);
        }
        if (const auto* ifs = dynamic_cast<const IfStatement*>(&stmt)) {
            return lowerIf(*ifs);
        }
        if (const auto* ws = dynamic_cast<const WhileStatement*>(&stmt)) return lowerWhile(*ws);
        if (const auto* dw = dynamic_cast<const DoWhileStatement*>(&stmt)) return lowerDoWhile(*dw);
        if (const auto* fe = dynamic_cast<const ForeverStatement*>(&stmt)) return lowerForever(*fe);
        if (const auto* rf = dynamic_cast<const RangeForStatement*>(&stmt)) return lowerRangeFor(*rf);
        if (const auto* fs = dynamic_cast<const ForStatement*>(&stmt)) return lowerFor(*fs);
        if (const auto* it = dynamic_cast<const IterateStatement*>(&stmt)) return lowerIterate(*it);
        if (const auto* lc = dynamic_cast<const LoopControlStatement*>(&stmt)) return lowerLoopControl(*lc);
        if (dynamic_cast<const FunctionDeclarationStatement*>(&stmt)) {
            return true; // nested function: ignored in M1
        }
        fail("native compiler: unsupported statement kind in M1 lowering");
        return false;
    }

    void startBlock(const std::string& label) {
        IrBlock b; b.label = label; fn->blocks.push_back(std::move(b));
        block = &fn->blocks.back();
    }

    bool lowerLoopControl(const LoopControlStatement& stmt) {
        if (loopStack.empty()) return fail("native compiler: loop control outside loop");
        IrInstr br; br.op = IrOp::Br;
        br.label = (stmt.kind() == LoopControlKind::Break) ? loopStack.back().breakLabel : loopStack.back().continueLabel;
        emit(std::move(br));
        // dead block to keep lowering valid
        startBlock(newLabel("after_loop_ctrl"));
        return true;
    }

    bool lowerWhile(const WhileStatement& stmt) {
        std::string condL = newLabel("while.cond");
        std::string bodyL = newLabel("while.body");
        std::string endL = newLabel("while.end");
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(condL);
        auto cond = lowerExpr(stmt.condition());
        if (!cond) return false;
        { IrInstr cbr; cbr.op=IrOp::CBr; cbr.args.push_back(*cond); cbr.label=bodyL; cbr.labelFalse=endL; emit(std::move(cbr)); }
        startBlock(bodyL);
        loopStack.push_back({endL, condL});
        for (const auto& s : stmt.statements()) if (!lowerStatement(*s)) { loopStack.pop_back(); return false; }
        loopStack.pop_back();
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(endL);
        return true;
    }

    bool lowerDoWhile(const DoWhileStatement& stmt) {
        std::string bodyL = newLabel("do.body");
        std::string condL = newLabel("do.cond");
        std::string endL = newLabel("do.end");
        { IrInstr br; br.op=IrOp::Br; br.label=bodyL; emit(std::move(br)); }
        startBlock(bodyL);
        loopStack.push_back({endL, condL});
        for (const auto& s : stmt.statements()) if (!lowerStatement(*s)) { loopStack.pop_back(); return false; }
        loopStack.pop_back();
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(condL);
        auto cond = lowerExpr(stmt.condition());
        if (!cond) return false;
        { IrInstr cbr; cbr.op=IrOp::CBr; cbr.args.push_back(*cond); cbr.label=bodyL; cbr.labelFalse=endL; emit(std::move(cbr)); }
        startBlock(endL);
        return true;
    }

    bool lowerForever(const ForeverStatement& stmt) {
        std::string bodyL = newLabel("forever.body");
        std::string endL = newLabel("forever.end");
        { IrInstr br; br.op=IrOp::Br; br.label=bodyL; emit(std::move(br)); }
        startBlock(bodyL);
        loopStack.push_back({endL, bodyL});
        for (const auto& s : stmt.statements()) if (!lowerStatement(*s)) { loopStack.pop_back(); return false; }
        loopStack.pop_back();
        { IrInstr br; br.op=IrOp::Br; br.label=bodyL; emit(std::move(br)); }
        startBlock(endL);
        return true;
    }

    bool lowerRangeFor(const RangeForStatement& stmt) {
        // for (name = start; name <= end; name++)
        auto startV = lowerExpr(stmt.start());
        auto endV = lowerExpr(stmt.end());
        if (!startV || !endV) return false;
        int r = newReg();
        IrType t = IrType::I64;
        IrInstr mov; mov.op=IrOp::Move; mov.dst=r; mov.type=t; mov.args.push_back(*startV); emit(std::move(mov));
        regTypes[r]=t; locals[stmt.name()] = r;
        std::string condL=newLabel("range.cond"), bodyL=newLabel("range.body"), stepL=newLabel("range.step"), endL=newLabel("range.end");
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(condL);
        // cond: i <= end
        IrInstr cmp; cmp.op=IrOp::CmpLe; cmp.dst=newReg(); cmp.type=IrType::Bool; cmp.args.push_back(IrValue::regValue(r)); cmp.args.push_back(*endV); emit(std::move(cmp));
        int cmpReg = fn->nextRegister-1; regTypes[cmpReg]=IrType::Bool;
        { IrInstr cbr; cbr.op=IrOp::CBr; cbr.args.push_back(IrValue::regValue(cmpReg)); cbr.label=bodyL; cbr.labelFalse=endL; emit(std::move(cbr)); }
        startBlock(bodyL);
        loopStack.push_back({endL, stepL});
        for (const auto& s : stmt.statements()) if (!lowerStatement(*s)) { loopStack.pop_back(); return false; }
        loopStack.pop_back();
        { IrInstr br; br.op=IrOp::Br; br.label=stepL; emit(std::move(br)); }
        startBlock(stepL);
        // i = i + 1
        IrInstr one; one.op=IrOp::ConstI64; one.dst=newReg(); one.type=IrType::I64; one.args.push_back(IrValue::immI64(1)); emit(std::move(one)); int oneR=fn->nextRegister-1; regTypes[oneR]=IrType::I64;
        IrInstr add; add.op=IrOp::Add; add.dst=newReg(); add.type=IrType::I64; add.args.push_back(IrValue::regValue(r)); add.args.push_back(IrValue::regValue(oneR)); emit(std::move(add)); int nr=fn->nextRegister-1; regTypes[nr]=IrType::I64;
        IrInstr mv; mv.op=IrOp::Move; mv.dst=r; mv.type=IrType::I64; mv.args.push_back(IrValue::regValue(nr)); emit(std::move(mv));
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(endL);
        return true;
    }

    bool lowerIterate(const IterateStatement& stmt) {
        auto countV = lowerExpr(stmt.count());
        if (!countV) return false;
        int counter = newReg();
        IrInstr zero; zero.op=IrOp::ConstI64; zero.dst=counter; zero.type=IrType::I64; zero.args.push_back(IrValue::immI64(0)); emit(std::move(zero)); regTypes[counter]=IrType::I64;
        std::string condL=newLabel("iter.cond"), bodyL=newLabel("iter.body"), stepL=newLabel("iter.step"), endL=newLabel("iter.end");
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(condL);
        IrInstr cmp; cmp.op=IrOp::CmpLt; cmp.dst=newReg(); cmp.type=IrType::Bool; cmp.args.push_back(IrValue::regValue(counter)); cmp.args.push_back(*countV); emit(std::move(cmp)); int cmpReg=fn->nextRegister-1; regTypes[cmpReg]=IrType::Bool;
        { IrInstr cbr; cbr.op=IrOp::CBr; cbr.args.push_back(IrValue::regValue(cmpReg)); cbr.label=bodyL; cbr.labelFalse=endL; emit(std::move(cbr)); }
        startBlock(bodyL);
        loopStack.push_back({endL, stepL});
        for (const auto& s : stmt.statements()) if (!lowerStatement(*s)) { loopStack.pop_back(); return false; }
        loopStack.pop_back();
        { IrInstr br; br.op=IrOp::Br; br.label=stepL; emit(std::move(br)); }
        startBlock(stepL);
        IrInstr one; one.op=IrOp::ConstI64; one.dst=newReg(); one.type=IrType::I64; one.args.push_back(IrValue::immI64(1)); emit(std::move(one)); int oneR=fn->nextRegister-1; regTypes[oneR]=IrType::I64;
        IrInstr add; add.op=IrOp::Add; add.dst=newReg(); add.type=IrType::I64; add.args.push_back(IrValue::regValue(counter)); add.args.push_back(IrValue::regValue(oneR)); emit(std::move(add)); int nr=fn->nextRegister-1; regTypes[nr]=IrType::I64;
        IrInstr mv; mv.op=IrOp::Move; mv.dst=counter; mv.type=IrType::I64; mv.args.push_back(IrValue::regValue(nr)); emit(std::move(mv));
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(endL);
        return true;
    }

    bool lowerFor(const ForStatement& stmt) {
        // C-style for: initializer; condition; step; body
        // initializer can be a Statement
        if (stmt.initializer()) { if (!lowerStatement(*stmt.initializer())) return false; }
        std::string condL=newLabel("for.cond"), bodyL=newLabel("for.body"), stepL=newLabel("for.step"), endL=newLabel("for.end");
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(condL);
        if (stmt.condition()) {
            auto cond = lowerExpr(*stmt.condition());
            if (!cond) return false;
            IrInstr cbr; cbr.op=IrOp::CBr; cbr.args.push_back(*cond); cbr.label=bodyL; cbr.labelFalse=endL; emit(std::move(cbr));
        } else {
            IrInstr br; br.op=IrOp::Br; br.label=bodyL; emit(std::move(br));
        }
        startBlock(bodyL);
        loopStack.push_back({endL, stepL});
        for (const auto& s : stmt.statements()) if (!lowerStatement(*s)) { loopStack.pop_back(); return false; }
        loopStack.pop_back();
        { IrInstr br; br.op=IrOp::Br; br.label=stepL; emit(std::move(br)); }
        startBlock(stepL);
        if (stmt.update()) { if (!lowerStatement(*stmt.update())) return false; }
        { IrInstr br; br.op=IrOp::Br; br.label=condL; emit(std::move(br)); }
        startBlock(endL);
        return true;
    }

    bool lowerExpressionStatement(const ExpressionStatement& stmt) {
        const Expression& expr = stmt.expression();
        if (const auto* call = dynamic_cast<const CallExpression*>(&expr)) {
            const std::string& name = call->name();
            if (name == "print" || name == "println") {
                for (const auto& arg : call->arguments()) {
                    auto v = lowerExpr(*arg);
                    if (!v) return false;
                    IrType t = IrType::Ptr;
                    if (v->kind == IrValue::Kind::Reg) {
                        auto it = regTypes.find(v->reg);
                        if (it != regTypes.end()) t = it->second;
                    } else if (v->kind == IrValue::Kind::ImmI64) t = IrType::I64;
                    else if (v->kind == IrValue::Kind::ImmBool) t = IrType::Bool;
                    else if (v->kind == IrValue::Kind::ImmF64) t = IrType::F64;
                    IrInstr ins; ins.op = IrOp::Call;
                    if (t == IrType::I64) ins.symbol = "lynx_rt_print_i64";
                    else if (t == IrType::Bool) ins.symbol = "lynx_rt_print_bool";
                    else ins.symbol = "lynx_rt_print_value";
                    ins.type = IrType::Void; ins.args.push_back(*v); emit(std::move(ins));
                }
                if (name == "println") {
                    IrInstr ins; ins.op = IrOp::Call; ins.symbol = "lynx_rt_print_newline";
                    ins.type = IrType::Void; emit(std::move(ins));
                }
                return true;
            }
            std::vector<IrValue> args;
            for (const auto& arg : call->arguments()) {
                auto v = lowerExpr(*arg);
                if (!v) return false;
                args.push_back(*v);
            }
            IrInstr ins; ins.op = IrOp::Call; ins.symbol = name; ins.type = IrType::Void;
            ins.args = std::move(args); emit(std::move(ins));
            return true;
        }
        auto v = lowerExpr(expr);
        return v.has_value();
    }

    bool lowerReturn(const ReturnStatement& stmt) {
        IrInstr ins; ins.op = IrOp::Ret;
        if (stmt.valueExpr() != nullptr) {
            auto v = lowerExpr(*stmt.valueExpr());
            if (!v) return false;
            ins.args.push_back(*v);
        }
        emit(std::move(ins));
        return true;
    }

    bool lowerVarDecl(const DeclarationStatement& stmt) {
        // M1: simple local initialized from scalar expression.
        const Expression* init = nullptr;
        // valueExpr() is a reference but may refer to null-initialized node; guard by checking pointer in source.
        // DeclarationStatement always stores a value_ (possibly literal none). Use it.
        init = &stmt.valueExpr();
        auto v = lowerExpr(*init);
        if (!v) return false;
        int r = newReg();
        IrType t = IrType::I64;
        if (v->kind == IrValue::Kind::Reg) { auto it=regTypes.find(v->reg); if(it!=regTypes.end()) t=it->second; }
        else if (v->kind == IrValue::Kind::ImmF64) t = IrType::F64;
        else if (v->kind == IrValue::Kind::ImmBool) t = IrType::Bool;
        IrInstr mov; mov.op = IrOp::Move; mov.dst = r; mov.type = t; mov.args.push_back(*v);
        emit(std::move(mov));
        regTypes[r] = t;
        locals[stmt.name()] = r;
        localTypeNames[stmt.name()] = stmt.declaredType();
        return true;
    }

    bool lowerAssign(const AssignmentStatement& stmt) {
        auto v = lowerExpr(stmt.valueExpr());
        if (!v) return false;
        auto itLoc = locals.find(stmt.name());
        IrType t = IrType::I64;
        if (v->kind == IrValue::Kind::Reg) { auto it=regTypes.find(v->reg); if(it!=regTypes.end()) t=it->second; }
        else if (v->kind == IrValue::Kind::ImmF64) t = IrType::F64;
        else if (v->kind == IrValue::Kind::ImmBool) t = IrType::Bool;
        int r;
        if (itLoc != locals.end()) {
            r = itLoc->second; // update existing vreg in place (loop-safe)
        } else {
            r = newReg();
            locals[stmt.name()] = r;
        }
        IrInstr mov; mov.op = IrOp::Move; mov.dst = r; mov.type = t; mov.args.push_back(*v);
        emit(std::move(mov));
        regTypes[r] = t;
        return true;
    }

    bool lowerIf(const IfStatement& stmt) {
        auto cond = lowerExpr(stmt.condition());
        if (!cond) return false;
        std::string thenLabel = newLabel("then");
        std::string elseLabel = newLabel("else");
        std::string endLabel = newLabel("endif");
        bool hasElse = stmt.hasElse();
        IrInstr cbr; cbr.op = IrOp::CBr; cbr.args.push_back(*cond);
        cbr.label = thenLabel; cbr.labelFalse = hasElse ? elseLabel : endLabel;
        emit(std::move(cbr));

        IrBlock thenBlock; thenBlock.label = thenLabel; fn->blocks.push_back(std::move(thenBlock));
        block = &fn->blocks.back();
        for (const auto& s : stmt.thenStatements()) { if (!lowerStatement(*s)) return false; }
        if (block->instructions.empty() || (block->instructions.back().op != IrOp::Ret && block->instructions.back().op != IrOp::Br)) {
            IrInstr br; br.op = IrOp::Br; br.label = endLabel; emit(std::move(br));
        }

        if (hasElse) {
            IrBlock elseBlock; elseBlock.label = elseLabel; fn->blocks.push_back(std::move(elseBlock));
            block = &fn->blocks.back();
            for (const auto& s : stmt.elseStatements()) { if (!lowerStatement(*s)) return false; }
            if (block->instructions.empty() || (block->instructions.back().op != IrOp::Ret && block->instructions.back().op != IrOp::Br)) {
                IrInstr br; br.op = IrOp::Br; br.label = endLabel; emit(std::move(br));
            }
        }

        IrBlock endBlock; endBlock.label = endLabel; fn->blocks.push_back(std::move(endBlock));
        block = &fn->blocks.back();
        return true;
    }

    bool lowerFunction(const Function& function) {
        IrFunction irFn;
        irFn.name = function.name;
        irFn.returnType = IrType::Void;
        if (function.returnType == "int" || function.returnType == "i64") irFn.returnType = IrType::I64;
        else if (function.returnType == "float") irFn.returnType = IrType::F64;
        else if (function.returnType == "bool" || function.returnType == "bit" || function.returnType == "numBool") irFn.returnType = IrType::Bool;
        else if (function.returnType == "str" || function.returnType == "any") irFn.returnType = IrType::Ptr;
        irFn.nextRegister = 0;
        IrBlock entry; entry.label = "entry"; irFn.blocks.push_back(std::move(entry));
        module.functions.push_back(std::move(irFn));
        fn = &module.functions.back();
        block = &fn->blocks.back();
        locals.clear();
        localTypeNames.clear();

        for (const auto& p : function.parameters) {
            int r = fn->nextRegister++;
            locals[p.name] = r;
            localTypeNames[p.name] = p.type;
            IrType t = IrType::Ptr;
            if (p.type == "int" || p.type == "i64") t = IrType::I64;
            else if (p.type == "float") t = IrType::F64;
            else if (p.type == "bool" || p.type == "bit" || p.type == "numBool") t = IrType::Bool;
            fn->params.push_back(t);
            regTypes[r] = t;
        }

        for (const auto& s : function.statements) {
            if (!lowerStatement(*s)) return false;
        }
        if (block->instructions.empty() || block->instructions.back().op != IrOp::Ret) {
            IrInstr ret; ret.op = IrOp::Ret; emit(std::move(ret));
        }
        return true;
    }
};

struct SemanticAnalyzer {
    const std::unordered_map<std::string, Function>* functions = nullptr;
    std::vector<std::unordered_map<std::string, bool>> scopes;
    int loopDepth = 0;
    std::string error;

    bool fail(const std::string& msg) { if (error.empty()) error = msg; return false; }
    void push() { scopes.emplace_back(); }
    void pop() { if (!scopes.empty()) scopes.pop_back(); }
    bool isDeclared(const std::string& n) const {
        for (auto it = scopes.rbegin(); it != scopes.rend(); ++it) if (it->count(n)) return true;
        return false;
    }
    void declare(const std::string& n) { if (!scopes.empty()) scopes.back()[n] = true; }

    bool analyzeExpr(const Expression& expr) {
        if (dynamic_cast<const LiteralExpression*>(&expr)) return true;
        if (const auto* var = dynamic_cast<const VariableExpression*>(&expr)) {
            if (!isDeclared(var->name())) return fail("native compiler: unknown variable '" + var->name() + "' (semantic analysis)");
            return true;
        }
        if (dynamic_cast<const ExistsExpression*>(&expr)) {
            // exists is a compile-time scope/name check in the native compiler subset.
            return true;
        }
        if (const auto* bin = dynamic_cast<const BinaryExpression*>(&expr)) {
            return analyzeExpr(bin->leftExpr()) && analyzeExpr(bin->rightExpr());
        }
        if (const auto* un = dynamic_cast<const UnaryExpression*>(&expr)) {
            return analyzeExpr(un->operandExpr());
        }
        if (const auto* call = dynamic_cast<const CallExpression*>(&expr)) {
            if (call->name() == "int32x4" || call->name() == "int64x2" || call->name() == "float32x4" || call->name() == "float64x2" ||
                call->name() == "simdGet" || call->name() == "simdSet" || call->name() == "simdLanes" ||
                call->name() == "simdSplatInt32" || call->name() == "simdSplatInt64" ||
                call->name() == "simdSplatFloat32" || call->name() == "simdSplatFloat64") {
                return fail("native compiler: SIMD ('" + call->name() + "') is not supported by the native compiler yet");
            }
            for (const auto& arg : call->arguments()) if (!analyzeExpr(*arg)) return false;
            if (functions) {
                auto it = functions->find(call->name());
                if (it != functions->end()) {
                    if (call->arguments().size() != it->second.parameters.size())
                        return fail("native compiler: function '" + call->name() + "' expects " +
                                    std::to_string(it->second.parameters.size()) + " argument(s), got " +
                                    std::to_string(call->arguments().size()));
                }
            }
            if ((call->name() == "print" || call->name() == "println") && call->arguments().empty())
                return fail("native compiler: '" + call->name() + "' expects at least 1 argument");
            return true;
        }
        return fail("native compiler: unsupported expression kind in native compilation");
    }

    bool analyzeStmt(const Statement& stmt) {
        if (const auto* decl = dynamic_cast<const DeclarationStatement*>(&stmt)) {
            if (isDeclared(decl->name())) {
                // redeclare in same scope is allowed in Lynxer semantics? be permissive: treat as update
            }
            if (!analyzeExpr(decl->valueExpr())) return false;
            declare(decl->name());
            return true;
        }
        if (const auto* assign = dynamic_cast<const AssignmentStatement*>(&stmt)) {
            if (!isDeclared(assign->name())) return fail("native compiler: assignment to undeclared variable '" + assign->name() + "' (semantic analysis)");
            return analyzeExpr(assign->valueExpr());
        }
        if (const auto* ret = dynamic_cast<const ReturnStatement*>(&stmt)) {
            if (ret->valueExpr()) return analyzeExpr(*ret->valueExpr());
            return true;
        }
        if (const auto* exprStmt = dynamic_cast<const ExpressionStatement*>(&stmt)) {
            return analyzeExpr(exprStmt->expression());
        }
        if (const auto* ifs = dynamic_cast<const IfStatement*>(&stmt)) {
            if (!analyzeExpr(ifs->condition())) return false;
            push();
            for (const auto& s : ifs->thenStatements()) if (!analyzeStmt(*s)) return false;
            pop();
            if (ifs->hasElse()) {
                push();
                for (const auto& s : ifs->elseStatements()) if (!analyzeStmt(*s)) return false;
                pop();
            }
            return true;
        }
        if (const auto* ws = dynamic_cast<const WhileStatement*>(&stmt)) {
            if (!analyzeExpr(ws->condition())) return false;
            push(); loopDepth++;
            for (const auto& s : ws->statements()) if (!analyzeStmt(*s)) return false;
            loopDepth--; pop(); return true;
        }
        if (const auto* dw = dynamic_cast<const DoWhileStatement*>(&stmt)) {
            push(); loopDepth++;
            for (const auto& s : dw->statements()) if (!analyzeStmt(*s)) return false;
            loopDepth--; pop();
            return analyzeExpr(dw->condition());
        }
        if (const auto* fs = dynamic_cast<const ForStatement*>(&stmt)) {
            push();
            if (fs->initializer() && !analyzeStmt(*fs->initializer())) return false;
            if (fs->condition() && !analyzeExpr(*fs->condition())) return false;
            loopDepth++;
            for (const auto& s : fs->statements()) if (!analyzeStmt(*s)) return false;
            loopDepth--;
            if (fs->update()) { if (!analyzeStmt(*fs->update())) return false; }
            pop(); return true;
        }
        if (const auto* rf = dynamic_cast<const RangeForStatement*>(&stmt)) {
            if (!analyzeExpr(rf->start()) || !analyzeExpr(rf->end())) return false;
            push(); declare(rf->name()); loopDepth++;
            for (const auto& s : rf->statements()) if (!analyzeStmt(*s)) return false;
            loopDepth--; pop(); return true;
        }
        if (const auto* fe = dynamic_cast<const ForeverStatement*>(&stmt)) {
            push(); loopDepth++;
            for (const auto& s : fe->statements()) if (!analyzeStmt(*s)) return false;
            loopDepth--; pop(); return true;
        }
        if (const auto* it = dynamic_cast<const IterateStatement*>(&stmt)) {
            if (!analyzeExpr(it->count())) return false;
            push(); loopDepth++;
            for (const auto& s : it->statements()) if (!analyzeStmt(*s)) return false;
            loopDepth--; pop(); return true;
        }
        if (dynamic_cast<const LoopControlStatement*>(&stmt)) {
            if (loopDepth <= 0) return fail("native compiler: loop control statement outside of loop");
            return true;
        }
        if (dynamic_cast<const FunctionDeclarationStatement*>(&stmt)) {
            // nested function declarations are accepted/ignored by lowerer (M1)
            return true;
        }
        if (dynamic_cast<const ImportStatement*>(&stmt)) {
            return fail("native compiler: import is not supported in native compilation yet");
        }
        return fail("native compiler: unsupported statement kind in native compilation");
    }

    bool analyzeFunction(const Function& fn) {
        push();
        std::unordered_map<std::string,bool> seen;
        for (const auto& p : fn.parameters) {
            if (seen.count(p.name)) return fail("native compiler: duplicate parameter '" + p.name + "' in function '" + fn.name + "'");
            seen[p.name]=true;
            declare(p.name);
        }
        for (const auto& s : fn.statements) if (!analyzeStmt(*s)) return false;
        pop();
        return true;
    }
};

static std::string analyzeProgramSemantics(const std::unordered_map<std::string, Function>& functions) {
    if (functions.empty()) return "native compiler: no functions to compile";
    if (!functions.count("main")) return "native compiler: missing entry function 'main'";
    SemanticAnalyzer sa;
    sa.functions = &functions;
    for (const auto& [name, fn] : functions) {
        (void)name;
        if (!sa.analyzeFunction(fn)) return sa.error;
    }
    return "";
}

} // namespace

CompileResult lowerProgramToIr(const std::unordered_map<std::string, Function>& functions,
                               const CompileOptions& options) {
    (void)options;
    {
        std::string semErr = analyzeProgramSemantics(functions);
        if (!semErr.empty()) { CompileResult r; r.ok = false; r.error = semErr; return r; }
    }
    Lowerer lowerer;
    std::vector<std::string> names;
    names.reserve(functions.size());
    for (const auto& [name, _] : functions) names.push_back(name);
    std::sort(names.begin(), names.end());
    bool hasMain = functions.count("main") != 0;
    lowerer.module.entry = hasMain ? "main" : (names.empty() ? "main" : names.front());
    for (const auto& name : names) {
        const Function& fn = functions.at(name);
        // Skip setup for now only? no, lower it too.
        if (!lowerer.lowerFunction(fn)) {
            CompileResult r; r.ok = false; r.error = lowerer.error; return r;
        }
    }
    optimizeIrModule(lowerer.module);
    CompileResult r;
    r.ok = true;
    std::ostringstream out;
    dumpIrModule(lowerer.module, out);
    r.irDump = out.str();
    return r;
}

CompileResult compileProgramNative(const std::unordered_map<std::string, Function>& functions,
                                   const CompileOptions& options) {
    {
        std::string semErr = analyzeProgramSemantics(functions);
        if (!semErr.empty()) { CompileResult r; r.ok = false; r.error = semErr; return r; }
    }
    CompileResult lowered = lowerProgramToIr(functions, options);
    if (!lowered.ok) return lowered;
    if (options.emitIr) {
        return lowered;
    }
    // Re-lower to get module object (lowerProgramToIr currently returns dump; keep simple for M2).
    Lowerer lowerer;
    std::vector<std::string> names;
    names.reserve(functions.size());
    for (const auto& [name, _] : functions) names.push_back(name);
    std::sort(names.begin(), names.end());
    bool hasMain = functions.count("main") != 0;
    lowerer.module.entry = hasMain ? "main" : (names.empty() ? "main" : names.front());
    for (const auto& name : names) {
        if (!lowerer.lowerFunction(functions.at(name))) {
            CompileResult r; r.ok = false; r.error = lowerer.error; return r;
        }
    }
    optimizeIrModule(lowerer.module);
    auto target = options.targetArch;
    if (target.empty()) {
#if defined(_WIN32)
#if defined(__aarch64__) || defined(_M_ARM64)
        target = "windows-arm64";
#else
        target = "windows-x64";
#endif
#elif defined(__aarch64__) || defined(_M_ARM64)
        target = "aarch64";
#else
        target = "x86_64";
#endif
    }
    if (target == "x86_64" || target == "amd64") {
        CodegenResult cg = emitX86_64Elf(lowerer.module, options.outputPath.empty() ? "a.out" : options.outputPath);
        CompileResult r;
        r.ok = cg.ok;
        r.error = cg.error;
        r.irDump = lowered.irDump;
        return r;
    }
    if (target == "aarch64" || target == "arm64") {
        AArch64CodegenResult cg = emitAArch64Elf(lowerer.module, options.outputPath.empty() ? "a.out" : options.outputPath);
        CompileResult r;
        r.ok = cg.ok;
        r.error = cg.error;
        r.irDump = lowered.irDump;
        return r;
    }
    if (target == "windows-x64" || target == "x86_64-windows" || target == "win64") {
        WinX64CodegenResult cg = emitWinX64Pe(lowerer.module, options.outputPath.empty() ? "a.exe" : options.outputPath);
        CompileResult r; r.ok = cg.ok; r.error = cg.error; r.irDump = lowered.irDump; return r;
    }
    if (target == "windows-arm64" || target == "aarch64-windows") {
        WinA64CodegenResult cg = emitWinA64Pe(lowerer.module, options.outputPath.empty() ? "a.exe" : options.outputPath);
        CompileResult r; r.ok = cg.ok; r.error = cg.error; r.irDump = lowered.irDump; return r;
    }
    CompileResult r;
    r.ok = false;
    r.irDump = lowered.irDump;
    r.error = "native compiler: unsupported target arch '" + target + "' (supported: x86_64, aarch64, windows-x64, windows-arm64)";
    return r;
}

CompileResult emitIrFromSource(const std::string& path,
                               const std::string& source,
                               const CompileOptions& options) {
    try {
        Lexer lexer(source, path);
        std::vector<Token> tokens = lexer.scan();
        Parser parser(tokens, path);
        auto functions = parser.parseProgram(false, true, false);
        CompileOptions opts = options;
        opts.emitIr = true;
        return compileProgramNative(functions, opts);
    } catch (const SourceError& e) {
        CompileResult r;
        r.ok = false;
        r.error = std::string(e.what());
        return r;
    } catch (const std::exception& e) {
        CompileResult r;
        r.ok = false;
        r.error = std::string(e.what());
        return r;
    }
}

CompileResult compileNativeFromSource(const std::string& path,
                                      const std::string& source,
                                      const CompileOptions& options) {
    try {
        Lexer lexer(source, path);
        std::vector<Token> tokens = lexer.scan();
        Parser parser(tokens, path);
        auto functions = parser.parseProgram(false, true, false);
        CompileOptions opts = options;
        opts.emitIr = false;
        return compileProgramNative(functions, opts);
    } catch (const SourceError& e) {
        CompileResult r;
        r.ok = false;
        r.error = std::string(e.what());
        return r;
    } catch (const std::exception& e) {
        CompileResult r;
        r.ok = false;
        r.error = std::string(e.what());
        return r;
    }
}

} // namespace compiler
} // namespace lynxer
