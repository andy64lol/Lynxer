#pragma once
#include "compiler_ir.hpp"
#include <string>
namespace lynxer { namespace compiler {
struct WinA64CodegenResult { bool ok=false; std::string error; };
WinA64CodegenResult emitWinA64Pe(const IrModule& module, const std::string& outputPath);
}}
