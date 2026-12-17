#pragma once

#include "ast.hpp"
#include "compiler_ir.hpp"

#include <string>
#include <unordered_map>

namespace lynxer {
namespace compiler {

struct CompileOptions {
    std::string inputPath;
    std::string outputPath;
    std::string targetArch; // "x86_64" | "aarch64" | host default
    bool emitIr = false;
    bool verbose = false;
};

struct CompileResult {
    bool ok = false;
    std::string error;
    std::string irDump;
};

// Lowers a parsed program into Lynxer IR (M1 subset). Returns error on
// unsupported constructs so callers can report clearly.
CompileResult lowerProgramToIr(
    const std::unordered_map<std::string, Function>& functions,
    const CompileOptions& options);

// Native compilation entry point (currently: IR lowering + dump; codegen/ELF
// backends are added by later phases).
CompileResult compileProgramNative(
    const std::unordered_map<std::string, Function>& functions,
    const CompileOptions& options);

// Convenience: parse source and lower to IR (M1). Used by --emit-ir.
CompileResult emitIrFromSource(const std::string& path,
                               const std::string& source,
                               const CompileOptions& options);

// Convenience: parse source and compile to native executable (M2 subset).
CompileResult compileNativeFromSource(const std::string& path,
                                      const std::string& source,
                                      const CompileOptions& options);

} // namespace compiler
} // namespace lynxer
