#include "ast.hpp"
#include "errorcodes.hpp"

#include "builtins.hpp"
#include "config.hpp"
#include "debugger.hpp"
#include "error.hpp"
#include "ffi_abi.h"
#include "interrupt.hpp"
#include "native_name.hpp"
#include "native_value.hpp"
#include "ops.hpp"
#include "optimizer.hpp"
#include "parser.hpp"
#include "platform.hpp"
#include "stdlib/lynxer_native_abi.h"
#include "types.hpp"

#include <algorithm>
#include <chrono>
#include <atomic>
#include <cstdint>
#include <exception>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <limits>
#include <mutex>
#include <sstream>
#include <thread>
#include <variant>

namespace lynxer {

namespace {
struct DebugFrameGuard {
    DebugFrameGuard(const std::string& name, Environment& environment) {
        debugPushFrame(name, environment);
    }
    ~DebugFrameGuard() { debugPopFrame(); }
};
} // namespace

Value invokeFunction(
    const Function& function, const std::vector<Value>& args,
    const std::vector<std::shared_ptr<CodeblockValue>>& blocks,
    Environment& environment, int line, int column);


// --- ownership built-in arguments ---------------------------------------------
//
// The ownership family takes variable names, not values, so these calls are
// dispatched before their arguments are evaluated.

namespace {

// The variable name an argument refers to, or "" when it is not a bare
// variable (which the built-in reports as a bad argument).
std::string ownershipArgumentName(const Expression& expression) {
    if (const auto* variable =
            dynamic_cast<const VariableExpression*>(&expression)) {
        return variable->name();
    }
    if (const auto* access =
            dynamic_cast<const DotAccessExpression*>(&expression)) {
        const auto* object =
            dynamic_cast<const VariableExpression*>(&access->object());
        if (object != nullptr && object->name() == "global") {
            return access->fieldName();
        }
    }
    return "";
}

std::vector<std::string> ownershipArgumentNames(
    const std::vector<ExpressionPtr>& arguments) {
    std::vector<std::string> names;
    names.reserve(arguments.size());
    for (const auto& argument : arguments) {
        names.push_back(ownershipArgumentName(*argument));
    }
    return names;
}

} // namespace

// --- record/enum helpers -------------------------------------------------------

namespace {

struct NativeRegistration {
    void* handle = nullptr;
    std::unordered_map<std::string, std::pair<void*, std::string>> functions;
    std::unordered_map<std::string, std::int64_t> constants;
    std::unordered_map<std::string, std::string> types;
    std::string error;
};

thread_local NativeRegistration* activeNativeRegistration = nullptr;

int nativeRegisterFunction(const char* name, const char* symbol,
                           const char* signature) {
    if (activeNativeRegistration == nullptr || !validNativeName(name) ||
        symbol == nullptr || signature == nullptr) {
        return 0;
    }
    void* address =
        platform::librarySymbol(activeNativeRegistration->handle, symbol);
    if (activeNativeRegistration->functions.count(name) ||
        activeNativeRegistration->constants.count(name) ||
        activeNativeRegistration->types.count(name)) {
        activeNativeRegistration->error = "duplicate native registration";
        return 0;
    }
    if (address == nullptr) {
        activeNativeRegistration->error = "registered symbol not found";
        return 0;
    }
    activeNativeRegistration->functions[name] = {address, signature};
    return 1;
}

int nativeRegisterConstant(const char* name, std::int64_t value) {
    if (activeNativeRegistration == nullptr || !validNativeName(name)) {
        return 0;
    }
    activeNativeRegistration->constants[name] = value;
    return 1;
}

int nativeRegisterType(const char* name, const char* layout) {
    if (activeNativeRegistration == nullptr || !validNativeName(name) ||
        layout == nullptr) {
        return 0;
    }
    activeNativeRegistration->types[name] = layout;
    return 1;
}

// A callback invoked by a native module can raise a C++ exception, but it
// cannot unwind through the native frames in between. `lynxerHostInvoke`
// stashes it here and `callNative` rethrows it once the native call returns.
std::exception_ptr deferredNativeError;
std::atomic<std::int64_t> pendingExitCode{0};
// Shift signed 32-bit process statuses so zero remains the unset sentinel.
constexpr std::int64_t EXIT_CODE_OFFSET = 2147483649LL;

// The top-level program environment, for callbacks that must resolve against
// the program's own functions rather than a module's. Set by executeProgram.
Environment* hostInvokeEnvironment = nullptr;

int lynxerHostInvokeImpl(void* context, const char* name, int hasArg, double arg,
                         bool acquireLock) {
    Environment* environment = hostInvokeEnvironment != nullptr
                                   ? hostInvokeEnvironment
                                   : static_cast<Environment*>(context);
    if (environment == nullptr) {
        return 1;
    }
    if (acquireLock) {
        lockInterpreter();
    }
    struct Relock {
        bool active;
        ~Relock() {
            if (active) {
                unlockInterpreter();
            }
        }
    } relock{acquireLock};
    try {
        std::vector<Value> arguments;
        if (hasArg != 0) {
            arguments.push_back(arg);
        }
        environment->callUserFunction(
            name, arguments,
            std::vector<std::shared_ptr<CodeblockValue>>(), 0, 0);
        return 0;
    } catch (const InterruptError&) {
        return 1;
    } catch (...) {
        if (!acquireLock) {
            deferredNativeError = std::current_exception();
        }
        return 1;
    }
}

int lynxerHostInvoke(void* context, const char* name, int hasArg, double arg) {
    return lynxerHostInvokeImpl(context, name, hasArg, arg, false);
}

int lynxerHostInvokeThreadsafe(void* context, const char* name, int hasArg,
                               double arg) {
    return lynxerHostInvokeImpl(context, name, hasArg, arg, true);
}

int lynxerHostInterrupted(void*) { return interruptRequested() ? 1 : 0; }

int lynxerHostRequestExit(void*, std::int64_t code) {
    std::int64_t expected = 0;
    const std::int64_t encoded =
        static_cast<std::int64_t>(static_cast<int>(code)) + EXIT_CODE_OFFSET;
    if (pendingExitCode.compare_exchange_strong(expected, encoded)) {
        markExitRequestedOnCurrentThread();
    }
    return 0;
}

// Runs `body(user)` with the interpreter lock released, so a module can block
// (a blocking wait or sleep) without wedging every other Lynxer thread. The
// lock is re-acquired on the way out, even if the body threw across the
// boundary, because a C callback cannot unwind into C++ safely.
int lynxerHostBlocking(void* /*context*/, void (*body)(void*), void* user) {
    if (body == nullptr) {
        return 1;
    }
    struct Relock {
        ~Relock() { lockInterpreter(); }
    };
    unlockInterpreter();
    Relock relock;
    body(user);
    return 0;
}

// The program's own arguments as a JSON array, for modules that report them
// (the `sys` module's argv/getArg/argCount). Returns a thread-local buffer the
// caller copies before the next call.
const char* lynxerHostProgramArgs(void* context) {
    Environment* environment = hostInvokeEnvironment != nullptr
                                   ? hostInvokeEnvironment
                                   : static_cast<Environment*>(context);
    static thread_local std::string buffer;
    if (environment == nullptr) {
        buffer = "[]";
        return buffer.c_str();
    }
    const char* hex = "0123456789abcdef";
    std::string json = "[";
    bool first = true;
    for (const auto& argument : environment->programArguments()) {
        if (!first) {
            json += ',';
        }
        first = false;
        json += '"';
        for (const char character : argument) {
            const auto byte = static_cast<unsigned char>(character);
            switch (character) {
                case '"': json += "\\\""; break;
                case '\\': json += "\\\\"; break;
                case '\n': json += "\\n"; break;
                case '\r': json += "\\r"; break;
                case '\t': json += "\\t"; break;
                default:
                    if (byte < 0x20) {
                        json += "\\u00";
                        json += hex[(byte >> 4) & 0xF];
                        json += hex[byte & 0xF];
                    } else {
                        json += character;
                    }
            }
        }
        json += '"';
    }
    json += "]";
    buffer = std::move(json);
    return buffer.c_str();
}


bool nativeValueParameter(const std::string& signature, std::size_t wanted) {
    std::size_t prefix = 0;
    for (const char* convention : {"cdecl:", "stdcall:"}) {
        const std::string value(convention);
        if (signature.rfind(value, 0) == 0) {
            prefix = value.size();
            break;
        }
    }
    if (signature.compare(prefix, 3, "v2:") == 0) {
        prefix += 3;
    }
    const std::size_t open = signature.find('(', prefix);
    const std::size_t close = signature.rfind(')');
    if (open == std::string::npos || close == std::string::npos || close < open) {
        return false;
    }
    std::size_t index = 0;
    std::size_t start = open + 1;
    std::size_t depth = 0;
    for (std::size_t position = start; position <= close; ++position) {
        const char character =
            position == close ? ',' : signature[position];
        if (character == '(') {
            ++depth;
        } else if (character == ')' && depth > 0) {
            --depth;
        } else if (character == ',' && depth == 0) {
            const std::string token = signature.substr(start, position - start);
            const std::size_t first = token.find_first_not_of(" \t\r\n");
            const std::size_t last = token.find_last_not_of(" \t\r\n");
            if (index == wanted && first != std::string::npos) {
                const std::string type =
                    token.substr(first, last - first + 1);
                return type == "value" ||
                       type.rfind("struct(", 0) == 0;
            }
            ++index;
            start = position + 1;
        }
    }
    return false;
}

Value callNativeInternal(void* address, const std::string& signature,
                         const std::vector<Value>& args, int line,
                         int column) {
    struct InterruptHandlerRestore {
        ~InterruptHandlerRestore() { installInterruptHandler(); }
    } restoreInterruptHandler;

    throwIfInterrupted();

    // Marshal every value into a tagged argument so the Rust engine can apply
    // the same strict/promoting rules the interpreter always has. The string
    // storage is reserved up front so its `c_str()` pointers stay valid for the
    // whole call.
    std::vector<std::string> textStorage;
    textStorage.reserve(args.size());
    std::vector<LynxerFfiArg> marshalled;
    marshalled.reserve(args.size());
    NativeAggregateStorage aggregateStorage;
    for (std::size_t index = 0; index < args.size(); ++index) {
        const auto& argument = args[index];
        LynxerFfiArg packed{};
        packed.i = 0;
        packed.f = 0.0;
        packed.s = nullptr;
        packed.data = nullptr;
        packed.data_length = 0;
        packed.value = nullptr;
        if (nativeValueParameter(signature, index)) {
            packed.tag = LYNXER_FFI_ARG_VALUE;
            packed.value = aggregateStorage.encode(argument, line, column);
        } else if (const auto* integer = std::get_if<std::int64_t>(&argument)) {
            packed.tag = LYNXER_FFI_ARG_INT;
            packed.i = *integer;
        } else if (const auto* number = std::get_if<double>(&argument)) {
            packed.tag = LYNXER_FFI_ARG_FLOAT;
            packed.f = *number;
        } else if (const auto* flag = std::get_if<bool>(&argument)) {
            packed.tag = LYNXER_FFI_ARG_BOOL;
            packed.i = *flag ? 1 : 0;
            packed.f = *flag ? 1.0 : 0.0;
        } else if (const auto* text = std::get_if<std::string>(&argument)) {
            packed.tag = LYNXER_FFI_ARG_STRING;
            textStorage.push_back(*text);
            packed.s = textStorage.back().c_str();
        } else if (const auto* wide = std::get_if<UInt64Value>(&argument)) {
            packed.tag = LYNXER_FFI_ARG_UINT64;
            packed.i = static_cast<std::int64_t>(wide->value);
        } else if (const auto* bytes =
                       std::get_if<std::shared_ptr<BytesValue>>(&argument)) {
            // The buffer is owned by the value in `args`, which outlives the
            // call, so the borrowed pointer stays valid throughout.
            packed.tag = LYNXER_FFI_ARG_BYTES;
            packed.data = (*bytes)->data.empty() ? nullptr
                                                 : (*bytes)->data.data();
            packed.data_length =
                static_cast<std::int64_t>((*bytes)->data.size());
        } else {
            packed.tag = LYNXER_FFI_ARG_OTHER;
        }
        marshalled.push_back(packed);
    }

    LynxerFfiResult result{};
    const int status =
        lynxer_ffi_call(address, signature.c_str(),
                        marshalled.empty() ? nullptr : marshalled.data(),
                        static_cast<std::int64_t>(marshalled.size()), &result);
    throwIfExitRequested();
    if (status != 0) {
        const char* message = lynxer_ffi_last_error();
        throw SourceError(message == nullptr ? "native call failed" : message,
                          line, column);
    }

    // A native module may have invoked a Lynxer callback that failed; surface
    // that error instead of a silent success.
    if (deferredNativeError != nullptr) {
        const std::exception_ptr pending = deferredNativeError;
        deferredNativeError = nullptr;
        std::rethrow_exception(pending);
    }
    throwIfInterrupted();

    switch (result.tag) {
        case LYNXER_FFI_INT64:
            return static_cast<std::int64_t>(result.i);
        case LYNXER_FFI_FLOAT64:
            return result.f;
        case LYNXER_FFI_CSTRING:
            return std::string(result.s == nullptr ? "" : result.s);
        case LYNXER_FFI_BYTES: {
            auto bytes = std::make_shared<BytesValue>();
            if (result.data != nullptr && result.data_length > 0) {
                bytes->data.assign(result.data,
                                   result.data + result.data_length);
            }
            return bytes;
        }
        case LYNXER_FFI_VALUE: {
            std::size_t remainingValues = 1 << 20;
            return decodeNativeValue(result.value, line, column, 0,
                                     remainingValues);
        }
        default:
            return std::int64_t{0};
    }
}

// Module sources and libraries carried by a compiled executable. Sources stay
// in memory; libraries are materialized to a temporary file at startup because
// dlopen needs a real path.
std::map<std::string, std::string>& embeddedModuleSources() {
    static std::map<std::string, std::string> instance;
    return instance;
}

std::map<std::string, std::string>& embeddedModuleLibraries() {
    static std::map<std::string, std::string> instance;
    return instance;
}

// Lookup keys for an embedded module: the reference as written, the reference
// plus ".lynx" when it has no extension, and the bare file name.
std::vector<std::string> embeddedLookupKeys(const std::string& requested) {
    std::vector<std::string> keys{requested};
    if (!std::filesystem::path(requested).has_extension()) {
        keys.push_back(requested + ".lynx");
    }
    keys.push_back(std::filesystem::path(requested).filename().string());
    return keys;
}

const std::string* findEmbeddedSource(const std::string& requested) {
    for (const auto& key : embeddedLookupKeys(requested)) {
        const auto found = embeddedModuleSources().find(key);
        if (found != embeddedModuleSources().end()) {
            return &found->second;
        }
    }
    return nullptr;
}

std::string findEmbeddedLibrary(const std::string& requested) {
    for (const auto& key : embeddedLookupKeys(requested)) {
        const auto found = embeddedModuleLibraries().find(key);
        if (found != embeddedModuleLibraries().end()) {
            return found->second;
        }
    }
    return "";
}

}  // namespace

void clearExitRequest(int code) {
    std::int64_t expected = static_cast<std::int64_t>(code) + EXIT_CODE_OFFSET;
    pendingExitCode.compare_exchange_strong(expected, 0);
}

void throwIfExitRequested() {
    const std::int64_t encoded = pendingExitCode.load();
    if (encoded != 0 && !suppressExitRequestOnCurrentThread()) {
        throw ExitControl(static_cast<int>(encoded - EXIT_CODE_OFFSET));
    }
}

Value callNative(void* address, const std::string& signature,
                 const std::vector<Value>& args, int line, int column) {
    return callNativeInternal(address, signature, args, line, column);
}

void setEmbeddedModuleSources(std::map<std::string, std::string> sources) {
    embeddedModuleSources() = std::move(sources);
}

const std::string* embeddedModuleSource(const std::string& requested) {
    return findEmbeddedSource(requested);
}

void setEmbeddedModuleLibraries(std::map<std::string, std::string> libraries) {
    embeddedModuleLibraries() = std::move(libraries);
}

std::vector<ImportRecord> collectImports(const std::string& source,
                                         const std::string& display,
                                         bool requireEntryPoints,
                                         bool emitDeprecationWarnings) {
    Lexer lexer(source, display);
    Parser parser(lexer.scan(), display);
    parser.parseProgram(requireEntryPoints, true, emitDeprecationWarnings);
    return parser.imports();
}

namespace {

// Read `entry` from the `[module]` table of `<moduleDirectory>/module.toml`.
// Deliberately minimal: the interpreter has no TOML library and only needs this
// one key. Returns "" when the manifest is missing or has no usable entry.
std::string moduleManifestEntry(const std::filesystem::path& moduleDirectory) {
    std::ifstream manifest(moduleDirectory / "module.toml");
    if (!manifest) {
        return "";
    }
    const auto trim = [](std::string value) {
        const auto first = value.find_first_not_of(" \t\r\n");
        if (first == std::string::npos) {
            return std::string();
        }
        const auto last = value.find_last_not_of(" \t\r\n");
        return value.substr(first, last - first + 1);
    };
    bool inModuleTable = false;
    std::string line;
    while (std::getline(manifest, line)) {
        const std::string trimmed = trim(line);
        if (trimmed.empty() || trimmed[0] == '#') {
            continue;
        }
        if (trimmed[0] == '[') {
            const auto close = trimmed.find(']');
            inModuleTable =
                close != std::string::npos && trimmed.substr(0, close + 1) == "[module]";
            continue;
        }
        if (!inModuleTable) {
            continue;
        }
        const auto equals = trimmed.find('=');
        if (equals == std::string::npos ||
            trim(trimmed.substr(0, equals)) != "entry") {
            continue;
        }
        std::string value = trim(trimmed.substr(equals + 1));
        if (value.empty()) {
            return "";
        }
        const char quote = value[0];
        if (quote == '"' || quote == '\'') {
            const auto close = value.find(quote, 1);
            if (close == std::string::npos) {
                return "";
            }
            return value.substr(1, close - 1);
        }
        const auto comment = value.find(" #");
        if (comment != std::string::npos) {
            value = trim(value.substr(0, comment));
        }
        return value;
    }
    return "";
}

}  // namespace

std::string resolveModulePath(const std::string& sourceDirectory,
                              const std::string& requested) {
    const std::string embedded = findEmbeddedLibrary(requested);
    if (!embedded.empty()) {
        return embedded;
    }
    const std::filesystem::path input(requested);
    std::vector<std::filesystem::path> candidates;
    if (input.has_extension()) {
        candidates.push_back(input);
    } else {
        candidates.push_back(input.string() + ".lynx");
    }

    // The resolved path is both opened and used as the module's display name in
    // diagnostics, so return it in generic (forward-slash) form: a resolved
    // module path then reads the same on Windows as on POSIX, and the Windows
    // file and loader APIs accept `/`.
    if (!sourceDirectory.empty()) {
        for (const auto& candidate : candidates) {
            const auto path = std::filesystem::path(sourceDirectory) / candidate;
            if (std::filesystem::exists(path)) {
                return path.generic_string();
            }
        }
    }
    for (const auto& candidate : candidates) {
        if (std::filesystem::exists(candidate)) {
            return candidate.generic_string();
        }
    }
    // Project modules: `modules/<name>/` holding a `module.toml` that names its
    // entry point, like Node's `node_modules/<name>/`. Only a bare,
    // extensionless name triggers this, and it is searched before the stdlib so
    // a project can shadow a stdlib module of the same name. The lookup walks up
    // from the importing file's directory (and the working directory) to the
    // filesystem root, so `import("foo")` finds the nearest `modules/foo/`.
    if (!input.has_extension() && requested.find('/') == std::string::npos &&
        requested.find('\\') == std::string::npos && requested != "." &&
        requested != "..") {
        std::vector<std::filesystem::path> moduleBases;
        const auto addBaseChain = [&moduleBases](const std::filesystem::path& start) {
            if (start.empty()) {
                return;
            }
            std::error_code absoluteError;
            std::filesystem::path base =
                std::filesystem::absolute(start, absoluteError);
            if (absoluteError) {
                return;
            }
            for (;;) {
                if (std::find(moduleBases.begin(), moduleBases.end(), base) ==
                    moduleBases.end()) {
                    moduleBases.push_back(base);
                }
                const auto parent = base.parent_path();
                if (parent.empty() || parent == base) {
                    break;
                }
                base = parent;
            }
        };
        addBaseChain(sourceDirectory);
        std::error_code cwdError;
        addBaseChain(std::filesystem::current_path(cwdError));

        for (const auto& base : moduleBases) {
            const auto moduleDirectory = base / "modules" / requested;
            std::error_code directoryError;
            if (!std::filesystem::is_directory(moduleDirectory, directoryError)) {
                continue;
            }
            const std::string entry = moduleManifestEntry(moduleDirectory);
            if (!entry.empty()) {
                const auto entryPath = moduleDirectory / entry;
                if (std::filesystem::exists(entryPath)) {
                    return entryPath.generic_string();
                }
            }
            for (const auto* fallback : {"index.lynx", "main.lynx"}) {
                const auto fallbackPath = moduleDirectory / fallback;
                if (std::filesystem::exists(fallbackPath)) {
                    return fallbackPath.generic_string();
                }
            }
        }
    }
    const auto stdlib = std::filesystem::path("stdlib");
    for (const auto& candidate : candidates) {
        const auto path = stdlib / candidate.filename();
        if (std::filesystem::exists(path)) {
            return path.generic_string();
        }
    }
    for (const auto& root : {std::filesystem::path("lynxer/stdlib"),
                             std::filesystem::path("../lynxer/stdlib")}) {
        for (const auto& candidate : candidates) {
            const auto path = root / candidate.filename();
            if (std::filesystem::exists(path)) {
                return path.generic_string();
            }
        }
    }
    // Last resort: the stdlib that ships with the interpreter. This is what
    // makes an installed binary work from any working directory; see
    // `stdlibDirectory()` for the POSIX symlink and Windows copy layouts.
    const auto installedStdlib = std::filesystem::path(stdlibDirectory());
    for (const auto& candidate : candidates) {
        const auto path = installedStdlib / candidate.filename();
        if (std::filesystem::exists(path)) {
            return path.generic_string();
        }
    }
    return "";
}

// --- Bridged bundled modules -----------------------------------------------
//
// A few built-in families are implemented by a bundled native module rather
// than by the interpreter itself: `sound*` reuses the Rust `sound` stdlib
// module, which already owns the audio backend. The module is loaded on first
// use and its operations are called through the same packed ABI an imported
// module uses, so there is one audio implementation rather than two.

namespace {

std::unordered_map<std::string, NativeRegistration>& bridgedModules() {
    static std::unordered_map<std::string, NativeRegistration> modules;
    return modules;
}

}  // namespace

const NativeRegistration* loadBridgedModule(const std::string& module) {
    auto& modules = bridgedModules();
    const auto found = modules.find(module);
    if (found != modules.end()) {
        return &found->second;
    }
    const std::string resolved = resolveModulePath("", module);
    if (resolved.empty()) {
        return nullptr;
    }
    void* handle = platform::openLibrary(resolved);
    if (handle == nullptr) {
        return nullptr;
    }
    auto initializer =
        reinterpret_cast<int (*)(int (*)(const char*, const char*, const char*),
                                 int (*)(const char*, std::int64_t),
                                 int (*)(const char*, const char*))>(
            platform::librarySymbol(handle, "lynxer_module_init_v1"));
    if (initializer == nullptr) {
        platform::closeLibrary(handle);
        return nullptr;
    }
    NativeRegistration registration;
    registration.handle = handle;
    activeNativeRegistration = &registration;
    const int status = initializer(nativeRegisterFunction,
                                   nativeRegisterConstant, nativeRegisterType);
    activeNativeRegistration = nullptr;
    if (status != 0) {
        platform::closeLibrary(handle);
        return nullptr;
    }
    return &modules.emplace(module, std::move(registration)).first->second;
}

Value callBridgedModule(const std::string& module, const std::string& operation,
                        const std::vector<Value>& args, int line, int column) {
    const NativeRegistration* registration = loadBridgedModule(module);
    if (registration == nullptr) {
        throw SourceError("cannot load the bundled '" + module +
                              "' backend that '" + operation + "' needs",
                          line, column);
    }
    const auto found = registration->functions.find(operation);
    if (found == registration->functions.end()) {
        throw SourceError("'" + module + "' does not provide '" + operation + "'",
                          line, column);
    }
    return callNative(found->second.first, found->second.second, args, line,
                      column);
}

namespace {

std::string findSourceModule(const Environment& environment,
                             const std::string& requested) {
    return resolveModulePath(environment.sourceDirectory(), requested);
}

RecordField* findRecordField(RecordValue& record, const std::string& name) {
    for (auto& field : record.fields) {
        if (field.name == name) {
            return &field;
        }
    }
    return nullptr;
}

// Field mutation with Lynxer error messages (docs: vargroups/structs/classes).
void setRecordField(RecordValue& record, const std::string& name,
                    const Value& value, int line, int column) {
    RecordField* field = findRecordField(record, name);
    if (field == nullptr) {
        throw SourceError("Instance of class '" + record.typeName +
                              "' has no field '" + name + "'",
                          line, column);
    }
    if (field->constant) {
        throw SourceError("Field '" + name + "' of instance '" +
                              record.typeName +
                              "' is const and cannot be changed",
                          line, column);
    }
    if (!typeMatches(field->type, value)) {
        throw SourceError("Field '" + name + "' of instance '" +
                              record.typeName + "' is declared as '" +
                              field->type + "' but received a '" +
                              typeNameOf(value) + "' value",
                          line, column);
    }
    field->value = value;
}

[[noreturn]] void noFieldError(const RecordValue& record,
                               const std::string& name, int line,
                               int column) {
    if (record.kind == RecordKind::VarGroup) {
        throw SourceError("vargroup '" + record.displayName +
                              "' has no field '" + name + "'",
                          line, column);
    }
    if (record.kind == RecordKind::Struct) {
        throw SourceError("Struct '" + record.typeName + "' has no field '" +
                              name + "'",
                          line, column);
    }
    throw SourceError("Instance of class '" + record.typeName +
                          "' has no field or method '" + name + "'",
                      line, column);
}

// Runs a class method with `this` and parameter bindings; shared by method
// calls and `new` construction.
Value runClassMethod(const std::shared_ptr<RecordValue>& receiver,
                     const ClassMethod& method, std::vector<Value> arguments,
                     Environment& environment, int line, int column) {
    if (arguments.size() != method.params.size()) {
        throw SourceError("method '" + method.name + "' of class '" +
                              receiver->typeName + "' expects " +
                              std::to_string(method.params.size()) +
                              " arguments, received " +
                              std::to_string(arguments.size()),
                          line, column);
    }
    environment.pushScope();
    DebugFrameGuard debugFrame(method.name, environment);
    environment.setVariableRawCurrent(
        "this", Variable{receiver->typeName, receiver, false});
    for (std::size_t index = 0; index < method.params.size(); ++index) {
        Value converted = Environment::convertForType(
            std::move(arguments[index]), method.params[index].first, line,
            column);
        environment.setVariableRawCurrent(
            method.params[index].second,
            Variable{method.params[index].first, std::move(converted), false});
    }
    try {
        for (const auto& statement : method.body) {
            debugBeforeStatement(*statement, environment);
            statement->execute(environment);
        }
    } catch (const ReturnControl& control) {
        const Value result = control.hasValue ? control.value : Value{};
        environment.popScope();
        return result;
    }
    environment.popScope();
    return Value{};
}

void runSuperConstructor(const std::string& parentClass,
                         const std::vector<ExpressionPtr>& expressions,
                         Environment& environment, int line, int column) {
    const Value& thisValue = environment.get("this", line, column);
    const auto* receiver =
        std::get_if<std::shared_ptr<RecordValue>>(&thisValue);
    if (receiver == nullptr || *receiver == nullptr ||
        (*receiver)->kind != RecordKind::Class ||
        !classIsA((*receiver)->typeName, parentClass)) {
        throw SourceError("super(...) requires a class instance in 'this'",
                          line, column);
    }

    std::vector<Value> arguments;
    arguments.reserve(expressions.size());
    for (const auto& expression : expressions) {
        arguments.push_back(expression->evaluate(environment));
    }

    const ClassDef* parent = TypeRegistry::instance().findClass(parentClass);
    const ClassMethod* constructor = findClassMethod(parent, "init");
    if (constructor == nullptr) {
        if (!arguments.empty()) {
            throw SourceError("parent class '" + parentClass +
                                  "' has no init() constructor but arguments were given",
                              line, column);
        }
        return;
    }
    runClassMethod(*receiver, *constructor, std::move(arguments), environment,
                   line, column);
}

// Collects the user-variable names a codeblock body references, in source
// order (used by exec's inferred bindings).
template <typename StatementContainer>
void collectNames(const StatementContainer& statements,
                  std::vector<std::string>& names);

const Statement* rawStatement(const Statement* statement) { return statement; }

const Statement* rawStatement(const StatementPtr& statement) {
    return statement.get();
}

void collectExpressionNames(const Expression& expression,
                            std::vector<std::string>& names);

void collectExpressionNames(const Expression& expression,
                            std::vector<std::string>& names) {
    if (const auto* variable = dynamic_cast<const VariableExpression*>(&expression)) {
        names.push_back(variable->name());
        return;
    }
    if (const auto* unary = dynamic_cast<const UnaryExpression*>(&expression)) {
        collectExpressionNames(unary->operandExpr(), names);
        return;
    }
    if (const auto* binary = dynamic_cast<const BinaryExpression*>(&expression)) {
        collectExpressionNames(binary->leftExpr(), names);
        collectExpressionNames(binary->rightExpr(), names);
        return;
    }
    if (const auto* call = dynamic_cast<const CallExpression*>(&expression)) {
        for (const auto& argument : call->arguments()) {
            collectExpressionNames(*argument, names);
        }
        return;
    }
    if (const auto* method = dynamic_cast<const MethodCallExpression*>(&expression)) {
        if (dynamic_cast<const VariableExpression*>(&method->receiver()) == nullptr) {
            collectExpressionNames(method->receiver(), names);
        }
        for (const auto& argument : method->arguments()) {
            collectExpressionNames(*argument, names);
        }
        return;
    }
    if (const auto* dot = dynamic_cast<const DotAccessExpression*>(&expression)) {
        collectExpressionNames(dot->object(), names);
        return;
    }
    if (const auto* interp = dynamic_cast<const InterpStringExpression*>(&expression)) {
        for (const auto& part : interp->expressions()) {
            collectExpressionNames(*part, names);
        }
        return;
    }
    if (const auto* list = dynamic_cast<const ListLiteralExpression*>(&expression)) {
        for (const auto& element : list->elements()) {
            collectExpressionNames(*element, names);
        }
        return;
    }
    if (const auto* tuple = dynamic_cast<const TupleLiteralExpression*>(&expression)) {
        for (const auto& element : tuple->elements()) {
            collectExpressionNames(*element, names);
        }
        return;
    }
    if (const auto* coerce = dynamic_cast<const TypeCoerceExpression*>(&expression)) {
        collectExpressionNames(coerce->inner(), names);
        return;
    }
    if (const auto* created = dynamic_cast<const NewExpression*>(&expression)) {
        for (const auto& argument : created->arguments()) {
            collectExpressionNames(*argument, names);
        }
        return;
    }
}

template <typename StatementContainer>
void collectNames(const StatementContainer& statements,
                  std::vector<std::string>& names) {
    for (const auto& statement : statements) {
        if (const auto* assignment =
                dynamic_cast<const AssignmentStatement*>(rawStatement(statement))) {
            names.push_back(assignment->name());
            collectExpressionNames(assignment->valueExpr(), names);
            continue;
        }
        if (const auto* declaration =
                dynamic_cast<const DeclarationStatement*>(rawStatement(statement))) {
            collectExpressionNames(declaration->valueExpr(), names);
            continue;
        }
        if (const auto* expressionStatement =
                dynamic_cast<const ExpressionStatement*>(rawStatement(statement))) {
            collectExpressionNames(expressionStatement->expression(), names);
            continue;
        }
        if (const auto* ifStatement =
                dynamic_cast<const IfStatement*>(rawStatement(statement))) {
            collectExpressionNames(ifStatement->condition(), names);
            collectNames(ifStatement->thenStatements(), names);
            collectNames(ifStatement->elseStatements(), names);
            continue;
        }
        if (const auto* whileStatement =
                dynamic_cast<const WhileStatement*>(rawStatement(statement))) {
            collectExpressionNames(whileStatement->condition(), names);
            collectNames(whileStatement->statements(), names);
            continue;
        }
        if (const auto* iterateStatement =
                dynamic_cast<const IterateStatement*>(rawStatement(statement))) {
            collectExpressionNames(iterateStatement->count(), names);
            collectNames(iterateStatement->statements(), names);
            continue;
        }
        if (const auto* foreverStatement =
                dynamic_cast<const ForeverStatement*>(rawStatement(statement))) {
            collectNames(foreverStatement->statements(), names);
            continue;
        }
        if (const auto* printStatement =
                dynamic_cast<const ExpressionStatement*>(rawStatement(statement))) {
            (void)printStatement;
            continue;
        }
    }
}

} // namespace


TypeCoerceExpression::TypeCoerceExpression(ExpressionPtr inner,
                                           std::string type)
    : inner_(std::move(inner)), type_(std::move(type)) {}

DotAccessExpression::DotAccessExpression(ExpressionPtr object, std::string field,
                                         int line, int column)
    : object_(std::move(object)), field_(std::move(field)), line_(line),
      column_(column) {}

MethodCallExpression::MethodCallExpression(
    ExpressionPtr object, std::string method, std::vector<ExpressionPtr> arguments,
    int line, int column)
    : object_(std::move(object)), method_(std::move(method)),
      arguments_(std::move(arguments)), line_(line), column_(column) {}

void MethodCallExpression::addInlineCodeblock(StatementList body) {
    codeblocks_.push_back(CodeblockArgument{"", std::move(body)});
}

void MethodCallExpression::addNamedCodeblock(std::string name) {
    codeblocks_.push_back(CodeblockArgument{std::move(name), {}});
}

NewExpression::NewExpression(std::string typeName,
                             std::vector<ExpressionPtr> arguments, int line,
                             int column)
    : typeName_(std::move(typeName)), arguments_(std::move(arguments)),
      line_(line), column_(column) {}

AddVarGroupExpression::AddVarGroupExpression(
    ExpressionPtr target, std::string type, std::string field,
    ExpressionPtr value, int line, int column)
    : target_(std::move(target)), type_(std::move(type)),
      field_(std::move(field)), value_(std::move(value)), line_(line),
      column_(column) {}

RemoveVarGroupExpression::RemoveVarGroupExpression(
    ExpressionPtr target, std::string field, int line, int column)
    : target_(std::move(target)), field_(std::move(field)), line_(line),
      column_(column) {}

Value TypeCoerceExpression::evaluate(Environment& environment) const {
    return environment.convertWithTypeBindings(inner_->evaluate(environment),
                                               type_, 0, 0);
}

Value DotAccessExpression::evaluate(Environment& environment) const {
    if (const auto* global =
            dynamic_cast<const VariableExpression*>(object_.get());
        global != nullptr && global->name() == "global") {
        // `global.name` is a variable when one exists, and otherwise names a
        // global function used as a value — which is how a callback is passed
        // to a built-in such as `nativeThreadStart`.
        if (!environment.hasVariable(field_)) {
            const auto registered = environment.findFunction(field_);
            if (registered == nullptr) {
                return environment.get(field_, line_, column_);
            }
            auto function = std::make_shared<CodeblockValue>();
            function->name = field_;
            function->function = std::static_pointer_cast<Function>(registered);
            return function;
        }
        return environment.get(field_, line_, column_);
    }
    // Enum namespace: identifier names a declared enum; the field is a
    // variant constructed without a payload.
    if (const auto* variable = dynamic_cast<const VariableExpression*>(object_.get())) {
        if (!environment.hasVariable(variable->name())) {
            if (const EnumDef* enumDef =
                    TypeRegistry::instance().findEnum(variable->name())) {
                for (const EnumVariant& variant : enumDef->variants) {
                    if (variant.name == field_) {
                        if (!variant.fields.empty()) {
                            throw SourceError(
                                "variant '" + field_ + "' of enum '" +
                                    variable->name() +
                                    "' requires payload values",
                                line_, column_);
                        }
                        return std::make_shared<EnumValue>(
                            EnumValue{variable->name(), field_, {}, {}});
                    }
                }
                throw SourceError("enum '" + variable->name() +
                                      "' has no variant '" + field_ + "'",
                                  line_, column_);
            }
        }
    }

    const Value object = object_->evaluate(environment);
    if (const auto* record = std::get_if<std::shared_ptr<RecordValue>>(&object)) {
        if (*record == nullptr) {
            throw SourceError("cannot access field of none", line_, column_);
        }
        const RecordField* field = findRecordField(**record, field_);
        if (field == nullptr) {
            noFieldError(**record, field_, line_, column_);
        }
        return field->value;
    }
    if (const auto* enumValue = std::get_if<std::shared_ptr<EnumValue>>(&object)) {
        if (*enumValue == nullptr) {
            throw SourceError("cannot access field of none", line_, column_);
        }
        for (std::size_t index = 0; index < (*enumValue)->fieldNames.size();
             ++index) {
            if ((*enumValue)->fieldNames[index] == field_) {
                return (*enumValue)->payload[index];
            }
        }
        throw SourceError("Enum variant '" + (*enumValue)->variantName +
                              "' has no payload '" + field_ + "'",
                          line_, column_);
    }
    throw SourceError("value of type '" + typeNameOf(object) +
                          "' has no field '" + field_ + "'",
                      line_, column_);
}

Value MethodCallExpression::evaluate(Environment& environment) const {
    std::vector<std::shared_ptr<CodeblockValue>> blocks;
    blocks.reserve(codeblocks_.size());
    for (const auto& codeblock : codeblocks_) {
        if (!codeblock.name.empty()) {
            Value value = environment.get(codeblock.name, line_, column_);
            const auto* stored = std::get_if<std::shared_ptr<CodeblockValue>>(&value);
            if (stored == nullptr || *stored == nullptr) {
                throw SourceError("'" + codeblock.name + "' is not a codeblock", line_, column_);
            }
            blocks.push_back(*stored);
            continue;
        }
        auto block = std::make_shared<CodeblockValue>();
        for (const auto& statement : codeblock.body) {
            block->body.push_back(statement.get());
        }
        blocks.push_back(std::move(block));
    }
    std::function<bool(const Expression&, std::string&)> qualify =
        [&](const Expression& node, std::string& result) {
            if (const auto* root =
                    dynamic_cast<const VariableExpression*>(&node)) {
                result = root->name();
                return true;
            }
            const auto* access = dynamic_cast<const DotAccessExpression*>(&node);
            if (access == nullptr || !qualify(access->object(), result)) {
                return false;
            }
            result += "." + access->fieldName();
            return true;
        };
    std::string qualified;
    if (qualify(*object_, qualified)) {
        const std::size_t separator = qualified.find('.');
        const std::string root = qualified.substr(0, separator);
        const bool moduleNamespace =
            environment.moduleNamespace(root) != nullptr;
        const bool namedFunction =
            !environment.hasVariable(root) &&
            environment.findFunction(root) != nullptr;
        if (moduleNamespace || namedFunction) {
            qualified += "." + method_;
            std::vector<Value> arguments;
            arguments.reserve(arguments_.size());
            for (const auto& argument : arguments_) {
                arguments.push_back(argument->evaluate(environment));
            }
            return environment.callUserFunction(qualified, arguments, blocks,
                                                line_, column_);
        }
    }

    // global.<builtin>(...) keeps its builtin-call meaning.
    if (const auto* variable = dynamic_cast<const VariableExpression*>(object_.get())) {
        if (variable->name() == "global") {
            if (isOwnershipBuiltin(method_)) {
                return callOwnershipBuiltin(
                    method_, ownershipArgumentNames(arguments_), environment,
                    line_, column_);
            }
            std::vector<Value> arguments;
            arguments.reserve(arguments_.size());
            for (const auto& argument : arguments_) {
                arguments.push_back(argument->evaluate(environment));
            }
            return callBuiltin(method_, arguments, environment, line_,
                               column_);
        }
        if (variable->name() == "embedPy") {
            throw SourceError(
                "Python bridging (embedPy) is not supported in Lynxer",
                line_, column_);
        }
        if (variable->name() == "async") {
            std::vector<Value> arguments;
            arguments.reserve(arguments_.size());
            for (const auto& argument : arguments_) {
                arguments.push_back(argument->evaluate(environment));
            }
            return environment.callUserFunction(method_, arguments, {}, line_,
                                                column_);
        }
        if (!environment.hasVariable(variable->name())) {
            if (const EnumDef* enumDef =
                    TypeRegistry::instance().findEnum(variable->name())) {
                for (const EnumVariant& variant : enumDef->variants) {
                    if (variant.name == method_) {
                        if (arguments_.size() != variant.fields.size()) {
                            throw SourceError(
                                "variant '" + method_ + "' of enum '" +
                                    variable->name() + "' expects " +
                                    std::to_string(variant.fields.size()) +
                                    " payload values, received " +
                                    std::to_string(arguments_.size()),
                                line_, column_);
                        }
                        std::unordered_map<std::string, std::string> genericBindings;
                        auto inferTypeName = [](const Value& v) -> std::string {
                            if (std::holds_alternative<std::int64_t>(v)) return "int";
                            if (std::holds_alternative<double>(v)) return "double";
                            if (std::holds_alternative<bool>(v)) return "bool";
                            if (std::holds_alternative<std::string>(v)) return "str";
                            if (const auto* rec = std::get_if<std::shared_ptr<RecordValue>>(&v)) return (*rec && !(*rec)->typeName.empty()) ? (*rec)->typeName : "any";
                            if (std::holds_alternative<std::shared_ptr<List>>(v)) return "list";
                            if (std::holds_alternative<std::shared_ptr<EnumValue>>(v)) return std::get<std::shared_ptr<EnumValue>>(v)->enumName;
                            return "any";
                        };
                        for (const auto& gp : enumDef->genericParams) {
                            for (std::size_t index = 0; index < variant.fields.size(); ++index) {
                                if (variant.fields[index].name == gp.bindsField) {
                                    genericBindings[gp.typeName] = inferTypeName(arguments_[index]->evaluate(environment));
                                    break;
                                }
                            }
                        }
                        std::vector<Value> payload;
                        std::vector<std::string> fieldNames;
                        for (std::size_t index = 0;
                             index < variant.fields.size(); ++index) {
                            Value arg = arguments_[index]->evaluate(environment);
                            std::string fieldType = variant.fields[index].type;
                            auto gb = genericBindings.find(fieldType);
                            if (gb != genericBindings.end()) fieldType = gb->second;
                            payload.push_back(Environment::convertForType(
                                std::move(arg), fieldType, line_, column_));
                            fieldNames.push_back(variant.fields[index].name);
                        }
                        return std::make_shared<EnumValue>(EnumValue{
                            variable->name(), method_, std::move(fieldNames),
                            std::move(payload)});
                    }
                }
                throw SourceError("enum '" + variable->name() +
                                      "' has no variant '" + method_ + "'",
                                  line_, column_);
            }
        }
    }

    const Value receiver = object_->evaluate(environment);
    const auto* record = std::get_if<std::shared_ptr<RecordValue>>(&receiver);
    if (record == nullptr || *record == nullptr) {
        throw SourceError("value of type '" + typeNameOf(receiver) +
                              "' has no method '" + method_ + "'",
                          line_, column_);
    }
    if ((*record)->kind == RecordKind::Class) {
        const ClassDef* classDef =
            TypeRegistry::instance().findClass((*record)->typeName);
        if (classDef == nullptr) {
            throw SourceError("unknown class '" + (*record)->typeName + "'",
                              line_, column_);
        }
        if (const ClassMethod* method = findClassMethod(classDef, method_)) {
            std::vector<Value> arguments;
            arguments.reserve(arguments_.size());
            for (const auto& argument : arguments_) {
                arguments.push_back(argument->evaluate(environment));
            }
            Environment& methodEnv = classDef->moduleEnvironment
                ? *static_cast<Environment*>(classDef->moduleEnvironment.get())
                : environment;
            return runClassMethod(*record, *method, std::move(arguments),
                                  methodEnv, line_, column_);
        }
        noFieldError(**record, method_, line_, column_);
    }
    if ((*record)->kind == RecordKind::Struct) {
        const StructDef* structDef =
            TypeRegistry::instance().findStruct((*record)->typeName);
        if (structDef != nullptr) {
            if (const ClassMethod* method = findStructMethod(structDef, method_)) {
                std::vector<Value> arguments;
                arguments.reserve(arguments_.size());
                for (const auto& argument : arguments_) {
                    arguments.push_back(argument->evaluate(environment));
                }
                Environment& methodEnv = structDef->moduleEnvironment
                    ? *static_cast<Environment*>(structDef->moduleEnvironment.get())
                    : environment;
                return runClassMethod(*record, *method, std::move(arguments),
                                      methodEnv, line_, column_);
            }
        }
        noFieldError(**record, method_, line_, column_);
    }
    noFieldError(**record, method_, line_, column_);
}

Value NewExpression::evaluate(Environment& environment) const {
    std::vector<Value> arguments;
    arguments.reserve(arguments_.size());
    for (const auto& argument : arguments_) {
        arguments.push_back(argument->evaluate(environment));
    }

    if (const StructDef* structDef =
            TypeRegistry::instance().findStruct(typeName_)) {
        const ClassMethod* initMethod = nullptr;
        for (const auto& method : structDef->methods) {
            if (method.name == "init") { initMethod = &method; break; }
        }
        if (initMethod != nullptr) {
            auto record = std::make_shared<RecordValue>();
            record->typeName = typeName_;
            record->displayName = typeName_;
            record->kind = RecordKind::Struct;
            for (const auto& fieldDef : structDef->fields) {
                RecordField field;
                field.type = fieldDef.type;
                field.name = fieldDef.name;
                field.constant = fieldDef.constant;
                field.value = Value{};
                record->fields.push_back(std::move(field));
            }
            Environment& methodEnv = structDef->moduleEnvironment
                ? *static_cast<Environment*>(structDef->moduleEnvironment.get())
                : environment;
            runClassMethod(record, *initMethod, std::move(arguments), methodEnv, line_, column_);
            return record;
        }
        if (arguments.size() != structDef->fields.size()) {
            throw SourceError("struct '" + typeName_ + "' expects " +
                                  std::to_string(structDef->fields.size()) +
                                  " arguments, received " +
                                  std::to_string(arguments.size()),
                              line_, column_);
        }
        std::unordered_map<std::string, std::string> genericBindings;
        auto inferTypeName = [](const Value& v) -> std::string {
            if (std::holds_alternative<std::int64_t>(v)) return "int";
            if (std::holds_alternative<double>(v)) return "double";
            if (std::holds_alternative<bool>(v)) return "bool";
            if (std::holds_alternative<std::string>(v)) return "str";
            if (const auto* rec = std::get_if<std::shared_ptr<RecordValue>>(&v)) return (*rec && !(*rec)->typeName.empty()) ? (*rec)->typeName : "any";
            if (std::holds_alternative<std::shared_ptr<List>>(v)) return "list";
            if (std::holds_alternative<std::shared_ptr<EnumValue>>(v)) return std::get<std::shared_ptr<EnumValue>>(v)->enumName;
            return "any";
        };
        for (const auto& gp : structDef->genericParams) {
            for (std::size_t i = 0; i < structDef->fields.size(); ++i) {
                if (structDef->fields[i].name == gp.bindsField) {
                    genericBindings[gp.typeName] = inferTypeName(arguments[i]);
                    break;
                }
            }
        }
        auto record = std::make_shared<RecordValue>();
        record->typeName = typeName_;
        record->displayName = typeName_;
        record->kind = RecordKind::Struct;
        for (std::size_t index = 0; index < structDef->fields.size(); ++index) {
            RecordField field;
            field.type = structDef->fields[index].type;
            auto gb = genericBindings.find(field.type);
            if (gb != genericBindings.end()) field.type = gb->second;
            field.name = structDef->fields[index].name;
            field.value = Environment::convertForType(
                std::move(arguments[index]), field.type, line_, column_);
            record->fields.push_back(std::move(field));
        }
        return record;
    }

    if (const ClassDef* classDef =
            TypeRegistry::instance().findClass(typeName_)) {
        auto record = std::make_shared<RecordValue>();
        record->typeName = typeName_;
        record->displayName = typeName_;
        record->kind = RecordKind::Class;
        for (const ClassDef* ancestor : classLineage(classDef)) {
            for (const ClassFieldDef& fieldDef : ancestor->fields) {
                RecordField field;
                field.type = fieldDef.type;
                field.name = fieldDef.name;
                field.constant = fieldDef.constant;
                field.value = fieldDef.initializer
                                  ? Environment::convertForType(
                                        fieldDef.initializer->evaluate(environment),
                                        fieldDef.type, line_, column_)
                                  : Value{};
                auto existing = std::find_if(
                    record->fields.begin(), record->fields.end(),
                    [&field](const RecordField& current) {
                        return current.name == field.name;
                    });
                if (existing == record->fields.end()) {
                    record->fields.push_back(std::move(field));
                } else {
                    *existing = std::move(field);
                }
            }
        }
        if (classDef->isTemplate) {
            if (arguments.size() != classDef->constructorParams.size()) {
                const std::size_t expected =
                    classDef->constructorParams.size();
                throw SourceError(
                    "template '" + typeName_ + "' expects " +
                        std::to_string(expected) +
                        (expected == 1 ? " argument, received "
                                       : " arguments, received ") +
                        std::to_string(arguments.size()),
                    line_, column_);
            }
            for (std::size_t index = 0;
                 index < classDef->constructorParams.size(); ++index) {
                const auto& parameter = classDef->constructorParams[index];
                auto field = std::find_if(
                    record->fields.begin(), record->fields.end(),
                    [&parameter](const RecordField& current) {
                        return current.name == parameter.second;
                    });
                if (field == record->fields.end()) {
                    throw SourceError(
                        "template '" + typeName_ +
                            "' has no field for parameter '" +
                            parameter.second + "'",
                        line_, column_);
                }
                field->value = Environment::convertForType(
                    std::move(arguments[index]), parameter.first, line_,
                    column_);
            }
            return record;
        }
        if (const ClassMethod* constructor =
                findClassMethod(classDef, "init")) {
            Environment& methodEnv = classDef->moduleEnvironment
                ? *static_cast<Environment*>(classDef->moduleEnvironment.get())
                : environment;
            runClassMethod(record, *constructor, std::move(arguments),
                           methodEnv, line_, column_);
            return record;
        }
        if (!arguments.empty()) {
            throw SourceError("class '" + typeName_ +
                                  "' has no init() constructor but arguments "
                                  "were given",
                              line_, column_);
        }
        return record;
    }

    throw SourceError("unknown type '" + typeName_ + "'", line_, column_);
}

Value AddVarGroupExpression::evaluate(Environment& environment) const {
    Value target = target_->evaluate(environment);
    auto* record = std::get_if<std::shared_ptr<RecordValue>>(&target);
    if (record == nullptr || *record == nullptr ||
        (*record)->kind != RecordKind::VarGroup) {
        throw SourceError("addVarGroup() expects a vargroup", line_, column_);
    }
    for (const RecordField& field : (*record)->fields) {
        if (field.name == field_) {
            throw SourceError("Duplicate field \"" + field_ +
                                  "\" in vargroup '" + (*record)->displayName +
                                  "'",
                              line_, column_);
        }
    }
    RecordField field;
    field.type = environment.resolveTypeName(type_);
    field.name = field_;
    field.value = environment.convertWithTypeBindings(
        value_->evaluate(environment), type_, line_, column_);
    (*record)->fields.push_back(std::move(field));
    return Value{};
}

Value RemoveVarGroupExpression::evaluate(Environment& environment) const {
    Value target = target_->evaluate(environment);
    auto* record = std::get_if<std::shared_ptr<RecordValue>>(&target);
    if (record == nullptr || *record == nullptr ||
        (*record)->kind != RecordKind::VarGroup) {
        throw SourceError("removeVarGroup() expects a vargroup", line_,
                          column_);
    }
    for (std::size_t index = 0; index < (*record)->fields.size(); ++index) {
        if ((*record)->fields[index].name == field_) {
            (*record)->fields.erase((*record)->fields.begin() +
                                    static_cast<std::ptrdiff_t>(index));
            return Value{};
        }
    }
    throw SourceError("vargroup '" + (*record)->displayName +
                          "' has no field '" + field_ + "'",
                      line_, column_);
}

VarGroupLiteralExpression::VarGroupLiteralExpression(
    std::vector<VarGroupFieldInit> fields)
    : fields_(std::move(fields)) {}

Value VarGroupLiteralExpression::evaluate(Environment& environment) const {
    auto record = std::make_shared<RecordValue>();
    record->kind = RecordKind::VarGroup;
    record->displayName = "dict";
    for (const auto& definition : fields_) {
        RecordField field;
        field.type = environment.resolveTypeName(definition.type);
        field.name = definition.name;
        field.constant = definition.constant;
        field.value = environment.convertWithTypeBindings(
            definition.value->evaluate(environment), definition.type, 0, 0);
        record->fields.push_back(std::move(field));
    }
    return record;
}

LiteralExpression::LiteralExpression(Value value) : value_(std::move(value)) {}

Value LiteralExpression::evaluate(Environment&) const { return value_; }

VariableExpression::VariableExpression(std::string name, int line, int column)
    : name_(std::move(name)), line_(line), column_(column) {}

Value VariableExpression::evaluate(Environment& environment) const {
    // A moved variable may not be read until it is reinitialised. Unknown names
    // fall through so the usual "unknown variable" error is reported.
    if (environment.hasVariable(name_)) {
        const std::string error = environment.ownershipError(name_, "read");
        if (!error.empty()) {
            throw SourceError(error, line_, column_);
        }
        return environment.get(name_, line_, column_);
    }
    if (name_.find('.') == std::string::npos) {
        const auto registered = environment.findFunction(name_);
        if (registered != nullptr) {
            auto callable = std::make_shared<CodeblockValue>();
            callable->name = name_;
            callable->function = std::static_pointer_cast<Function>(registered);
            if (callable->function->isLambda ||
                (!callable->function->isGlobal &&
                 !callable->function->isFileFunction)) {
                callable->closure = std::make_shared<Environment>(environment);
            }
            return callable;
        }
    }
    if (name_.find('.') == std::string::npos &&
               isBuiltinName(name_)) {
        // A builtin is a call target, not a value: name it precisely instead of
        // reporting the name as an unknown variable.
        throw SourceError("builtin '" + name_ + "' cannot be used as a value",
                          line_, column_);
    }
    return environment.get(name_, line_, column_);
}

UnaryExpression::UnaryExpression(std::string operation, ExpressionPtr operand,
                                 int line, int column)
    : operation_(std::move(operation)), operand_(std::move(operand)),
      line_(line), column_(column) {}

BinaryExpression::BinaryExpression(std::string operation, ExpressionPtr left,
                                   ExpressionPtr right, int line, int column)
    : operation_(std::move(operation)), left_(std::move(left)),
      right_(std::move(right)), line_(line), column_(column) {}

namespace {

// Symbolic spellings are kept working so existing sources still run, but the
// keyword form is the one to use. Each returns the replacement keyword, or
// nullptr when the spelling is already canonical.
const char* deprecatedBinaryReplacement(const std::string& operation) {
    if (operation == "==") return "is";
    if (operation == "!=") return "isnt";
    if (operation == "not is") return "isnt";
    if (operation == "&&") return "and";
    if (operation == "||") return "or";
    if (operation == "!&&") return "nand";
    if (operation == "!||") return "nor";
    if (operation == "&") return "bitand";
    if (operation == "|") return "bitor";
    if (operation == "^") return "bitxor";
    if (operation == "!&") return "bitnand";
    if (operation == "!|") return "bitnor";
    if (operation == "!^") return "bitxnor";
    if (operation == "<<") return "bitleft";
    if (operation == ">>") return "bitright";
    return nullptr;
}

const char* deprecatedUnaryReplacement(const std::string& operation) {
    if (operation == "!!") return "not";
    if (operation == "~") return "bitnot";
    return nullptr;
}

} // namespace

Value UnaryExpression::evaluate(Environment& environment) const {
    if (!warned_ && !environment.deprecationWarningSuppressed()) {
        if (const char* replacement = deprecatedUnaryReplacement(operation_)) {
            warned_ = true;
            const std::string message =
                "operator '" + operation_ + "' is deprecated; use '" +
                replacement + "' instead.";
            std::cerr << "Warning: line " << line_ << ", column " << column_
                      << " [" << displayCode(diagnosticCodeForMessage(message)) << "]: "
                      << message << '\n';
        }
    }
    return applyUnary(operation_, operand_->evaluate(environment), line_,
                      column_);
}

Value BinaryExpression::evaluate(Environment& environment) const {
    const Value left = left_->evaluate(environment);
    const bool isAnd = operation_ == "&&" || operation_ == "and";
    const bool isOr = operation_ == "||" || operation_ == "or";
    if (isAnd && !isTruthy(left)) {
        return false;
    }
    if (isOr && isTruthy(left)) {
        return true;
    }
    const Value right = right_->evaluate(environment);

    if (isAnd || isOr) {
        return isTruthy(right);
    }
    if (!warned_ && !environment.deprecationWarningSuppressed()) {
        if (const char* replacement =
                deprecatedBinaryReplacement(operation_)) {
            warned_ = true;
            const std::string message =
                "operator '" + operation_ + "' is deprecated; use '" +
                replacement + "' instead.";
            std::cerr << "Warning: line " << line_ << ", column " << column_
                      << " [" << displayCode(diagnosticCodeForMessage(message)) << "]: "
                      << message << '\n';
        }
    }
    return applyBinary(binOpFromString(operation_, line_, column_), left,
                       right, line_, column_);
}

CallExpression::CallExpression(std::string name,
                               std::vector<ExpressionPtr> arguments, int line,
                               int column)
    : name_(std::move(name)), arguments_(std::move(arguments)), line_(line),
      column_(column) {}

void CallExpression::addInlineCodeblock(StatementList body) {
    codeblocks_.push_back(CodeblockArgument{"", std::move(body)});
}

void CallExpression::addNamedCodeblock(std::string name) {
    codeblocks_.push_back(CodeblockArgument{std::move(name), {}});
}

Value CallExpression::evaluate(Environment& environment) const {
    if (isOwnershipBuiltin(name_)) {
        return callOwnershipBuiltin(name_, ownershipArgumentNames(arguments_),
                                    environment, line_, column_);
    }
    std::vector<Value> arguments;
    arguments.reserve(arguments_.size());
    for (const auto& argument : arguments_) {
        arguments.push_back(argument->evaluate(environment));
    }
    std::vector<std::shared_ptr<CodeblockValue>> blocks;
    blocks.reserve(codeblocks_.size());
    for (const auto& codeblock : codeblocks_) {
        if (!codeblock.name.empty()) {
            Value value = environment.get(codeblock.name, line_, column_);
            const auto* stored =
                std::get_if<std::shared_ptr<CodeblockValue>>(&value);
            if (stored == nullptr || *stored == nullptr) {
                throw SourceError("'" + codeblock.name + "' is not a codeblock",
                                  line_, column_);
            }
            blocks.push_back(*stored);
            continue;
        }
        auto block = std::make_shared<CodeblockValue>();
        for (const auto& statement : codeblock.body) {
            block->body.push_back(statement.get());
        }
        blocks.push_back(std::move(block));
    }
    try {
        // A variable holding a function value is called through the name that
        // value carries, so `f(1)` works for `codeblock f = global.worker`.
        if (environment.hasVariable(name_)) {
            const Value stored = environment.get(name_, line_, column_);
            const auto* function =
                std::get_if<std::shared_ptr<CodeblockValue>>(&stored);
            if (function != nullptr && *function != nullptr &&
                (*function)->function != nullptr) {
                Environment& callEnvironment = (*function)->closure != nullptr
                                                   ? *(*function)->closure
                                                   : environment;
                return invokeFunction(*(*function)->function, arguments,
                                      blocks, callEnvironment, line_, column_);
            }
            if (function != nullptr && *function != nullptr &&
                !(*function)->name.empty()) {
                return environment.callUserFunction((*function)->name, arguments,
                                                    blocks, line_, column_);
            }
        }
        // Without `global.`, a module function with a builtin name can no
        // longer disambiguate; prefer the builtin for builtin names.
        if (isBuiltinName(name_)) {
            return callBuiltin(name_, arguments, environment, line_, column_);
        }
        return environment.callUserFunction(name_, arguments, blocks, line_,
                                            column_);
    } catch (const SourceError& error) {
        if (error.what() != std::string("unknown function '" + name_ + "'")) {
            throw;
        }
    }
    return callBuiltin(name_, arguments, environment, line_, column_);
}

ListLiteralExpression::ListLiteralExpression(
    std::vector<ExpressionPtr> elements)
    : elements_(std::move(elements)) {}

Value ListLiteralExpression::evaluate(Environment& environment) const {
    std::vector<Value> values;
    values.reserve(elements_.size());
    for (const auto& element : elements_) {
        values.push_back(element->evaluate(environment));
    }
    return std::make_shared<List>(List{std::move(values)});
}

TupleLiteralExpression::TupleLiteralExpression(
    std::vector<ExpressionPtr> elements)
    : elements_(std::move(elements)) {}

Value TupleLiteralExpression::evaluate(Environment& environment) const {
    std::vector<Value> values;
    values.reserve(elements_.size());
    for (const auto& element : elements_) {
        values.push_back(element->evaluate(environment));
    }
    return std::make_shared<Tuple>(Tuple{std::move(values)});
}

void InterpStringExpression::addLiteral(std::string text) {
    literals_.push_back(std::move(text));
}

void InterpStringExpression::addExpression(ExpressionPtr expression) {
    expressions_.push_back(std::move(expression));
}

Value InterpStringExpression::evaluate(Environment& environment) const {
    std::vector<Value> values;
    values.reserve(expressions_.size());
    for (const auto& expression : expressions_) {
        values.push_back(expression->evaluate(environment));
    }
    return assembleInterp(literals_, values);
}

DeclarationStatement::DeclarationStatement(std::string type, std::string name,
                                           ExpressionPtr value, int line,
                                           int column, bool constant)
    : type_(std::move(type)), name_(std::move(name)),
      value_(std::move(value)), line_(line), column_(column),
      constant_(constant) {}

void DeclarationStatement::execute(Environment& environment) const {
    // Redeclaring an existing name is a write to it, so the ownership rules
    // apply (a moved variable is reinitialised; a borrowed one is not writable).
    if (environment.hasVariable(name_)) {
        const std::string error = environment.ownershipError(name_, "write to");
        if (!error.empty()) {
            throw SourceError(error, line_, column_);
        }
    }
    const std::string resolvedType = environment.resolveTypeName(type_);
    Value value = environment.convertWithTypeBindings(
        value_->evaluate(environment), type_, line_, column_);
    if (resolvedType == "tuple" &&
        dynamic_cast<const ListLiteralExpression*>(value_.get()) != nullptr) {
        environment.warnTupleBracketLiteral(line_, column_);
    }
    if (constant_) {
        environment.declareConstant(name_, resolvedType, std::move(value), line_,
                                     column_);
    } else {
        environment.declare(name_, resolvedType, std::move(value), line_, column_);
    }
}

SharedDeclarationStatement::SharedDeclarationStatement(
    std::string type, std::string name, std::string source, int line,
    int column)
    : type_(std::move(type)), name_(std::move(name)),
      source_(std::move(source)), line_(line), column_(column) {}

void SharedDeclarationStatement::execute(Environment& environment) const {
    // The aliased source must be readable, so reject a moved (or otherwise
    // unreadable) variable before this declaration takes effect.
    const std::string readError =
        environment.ownershipError(source_, "borrow from");
    if (!readError.empty()) {
        throw SourceError(readError, line_, column_);
    }
    const std::string resolvedType = environment.resolveTypeName(type_);
    Value value = environment.convertWithTypeBindings(
        environment.get(source_, line_, column_), type_, line_, column_);
    environment.declare(name_, resolvedType, std::move(value), line_, column_);
    const std::string error = environment.borrowMutate(source_, name_);
    if (!error.empty()) {
        throw SourceError(error, line_, column_);
    }
}

AssignmentStatement::AssignmentStatement(std::string name, ExpressionPtr value,
                                         int line, int column)
    : name_(std::move(name)), value_(std::move(value)), line_(line),
      column_(column) {}

void AssignmentStatement::execute(Environment& environment) const {
    if (dynamic_cast<const ListLiteralExpression*>(value_.get()) != nullptr &&
        environment.declaredTypeOf(name_) == "tuple") {
        environment.warnTupleBracketLiteral(line_, column_);
    }
    environment.assign(name_, value_->evaluate(environment), line_, column_);
}

LoopControlStatement::LoopControlStatement(LoopControlKind kind)
    : kind_(kind) {}

void LoopControlStatement::execute(Environment&) const {
    throw LoopControl(kind_);
}

ExpressionStatement::ExpressionStatement(ExpressionPtr expression)
    : expression_(std::move(expression)) {}

void ExpressionStatement::execute(Environment& environment) const {
    expression_->evaluate(environment);
}


namespace {

// Restores temporary bindings saved as (name, snapshot); an absent variable
// is represented by a default-constructed Variable.
void restoreSavedVariables(
    const std::vector<std::pair<std::string, Variable>>& saved,
    Environment& environment) {
    for (const auto& restored : saved) {
        if (restored.second.type.empty() &&
            std::holds_alternative<std::monostate>(restored.second.value)) {
            environment.removeVariable(restored.first);
        } else {
            environment.setVariableRaw(restored.first, restored.second);
        }
    }
}

} // namespace

bool matchPattern(const Expression& pattern, const Value& value,
                  std::vector<std::pair<std::string, Value>>& bindings,
                  Environment& environment, int line, int column) {
    (void)line;
    (void)column;
    if (const auto* variable = dynamic_cast<const VariableExpression*>(&pattern)) {
        if (variable->name() == "_") {
            return true;
        }
        bindings.emplace_back(variable->name(), value);
        return true;
    }
    if (const auto* coerce = dynamic_cast<const TypeCoerceExpression*>(&pattern)) {
        if (const auto* inner = dynamic_cast<const VariableExpression*>(&coerce->inner())) {
            if (inner->name() == "_") {
                return true;
            }
            bindings.emplace_back(inner->name(), value);
            return true;
        }
        return valuesEqual(coerce->evaluate(environment), value);
    }
    if (const auto* listPattern =
            dynamic_cast<const ListLiteralExpression*>(&pattern)) {
        const auto* list = std::get_if<std::shared_ptr<List>>(&value);
        if (list == nullptr || *list == nullptr ||
            (*list)->elements.size() != listPattern->elements().size()) {
            return false;
        }
        for (std::size_t index = 0; index < listPattern->elements().size();
             ++index) {
            if (!matchPattern(*listPattern->elements()[index],
                              (*list)->elements[index], bindings, environment,
                              line, column)) {
                return false;
            }
        }
        return true;
    }
    if (const auto* tuplePattern =
            dynamic_cast<const TupleLiteralExpression*>(&pattern)) {
        const auto* tuple = std::get_if<std::shared_ptr<Tuple>>(&value);
        if (tuple == nullptr || *tuple == nullptr ||
            (*tuple)->elements.size() != tuplePattern->elements().size()) {
            return false;
        }
        for (std::size_t index = 0; index < tuplePattern->elements().size();
             ++index) {
            if (!matchPattern(*tuplePattern->elements()[index],
                              (*tuple)->elements[index], bindings, environment,
                              line, column)) {
                return false;
            }
        }
        return true;
    }
    if (const auto* method = dynamic_cast<const MethodCallExpression*>(&pattern)) {
        const auto* receiver =
            dynamic_cast<const VariableExpression*>(&method->receiver());
        if (receiver == nullptr) {
            return valuesEqual(method->evaluate(environment), value);
        }
        const auto* enumValue = std::get_if<std::shared_ptr<EnumValue>>(&value);
        if (enumValue == nullptr || *enumValue == nullptr ||
            (*enumValue)->enumName != receiver->name() ||
            (*enumValue)->variantName != method->methodName() ||
            (*enumValue)->payload.size() != method->arguments().size()) {
            return false;
        }
        for (std::size_t index = 0; index < method->arguments().size();
             ++index) {
            if (!matchPattern(*method->arguments()[index],
                              (*enumValue)->payload[index], bindings,
                              environment, line, column)) {
                return false;
            }
        }
        return true;
    }
    if (const auto* dot = dynamic_cast<const DotAccessExpression*>(&pattern)) {
        const auto* receiver =
            dynamic_cast<const VariableExpression*>(&dot->object());
        if (receiver == nullptr) {
            return valuesEqual(dot->evaluate(environment), value);
        }
        const auto* enumValue = std::get_if<std::shared_ptr<EnumValue>>(&value);
        return enumValue != nullptr && *enumValue != nullptr &&
               (*enumValue)->enumName == receiver->name() &&
               (*enumValue)->variantName == dot->fieldName() &&
               (*enumValue)->payload.empty();
    }
    return valuesEqual(pattern.evaluate(environment), value);
}

DotAssignmentStatement::DotAssignmentStatement(std::vector<std::string> path,
                                               std::string type,
                                               ExpressionPtr value, int line,
                                               int column)
    : path_(std::move(path)), type_(std::move(type)),
      value_(std::move(value)), line_(line), column_(column) {}

void DotAssignmentStatement::execute(Environment& environment) const {
    Value value = value_->evaluate(environment);
    if (!type_.empty()) {
        value = environment.convertWithTypeBindings(std::move(value), type_,
                                                    line_, column_);
    }
    const Value& base = environment.get(path_[0], line_, column_);
    const auto* baseRecord = std::get_if<std::shared_ptr<RecordValue>>(&base);
    if (baseRecord == nullptr || *baseRecord == nullptr) {
        throw SourceError("value of type '" + typeNameOf(base) +
                              "' has no field '" + path_[1] + "'",
                          line_, column_);
    }
    RecordValue* record = baseRecord->get();
    if (record->kind == RecordKind::VarGroup && type_.empty()) {
        throw SourceError(
            "Dict/vargroup and legacy class-field assignment requires an explicit "
            "type", line_, column_);
    }
    for (std::size_t index = 1; index + 1 < path_.size(); ++index) {
        const RecordField* field = findRecordField(*record, path_[index]);
        if (field == nullptr) {
            noFieldError(*record, path_[index], line_, column_);
        }
        const auto* nested =
            std::get_if<std::shared_ptr<RecordValue>>(&field->value);
        if (nested == nullptr || *nested == nullptr) {
            throw SourceError("value of type '" + typeNameOf(field->value) +
                                  "' has no field '" + path_[index + 1] + "'",
                              line_, column_);
        }
        record = nested->get();
    }
    setRecordField(*record, path_.back(), value, line_, column_);
}

SwitchStatement::SwitchStatement(ExpressionPtr value,
                                 std::vector<SwitchCase> cases, int line,
                                 int column)
    : value_(std::move(value)), cases_(std::move(cases)), line_(line),
      column_(column) {}

void SwitchStatement::execute(Environment& environment) const {
    const Value value = value_->evaluate(environment);
    std::vector<std::pair<std::string, Value>> bindings;
    const StatementList* defaultBody = nullptr;
    for (const SwitchCase& switchCase : cases_) {
        if (switchCase.pattern == nullptr) {
            defaultBody = &switchCase.body;
            continue;
        }
        bindings.clear();
        if (matchPattern(*switchCase.pattern, value, bindings, environment,
                         0, 0)) {
            std::vector<std::pair<std::string, Variable>> saved;
            for (const auto& binding : bindings) {
                saved.emplace_back(binding.first,
                                   environment.hasVariable(binding.first)
                                       ? environment.variableSnapshot(
                                             binding.first)
                                       : Variable{});
                environment.setVariableRawCurrent(
                    binding.first, Variable{"any", binding.second, false});
            }
            try {
                executeStatements(switchCase.body, environment);
            } catch (...) {
                restoreSavedVariables(saved, environment);
                throw;
            }
            restoreSavedVariables(saved, environment);
            return;
        }
    }
    if (defaultBody != nullptr) {
        executeStatements(*defaultBody, environment);
    }
}

TryCatchStatement::TryCatchStatement(StatementList tryStatements,
                                     std::vector<CatchClause> catches,
                                     bool hasFinally,
                                     StatementList finallyStatements,
                                     int line, int column)
    : tryStatements_(std::move(tryStatements)),
      catches_(std::move(catches)), hasFinally_(hasFinally),
      finallyStatements_(std::move(finallyStatements)), line_(line),
      column_(column) {}

void TryCatchStatement::execute(Environment& environment) const {
    std::exception_ptr pending;
    try {
        executeStatements(tryStatements_, environment);
    } catch (const SourceError& error) {
        const auto handler = std::find_if(
            catches_.begin(), catches_.end(),
            [&error](const CatchClause& clause) {
                return clause.errorCode.empty() ||
                       diagnosticCodesMatch(clause.errorCode, error.code);
            });
        if (handler == catches_.end()) {
            pending = std::current_exception();
        } else {
            const std::string previousExceptionInfo = activeExceptionInfo();
            const std::string previousExceptionCode = activeExceptionCode();
            std::ostringstream exceptionDetails;
            exceptionDetails << "Traceback (most recent call last):\n"
                             << "  File \""
                             << (error.source.empty() ? "<program>" : error.source)
                             << "\", line " << error.line << ", column "
                             << error.column << "\n"
                             << error.what();
            setActiveExceptionInfo(exceptionDetails.str());
            setActiveExceptionCode(error.code);
            try {
                if (!handler->catchName.empty()) {
                    const std::string& catchName = handler->catchName;
                    if (environment.hasVariable(catchName)) {
                        const Variable existing =
                            environment.variableSnapshot(catchName);
                        if (existing.constant) {
                            throw SourceError("Cannot bind catch variable '" +
                                              catchName +
                                              "': it is declared as const",
                                              handler->line, handler->column);
                        }
                        if (existing.type != "str" && existing.type != "any") {
                            throw SourceError(
                                "Cannot bind catch variable '" + catchName +
                                "' as 'str': '" + catchName +
                                "' is already declared as '" +
                                existing.type + "'",
                                handler->line, handler->column);
                        }
                        environment.assign(catchName,
                                           std::string(error.what()),
                                           handler->line,
                                           handler->column);
                    } else {
                        environment.declare(catchName, "str",
                                            std::string(error.what()),
                                            handler->line, handler->column);
                    }
                }
                executeStatements(handler->body, environment);
            } catch (...) {
                pending = std::current_exception();
            }
            setActiveExceptionInfo(previousExceptionInfo);
            setActiveExceptionCode(previousExceptionCode);
        }
    } catch (...) {
        pending = std::current_exception();
    }

    if (hasFinally_) {
        try {
            executeStatements(finallyStatements_, environment);
        } catch (...) {
            pending = std::current_exception();
        }
    }
    if (pending != nullptr) std::rethrow_exception(pending);
}

ReturnStatement::ReturnStatement(ExpressionPtr value, int line, int column)
    : value_(std::move(value)), line_(line), column_(column) {}

void ReturnStatement::execute(Environment& environment) const {
    if (value_ != nullptr) {
        throw ReturnControl{value_->evaluate(environment), true};
    }
    throw ReturnControl{Value{}, false};
}

CodeblockDeclarationStatement::CodeblockDeclarationStatement(
    std::string name, std::vector<std::pair<std::string, std::string>> params,
    StatementList body, int line, int column)
    : name_(std::move(name)), params_(std::move(params)),
      body_(std::move(body)), line_(line), column_(column) {}

void CodeblockDeclarationStatement::execute(Environment& environment) const {
    auto block = std::make_shared<CodeblockValue>();
    block->name = name_;
    block->params = params_;
    block->body.clear();
    for (const auto& statement : body_) {
        block->body.push_back(statement.get());
    }
    environment.declare(name_, "codeblock", block, line_, column_);
}

ExecStatement::ExecStatement(std::vector<ExpressionPtr> arguments,
                             std::string blockName,
                             std::vector<std::pair<std::string, std::string>> params,
                             StatementList body, int line, int column)
    : arguments_(std::move(arguments)), blockName_(std::move(blockName)),
      params_(std::move(params)), body_(std::move(body)), line_(line),
      column_(column) {}

void ExecStatement::runBody(
    const StatementList& body,
    std::vector<std::pair<std::string, Variable>>& saved,
    Environment& environment) const {
    // Run the body with the temporary parameter bindings in place, restoring
    // the previous bindings whether the body returns, breaks, or throws.
    try {
        executeStatements(body, environment);
    } catch (...) {
        restoreSavedVariables(saved, environment);
        throw;
    }
    restoreSavedVariables(saved, environment);
}

void ExecStatement::execute(Environment& environment) const {
    if (!blockName_.empty()) {
        // Named form: exec(args){{blockName}}
        Value blockValue = environment.get(blockName_, line_, column_);
        const auto* block =
            std::get_if<std::shared_ptr<CodeblockValue>>(&blockValue);
        if (block == nullptr || *block == nullptr) {
            throw SourceError("'" + blockName_ + "' is not a codeblock",
                              line_, column_);
        }
        std::vector<Value> arguments;
        arguments.reserve(arguments_.size());
        for (const auto& argument : arguments_) {
            arguments.push_back(argument->evaluate(environment));
        }
        std::vector<std::pair<std::string, std::string>> params = (*block)->params;
        if (params.empty()) {
            // Infer names from the user variables the body references.
            std::vector<std::string> ordered;
            collectNames((*block)->body, ordered);
            if (ordered.size() != arguments.size()) {
                throw SourceError(
                    "exec() expects " + std::to_string(ordered.size()) +
                        " values for codeblock '" + blockName_ +
                        "', received " + std::to_string(arguments.size()),
                    line_, column_);
            }
            for (const std::string& name : ordered) {
                params.emplace_back("any", name);
            }
        }
        if (params.size() != arguments.size()) {
            throw SourceError("exec() expects " +
                                  std::to_string(params.size()) +
                                  " values, received " +
                                  std::to_string(arguments.size()),
                              line_, column_);
        }
        std::vector<std::pair<std::string, Variable>> saved;
        for (std::size_t index = 0; index < params.size(); ++index) {
            const std::string resolvedType =
                environment.resolveTypeName(params[index].first);
            Value converted = environment.convertWithTypeBindings(
                std::move(arguments[index]), params[index].first, line_,
                column_);
            saved.emplace_back(params[index].second,
                               environment.hasVariable(params[index].second)
                                   ? environment.variableSnapshot(
                                         params[index].second)
                                   : Variable{});
            environment.setVariableRaw(
                params[index].second,
                Variable{resolvedType, std::move(converted), false});
        }
        const std::vector<const Statement*>& body = (*block)->body;
        try {
            for (const auto& statement : body) {
                debugBeforeStatement(*statement, environment);
                statement->execute(environment);
            }
        } catch (...) {
            restoreSavedVariables(saved, environment);
            throw;
        }
        restoreSavedVariables(saved, environment);
        return;
    }

    // Inline form: exec(params){ body } — values come from the surrounding
    // scope by parameter name.
    std::vector<std::pair<std::string, Variable>> saved;
    for (const auto& param : params_) {
        Value value = environment.get(param.second, line_, column_);
        const std::string resolvedType = environment.resolveTypeName(param.first);
        value = environment.convertWithTypeBindings(std::move(value),
                                                    param.first, line_, column_);
        saved.emplace_back(param.second,
                           environment.hasVariable(param.second)
                               ? environment.variableSnapshot(param.second)
                               : Variable{});
        environment.setVariableRaw(
            param.second, Variable{resolvedType, std::move(value), false});
    }
    runBody(body_, saved, environment);
}

void FunctionDeclarationStatement::execute(Environment& environment) const {
    environment.registerFunction(function_->name,
                                 std::shared_ptr<void>(function_),
                                 function_->isLambda);
}

Value invokeFunction(
    const Function& function, const std::vector<Value>& args,
    const std::vector<std::shared_ptr<CodeblockValue>>& blocks,
    Environment& environment, int line, int column) {
    if (args.size() > function.parameters.size()) {
        throw SourceError(
            "function '" + function.name + "' expects at most " +
                std::to_string(function.parameters.size()) + " arguments, received " +
                std::to_string(args.size()),
            line, column);
    }
    if (blocks.size() != function.codeblockParameters.size()) {
        throw SourceError(
            "function '" + function.name + "' expects exactly " +
                std::to_string(function.codeblockParameters.size()) +
                " code block(s), but got " + std::to_string(blocks.size()),
            line, column);
    }

    environment.pushScope();
    DebugFrameGuard debugFrame(function.name, environment);
    try {
        if (function.isLambda) {
            environment.registerFunction(
                function.name,
                std::shared_ptr<void>(const_cast<Function*>(&function),
                                      [](void*) {}),
                true);
        }
        for (std::size_t index = 0; index < function.parameters.size(); ++index) {
            Value value;
            if (index < args.size()) {
                value = args[index];
            } else if (function.parameters[index].defaultValue != nullptr) {
                value = function.parameters[index].defaultValue->evaluate(environment);
            } else {
                throw SourceError(
                    "function '" + function.name + "' expects at least " +
                        std::to_string(index + 1) + " arguments, received " +
                        std::to_string(args.size()),
                    line, column);
            }
            const Parameter& parameter = function.parameters[index];
            std::string parameterType;
            if (parameter.infersGenericType) {
                parameterType = typeNameOf(value);
                environment.bindGenericType(parameter.type, parameterType,
                                            line, column);
            } else {
                parameterType = environment.resolveTypeName(parameter.type);
            }
            value = Environment::convertForType(std::move(value),
                                                parameterType, line, column);
            environment.setVariableRawCurrent(
                parameter.name,
                Variable{std::move(parameterType), std::move(value), false});
        }
        for (std::size_t index = 0; index < blocks.size(); ++index) {
            const auto& block = blocks[index];
            environment.setVariableRawCurrent(
                function.codeblockParameters[index],
                Variable{"codeblock", block, false});
        }

        // explicit generic constraints
        for (const auto& gc : function.genericConstraints) {
            const std::string bound = environment.resolveTypeName(gc.typeName);
            auto satisfies = [&](const std::string& c) -> bool {
                if (c == "any") return true;
                if (c == "number" || c == "numeric") return bound == "int" || bound == "int8" || bound == "int16" || bound == "int32" || bound == "int64" || bound == "uint8" || bound == "uint16" || bound == "uint32" || bound == "uint64" || bound == "float" || bound == "float32" || bound == "float64" || bound == "double" || bound == "num";
                if (c == "integer" || c == "intlike") return bound == "int" || bound == "int8" || bound == "int16" || bound == "int32" || bound == "int64" || bound == "uint8" || bound == "uint16" || bound == "uint32" || bound == "uint64";
                if (c == "float" || c == "floating") return bound == "float" || bound == "float32" || bound == "float64" || bound == "double";
                if (c == "string" || c == "str") return bound == "str" || bound == "string";
                if (c == "bool" || c == "boolean") return bound == "bool";
                return bound == c;
            };
            if (!satisfies(gc.constraint)) {
                throw SourceError("generic type '" + gc.typeName + "' bound to '" + bound + "' does not satisfy constraint '" + gc.constraint + "' in function '" + function.name + "'", line, column);
            }
        }

        // require contracts
        for (const auto& req : function.preconditions) {
            Value ok = req.expression->evaluate(environment);
            if (!isTruthy(ok)) {
                throw SourceError("require contract failed in function '" + function.name + "'", req.line, req.column);
            }
        }

        Value result;
        try {
            executeStatements(function.statements, environment);
        } catch (const ReturnControl& control) {
            result = control.hasValue ? control.value : Value{};
        }
        if (function.returnType != "any") {
            result = environment.convertWithTypeBindings(
                std::move(result), function.returnType, line, column);
        }
        // ensure contracts (can see locals/params and result via implicit name? we expose `result` not by name; example uses local y)
        // Bind special name 'result' for ensure clauses when not already present.
        const bool hadResult = environment.hasVariable("result");
        if (!function.ensures.empty() && !hadResult) {
            environment.setVariableRawCurrent("result", Variable{function.returnType == "any" ? typeNameOf(result) : environment.resolveTypeName(function.returnType), result, false});
        }
        for (const auto& ens : function.ensures) {
            Value ok = ens.expression->evaluate(environment);
            if (!isTruthy(ok)) {
                throw SourceError("ensure contract failed in function '" + function.name + "'", ens.line, ens.column);
            }
        }
        environment.popScope();
        return result;
    } catch (...) {
        environment.popScope();
        throw;
    }
}

Value callFunctionValue(
    const std::shared_ptr<CodeblockValue>& callable,
    const std::vector<Value>& arguments,
    const std::vector<std::shared_ptr<CodeblockValue>>& codeblocks,
    Environment& environment, int line, int column) {
    if (callable == nullptr) {
        throw SourceError("value is not a function", line, column);
    }
    if (callable->function != nullptr) {
        Environment& callEnvironment = callable->closure != nullptr
                                           ? *callable->closure
                                           : environment;
        return invokeFunction(*callable->function, arguments, codeblocks,
                              callEnvironment, line, column);
    }
    if (!callable->name.empty()) {
        return environment.callUserFunction(callable->name, arguments,
                                            codeblocks, line, column);
    }
    throw SourceError("value is not a function", line, column);
}

// One lock guards every evaluation of Lynxer code. It is recursive because a
// nested evaluation (a callback into Lynxer from a native module, say) happens
// on the thread that already holds it.
namespace {

std::recursive_mutex& interpreterLock() {
    static std::recursive_mutex lock;
    return lock;
}

const Function* findFunctionPath(
    const std::unordered_map<std::string, Function>& functions,
    std::string requested) {
    if (requested.rfind("global.", 0) == 0) {
        requested.erase(0, 7);
    } else if (requested.rfind("local.", 0) == 0) {
        requested.erase(0, 6);
    }
    const std::size_t separator = requested.find('.');
    const auto root = functions.find(requested.substr(0, separator));
    if (root == functions.end()) {
        return nullptr;
    }
    const Function* function = &root->second;
    std::size_t start = separator;
    while (start != std::string::npos) {
        const std::size_t end = requested.find('.', start + 1);
        const std::string component =
            requested.substr(start + 1, end == std::string::npos
                                             ? std::string::npos
                                             : end - start - 1);
        const auto nested = std::find_if(
            function->nestedFunctions.begin(), function->nestedFunctions.end(),
            [&component](const std::shared_ptr<Function>& candidate) {
                return candidate != nullptr && candidate->name == component;
            });
        if (nested == function->nestedFunctions.end()) {
            return nullptr;
        }
        function = nested->get();
        start = end;
    }
    return function;
}

}  // namespace

void lockInterpreter() { interpreterLock().lock(); }

void unlockInterpreter() { interpreterLock().unlock(); }

// Registers the program's top-level functions and installs the user-function
// handler. Shared by `executeProgram` and the embedding runtime, which must
// keep the environment alive after `setup()` instead of running `main()`.
void prepareProgram(const std::unordered_map<std::string, Function>& functions,
                    Environment& environment) {
    // Native modules are often imported from inside a source module (for
    // example `game.lynx` importing `game.so`), so the environment captured at
    // attach time belongs to that module and only knows its own functions.
    // Frame callbacks must resolve against the top-level program, so record it
    // here for `lynxerHostInvoke`.
    hostInvokeEnvironment = &environment;
    for (const auto& entry : functions) {
        const Function* function = &entry.second;
        environment.registerFunction(
            entry.first,
            std::shared_ptr<void>(const_cast<Function*>(function),
                                  [](void*) {}));
    }
    environment.setUserFunctionHandler(
        [&functions](const std::string& requested,
                     const std::vector<Value>& args,
                     const std::vector<std::shared_ptr<CodeblockValue>>& blocks,
                     Environment& env, int line, int column) -> Value {
            if (requested.find('.') != std::string::npos) {
                if (const Function* qualified =
                        findFunctionPath(functions, requested)) {
                    return invokeFunction(*qualified, args, blocks, env, line,
                                          column);
                }
            }
            std::string name = requested;
            const std::size_t dot = name.rfind('.');
            if (dot != std::string::npos) {
                name = name.substr(dot + 1);
            }
            if (const auto local = env.findFunction(name)) {
                return invokeFunction(*std::static_pointer_cast<Function>(local),
                                      args, blocks, env, line, column);
            }
            const auto found = functions.find(name);
            if (found != functions.end()) {
                return invokeFunction(found->second, args, blocks, env, line,
                                      column);
            }
            return callBuiltin(requested, args, env, line, column);
        });
}

// Runs `setup()` if the program defines it. `setup` returns are ignored
// and setup parameters must carry defaults, matching the lifecycle entry point.
void runSetup(const std::unordered_map<std::string, Function>& functions,
              Environment& environment) {
    const auto setup = functions.find("setup");
    if (setup != functions.end()) {
        environment.setSetupInProgress(true);
        try {
            DebugFrameGuard debugFrame("setup", environment);
            for (const Parameter& parameter : setup->second.parameters) {
                if (parameter.defaultValue == nullptr) {
                    throw SourceError(
                        "setup() parameters must have defaults", 0, 0);
                }
                Value value = parameter.defaultValue->evaluate(environment);
                value = Environment::convertForType(
                    std::move(value), parameter.type, 0, 0);
                environment.setVariableRawCurrent(
                    parameter.name,
                    Variable{parameter.type, std::move(value), false});
            }
            executeStatements(setup->second.statements, environment);
        } catch (const ReturnControl&) {
            // setup returns are ignored, matching the lifecycle entry point.
        }
    }
    environment.setSetupInProgress(false);
}

Environment* currentHostInvokeEnvironment() { return hostInvokeEnvironment; }

void setHostInvokeEnvironment(Environment* environment) {
    hostInvokeEnvironment = environment;
}

void executeProgram(const std::unordered_map<std::string, Function>& functions,
                    Environment& environment) {
    // The interpreter is not re-entrant: exactly one thread evaluates Lynxer
    // code at a time. `nativeThread*` runs a callback on another thread, and it
    // releases this lock only while it is blocked waiting for that thread, so
    // the two never evaluate at once. See `nativeThreadJoin` in builtins.cpp.
    std::lock_guard<std::recursive_mutex> interpreterGuard(interpreterLock());
    // A program may leave a native thread running. Join it before the
    // environment it captured goes away — including when main throws.
    struct ThreadReaper {
        bool joined = false;

        void join() {
            if (!joined) {
                joinNativeThreadsAtExit();
                joinAsyncTasksAtExit();
                joined = true;
            }
        }

        ~ThreadReaper() {
            join();
        }
    } threadReaper;
    prepareProgram(functions, environment);
    runSetup(functions, environment);

    const std::string entryName =
        environment.mainOverride().empty() ? "main" : environment.mainOverride();
    const auto entry = functions.find(entryName);
    if (entry == functions.end()) {
        throw SourceError("entry-point function '" + entryName + "' was not found",
                          0, 0);
    }
    invokeFunction(entry->second, {}, {}, environment, 0, 0);
    threadReaper.join();
    throwIfExitRequested();
}

namespace {

// Attribute an error to the module it came from, unless it already names a
// source (nested imports: the innermost origin wins). Without this, a parse or
// runtime failure inside an imported module is printed against the importing
// program's file with the module's line/column.
SourceError withModuleSource(const SourceError& error,
                             const std::string& module) {
    if (!error.source.empty()) {
        return error;
    }
    return SourceError(error.what(), error.line, error.column, module,
                       error.code);
}

}  // namespace

void ImportStatement::execute(Environment& environment) const {
    const std::string module = moduleNameFromPath(path_);
    const std::string namespaceName = alias_.empty() ? module : alias_;
    const bool nativeImport = isNativeLibraryPath(path_);
    const std::string importKey = nativeImport ? path_ : module;
    if (module.empty()) {
        throw SourceError("module path has no name", line_, column_);
    }
    if (environment.hasImportedModule(importKey)) {
        const std::string existingName =
            environment.importedModuleNamespace(importKey);
        const auto existing = environment.moduleNamespace(existingName);
        if (existing != nullptr && existingName != namespaceName) {
            environment.registerModuleNamespace(namespaceName, existing);
            environment.aliasModuleFunctions(existingName, namespaceName);
        }
        if (importAll_) {
            environment.importAllModuleFunctions(namespaceName, line_,
                                                  column_);
        }
        return;
    }
    if (isNativeLibraryPath(path_)) {
        const std::string nativePath =
            findSourceModule(environment, path_).empty()
                ? path_
                : findSourceModule(environment, path_);
        const std::string loadPath =
            std::filesystem::path(nativePath).is_relative()
                ? (std::filesystem::current_path() /
                   std::filesystem::path(nativePath))
                      .string()
                : nativePath;
        void* handle = platform::openLibrary(loadPath);
        if (handle == nullptr) {
            const std::string reason = platform::lastLibraryError();
            const std::string detail = reason.empty() ? "" : ": " + reason;
            throw SourceError("could not load native module '" + path_ + "'" +
                                  detail,
                              line_, column_);
        }
        auto initializer =
            reinterpret_cast<int (*)(int (*)(const char*, const char*,
                                             const char*),
                                     int (*)(const char*, std::int64_t),
                                     int (*)(const char*, const char*))>(
                platform::librarySymbol(handle, "lynxer_module_init_v1"));
        if (initializer == nullptr) {
            platform::closeLibrary(handle);
            throw SourceError("native module lifecycle failure: missing "
                              "lynxer_module_init_v1 entry point",
                              line_, column_);
        }
        NativeRegistration registration;
        registration.handle = handle;
        activeNativeRegistration = &registration;
        const int status = initializer(nativeRegisterFunction,
                                        nativeRegisterConstant,
                                        nativeRegisterType);
        activeNativeRegistration = nullptr;
        if (status != 0 || !registration.error.empty()) {
            const std::string detail = registration.error.empty()
                                            ? "initializer returned non-zero"
                                            : registration.error;
            platform::closeLibrary(handle);
            throw SourceError("native module lifecycle failure: " + detail,
                              line_, column_);
        }
        // Prefer the extended host API when present; its separate symbol keeps
        // older v1 host structures safe from overreads.
        auto attachV2 = reinterpret_cast<int (*)(const LynxerHostApiV2*)>(
            platform::librarySymbol(handle, "lynxer_module_attach_v2"));
        auto attachV1 = reinterpret_cast<int (*)(const LynxerHostApi*)>(
            platform::librarySymbol(handle, "lynxer_module_attach_v1"));
        int attachStatus = 0;
        if (attachV2 != nullptr) {
            LynxerHostApiV2 host{};
            host.version = 2;
            host.program_args = lynxerHostProgramArgs;
            host.blocking = lynxerHostBlocking;
            host.context = &environment;
            host.invoke = lynxerHostInvoke;
            host.interrupted = lynxerHostInterrupted;
            host.request_exit = lynxerHostRequestExit;
            host.invoke_threadsafe = lynxerHostInvokeThreadsafe;
            attachStatus = attachV2(&host);
        } else if (attachV1 != nullptr) {
            LynxerHostApi host{};
            host.version = 1;
            host.program_args = lynxerHostProgramArgs;
            host.blocking = lynxerHostBlocking;
            host.context = &environment;
            host.invoke = lynxerHostInvoke;
            host.interrupted = lynxerHostInterrupted;
            host.request_exit = lynxerHostRequestExit;
            attachStatus = attachV1(&host);
        }
        if (attachStatus != 0) {
            platform::closeLibrary(handle);
            throw SourceError("native module lifecycle failure: attach "
                              "rejected the host API",
                              line_, column_);
        }
        environment.markImportedModule(importKey);
        environment.retainNativeModule(std::shared_ptr<void>(
            handle, [](void* value) { platform::closeLibrary(value); }));
        auto namespaceValue = std::make_shared<RecordValue>();
        namespaceValue->typeName = "module";
        namespaceValue->displayName = namespaceName;
        namespaceValue->kind = RecordKind::VarGroup;
        for (const auto& entry : registration.constants) {
            namespaceValue->fields.push_back(
                RecordField{"int", entry.first, entry.second, true});
        }
        for (const auto& entry : registration.types) {
            namespaceValue->fields.push_back(
                RecordField{"str", entry.first, entry.second, true});
        }
        environment.registerModuleNamespace(namespaceName, namespaceValue);
        environment.setImportedModuleNamespace(importKey, namespaceName);
        for (const auto& entry : registration.functions) {
            environment.registerModuleFunction(
                namespaceName + "." + entry.first,
                [address = entry.second.first, signature = entry.second.second](
                    const std::string&, const std::vector<Value>& args,
                    const std::vector<std::shared_ptr<CodeblockValue>>&,
                    Environment&, int line, int column) {
                    return callNative(address, signature, args, line, column);
                });
        }
        if (importAll_) {
            environment.importAllModuleFunctions(namespaceName, line_,
                                                  column_);
        }
        return;
    }
    // A compiled executable carries its module sources in memory; otherwise the
    // module is read from the filesystem.
    std::string source;
    std::string resolved;
    if (const std::string* embedded = findEmbeddedSource(path_);
        embedded != nullptr) {
        resolved = path_;
        source = *embedded;
    } else {
        resolved = findSourceModule(environment, path_);
        if (resolved.empty()) {
            throw SourceError("module '" + path_ + "' was not found", line_,
                              column_);
        }
        std::ifstream input(resolved);
        std::ostringstream content;
        content << input.rdbuf();
        source = content.str();
    }
    std::shared_ptr<std::unordered_map<std::string, Function>> functions;
    try {
        Lexer lexer(source, resolved);
        Parser parser(lexer.scan(), resolved);
        functions =
            std::make_shared<std::unordered_map<std::string, Function>>(
                parser.parseProgram(false, false, false));
    } catch (const SourceError& error) {
        throw withModuleSource(error, resolved);
    }
    if (optimizerEnabled()) {
        optimizeProgram(*functions, optimizationStats());
    }

    auto moduleEnvironment = std::make_shared<Environment>();
    const std::filesystem::path resolvedPath(resolved);
    if (resolvedPath.has_parent_path()) {
        moduleEnvironment->setSourceDirectory(resolvedPath.parent_path().string());
    }
    TypeRegistry::instance().forEachStruct([&](StructDef& def) {
        if (!def.moduleEnvironment && source.find("struct " + def.name) != std::string::npos) {
            def.moduleEnvironment = moduleEnvironment;
        }
    });
    TypeRegistry::instance().forEachClass([&](ClassDef& def) {
        if (!def.moduleEnvironment && (source.find("class " + def.name) != std::string::npos || source.find("template " + def.name) != std::string::npos)) {
            def.moduleEnvironment = moduleEnvironment;
        }
    });
    for (const auto& entry : *functions) {
        moduleEnvironment->registerFunction(
            entry.first,
            std::shared_ptr<void>(const_cast<Function*>(&entry.second),
                                  [](void*) {}));
    }
    moduleEnvironment->setUserFunctionHandler(
        [functions](const std::string& requested,
                     const std::vector<Value>& args,
                     const std::vector<std::shared_ptr<CodeblockValue>>& blocks,
                     Environment& env, int line, int column) -> Value {
            const auto found = functions->find(requested);
            if (found != functions->end()) {
                return invokeFunction(found->second, args, blocks, env, line,
                                      column);
            }
            return callBuiltin(requested, args, env, line, column);
        });
    environment.markImportedModule(module);
    const auto setup = functions->find("setup");
    if (setup != functions->end()) {
        moduleEnvironment->setSetupInProgress(true);
        try {
            for (const auto& parameter : setup->second.parameters) {
                if (parameter.defaultValue == nullptr) {
                    throw SourceError(
                        "setup() parameters must have defaults", line_,
                        column_);
                }
                moduleEnvironment->setVariableRawCurrent(
                    parameter.name,
                    Variable{parameter.type,
                             Environment::convertForType(
                                 parameter.defaultValue->evaluate(
                                     *moduleEnvironment),
                                 parameter.type, line_, column_),
                             false});
            }
            executeStatements(setup->second.statements, *moduleEnvironment);
        } catch (const SourceError& error) {
            moduleEnvironment->setSetupInProgress(false);
            throw withModuleSource(error, resolved);
        } catch (...) {
            moduleEnvironment->setSetupInProgress(false);
            throw;
        }
        moduleEnvironment->setSetupInProgress(false);
    }
    auto namespaceValue = std::make_shared<RecordValue>();
    namespaceValue->typeName = "module";
    namespaceValue->displayName = namespaceName;
    namespaceValue->kind = RecordKind::VarGroup;
    for (const auto& variable : moduleEnvironment->currentVariables()) {
        namespaceValue->fields.push_back(
            RecordField{variable.second.type, variable.first,
                        variable.second.value, variable.second.constant});
    }
    environment.registerModuleNamespace(namespaceName, namespaceValue);
    environment.setImportedModuleNamespace(importKey, namespaceName);
    std::function<void(const Function&, const std::string&)> registerFunction;
    registerFunction = [&](const Function& function,
                           const std::string& qualifiedName) {
        const Function* target = &function;
        environment.registerModuleFunction(
            namespaceName + "." + qualifiedName,
            [moduleEnvironment, functions, target, resolved](
                const std::string&, const std::vector<Value>& args,
                const std::vector<std::shared_ptr<CodeblockValue>>& blocks,
                Environment&, int line, int column) {
                try {
                    return invokeFunction(*target, args, blocks,
                                          *moduleEnvironment, line, column);
                } catch (const SourceError& error) {
                    throw withModuleSource(error, resolved);
                }
            });
        for (const auto& nested : function.nestedFunctions) {
            if (nested != nullptr) {
                registerFunction(*nested,
                                 qualifiedName + "." + nested->name);
            }
        }
    };
    for (const auto& entry : *functions) {
        if (entry.first != "setup" && entry.first != "main") {
            registerFunction(entry.second, entry.first);
        }
    }
    if (importAll_) {
        environment.importAllModuleFunctions(namespaceName, line_, column_);
    }
}

void executeStatements(const StatementList& statements,
                       Environment& environment) {
    // Lynxer uses a single flat scope per function: declarations inside
    // control-flow blocks are visible in the enclosing (function) scope and
    // re-declaring an existing name overwrites it, matching the Python
    // reference. Only function/method invocation pushes a fresh scope.
    for (const auto& statement : statements) {
        throwIfInterrupted();
        throwIfExitRequested();
        debugBeforeStatement(*statement, environment);
        statement->execute(environment);
    }
}

IfStatement::IfStatement(ExpressionPtr condition, StatementList thenStatements,
                         StatementList elseStatements, bool hasElse)
    : condition_(std::move(condition)),
      thenStatements_(std::move(thenStatements)),
      elseStatements_(std::move(elseStatements)), hasElse_(hasElse) {}

void IfStatement::execute(Environment& environment) const {
    if (isTruthy(condition_->evaluate(environment))) {
        executeStatements(thenStatements_, environment);
    } else if (hasElse_) {
        executeStatements(elseStatements_, environment);
    }
}

WhileStatement::WhileStatement(ExpressionPtr condition, StatementList statements)
    : condition_(std::move(condition)), statements_(std::move(statements)) {}

void WhileStatement::execute(Environment& environment) const {
    while (isTruthy(condition_->evaluate(environment))) {
        throwIfInterrupted();
        try {
            executeStatements(statements_, environment);
        } catch (const LoopControl& control) {
            if (control.kind == LoopControlKind::Break) {
                break;
            }
            // Continue/restart jumps to the next condition check.
        }
    }
}

ForStatement::ForStatement(StatementPtr initializer, ExpressionPtr condition,
                           StatementPtr update, StatementList statements)
    : initializer_(std::move(initializer)),
      condition_(std::move(condition)), update_(std::move(update)),
      statements_(std::move(statements)) {}

void ForStatement::execute(Environment& environment) const {
    initializer_->execute(environment);
    while (isTruthy(condition_->evaluate(environment))) {
        throwIfInterrupted();
        bool shouldBreak = false;
        try {
            executeStatements(statements_, environment);
        } catch (const LoopControl& control) {
            shouldBreak = control.kind == LoopControlKind::Break;
        }
        if (shouldBreak) {
            break;
        }
        update_->execute(environment);
    }
}

RangeForStatement::RangeForStatement(std::string type, std::string name,
                                     ExpressionPtr start, ExpressionPtr end,
                                     bool inclusive, ExpressionPtr step,
                                     int line, int column,
                                     StatementList statements)
    : type_(std::move(type)), name_(std::move(name)),
      start_(std::move(start)), end_(std::move(end)), step_(std::move(step)),
      inclusive_(inclusive), line_(line), column_(column),
      statements_(std::move(statements)) {}

void RangeForStatement::execute(Environment& environment) const {
    const Value startValue = start_->evaluate(environment);
    const Value endValue = end_->evaluate(environment);
    const Value stepValue =
        step_ == nullptr ? Value{static_cast<std::int64_t>(1)}
                         : step_->evaluate(environment);
    if (!std::holds_alternative<std::int64_t>(startValue) ||
        !std::holds_alternative<std::int64_t>(endValue) ||
        !std::holds_alternative<std::int64_t>(stepValue)) {
        throw SourceError("for range bounds and step must be integers", line_,
                          column_);
    }
    const std::int64_t start = std::get<std::int64_t>(startValue);
    const std::int64_t end = std::get<std::int64_t>(endValue);
    const std::int64_t step = std::get<std::int64_t>(stepValue);
    if (step == 0) {
        throw SourceError("for range step must not be zero", line_, column_);
    }
    environment.declare(name_, type_.empty() ? "int" : type_, Value{start},
                        line_, column_);
    const bool ascending = step > 0;
    for (std::int64_t value = start;
         ascending ? (inclusive_ ? value <= end : value < end)
                   : (inclusive_ ? value >= end : value > end);
         value += step) {
        throwIfInterrupted();
        environment.assign(name_, Value{value}, line_, column_);
        bool shouldBreak = false;
        try {
            executeStatements(statements_, environment);
        } catch (const LoopControl& control) {
            shouldBreak = control.kind == LoopControlKind::Break;
        }
        if (shouldBreak) {
            break;
        }
    }
}

DoWhileStatement::DoWhileStatement(ExpressionPtr condition,
                                   StatementList statements)
    : condition_(std::move(condition)), statements_(std::move(statements)) {}

void DoWhileStatement::execute(Environment& environment) const {
    for (;;) {
        throwIfInterrupted();
        try {
            executeStatements(statements_, environment);
        } catch (const LoopControl& control) {
            if (control.kind == LoopControlKind::Break) {
                break;
            }
            // Continue/restart proceeds to the condition check.
        }
        if (condition_ != nullptr &&
            !isTruthy(condition_->evaluate(environment))) {
            break;
        }
    }
}

IterateStatement::IterateStatement(ExpressionPtr count, StatementList statements,
                                   int line, int column)
    : count_(std::move(count)), statements_(std::move(statements)),
      line_(line), column_(column) {}

SuperConstructorStatement::SuperConstructorStatement(
    std::string parentClass, std::vector<ExpressionPtr> arguments, int line,
    int column)
    : parentClass_(std::move(parentClass)),
      arguments_(std::move(arguments)), line_(line), column_(column) {}

void SuperConstructorStatement::execute(Environment& environment) const {
    runSuperConstructor(parentClass_, arguments_, environment, line_, column_);
}

void SuperConstructorStatement::optimizeChildren(OptimizationStats& stats) {
    for (auto& argument : arguments_) {
        argument = optimizeExpression(std::move(argument), stats);
    }
}

void IterateStatement::execute(Environment& environment) const {
    const Value countValue = count_->evaluate(environment);
    if (!std::holds_alternative<std::int64_t>(countValue)) {
        throw SourceError("iterate() count must be an integer", line_, column_);
    }
    const auto count = std::get<std::int64_t>(countValue);
    for (std::int64_t index = 0; index < count; ++index) {
        throwIfInterrupted();
        try {
            executeStatements(statements_, environment);
        } catch (const LoopControl& control) {
            if (control.kind == LoopControlKind::Break) {
                break;
            }
            // Continue/restart proceeds to the next fixed iteration.
        }
    }
}

ForeverStatement::ForeverStatement(StatementList statements, int line,
                                   int column)
    : statements_(std::move(statements)), line_(line), column_(column) {}

void ForeverStatement::execute(Environment& environment) const {
    if (!warned_ && !environment.foreverWarningSuppressed() &&
        !statementsContainBreak(statements_)) {
        warned_ = true;
        const std::string& message = Config::instance().get(
            "warning.forever_no_break",
            "forever() has no break; it will run until the process is "
            "stopped. Add break; or call suppressForeverWarning() in "
            "fn setup(){}.");
        std::cerr << "Warning: [" << displayCode(diagnosticCodeForMessage(message)) << "] "
                  << message << '\n';
    }
    for (;;) {
        throwIfInterrupted();
        bool shouldBreak = false;
        try {
            executeStatements(statements_, environment);
        } catch (const LoopControl& control) {
            shouldBreak = control.kind == LoopControlKind::Break;
        }
        if (shouldBreak) {
            return;
        }
        const double seconds = environment.foreverDelay();
        if (seconds > 0.0) {
            const auto deadline = std::chrono::steady_clock::now() +
                                  std::chrono::duration<double>(seconds);
            while (std::chrono::steady_clock::now() < deadline) {
                throwIfInterrupted();
                const std::chrono::duration<double> remaining =
                    deadline - std::chrono::steady_clock::now();
                std::this_thread::sleep_for(
                    std::min(std::chrono::duration<double>(0.05), remaining));
            }
        }
    }
}

bool statementsContainBreak(const StatementList& statements) {
    for (const auto& statement : statements) {
        const LoopControlStatement* control =
            dynamic_cast<const LoopControlStatement*>(statement.get());
        if (control != nullptr) {
            return true;
        }
        if (const auto* ifStatement =
                dynamic_cast<const IfStatement*>(statement.get())) {
            if (statementsContainBreak(ifStatement->thenStatements()) ||
                statementsContainBreak(ifStatement->elseStatements())) {
                return true;
            }
        }
        if (const auto* whileStatement =
                dynamic_cast<const WhileStatement*>(statement.get())) {
            if (statementsContainBreak(whileStatement->statements())) {
                return true;
            }
        }
        if (const auto* forStatement =
                dynamic_cast<const ForStatement*>(statement.get())) {
            if (statementsContainBreak(forStatement->statements())) {
                return true;
            }
        }
        if (const auto* rangeForStatement =
                dynamic_cast<const RangeForStatement*>(statement.get())) {
            if (statementsContainBreak(rangeForStatement->statements())) {
                return true;
            }
        }
        if (const auto* doWhileStatement =
                dynamic_cast<const DoWhileStatement*>(statement.get())) {
            if (statementsContainBreak(doWhileStatement->statements())) {
                return true;
            }
        }
        if (const auto* iterateStatement =
                dynamic_cast<const IterateStatement*>(statement.get())) {
            if (statementsContainBreak(iterateStatement->statements())) {
                return true;
            }
        }
        if (const auto* foreverStatement =
                dynamic_cast<const ForeverStatement*>(statement.get())) {
            if (statementsContainBreak(foreverStatement->statements())) {
                return true;
            }
        }
    }
    return false;
}

// --- AST optimization pass ---------------------------------------------------
//
// Runs once, after parsing and before execution, in interpreted and compiled
// runs alike. It must be semantics-preserving: a folded node computes exactly
// what the interpreter would have, and anything that could throw, warn, or
// otherwise behave differently is left alone so the runtime keeps the original
// behaviour at the original source location.

ExpressionPtr Expression::optimize(OptimizationStats&) { return nullptr; }

void Statement::optimizeChildren(OptimizationStats&) {}

bool Statement::rewrite(StatementList&, OptimizationStats&) { return false; }

namespace {

// A literal whose value is safe to fold into a replacement literal. UInt64 and
// container-like values are excluded: `applyUnary` mishandles UInt64, and
// caching a list/tuple/record/object/codeblock Value would alias one mutable
// object across evaluations or hold non-owning AST pointers.
bool foldableLiteral(const Expression* expression, Value& value) {
    const auto* literal = dynamic_cast<const LiteralExpression*>(expression);
    if (literal == nullptr) {
        return false;
    }
    if (std::holds_alternative<UInt64Value>(literal->value())) {
        return false;
    }
    value = literal->value();
    return true;
}

} // namespace

ExpressionPtr UnaryExpression::optimize(OptimizationStats& stats) {
    operand_ = optimizeExpression(std::move(operand_), stats);
    Value operand;
    if (!foldableLiteral(operand_.get(), operand)) {
        return nullptr;
    }
    // Deprecated spellings must reach the runtime so they still warn.
    if (deprecatedUnaryReplacement(operation_) != nullptr) {
        return nullptr;
    }
    // Negating INT64_MIN is signed overflow; leave it to the runtime.
    if (operation_ == "-") {
        if (const auto* integer = std::get_if<std::int64_t>(&operand)) {
            if (*integer == std::numeric_limits<std::int64_t>::min()) {
                return nullptr;
            }
        }
    }
    try {
        Value folded = applyUnary(operation_, operand, line_, column_);
        ++stats.constantFolds;
        return std::make_unique<LiteralExpression>(folded);
    } catch (const std::exception&) {
        // A literal-only operation that raises stays a runtime error; do not
        // fold it and do not count it.
        return nullptr;
    }
}

ExpressionPtr BinaryExpression::optimize(OptimizationStats& stats) {
    left_ = optimizeExpression(std::move(left_), stats);
    right_ = optimizeExpression(std::move(right_), stats);

    const bool isAnd = operation_ == "&&" || operation_ == "and";
    const bool isOr = operation_ == "||" || operation_ == "or";
    Value left;
    Value right;
    const bool leftLiteral = foldableLiteral(left_.get(), left);
    const bool rightLiteral = foldableLiteral(right_.get(), right);

    // When the left operand decides the result, the runtime never evaluates the
    // right side either, so dropping it is exact.
    if (isAnd && leftLiteral && !isTruthy(left)) {
        ++stats.shortCircuits;
        return std::make_unique<LiteralExpression>(false);
    }
    if (isOr && leftLiteral && isTruthy(left)) {
        ++stats.shortCircuits;
        return std::make_unique<LiteralExpression>(true);
    }
    if (isAnd || isOr) {
        // A non-deciding and/or returns isTruthy(right); both operands must be
        // literals for the fold to be free of side effects.
        if (leftLiteral && rightLiteral) {
            ++stats.constantFolds;
            return std::make_unique<LiteralExpression>(isTruthy(right));
        }
        return nullptr;
    }

    if (!leftLiteral || !rightLiteral) {
        return nullptr;
    }
    // Deprecated spellings must reach the runtime so they still warn.
    if (deprecatedBinaryReplacement(operation_) != nullptr) {
        return nullptr;
    }
    // Integer exponentiation can overflow (signed UB) or iterate for an
    // unbounded time; leave it to the runtime, which already defines it.
    if (operation_ == "**" && std::holds_alternative<std::int64_t>(left) &&
        std::holds_alternative<std::int64_t>(right)) {
        return nullptr;
    }
    try {
        Value folded = applyBinary(binOpFromString(operation_, line_, column_),
                                   left, right, line_, column_);
        ++stats.constantFolds;
        return std::make_unique<LiteralExpression>(folded);
    } catch (const std::exception&) {
        return nullptr;
    }
}

Value AwaitExpression::evaluate(Environment& environment) const {
    return awaitValue(expression_->evaluate(environment), line_, column_);
}

ExpressionPtr AwaitExpression::optimize(OptimizationStats& stats) {
    expression_ = optimizeExpression(std::move(expression_), stats);
    return nullptr;
}

ExpressionPtr CallExpression::optimize(OptimizationStats& stats) {
    for (auto& argument : arguments_) {
        argument = optimizeExpression(std::move(argument), stats);
    }
    for (auto& codeblock : codeblocks_) {
        optimizeStatementList(codeblock.body, stats);
    }
    return nullptr;
}

ExpressionPtr ListLiteralExpression::optimize(OptimizationStats& stats) {
    for (auto& element : elements_) {
        element = optimizeExpression(std::move(element), stats);
    }
    return nullptr;
}

ExpressionPtr TupleLiteralExpression::optimize(OptimizationStats& stats) {
    for (auto& element : elements_) {
        element = optimizeExpression(std::move(element), stats);
    }
    return nullptr;
}

ExpressionPtr TypeCoerceExpression::optimize(OptimizationStats& stats) {
    inner_ = optimizeExpression(std::move(inner_), stats);
    return nullptr;
}

ExpressionPtr DotAccessExpression::optimize(OptimizationStats& stats) {
    object_ = optimizeExpression(std::move(object_), stats);
    return nullptr;
}

ExpressionPtr MethodCallExpression::optimize(OptimizationStats& stats) {
    object_ = optimizeExpression(std::move(object_), stats);
    for (auto& argument : arguments_) {
        argument = optimizeExpression(std::move(argument), stats);
    }
    return nullptr;
}

ExpressionPtr NewExpression::optimize(OptimizationStats& stats) {
    for (auto& argument : arguments_) {
        argument = optimizeExpression(std::move(argument), stats);
    }
    return nullptr;
}

ExpressionPtr AddVarGroupExpression::optimize(OptimizationStats& stats) {
    target_ = optimizeExpression(std::move(target_), stats);
    value_ = optimizeExpression(std::move(value_), stats);
    return nullptr;
}

ExpressionPtr RemoveVarGroupExpression::optimize(OptimizationStats& stats) {
    target_ = optimizeExpression(std::move(target_), stats);
    return nullptr;
}

ExpressionPtr VarGroupLiteralExpression::optimize(OptimizationStats& stats) {
    for (auto& field : fields_) {
        field.value = optimizeExpression(std::move(field.value), stats);
    }
    return nullptr;
}

ExpressionPtr InterpStringExpression::optimize(OptimizationStats& stats) {
    for (auto& expression : expressions_) {
        expression = optimizeExpression(std::move(expression), stats);
    }
    return nullptr;
}

void DeclarationStatement::optimizeChildren(OptimizationStats& stats) {
    value_ = optimizeExpression(std::move(value_), stats);
}

void AssignmentStatement::optimizeChildren(OptimizationStats& stats) {
    value_ = optimizeExpression(std::move(value_), stats);
}

void DotAssignmentStatement::optimizeChildren(OptimizationStats& stats) {
    value_ = optimizeExpression(std::move(value_), stats);
}

void ReturnStatement::optimizeChildren(OptimizationStats& stats) {
    value_ = optimizeExpression(std::move(value_), stats);
}

void ExpressionStatement::optimizeChildren(OptimizationStats& stats) {
    expression_ = optimizeExpression(std::move(expression_), stats);
}

void IfStatement::optimizeChildren(OptimizationStats& stats) {
    condition_ = optimizeExpression(std::move(condition_), stats);
    optimizeStatementList(thenStatements_, stats);
    optimizeStatementList(elseStatements_, stats);
}

bool IfStatement::rewrite(StatementList& out, OptimizationStats& stats) {
    const auto* literal =
        dynamic_cast<const LiteralExpression*>(condition_.get());
    if (literal == nullptr) {
        return false;
    }
    ++stats.deadBranches;
    out = isTruthy(literal->value()) ? std::move(thenStatements_)
                                     : std::move(elseStatements_);
    return true;
}

void WhileStatement::optimizeChildren(OptimizationStats& stats) {
    condition_ = optimizeExpression(std::move(condition_), stats);
    optimizeStatementList(statements_, stats);
}

bool WhileStatement::rewrite(StatementList&, OptimizationStats& stats) {
    const auto* literal =
        dynamic_cast<const LiteralExpression*>(condition_.get());
    if (literal == nullptr || isTruthy(literal->value())) {
        return false;
    }
    ++stats.deadBranches;
    return true;
}

void ForStatement::optimizeChildren(OptimizationStats& stats) {
    if (initializer_) {
        initializer_->optimizeChildren(stats);
    }
    condition_ = optimizeExpression(std::move(condition_), stats);
    if (update_) {
        update_->optimizeChildren(stats);
    }
    optimizeStatementList(statements_, stats);
}

void RangeForStatement::optimizeChildren(OptimizationStats& stats) {
    start_ = optimizeExpression(std::move(start_), stats);
    end_ = optimizeExpression(std::move(end_), stats);
    if (step_) {
        step_ = optimizeExpression(std::move(step_), stats);
    }
    optimizeStatementList(statements_, stats);
}

void DoWhileStatement::optimizeChildren(OptimizationStats& stats) {
    condition_ = optimizeExpression(std::move(condition_), stats);
    optimizeStatementList(statements_, stats);
}

void IterateStatement::optimizeChildren(OptimizationStats& stats) {
    count_ = optimizeExpression(std::move(count_), stats);
    optimizeStatementList(statements_, stats);
}

bool IterateStatement::rewrite(StatementList&, OptimizationStats& stats) {
    const auto* literal = dynamic_cast<const LiteralExpression*>(count_.get());
    if (literal == nullptr) {
        return false;
    }
    const auto* count = std::get_if<std::int64_t>(&literal->value());
    if (count == nullptr || *count > 0) {
        return false;
    }
    ++stats.deadBranches;
    return true;
}

void ForeverStatement::optimizeChildren(OptimizationStats& stats) {
    optimizeStatementList(statements_, stats);
}

void SwitchStatement::optimizeChildren(OptimizationStats& stats) {
    value_ = optimizeExpression(std::move(value_), stats);
    for (auto& switchCase : cases_) {
        // Patterns bind identifiers when they match, so they are left intact.
        optimizeStatementList(switchCase.body, stats);
    }
}

void TryCatchStatement::optimizeChildren(OptimizationStats& stats) {
    optimizeStatementList(tryStatements_, stats);
    for (CatchClause& clause : catches_) {
        optimizeStatementList(clause.body, stats);
    }
    optimizeStatementList(finallyStatements_, stats);
}

void CodeblockDeclarationStatement::optimizeChildren(OptimizationStats& stats) {
    optimizeStatementList(body_, stats);
}

void ExecStatement::optimizeChildren(OptimizationStats& stats) {
    for (auto& argument : arguments_) {
        argument = optimizeExpression(std::move(argument), stats);
    }
    optimizeStatementList(body_, stats);
}

void FunctionDeclarationStatement::optimizeChildren(OptimizationStats& stats) {
    if (function_) {
        optimizeFunction(*function_, stats);
    }
}

// --- AST dump -----------------------------------------------------------------
//
// Renders the parsed program as a position-free, indented tree for `--ast`.
// The layout mirrors the Python reference's `_ast_lines`: a node prints its
// class name, then each field as `name:` one level deeper with the value two
// levels deeper, lists as `list[` ... `]`, and source positions are omitted.

namespace {

std::string reprString(const std::string& text) {
    std::string out = "'";
    for (char character : text) {
        switch (character) {
            case '\\': out += "\\\\"; break;
            case '\'': out += "\\'"; break;
            case '\n': out += "\\n"; break;
            case '\t': out += "\\t"; break;
            case '\r': out += "\\r"; break;
            default: out += character;
        }
    }
    out += "'";
    return out;
}

std::string astValueRepr(const Value& value) {
    if (std::holds_alternative<std::monostate>(value)) {
        return "none";
    }
    if (const auto* text = std::get_if<std::string>(&value)) {
        return reprString(*text);
    }
    if (const auto* character = std::get_if<CharValue>(&value)) {
        return reprString(character->text);
    }
    return valueToString(value);
}

void writeIndent(std::ostream& out, int indent) {
    out << std::string(static_cast<std::size_t>(indent), ' ');
}

void dumpScalarLine(std::ostream& out, int indent, const std::string& text) {
    writeIndent(out, indent);
    out << text << '\n';
}

void dumpString(std::ostream& out, int indent, const std::string& text) {
    dumpScalarLine(out, indent, reprString(text));
}

void dumpValueLine(std::ostream& out, int indent, const Value& value) {
    dumpScalarLine(out, indent, astValueRepr(value));
}

void dumpNode(std::ostream& out, int indent, const Expression* expression) {
    if (expression == nullptr) {
        dumpScalarLine(out, indent, "none");
        return;
    }
    expression->dump(out, indent);
}

void dumpNode(std::ostream& out, int indent, const Statement* statement) {
    if (statement == nullptr) {
        dumpScalarLine(out, indent, "none");
        return;
    }
    statement->dump(out, indent);
}

// Field label at nodeIndent+2; its value follows at nodeIndent+4.
void dumpFieldLabel(std::ostream& out, int nodeIndent, const char* name) {
    writeIndent(out, nodeIndent + 2);
    out << name << ":\n";
}

void dumpExprField(std::ostream& out, int nodeIndent, const char* name,
                   const Expression* expression) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpNode(out, nodeIndent + 4, expression);
}

void dumpStmtField(std::ostream& out, int nodeIndent, const char* name,
                   const Statement* statement) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpNode(out, nodeIndent + 4, statement);
}

void dumpStringField(std::ostream& out, int nodeIndent, const char* name,
                     const std::string& text) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpString(out, nodeIndent + 4, text);
}

void dumpValueField(std::ostream& out, int nodeIndent, const char* name,
                    const Value& value) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpValueLine(out, nodeIndent + 4, value);
}

void dumpBoolField(std::ostream& out, int nodeIndent, const char* name,
                   bool value) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpScalarLine(out, nodeIndent + 4, value ? "true" : "false");
}

void dumpExprList(std::ostream& out, int indent,
                  const std::vector<ExpressionPtr>& items) {
    if (items.empty()) {
        dumpScalarLine(out, indent, "list[]");
        return;
    }
    dumpScalarLine(out, indent, "list[");
    for (const auto& item : items) {
        dumpNode(out, indent + 2, item.get());
    }
    dumpScalarLine(out, indent, "]");
}

void dumpStmtList(std::ostream& out, int indent, const StatementList& items) {
    if (items.empty()) {
        dumpScalarLine(out, indent, "list[]");
        return;
    }
    dumpScalarLine(out, indent, "list[");
    for (const auto& item : items) {
        dumpNode(out, indent + 2, item.get());
    }
    dumpScalarLine(out, indent, "]");
}

void dumpStringList(std::ostream& out, int indent,
                    const std::vector<std::string>& items) {
    if (items.empty()) {
        dumpScalarLine(out, indent, "list[]");
        return;
    }
    dumpScalarLine(out, indent, "list[");
    for (const auto& item : items) {
        dumpString(out, indent + 2, item);
    }
    dumpScalarLine(out, indent, "]");
}

void dumpExprListField(std::ostream& out, int nodeIndent, const char* name,
                       const std::vector<ExpressionPtr>& items) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpExprList(out, nodeIndent + 4, items);
}

void dumpStmtListField(std::ostream& out, int nodeIndent, const char* name,
                       const StatementList& items) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpStmtList(out, nodeIndent + 4, items);
}

void dumpStringListField(std::ostream& out, int nodeIndent, const char* name,
                         const std::vector<std::string>& items) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpStringList(out, nodeIndent + 4, items);
}

void dumpParamPairs(std::ostream& out, int indent,
                    const std::vector<std::pair<std::string, std::string>>& params) {
    if (params.empty()) {
        dumpScalarLine(out, indent, "list[]");
        return;
    }
    dumpScalarLine(out, indent, "list[");
    for (const auto& param : params) {
        dumpScalarLine(out, indent + 2, "Parameter");
        dumpStringField(out, indent + 2, "type", param.first);
        dumpStringField(out, indent + 2, "name", param.second);
    }
    dumpScalarLine(out, indent, "]");
}

void dumpParamsField(std::ostream& out, int nodeIndent, const char* name,
                     const std::vector<std::pair<std::string, std::string>>& params) {
    dumpFieldLabel(out, nodeIndent, name);
    dumpParamPairs(out, nodeIndent + 4, params);
}

void dumpFunction(std::ostream& out, const Function& function, int indent) {
    dumpScalarLine(out, indent, "Function");
    dumpStringField(out, indent, "name", function.name);
    dumpFieldLabel(out, indent, "parameters");
    if (function.parameters.empty()) {
        dumpScalarLine(out, indent + 4, "list[]");
    } else {
        dumpScalarLine(out, indent + 4, "list[");
        for (const Parameter& parameter : function.parameters) {
            dumpScalarLine(out, indent + 6, "Parameter");
            dumpStringField(out, indent + 6, "type", parameter.type);
            dumpStringField(out, indent + 6, "name", parameter.name);
            if (parameter.infersGenericType) {
                dumpScalarLine(out, indent + 6, "infersGenericType true");
            }
            dumpExprField(out, indent + 6, "defaultValue",
                          parameter.defaultValue.get());
        }
        dumpScalarLine(out, indent + 4, "]");
    }
    dumpStringListField(out, indent, "codeblockParameters",
                        function.codeblockParameters);
    dumpStringField(out, indent, "returnType", function.returnType);
    dumpBoolField(out, indent, "isGlobal", function.isGlobal);
    dumpBoolField(out, indent, "isFileFunction", function.isFileFunction);
    dumpBoolField(out, indent, "isLambda", function.isLambda);
    dumpStmtListField(out, indent, "statements", function.statements);
}

} // namespace

void LiteralExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "LiteralExpression");
    dumpValueField(out, indent, "value", value_);
}

void VariableExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "VariableExpression");
    dumpStringField(out, indent, "name", name_);
}

ExistsExpression::ExistsExpression(std::string typeName, std::string name, int line, int column)
    : typeName_(std::move(typeName)), name_(std::move(name)), target_(nullptr), line_(line), column_(column) {}

ExistsExpression::ExistsExpression(ExpressionPtr target, int line, int column)
    : typeName_(), name_(), target_(std::move(target)), line_(line), column_(column) {}

Value ExistsExpression::evaluate(Environment& environment) const {
    if (target_) {
        try {
            Value value = target_->evaluate(environment);
            if (typeName_.empty()) return true;
            return typeMatches(typeName_, value);
        } catch (const SourceError& e) {
            const std::string msg = e.what();
            if (msg.find("has no field") != std::string::npos ||
                msg.find("out of bounds") != std::string::npos ||
                msg.find("unknown variable") != std::string::npos ||
                msg.find("does not exist") != std::string::npos ||
                msg.find("undefined") != std::string::npos) {
                return false;
            }
            throw;
        }
    }
    if (!environment.hasVariable(name_)) {
        return false;
    }
    if (typeName_.empty()) {
        return true;
    }
    const std::string error = environment.ownershipError(name_, "read");
    if (!error.empty()) {
        throw SourceError(error, line_, column_);
    }
    const Value value = environment.get(name_, line_, column_);
    return typeMatches(typeName_, value);
}

void ExistsExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "ExistsExpression");
    if (!typeName_.empty()) dumpStringField(out, indent, "type", typeName_);
    if (target_) dumpExprField(out, indent, "target", target_.get());
    else dumpStringField(out, indent, "name", name_);
}

void UnaryExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "UnaryExpression");
    dumpStringField(out, indent, "operation", operation_);
    dumpExprField(out, indent, "operand", operand_.get());
}

void AwaitExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "AwaitExpression");
    dumpExprField(out, indent, "expression", expression_.get());
}

void BinaryExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "BinaryExpression");
    dumpStringField(out, indent, "operation", operation_);
    dumpExprField(out, indent, "left", left_.get());
    dumpExprField(out, indent, "right", right_.get());
}

void CallExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "CallExpression");
    dumpStringField(out, indent, "name", name_);
    dumpExprListField(out, indent, "arguments", arguments_);
    dumpFieldLabel(out, indent, "codeblocks");
    if (codeblocks_.empty()) {
        dumpScalarLine(out, indent + 4, "list[]");
    } else {
        dumpScalarLine(out, indent + 4, "list[");
        for (const CodeblockArgument& codeblock : codeblocks_) {
            dumpScalarLine(out, indent + 6, "CodeblockArgument");
            dumpStringField(out, indent + 6, "name", codeblock.name);
            dumpStmtListField(out, indent + 6, "body", codeblock.body);
        }
        dumpScalarLine(out, indent + 4, "]");
    }
}

void ListLiteralExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "ListLiteralExpression");
    dumpExprListField(out, indent, "elements", elements_);
}

void TupleLiteralExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "TupleLiteralExpression");
    dumpExprListField(out, indent, "elements", elements_);
}

void TypeCoerceExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "TypeCoerceExpression");
    dumpExprField(out, indent, "inner", inner_.get());
    dumpStringField(out, indent, "type", type_);
}

void DotAccessExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "DotAccessExpression");
    dumpExprField(out, indent, "object", object_.get());
    dumpStringField(out, indent, "field", field_);
}

void MethodCallExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "MethodCallExpression");
    dumpExprField(out, indent, "receiver", object_.get());
    dumpStringField(out, indent, "method", method_);
    dumpExprListField(out, indent, "arguments", arguments_);
}

void NewExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "NewExpression");
    dumpStringField(out, indent, "typeName", typeName_);
    dumpExprListField(out, indent, "arguments", arguments_);
}

void AddVarGroupExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "AddVarGroupExpression");
    dumpExprField(out, indent, "target", target_.get());
    dumpStringField(out, indent, "type", type_);
    dumpStringField(out, indent, "field", field_);
    dumpExprField(out, indent, "value", value_.get());
}

void RemoveVarGroupExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "RemoveVarGroupExpression");
    dumpExprField(out, indent, "target", target_.get());
    dumpStringField(out, indent, "field", field_);
}

void VarGroupLiteralExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "VarGroupLiteralExpression");
    dumpFieldLabel(out, indent, "fields");
    if (fields_.empty()) {
        dumpScalarLine(out, indent + 4, "list[]");
        return;
    }
    dumpScalarLine(out, indent + 4, "list[");
    for (const VarGroupFieldInit& field : fields_) {
        dumpScalarLine(out, indent + 6, "VarGroupFieldInit");
        dumpStringField(out, indent + 6, "type", field.type);
        dumpStringField(out, indent + 6, "name", field.name);
        dumpBoolField(out, indent + 6, "constant", field.constant);
        dumpExprField(out, indent + 6, "value", field.value.get());
    }
    dumpScalarLine(out, indent + 4, "]");
}

void InterpStringExpression::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "InterpStringExpression");
    dumpStringListField(out, indent, "literals", literals_);
    dumpExprListField(out, indent, "expressions", expressions_);
}

void DeclarationStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "DeclarationStatement");
    dumpStringField(out, indent, "type", type_);
    dumpStringField(out, indent, "name", name_);
    dumpBoolField(out, indent, "constant", constant_);
    dumpExprField(out, indent, "value", value_.get());
}

void SharedDeclarationStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "SharedDeclarationStatement");
    dumpStringField(out, indent, "type", type_);
    dumpStringField(out, indent, "name", name_);
    dumpStringField(out, indent, "source", source_);
}

void AssignmentStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "AssignmentStatement");
    dumpStringField(out, indent, "name", name_);
    dumpExprField(out, indent, "value", value_.get());
}

void DotAssignmentStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "DotAssignmentStatement");
    dumpStringListField(out, indent, "path", path_);
    dumpStringField(out, indent, "type", type_);
    dumpExprField(out, indent, "value", value_.get());
}

void SwitchStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "SwitchStatement");
    dumpExprField(out, indent, "value", value_.get());
    dumpFieldLabel(out, indent, "cases");
    if (cases_.empty()) {
        dumpScalarLine(out, indent + 4, "list[]");
        return;
    }
    dumpScalarLine(out, indent + 4, "list[");
    for (const SwitchCase& switchCase : cases_) {
        dumpScalarLine(out, indent + 6, "SwitchCase");
        dumpExprField(out, indent + 6, "pattern", switchCase.pattern.get());
        dumpStmtListField(out, indent + 6, "body", switchCase.body);
    }
    dumpScalarLine(out, indent + 4, "]");
}

void TryCatchStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "TryCatchStatement");
    dumpStmtListField(out, indent, "try", tryStatements_);
    dumpFieldLabel(out, indent, "catches");
    dumpScalarLine(out, indent + 4, "list[");
    for (const CatchClause& clause : catches_) {
        dumpScalarLine(out, indent + 6, "CatchClause");
        dumpStringField(out, indent + 6, "errorCode", clause.errorCode);
        dumpStringField(out, indent + 6, "catchName", clause.catchName);
        dumpStmtListField(out, indent + 6, "body", clause.body);
    }
    dumpScalarLine(out, indent + 4, "]");
    if (hasFinally_) {
        dumpStmtListField(out, indent, "finally", finallyStatements_);
    }
}

void ReturnStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "ReturnStatement");
    dumpExprField(out, indent, "value", value_.get());
}

void SuperConstructorStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "SuperConstructorStatement");
    dumpStringField(out, indent, "parentClass", parentClass_);
    dumpExprListField(out, indent, "arguments", arguments_);
}

void CodeblockDeclarationStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "CodeblockDeclarationStatement");
    dumpStringField(out, indent, "name", name_);
    dumpParamsField(out, indent, "parameters", params_);
    dumpStmtListField(out, indent, "body", body_);
}

void ExecStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "ExecStatement");
    dumpExprListField(out, indent, "arguments", arguments_);
    dumpStringField(out, indent, "blockName", blockName_);
    dumpParamsField(out, indent, "parameters", params_);
    dumpStmtListField(out, indent, "body", body_);
}

void FunctionDeclarationStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "FunctionDeclarationStatement");
    dumpFieldLabel(out, indent, "function");
    if (function_ == nullptr) {
        dumpScalarLine(out, indent + 4, "none");
        return;
    }
    dumpFunction(out, *function_, indent + 4);
}

void LoopControlStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "LoopControlStatement");
    dumpStringField(out, indent, "kind",
                    kind_ == LoopControlKind::Break ? "break" : "continue");
}

void ExpressionStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "ExpressionStatement");
    dumpExprField(out, indent, "expression", expression_.get());
}

void ImportStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "ImportStatement");
    dumpStringField(out, indent, "path", path_);
    dumpStringField(out, indent, "alias", alias_);
}

void IfStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "IfStatement");
    dumpExprField(out, indent, "condition", condition_.get());
    dumpBoolField(out, indent, "hasElse", hasElse_);
    dumpStmtListField(out, indent, "then", thenStatements_);
    dumpStmtListField(out, indent, "else", elseStatements_);
}

void WhileStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "WhileStatement");
    dumpExprField(out, indent, "condition", condition_.get());
    dumpStmtListField(out, indent, "body", statements_);
}

void ForStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "ForStatement");
    dumpStmtField(out, indent, "initializer", initializer_.get());
    dumpExprField(out, indent, "condition", condition_.get());
    dumpStmtField(out, indent, "update", update_.get());
    dumpStmtListField(out, indent, "body", statements_);
}

void RangeForStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "RangeForStatement");
    dumpExprField(out, indent, "start", start_.get());
    dumpExprField(out, indent, "end", end_.get());
    if (step_ != nullptr) {
        dumpExprField(out, indent, "step", step_.get());
    }
    dumpStmtListField(out, indent, "body", statements_);
}

void DoWhileStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "DoWhileStatement");
    dumpExprField(out, indent, "condition", condition_.get());
    dumpStmtListField(out, indent, "body", statements_);
}

void IterateStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "IterateStatement");
    dumpExprField(out, indent, "count", count_.get());
    dumpStmtListField(out, indent, "body", statements_);
}

void ForeverStatement::dump(std::ostream& out, int indent) const {
    dumpScalarLine(out, indent, "ForeverStatement");
    dumpStmtListField(out, indent, "body", statements_);
}

void dumpProgram(std::ostream& out, const std::vector<const Function*>& functions) {
    dumpScalarLine(out, 0, "Program");
    dumpFieldLabel(out, 0, "functions");
    if (functions.empty()) {
        dumpScalarLine(out, 4, "list[]");
        return;
    }
    dumpScalarLine(out, 4, "list[");
    for (const Function* function : functions) {
        dumpFunction(out, *function, 6);
    }
    dumpScalarLine(out, 4, "]");
}

} // namespace lynxer
