#pragma once
#include "compiler_ir.hpp"
#include <string>
namespace lynxer { namespace compiler {
struct WinX64CodegenResult { bool ok=false; std::string error; };
WinX64CodegenResult emitWinX64Pe(const IrModule& module, const std::string& outputPath);
}} 
