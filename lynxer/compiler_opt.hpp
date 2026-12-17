#pragma once

#include "compiler_ir.hpp"

namespace lynxer {
namespace compiler {

struct IrOptStats {
    int constFolded = 0;
    int deadInstructionsRemoved = 0;
    int blocksSimplified = 0;
};

// Runs basic IR optimizations in place. Returns stats.
IrOptStats optimizeIrModule(IrModule& module);

} // namespace compiler
} // namespace lynxer
