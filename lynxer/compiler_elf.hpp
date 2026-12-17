#pragma once

#include <cstdint>
#include <string>
#include <vector>

namespace lynxer {
namespace compiler {

struct ElfWriteResult {
    bool ok = false;
    std::string error;
};

// Writes a minimal ELF64 executable (x86-64 or AArch64) with one RX load
// segment (code) and one R load segment (rodata). entryOffset is relative to
// the start of code.
ElfWriteResult writeElf64Executable(const std::string& outputPath,
                                    uint16_t machine,
                                    const std::vector<uint8_t>& code,
                                    uint64_t entryOffset,
                                    const std::vector<uint8_t>& rodata);

} // namespace compiler
} // namespace lynxer
