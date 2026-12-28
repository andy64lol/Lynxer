// Lynxer `slint` stdlib backend.
// Minimal Slint integration surface. This backend compiles without Slint
// development headers; when no Slint runtime bridge is available it returns
// safe sentinel values.

#include <cstdint>
#include <fstream>
#include <sstream>
#include <string>
#include <utility>

using RegisterFunction = int (*)(const char*, const char*, const char*);
using RegisterConstant = int (*)(const char*, std::int64_t);
using RegisterType = int (*)(const char*, const char*);

static const char* stable(std::string value) {
    thread_local std::string result;
    result = std::move(value);
    return result.c_str();
}

static std::string readFileText(const std::string& path) {
    std::ifstream in(path, std::ios::binary);
    if (!in) return {};
    std::ostringstream ss;
    ss << in.rdbuf();
    return ss.str();
}

extern "C" {

int lynx_slintAvailable(void) {
#if defined(LYNXER_HAS_SLINT)
    return 1;
#else
    return 0;
#endif
}

const char* lynx_slintVersion(void) {
#if defined(LYNXER_HAS_SLINT)
    return stable(std::string("slint (linked)"));
#else
    return stable(std::string("slint-unavailable"));
#endif
}

int lynx_slintRunString(const char* source) {
    (void)source;
    // No linked Slint runtime in this build; keep a safe no-op contract.
    return 0;
}

int lynx_slintRunFile(const char* path) {
    std::string src = readFileText(path ? path : "");
    (void)src;
    return 0;
}

const char* lynx_slintPreviewString(const char* source) {
    if (source == nullptr) return stable("");
    std::string s(source);
    std::string first;
    for (char c : s) {
        if (c == '\n' || c == '\r') break;
        first.push_back(c);
    }
    std::ostringstream out;
    out << "len=" << s.size();
    if (!first.empty()) out << ";first=" << first;
    return stable(out.str());
}

int lynxer_module_init_v1(RegisterFunction function,
                          RegisterConstant, RegisterType) {
    return function("slintAvailable", "lynx_slintAvailable", "cdecl:int64()") &&
           function("slintVersion", "lynx_slintVersion", "cdecl:cstring()") &&
           function("slintRunString", "lynx_slintRunString", "cdecl:int64(cstring)") &&
           function("slintRunFile", "lynx_slintRunFile", "cdecl:int64(cstring)") &&
           function("slintPreviewString", "lynx_slintPreviewString", "cdecl:cstring(cstring)")
        ? 0
        : 1;
}

} // extern "C"
