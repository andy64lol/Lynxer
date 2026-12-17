#include "compiler_ir.hpp"

#include <ostream>
#include <sstream>

namespace lynxer {
namespace compiler {

std::string irTypeName(IrType type) {
    switch (type) {
        case IrType::Void: return "void";
        case IrType::I64: return "i64";
        case IrType::F64: return "f64";
        case IrType::Bool: return "bool";
        case IrType::Ptr: return "ptr";
    }
    return "unknown";
}

IrValue IrValue::regValue(int id) {
    IrValue v;
    v.kind = Kind::Reg;
    v.reg = id;
    return v;
}

IrValue IrValue::immI64(std::int64_t value) {
    IrValue v;
    v.kind = Kind::ImmI64;
    v.i64 = value;
    return v;
}

IrValue IrValue::immF64(double value) {
    IrValue v;
    v.kind = Kind::ImmF64;
    v.f64 = value;
    return v;
}

IrValue IrValue::immBool(bool value) {
    IrValue v;
    v.kind = Kind::ImmBool;
    v.b = value;
    return v;
}

IrValue IrValue::null() {
    return {};
}

std::string irValueName(const IrValue& value) {
    switch (value.kind) {
        case IrValue::Kind::Reg:
            return "%r" + std::to_string(value.reg);
        case IrValue::Kind::ImmI64:
            return std::to_string(value.i64);
        case IrValue::Kind::ImmF64: {
            std::ostringstream out;
            out << value.f64;
            return out.str();
        }
        case IrValue::Kind::ImmBool:
            return value.b ? "true" : "false";
        case IrValue::Kind::Null:
            return "null";
    }
    return "?";
}

std::string irOpName(IrOp op) {
    switch (op) {
        case IrOp::ConstI64: return "const.i64";
        case IrOp::ConstF64: return "const.f64";
        case IrOp::ConstBool: return "const.bool";
        case IrOp::ConstStr: return "const.str";
        case IrOp::Move: return "move";
        case IrOp::Add: return "add";
        case IrOp::Sub: return "sub";
        case IrOp::Mul: return "mul";
        case IrOp::Div: return "div";
        case IrOp::Mod: return "mod";
        case IrOp::Neg: return "neg";
        case IrOp::CmpEq: return "cmp.eq";
        case IrOp::CmpNe: return "cmp.ne";
        case IrOp::CmpLt: return "cmp.lt";
        case IrOp::CmpLe: return "cmp.le";
        case IrOp::CmpGt: return "cmp.gt";
        case IrOp::CmpGe: return "cmp.ge";
        case IrOp::Call: return "call";
        case IrOp::Ret: return "ret";
        case IrOp::Br: return "br";
        case IrOp::CBr: return "cbr";
        case IrOp::Label: return "label";
    }
    return "op";
}

int IrModule::addString(const std::string& value) {
    for (std::size_t i = 0; i < strings.size(); ++i) {
        if (strings[i] == value) return static_cast<int>(i);
    }
    strings.push_back(value);
    return static_cast<int>(strings.size() - 1);
}

void dumpIrModule(const IrModule& module, std::ostream& out) {
    out << "; lynxer-ir\n";
    out << "entry @" << module.entry << "\n";
    for (std::size_t i = 0; i < module.strings.size(); ++i) {
        out << "str." << i << " = " << "\"";
        for (char c : module.strings[i]) {
            switch (c) {
                case '\\': out << "\\\\"; break;
                case '"': out << "\\\""; break;
                case '\n': out << "\\n"; break;
                case '\t': out << "\\t"; break;
                default: out << c; break;
            }
        }
        out << "\"\n";
    }
    for (const auto& fn : module.functions) {
        out << "\nfn @" << fn.name << "(";
        for (std::size_t i = 0; i < fn.params.size(); ++i) {
            if (i != 0) out << ", ";
            out << irTypeName(fn.params[i]);
        }
        out << ") -> " << irTypeName(fn.returnType) << " {\n";
        for (const auto& block : fn.blocks) {
            out << block.label << ":\n";
            for (const auto& ins : block.instructions) {
                out << "  ";
                if (ins.dst.has_value()) {
                    out << "%r" << *ins.dst << " = ";
                }
                out << irOpName(ins.op);
                if (ins.op == IrOp::ConstStr) {
                    out << " str." << ins.stringIndex;
                }
                if (!ins.symbol.empty()) {
                    out << " @" << ins.symbol;
                }
                for (const auto& arg : ins.args) {
                    out << " " << irValueName(arg);
                }
                if (!ins.label.empty()) {
                    out << " " << ins.label;
                }
                if (!ins.labelFalse.empty()) {
                    out << " else " << ins.labelFalse;
                }
                if (ins.line > 0) {
                    out << "  ; line " << ins.line;
                }
                out << "\n";
            }
        }
        out << "}\n";
    }
}

} // namespace compiler
} // namespace lynxer
