#pragma once

#include "compiler_ir.hpp"

#include <cstdint>
#include <string>
#include <vector>

namespace lynxer {
namespace compiler {

struct CodegenResult {
    bool ok = false;
    std::string error;
};

CodegenResult emitX86_64Elf(const IrModule& module, const std::string& outputPath);

} // namespace compiler
} // namespace lynxer
