#include "compiler_elf.hpp"

#include <cstring>
#include <fstream>

namespace lynxer {
namespace compiler {

namespace {

void put16At(std::vector<uint8_t>& b, size_t off, uint16_t v) { b[off] = (uint8_t)(v & 0xff); b[off+1] = (uint8_t)((v >> 8) & 0xff); }
void put32At(std::vector<uint8_t>& b, size_t off, uint32_t v) { for (int i=0;i<4;i++) b[off+i] = (uint8_t)((v>>(8*i))&0xff); }
void put64At(std::vector<uint8_t>& b, size_t off, uint64_t v) { for (int i=0;i<8;i++) b[off+i] = (uint8_t)((v>>(8*i))&0xff); }

constexpr uint64_t kBase = 0x400000;
constexpr uint64_t kPage = 0x1000;

uint64_t alignUp(uint64_t v, uint64_t a) { return (v + a - 1) & ~(a - 1); }

} // namespace

ElfWriteResult writeElf64Executable(const std::string& outputPath,
                                    uint16_t machine,
                                    const std::vector<uint8_t>& code,
                                    uint64_t entryOffset,
                                    const std::vector<uint8_t>& rodata) {
    ElfWriteResult r;
    if (code.empty()) { r.error = "native compiler: empty code segment"; return r; }

    // Layout:
    // [ELF header][PHDR code][PHDR rodata][pad][code][pad][rodata]
    const uint64_t ehsize = 64;
    const uint64_t phentsize = 56;
    const uint64_t phnum = 1;
    const uint64_t headersSize = ehsize + phentsize * phnum;
    const uint64_t codeFileOff = alignUp(headersSize, 16);
    const uint64_t codeAddr = kBase + codeFileOff;
    const uint64_t rodataFileOff = alignUp(codeFileOff + code.size(), 16);
    const uint64_t rodataAddr = kBase + rodataFileOff;
    const uint64_t fileSize = rodata.empty() ? (codeFileOff + code.size()) : (rodataFileOff + rodata.size());

    std::vector<uint8_t> out(fileSize, 0);

    // ELF header
    out[0]=0x7f; out[1]='E'; out[2]='L'; out[3]='F';
    out[4]=2; // ELFCLASS64
    out[5]=1; // little endian
    out[6]=1; // version
    out[7]=0; // SYSV
    // ident padding left as 0
    // e_type
    put16At(out, 16, 2); // ET_EXEC
    put16At(out, 18, machine);
    put32At(out, 20, 1); // version
    put64At(out, 24, codeAddr + entryOffset); // e_entry
    put64At(out, 32, ehsize); // e_phoff
    put64At(out, 40, 0); // e_shoff
    put32At(out, 48, 0); // flags
    put16At(out, 52, (uint16_t)ehsize);
    put16At(out, 54, (uint16_t)phentsize);
    put16At(out, 56, (uint16_t)phnum);
    put16At(out, 58, 0); // shentsize
    put16At(out, 60, 0); // shnum
    put16At(out, 62, 0); // shstrndx

    auto writePh = [&](size_t idx, uint32_t type, uint32_t flags, uint64_t off, uint64_t addr, uint64_t filesz, uint64_t memsz, uint64_t align) {
        size_t p = ehsize + idx * phentsize;
        put32At(out, p+0, type);
        put32At(out, p+4, flags);
        put64At(out, p+8, off);
        put64At(out, p+16, addr);
        put64At(out, p+24, addr);
        put64At(out, p+32, filesz);
        put64At(out, p+40, memsz);
        put64At(out, p+48, align);
    };

    // Single RX segment covering the whole image (simpler for M2).
    writePh(0, 1 /*PT_LOAD*/, 5 /*R|X*/, 0, kBase, fileSize, fileSize, kPage);

    std::memcpy(out.data() + codeFileOff, code.data(), code.size());
    if (!rodata.empty()) {
        std::memcpy(out.data() + rodataFileOff, rodata.data(), rodata.size());
    }

    std::ofstream f(outputPath, std::ios::binary | std::ios::trunc);
    if (!f) { r.error = "native compiler: cannot write '" + outputPath + "'"; return r; }
    f.write(reinterpret_cast<const char*>(out.data()), (std::streamsize)out.size());
    if (!f) { r.error = "native compiler: failed writing '" + outputPath + "'"; return r; }
    f.close();
    // chmod +x
    // (use platform::setExecutable from existing code would be nice, but keep dependency small)
    r.ok = true;
    return r;
}

} // namespace compiler
} // namespace lynxer
