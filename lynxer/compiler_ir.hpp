#pragma once

#include <cstdint>
#include <iosfwd>
#include <optional>
#include <string>
#include <variant>
#include <vector>

namespace lynxer {
namespace compiler {

enum class IrType {
    Void,
    I64,
    F64,
    Bool,
    Ptr, // opaque runtime-managed value / object / string
};

std::string irTypeName(IrType type);

struct IrValue {
    enum class Kind { Reg, ImmI64, ImmF64, ImmBool, Null };
    Kind kind = Kind::Null;
    int reg = -1;
    std::int64_t i64 = 0;
    double f64 = 0.0;
    bool b = false;

    static IrValue regValue(int id);
    static IrValue immI64(std::int64_t value);
    static IrValue immF64(double value);
    static IrValue immBool(bool value);
    static IrValue null();
};

std::string irValueName(const IrValue& value);

enum class IrOp {
    ConstI64,
    ConstF64,
    ConstBool,
    ConstStr, // loads string-table entry by index into a Ptr reg
    Move,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Neg,
    CmpEq,
    CmpNe,
    CmpLt,
    CmpLe,
    CmpGt,
    CmpGe,
    Call,    // direct call: callee symbol, args, optional result
    Ret,
    Br,      // unconditional branch
    CBr,     // conditional branch
    Label,   // pseudo-op marker (also kept as block label)
};

std::string irOpName(IrOp op);

struct IrInstr {
    IrOp op = IrOp::Ret;
    std::optional<int> dst;          // destination register
    std::vector<IrValue> args;       // operands / call args
    std::string symbol;              // call target / metadata
    std::string label;               // Br/CBr/Label
    std::string labelFalse;          // CBr false target
    int stringIndex = -1;            // ConstStr
    IrType type = IrType::Void;      // result/operand type hint
    int line = 0;
    int column = 0;
};

struct IrBlock {
    std::string label;
    std::vector<IrInstr> instructions; // includes terminator
};

struct IrFunction {
    std::string name;
    std::vector<IrType> params;
    IrType returnType = IrType::Void;
    std::vector<IrBlock> blocks;
    int nextRegister = 0;
};

struct IrModule {
    std::vector<std::string> strings;
    std::vector<IrFunction> functions;
    std::string entry = "main";

    int addString(const std::string& value);
};

void dumpIrModule(const IrModule& module, std::ostream& out);

} // namespace compiler
} // namespace lynxer
