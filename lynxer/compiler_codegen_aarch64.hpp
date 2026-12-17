#pragma once

#include "compiler_ir.hpp"
#include <string>

namespace lynxer {
namespace compiler {

struct AArch64CodegenResult {
    bool ok = false;
    std::string error;
};

AArch64CodegenResult emitAArch64Elf(const IrModule& module, const std::string& outputPath);

} // namespace compiler
} // namespace lynxer
