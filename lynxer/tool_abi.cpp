// In-process bridge to the C++ CLI/tool implementation. Keeping this wrapper
// in its own translation unit leaves `shell.cpp` unaware that a Rust host may
// be driving it; the only contract is `tool_abi.h`.

#include "tool_abi.h"

#include "shell.hpp"

#include <cstdio>
#include <iostream>
#include <vector>

extern "C" int lynxer_run_tool(int argc, const char* const* argv) {
    if (argc < 1 || argv == nullptr) {
        return 1;
    }

    std::vector<char*> forwarded(static_cast<std::size_t>(argc) + 1, nullptr);
    for (int index = 0; index < argc; ++index) {
        if (argv[index] == nullptr) {
            return 1;
        }
        forwarded[static_cast<std::size_t>(index)] =
            const_cast<char*>(argv[index]);
    }

    const int code = lynxer::shellMain(argc, forwarded.data());

    // A Rust host keeps the library loaded until the process exits and then
    // lets the OS reclaim it, so the C++ iostream destructors do not run. A
    // tool's output goes through pipes in tests and LSP clients, which need an
    // explicit flush before control returns to Rust.
    std::cout.flush();
    std::cerr.flush();
    std::fflush(nullptr);
    return code;
}
