PYTHON   ?= $(shell command -v python3 2>/dev/null || command -v python 2>/dev/null || echo python3)

# A bare `make` shows the help instead of building whichever file rule
# happens to be declared first (a single stdlib .so).
.DEFAULT_GOAL := help

# --- Lynxer: the standalone C++ implementation -----------------------------
# Every path is repo-root relative.
LYNXER_DIR := lynxer
LYNXER_TARGET := $(LYNXER_DIR)/lynxer
LYNXER_SOURCES := $(addprefix $(LYNXER_DIR)/,main.cpp shell.cpp lexer.cpp runtime.cpp types.cpp builtins.cpp ops.cpp ast.cpp optimizer.cpp formatter.cpp parser.cpp lint.cpp debugger.cpp config.cpp bundle.cpp compiler_ir.cpp compiler_opt.cpp compiler_elf.cpp compiler_codegen_x86_64.cpp compiler_codegen_aarch64.cpp compiler_codegen_win_x86_64.cpp compiler_codegen_win_aarch64.cpp compiler_pipeline.cpp interrupt.cpp native_value.cpp exports.cpp embed.cpp tool_abi.cpp platform.cpp winapi.cpp poll_win.cpp iocp.cpp)
LYNXER_OBJECTS := $(LYNXER_SOURCES:.cpp=.o)
LYNXER_OBJECTS_ARM64 := $(LYNXER_SOURCES:.cpp=.o-arm64)
LYNXER_HEADERS := $(wildcard $(LYNXER_DIR)/*.hpp)
LYNXER_CXX ?= c++

# --- Host platform -----------------------------------------------------------
# `OS` is `Windows_NT` on Windows and normally unset elsewhere, which is not
# enough on its own to know the host. Detect it once and key every platform
# decision off `LYNXER_HOST_OS` / `LYNXER_ON_*` rather than guessing.
ifeq ($(OS),Windows_NT)
LYNXER_HOST_OS := windows
else
LYNXER_HOST_OS := $(shell uname -s 2>/dev/null)
ifeq ($(strip $(LYNXER_HOST_OS)),)
LYNXER_HOST_OS := unknown
endif
# MSYS2/Git and Cygwin set `OS` only sometimes; their `uname` names them.
ifneq ($(filter MINGW% MSYS% CYGWIN%,$(LYNXER_HOST_OS)),)
LYNXER_HOST_OS := windows
endif
endif
LYNXER_ON_WINDOWS := $(if $(filter windows,$(LYNXER_HOST_OS)),1,)
LYNXER_ON_MACOS := $(if $(filter Darwin macos,$(LYNXER_HOST_OS)),1,)

# The interpreter is `lynxer` on POSIX and `lynxer.exe` on Windows. MinGW appends
# `.exe` on its own, so name it explicitly to keep make's prerequisites and
# `$(CLYX)` pointing at the file that actually exists.
LYNXER_TARGET := $(LYNXER_DIR)/lynxer$(if $(LYNXER_ON_WINDOWS),.exe,)

# Platform compile flags and link libraries.
#
# -fPIC, not -fPIE: the same objects are linked into the PIE interpreter and
# into the shared embedding runtime. `-ftls-model=global-dynamic`
# keeps the thread_local state (error buffers, native callbacks) valid in a
# shared object, where the default local-exec model is rejected by the linker.
# Neither flag applies on Windows, where MinGW builds a PE DLL.
#
# `-ldl` exists on Linux and the BSDs but not on macOS (`dlopen` lives in
# libSystem) or Windows, so it is added only off macOS.
ifeq ($(LYNXER_ON_WINDOWS),1)
LYNXER_PLATFORM_FLAGS :=
LYNXER_PLATFORM_LIBS := -lpthread -lm -lpsapi -lshell32 -lole32 -luuid -ladvapi32 -luser32 -lws2_32
LYNXER_MODULE_LDFLAGS := -lpsapi -Wl,--export-all-symbols
LYNXER_BUILD_SHARED := 1
else
LYNXER_PLATFORM_FLAGS := -fPIC -ftls-model=global-dynamic
ifeq ($(LYNXER_ON_MACOS),1)
LYNXER_PLATFORM_LIBS := -lpthread -lm -lffi
# macOS needs a separate install-name/export-list implementation.
LYNXER_BUILD_SHARED := 0
else
LYNXER_PLATFORM_LIBS := -lpthread -ldl -lm -lffi
LYNXER_BUILD_SHARED := 1
endif
endif

# Distributable x86-64 binaries must run on any x86-64 CPU. Some build hosts
# default to a higher x86-64 ISA level (GCC emitting AVX2, glibc's startup
# objects requiring v3), which makes glibc refuse to load the interpreter on
# older CPUs with "CPU ISA level is lower than required". Release builds opt in
# with LYNXER_BASELINE_ISA=1 so every object is compiled for the baseline ISA.
ifeq ($(LYNXER_BASELINE_ISA),1)
LYNXER_ISA_CXXFLAGS := -march=x86-64
LYNXER_ISA_RUSTFLAGS := -C target-cpu=x86-64
else
LYNXER_ISA_CXXFLAGS :=
LYNXER_ISA_RUSTFLAGS :=
endif

# --- Link-time / size optimisation -----------------------------------------
# Section splitting lets the linker drop unreferenced functions and data from
# the interpreter (the IDE removal alone deleted ~3000 lines of code). It is
# safe for the shared libraries too: their exported symbols are pinned by a
# version script / DEF file, so GC cannot remove the ABI surface.
#
# LTO is opt-in: it must be applied consistently to compilation and linking,
# and mixing it into the cdylib/shared-module builds would change their ABI
# behaviour. `make buildLynxer LYNXER_LTO=1` enables it for the executable.
LYNXER_LTO ?=
ifeq ($(LYNXER_LTO),1)
LYNXER_LTO_CXXFLAGS := -flto
LYNXER_LTO_LDFLAGS := -flto
else
LYNXER_LTO_CXXFLAGS :=
LYNXER_LTO_LDFLAGS :=
endif

LYNXER_CXXFLAGS ?= -std=c++17 -O2 -DNDEBUG -ffunction-sections -fdata-sections $(LYNXER_LTO_CXXFLAGS) -Wall -Wextra -pedantic $(LYNXER_PLATFORM_FLAGS) $(LYNXER_ISA_CXXFLAGS)

# Debug build (`make debugLynxer`): -O0 -g with asserts on (no -DNDEBUG, no
# LTO/gc-sections). Objects live under lynxer/build/debug/ so a debug build
# never reuses or overwrites the release objects. The linked Rust staticlibs
# remain the release archives, so only the C++ side carries debug symbols.
LYNXER_DEBUG_DIR := $(LYNXER_DIR)/build/debug
LYNXER_DEBUG_TARGET := $(LYNXER_DEBUG_DIR)/lynxer$(if $(LYNXER_ON_WINDOWS),.exe,)
LYNXER_DEBUG_OBJECTS := $(patsubst $(LYNXER_DIR)/%.cpp,$(LYNXER_DEBUG_DIR)/%.o,$(LYNXER_SOURCES))
LYNXER_DEBUG_CXXFLAGS := -std=c++17 -O0 -g -Wall -Wextra -pedantic $(LYNXER_PLATFORM_FLAGS) $(LYNXER_ISA_CXXFLAGS)
# The interpreter is a standalone product; drop unused sections at link time.
LYNXER_EXE_LDFLAGS ?= -Wl,--gc-sections $(LYNXER_LTO_LDFLAGS)
LYNXER_MODULE_LDFLAGS ?=

# Modules a Windows build must skip because they have no Windows backend yet.
# `sys` is built on Linux system calls; the other portable modules have Win32
# paths in `subprocess.hpp` or their own backends.
ifeq ($(LYNXER_ON_WINDOWS),1)
LYNXER_WINDOWS_SKIP_MODULES := sys
else
LYNXER_WINDOWS_SKIP_MODULES :=
endif

# Native (C++) stdlib modules: every lynxer/stdlib/<name>.cpp -> <name>.so.
LYNXER_ALL_NATIVE_SOURCES := $(wildcard $(LYNXER_DIR)/stdlib/*.cpp)
LYNXER_NATIVE_SOURCES := $(filter-out $(addprefix $(LYNXER_DIR)/stdlib/,$(addsuffix .cpp,$(LYNXER_WINDOWS_SKIP_MODULES))),$(LYNXER_ALL_NATIVE_SOURCES))
# Modules whose backend is Windows-only. They are filtered out on every other
# host so a Linux/macOS build does not try to compile Win32 headers.
LYNXER_WINDOWS_ONLY_MODULES := winreg winpipe
ifneq ($(LYNXER_ON_WINDOWS),1)
LYNXER_NATIVE_SOURCES := $(filter-out $(addprefix $(LYNXER_DIR)/stdlib/,$(addsuffix .cpp,$(LYNXER_WINDOWS_ONLY_MODULES))),$(LYNXER_NATIVE_SOURCES))
endif
LYNXER_NATIVE_MODULES := $(LYNXER_NATIVE_SOURCES:.cpp=.so)

$(LYNXER_DIR)/stdlib/winapi_native.so: $(LYNXER_DIR)/stdlib/winapi_native.cpp $(LYNXER_DIR)/winapi.cpp $(LYNXER_DIR)/winapi.hpp $(LYNXER_DIR)/runtime.hpp $(LYNXER_DIR)/ffi_abi.h
	$(LYNXER_CXX) -std=c++17 -O2 -Wall -Wextra -pedantic $(if $(LYNXER_ON_WINDOWS),,-fPIC) -shared $< -o $@ $(LYNXER_MODULE_LDFLAGS) $(if $(LYNXER_ON_WINDOWS),$(LYNXER_PLATFORM_LIBS),)

# Rust backends: self-contained cdylibs that the interpreter dlopens directly.
LYNXER_RUST_DIR := $(LYNXER_DIR)/rust
LYNXER_RUST_TARGET_DIR := $(LYNXER_DIR)/build/rust
# Cargo names a `cdylib` `lib<name>.so` on Linux and the BSDs, `lib<name>.dylib`
# on macOS, and `<name>.dll` (no `lib` prefix) on Windows.
ifeq ($(LYNXER_ON_WINDOWS),1)
LYNXER_CDYLIB_PREFIX :=
LYNXER_CDYLIB_SUFFIX := .dll
else ifeq ($(LYNXER_ON_MACOS),1)
LYNXER_CDYLIB_PREFIX := lib
LYNXER_CDYLIB_SUFFIX := .dylib
else
LYNXER_CDYLIB_PREFIX := lib
LYNXER_CDYLIB_SUFFIX := .so
endif
LYNXER_RUST_MANIFEST := $(LYNXER_RUST_DIR)/Cargo.toml
LYNXER_RUST_SOURCES := $(wildcard $(LYNXER_RUST_DIR)/*/src/*.rs) \
                        $(wildcard $(LYNXER_RUST_DIR)/*/Cargo.toml) \
                        $(LYNXER_RUST_MANIFEST) $(LYNXER_RUST_DIR)/Cargo.lock
LYNXER_RUST_MODULE_NAMES := email encoding crypto compress game graphics html image ini json lua markdown network numutils pdf raylib re regex server sound sqldb text toml tui uuid watch xml yaml

LYNXER_RUST_MODULES := $(LYNXER_RUST_MODULE_NAMES:%=$(LYNXER_DIR)/stdlib/%.so)

# One cargo invocation builds the 27 backends that share the lynxer_stdlib
# package. `json` is a second invocation because it is the only module that
# enables serde_json/preserve_order, and Cargo unifies dependency features
# across every target in a package (see rust/Cargo.toml). The stamp is the
# single prerequisite of the per-module copy rules below.
LYNXER_RUST_STDLIB_STAMP := $(LYNXER_RUST_TARGET_DIR)/release/lynxer_stdlib.stamp

# The native-call engine is not a stdlib module: it is a Rust staticlib linked
# directly into the interpreter, and cargo is required to build it.
LYNXER_FFI_ABI_HEADER := $(LYNXER_DIR)/ffi_abi.h
LYNXER_FFI_STATICLIB := $(LYNXER_RUST_TARGET_DIR)/release/liblynxer_ffi.a
LYNXER_OPTIMIZER_STATICLIB := $(LYNXER_RUST_TARGET_DIR)/release/liblynxer_optimizer.a
LYNXER_CONFIG_STATICLIB := $(LYNXER_RUST_TARGET_DIR)/release/liblynxer_config.a
LYNXER_LEXER_STATICLIB := $(LYNXER_RUST_TARGET_DIR)/release/liblynxer_lexer.a
# `rustc --print native-static-libs` records the native libraries the staticlib
# needs at the final link: Windows system DLL imports (ntdll, ws2_32, userenv,
# ...) and the C runtime. A Rust staticlib does not carry its dependencies'
# link directives, so the C++ link has to add them; capturing the exact list
# here keeps that correct on every platform. The vendored libffi objects are
# already inside the archive on Windows.
LYNXER_FFI_BUILD_LOG := $(LYNXER_RUST_TARGET_DIR)/release/lynxer_ffi-build.log
LYNXER_FFI_NATIVE_LIBS := $(LYNXER_RUST_TARGET_DIR)/release/lynxer_ffi.native-libs
LYNXER_RUSTC ?= rustc
# A Rust `staticlib` does not carry its dependencies' link directives. On Windows
# the archive needs the system DLL import libraries (`ntdll`, `ws2_32`,
# `userenv`, ...) that nothing else supplies, so add what
# `rustc --print native-static-libs` reported. On POSIX the C++ driver and
# `LYNXER_PLATFORM_LIBS` already cover it, and naming `-lc` fails on hosts with
# no `libc.so` development symlink, so the captured list is not used there.
# Recursive (`=`) so the `cat` runs when the link recipe expands, after the
# archive and its `.native-libs` file have been built.
ifeq ($(LYNXER_ON_WINDOWS),1)
# Rust's Windows GNU toolchains keep import libraries such as
# `libsynchronization.a` in the target's `lib/self-contained` directory. They
# are available to Rust's own linker but not necessarily on MinGW GCC's search
# path when it links this staticlib. MSYS2 also installs the CRT import library
# in its active prefix, so add both library directories explicitly.
LYNXER_FFI_RUST_LIBDIR = $(shell cygpath -u "$$($(LYNXER_RUSTC) --print target-libdir 2>/dev/null)" 2>/dev/null)
LYNXER_FFI_MINGW_LIBDIR = $(shell cygpath -u "$$MINGW_PREFIX" 2>/dev/null)
LYNXER_FFI_NATIVE_LIBS_LIST = $(shell cat $(LYNXER_FFI_NATIVE_LIBS) 2>/dev/null)
LYNXER_FFI_LINK_LIBS = $(if $(LYNXER_FFI_MINGW_LIBDIR),-L"$(LYNXER_FFI_MINGW_LIBDIR)/lib" $(if $(LYNXER_FFI_RUST_LIBDIR),-L"$(LYNXER_FFI_RUST_LIBDIR)/self-contained",) $(filter-out -lsynchronization,$(LYNXER_FFI_NATIVE_LIBS_LIST)) "$(LYNXER_FFI_MINGW_LIBDIR)/lib/libsynchronization.a",$(LYNXER_FFI_NATIVE_LIBS_LIST))
else
LYNXER_FFI_LINK_LIBS =
endif

# The embedding runtime and its public C header. On Windows MinGW's import
# library is linked by emitted DLLs; POSIX uses the shared object directly.
ifeq ($(LYNXER_ON_WINDOWS),1)
LYNXER_SHARED := $(LYNXER_DIR)/lynxer.dll
LYNXER_SHARED_IMPORT := $(LYNXER_DIR)/lynxer.dll.a
LYNXER_SHARED_EXPORTS := $(LYNXER_DIR)/liblynxer.def
else
LYNXER_SHARED := $(LYNXER_DIR)/liblynxer.so
LYNXER_SHARED_IMPORT := $(LYNXER_SHARED)
LYNXER_SHARED_EXPORTS := $(LYNXER_DIR)/liblynxer.map
endif
ifeq ($(LYNXER_BUILD_SHARED),1)
LYNXER_SHARED_BUILT := $(LYNXER_SHARED)
ifeq ($(LYNXER_ON_WINDOWS),1)
LYNXER_SHARED_BUILT += $(LYNXER_SHARED_IMPORT)
LYNXER_EMIT_TEST :=
else
LYNXER_EMIT_TEST := testLynxerEmit
endif
else
LYNXER_SHARED_BUILT :=
LYNXER_EMIT_TEST :=
endif
LYNXER_SHARED_OBJECTS := $(filter-out $(LYNXER_DIR)/main.o,$(LYNXER_OBJECTS))
LYNXER_PUBLIC_HEADERS := $(LYNXER_DIR)/lynxer.h $(LYNXER_DIR)/tool_abi.h $(LYNXER_FFI_ABI_HEADER)

# The Rust toolchain is required, not optional: every Rust backend is built by
# cargo, and the interpreter links the Rust native-call engine. A missing
# toolchain or a failed `cargo build` is a hard error -- Lynxer always builds
# complete, never a subset of itself.
LYNXER_CARGO ?= cargo

# --- Wynxer: the separate web language (Rust crate in wynxer/) --------------
WYNXER_DIR := wynxer
WYNXER_CARGO ?= $(LYNXER_CARGO)
RUST_LYNXER_DIR := lynxer-rs
RUST_LYNXER_MANIFEST := $(RUST_LYNXER_DIR)/Cargo.toml
RUST_LYNXER_TARGET ?=
RUST_LYNXER_TARGET_FLAG := $(if $(RUST_LYNXER_TARGET),--target $(RUST_LYNXER_TARGET),)
RUST_LYNXER_BIN := $(RUST_LYNXER_DIR)/target/$(if $(RUST_LYNXER_TARGET),$(RUST_LYNXER_TARGET)/,)release/lynxer-rs$(if $(LYNXER_ON_WINDOWS),.exe,)
RUST_LYNXER_DEBUG_BIN := $(RUST_LYNXER_DIR)/target/$(if $(RUST_LYNXER_TARGET),$(RUST_LYNXER_TARGET)/,)debug/lynxer-rs$(if $(LYNXER_ON_WINDOWS),.exe,)
RUST_LYNXER_CARGO ?= $(LYNXER_CARGO)
WYNXER_TARGET_DIR := $(WYNXER_DIR)/target
WYNXER_BIN := $(WYNXER_TARGET_DIR)/release/wynxer$(if $(LYNXER_ON_WINDOWS),.exe,)
WYNXER_DEBUG_BIN := $(WYNXER_TARGET_DIR)/debug/wynxer$(if $(LYNXER_ON_WINDOWS),.exe,)

# --- Bobcat: the unified terminal + GUI IDE (bobcat/) -----------------------
BOBCAT_DIR := bobcat
BOBCAT_MANIFEST := $(BOBCAT_DIR)/Cargo.toml
BOBCAT_BIN := $(BOBCAT_DIR)/target/release/bobcat$(if $(LYNXER_ON_WINDOWS),.exe,)
BOBCAT_DEBUG_BIN := $(BOBCAT_DIR)/target/debug/bobcat$(if $(LYNXER_ON_WINDOWS),.exe,)

# Every stdlib backend, C++ and Rust. Nothing here is conditional.
LYNXER_NATIVE_BUILT := $(LYNXER_NATIVE_MODULES) $(LYNXER_RUST_MODULES)

# Lynxer suite fixtures and static contract check.
LYNXER_CONTRACT_CHECK := $(LYNXER_DIR)/scripts/check_module_contracts.py
LYNXER_CONDITION_FIXTURE := $(LYNXER_DIR)/examples/conditions.lynx
LYNXER_LOOP_FIXTURE := $(LYNXER_DIR)/examples/loops.lynx
LYNXER_ERROR_FIXTURE := $(LYNXER_DIR)/examples/control_flow_error.lynx
LYNXER_COMMENT_FIXTURE := $(LYNXER_DIR)/examples/comments.lynx
LYNXER_ENTRY_POINT_ERROR_FIXTURE := $(LYNXER_DIR)/examples/missing_main.lynx
# A run-time failure raised inside an imported module: the diagnostic must name
# the module file, not the importing program.
LYNXER_MODULE_ERROR_FIXTURE := $(LYNXER_DIR)/examples/module_error.lynx
LYNXER_MODULE_ERROR_LIB := $(LYNXER_DIR)/examples/module_error_lib.lynx
LYNXER_INPUTLN_FIXTURE := $(LYNXER_DIR)/examples/inputln.lynx
LYNXER_MILESTONE4_FIXTURE := $(LYNXER_DIR)/examples/milestone4.lynx
LYNXER_MILESTONE4_PATTERN_FIXTURE := $(LYNXER_DIR)/examples/milestone4_patterns.lynx
LYNXER_MILESTONE5_FIXTURE := $(LYNXER_DIR)/examples/milestone5.lynx
LYNXER_MILESTONE5_CODEBLOCK_FIXTURE := $(LYNXER_DIR)/examples/milestone5_codeblocks.lynx
LYNXER_SUPER_FIXTURE := $(LYNXER_DIR)/examples/super_constructors.lynx
LYNXER_TEMPLATE_FIXTURE := $(LYNXER_DIR)/examples/templates.lynx
LYNXER_FUNCTION_VALUE_FIXTURE := $(LYNXER_DIR)/examples/function_values.lynx
LYNXER_TRY_FINALLY_FIXTURE := $(LYNXER_DIR)/examples/try_finally.lynx
LYNXER_CATCH_ERROR_CODE_FIXTURE := $(LYNXER_DIR)/examples/catch_error_code.lynx
LYNXER_FUNCTION_DEPRECATIONS_FIXTURE := $(LYNXER_DIR)/examples/function_deprecations.lynx
LYNXER_CLASS_TEMPLATE_DEPRECATIONS_FIXTURE := $(LYNXER_DIR)/examples/class_template_deprecations.lynx
LYNXER_LINT_FIXTURE := $(LYNXER_DIR)/examples/lint_static.lynx
LYNXER_DEBUGGER_FIXTURE := $(LYNXER_DIR)/examples/debugger.lynx
LYNXER_DEBUGGER_TEST := $(LYNXER_DIR)/scripts/test_debugger.py
LYNXER_LSP_TEST := $(LYNXER_DIR)/scripts/test_lsp.py
LYNXER_MILESTONE6_FIXTURE := $(LYNXER_DIR)/examples/milestone6_module.lynx
LYNXER_MILESTONE6_MATH_FIXTURE := $(LYNXER_DIR)/examples/milestone6_math_native.lynx
# A module imported by a path with a directory component, resolved relative to
# the importing program's own directory: import("testPath/example.lynx").
LYNXER_PATH_IMPORT_FIXTURE := $(LYNXER_DIR)/examples/testPathImport.lynx
LYNXER_MACRO_FIXTURE := $(LYNXER_DIR)/examples/macros.lynx
LYNXER_NATIVE_STDLIB_FIXTURE := $(LYNXER_DIR)/examples/native_stdlibs.lynx
# The program's own command line (sys.argv). Run with extra arguments so the
# fixture can assert the script path is entry 0 and the rest follow it.
LYNXER_PROGRAM_ARGS_FIXTURE := $(LYNXER_DIR)/examples/program_args.lynx
LYNXER_SIGNATURE_SOURCE := $(LYNXER_DIR)/examples/native_signatures.cpp
LYNXER_SIGNATURE_MODULE := $(LYNXER_DIR)/examples/native_signatures.so
LYNXER_SIGNATURE_FIXTURE := $(LYNXER_DIR)/examples/native_signatures.lynx
# Every lynxer/examples/stdlib_<name>.lynx must ship a sibling .expected file.
# The sound fixture runs with a null output device (`LYNXER_SOUND_NULL=1`):
# loading, duration, handle bookkeeping and every error path are device
# independent, so headless CI hosts exercise the same expected output as a box
# with a real ALSA card.
LYNXER_SOUND_FIXTURE := $(LYNXER_DIR)/examples/stdlib_sound.lynx
# The server TLS fixture completes a real handshake, so it needs `curl`. The
# certificates are checked in under `examples/assets`, so `openssl` is not
# required. When curl is missing the fixture is skipped and says so.
HAVE_TLS_TOOLS := $(if $(shell command -v curl 2>/dev/null),1,)
LYNXER_SERVER_TLS_FIXTURE := $(LYNXER_DIR)/examples/stdlib_server_tls.lynx
LYNXER_GUI_FIXTURES := $(LYNXER_DIR)/examples/gui_graphics_window.lynx \
	$(LYNXER_DIR)/examples/gui_game_window.lynx
# Real-window tests. The normal fixtures run headless (the callbacks are driven
# by LYNXER_GAME_HEADLESS/LYNXER_GRAPHICS_HEADLESS), so a display is only needed
# for the explicit testLynxerGui target. Set LYNXER_SKIP_DISPLAY=1 to drop the
# general game/graphics fixtures from this run.
LYNXER_SKIP_DISPLAY ?= 0
ifeq ($(LYNXER_SKIP_DISPLAY),1)
LYNXER_DISPLAY_FIXTURES := stdlib_game stdlib_graphics
else
LYNXER_DISPLAY_FIXTURES :=
endif
LYNXER_DISPLAY_FIXTURE_FILES := $(LYNXER_DISPLAY_FIXTURES:%=$(LYNXER_DIR)/examples/%.lynx)
# The tui fixture is split out: its prompts read stdin, which the generic loop
# does not feed, so it runs from a dedicated target with piped input (see below).
LYNXER_TUI_FIXTURE := $(LYNXER_DIR)/examples/stdlib_tui.lynx
LYNXER_STDLIB_FIXTURES := $(filter-out $(LYNXER_TUI_FIXTURE) $(LYNXER_SERVER_TLS_FIXTURE) $(LYNXER_DISPLAY_FIXTURE_FILES),$(wildcard $(LYNXER_DIR)/examples/stdlib_*.lynx))
# Built-in-family fixtures (lynxer/examples/builtin_<name>.lynx) do too.
LYNXER_MILESTONE7_NEW_FIXTURES := $(LYNXER_DIR)/examples/builtin_async.lynx $(LYNXER_DIR)/examples/builtin_ffi.lynx $(LYNXER_DIR)/examples/builtin_ffi_errors.lynx $(LYNXER_DIR)/examples/builtin_bytes.lynx
# Ownership/borrowing built-ins: moves, borrows, swaps and their error paths.
LYNXER_OWNERSHIP_FIXTURES := $(LYNXER_DIR)/examples/ownership.lynx
# Tuple literals: the canonical `()` form plus the legacy bracket literal
# `[int 1, int 2]`, which a `tuple` target coerces to a tuple.
LYNXER_TUPLE_FIXTURES := $(LYNXER_DIR)/examples/tuple_rebinding.lynx
# Range `for` loop: for (int i = start (.. | ..=) end [.. step]).
LYNXER_RANGE_FIXTURES := $(LYNXER_DIR)/examples/range_for.lynx
# Module example: a program that imports a module and calls one of its
# functions, showing how modules are loaded (and embedded under --compile).
LYNXER_MODULE_EXAMPLE_FIXTURES := $(LYNXER_DIR)/examples/foo_example.lynx
# Language feature fixtures (exists/contracts/SIMD).
LYNXER_FEATURE_FIXTURES := $(LYNXER_DIR)/examples/exists.lynx $(LYNXER_DIR)/examples/contracts.lynx $(LYNXER_DIR)/examples/contracts_native.lynx $(LYNXER_DIR)/examples/contract_require_fail.lynx $(LYNXER_DIR)/examples/contract_ensure_fail.lynx $(LYNXER_DIR)/examples/simd_basic.lynx $(LYNXER_DIR)/examples/simd_load_store.lynx $(LYNXER_DIR)/examples/simd_load_store_i64.lynx $(LYNXER_DIR)/examples/simd_load_store_float.lynx $(LYNXER_DIR)/examples/simd_mask.lynx $(LYNXER_DIR)/examples/simd_edge_cases.lynx
# Low-level fixtures: native-memory typed/endian access and the portable named
# syscalls. They assert only host-independent behaviour, so the same expected
# output holds on amd64 and arm64, and both CI jobs run them.
LYNXER_LOWLEVEL_FIXTURES := $(LYNXER_DIR)/examples/lowlevel_memory.lynx \
	$(LYNXER_DIR)/examples/lowlevel_syscalls.lynx \
	$(LYNXER_DIR)/examples/lowlevel_arch.lynx \
	$(LYNXER_DIR)/examples/native_memory_structs.lynx \
	$(LYNXER_DIR)/examples/memory_atomics.lynx \
	$(LYNXER_DIR)/examples/raw_addresses.lynx \
	$(LYNXER_DIR)/examples/native_sync.lynx \
	$(LYNXER_DIR)/examples/native_sync_threads.lynx \
	$(LYNXER_DIR)/examples/native_module_api.lynx \
	$(LYNXER_DIR)/examples/syscall_extended.lynx \
	$(LYNXER_DIR)/examples/syscall_io_uring.lynx \
	$(LYNXER_DIR)/examples/language_fields.lynx
# Architecture-specific syscall fixtures. They stay out of testLynxer because
# each drives syscalls that exist on only one target: the AMD64 job runs
# amd64Syscalls.lynx (poll/epoll_wait, and the ARM64-only wrappers must be
# rejected), the ARM64 job runs arm64Syscalls.lynx (ppoll/epoll_pwait). Each is
# diffed against its .expected file by a target that refuses to run on the
# wrong host architecture.
LYNXER_AMD64_SYSCALL_FIXTURE := $(LYNXER_DIR)/examples/amd64Syscalls.lynx
LYNXER_ARM64_SYSCALL_FIXTURE := $(LYNXER_DIR)/examples/arm64Syscalls.lynx
# Compatibility fixture for the deprecated symbolic operator spellings. It is
# diffed like a stdlib fixture and also compiled, so the old spellings keep
# working through both the interpreter and --compile.
LYNXER_DEPRECATED_FIXTURES := $(LYNXER_DIR)/examples/deprecated_operators.lynx
# Single self-checking test that exercises every stdlib module at once.
LYNXER_STDLIB_TEST_ALL := $(LYNXER_DIR)/examples/stdlibTestAll.lynx
# AST optimizer: fixture plus its expected stdout+stderr, so an optimized run,
# a --no-opt run and the report all have something to compare against.
LYNXER_OPTIMIZER_FIXTURE := $(LYNXER_DIR)/examples/optimizer.lynx
LYNXER_OPTIMIZER_EXPECTED := $(LYNXER_DIR)/examples/optimizer.expected
LYNXER_OPTIMIZER_DEPRECATED_FIXTURE := $(LYNXER_DIR)/examples/optimizer_deprecated.lynx
# Formatter fixture: a deliberately messy source file and its canonical form.
LYNXER_FORMATTER_INPUT := $(LYNXER_DIR)/examples/formatter_input.lynx
LYNXER_FORMATTER_EXPECTED := $(LYNXER_DIR)/examples/formatter_expected.lynx
LYNXER_LIST_STDLIB_MODULES := cli colorlib collections compress crypto csv debug email encoding fileIO game graphics gtk html image js json lua markdown math \
	multiprocessing network numutils os path pdf qt random raylib re regex server shell slint sound sqldb sys linux-amd64 linux-arm64 text time toml tui turtle typing uuid watch winAPI-amd64 winAPI-arm64 xml yaml
# Import-parity fixtures (interpreted vs compiled).
LYNXER_PARITY_FIXTURES := native_stdlibs native_aggregate milestone6_module testPathImport importAll importAll_collision importAll_local_collision functions_fn macros milestone6_math_native stdlib_encoding stdlib_crypto stdlib_compress stdlib_json stdlib_uuid \
 stdlib_toml stdlib_ini stdlib_xml stdlib_yaml stdlib_watch stdlib_numutils stdlib_sound \
	stdlib_re stdlib_path stdlib_text stdlib_collections stdlib_game stdlib_graphics stdlib_gtk stdlib_image stdlib_image_svg stdlib_image_formats stdlib_lua stdlib_qt stdlib_raylib stdlib_slint stdlib_sqldb stdlib_tui deprecated_operators optimizer \
	lowlevel_memory lowlevel_syscalls lowlevel_arch language_fields ownership \
	templates class_template_deprecations foo_example range_for exists
LYNXER_PARITY_FIXTURES := $(filter-out $(LYNXER_DISPLAY_FIXTURES),$(LYNXER_PARITY_FIXTURES))
# SIMD native compile supported (x86-64 and AArch64 memory helpers present).
LYNXER_PARITY_FIXTURES += simd_basic simd_load_store simd_load_store_i64 simd_load_store_float simd_mask contracts_native

# --- Checks that cannot run on Windows -------------------------------------
# The named syscalls and native memory/sync surface are Linux-only. The `sys`
# module is not built there, the os/path fixtures assert POSIX semantics, and
# `watchFd` has no pollable descriptor on Windows (winwatch covers that backend).
# See docs/windows.md.
LYNXER_WINDOWS_SKIP_STEMS := \
	stdlib_os stdlib_path stdlib_sys stdlib_watch stdlibTestAll \
	native_stdlibs program_args

ifeq ($(LYNXER_ON_WINDOWS),1)
LYNXER_WINDOWS_SKIP_FILES := $(addprefix $(LYNXER_DIR)/examples/,$(addsuffix .lynx,$(LYNXER_WINDOWS_SKIP_STEMS)))
LYNXER_STDLIB_FIXTURES := $(filter-out $(LYNXER_WINDOWS_SKIP_FILES),$(LYNXER_STDLIB_FIXTURES))
LYNXER_PARITY_FIXTURES := $(filter-out $(LYNXER_WINDOWS_SKIP_STEMS) lowlevel_memory lowlevel_syscalls lowlevel_arch,$(LYNXER_PARITY_FIXTURES))
LYNXER_EXIT_FIXTURES :=
LYNXER_EXIT_THREAD_FIXTURES :=
LYNXER_NATIVE_STDLIB_FIXTURE :=
LYNXER_PROGRAM_ARGS_FIXTURE :=
LYNXER_STDLIB_TEST_ALL :=
LYNXER_LOWLEVEL_FIXTURES :=
# The WinAPI fixtures require the Windows runtime and use the matching
# architecture namespace, so they run in the Windows jobs only.
LYNXER_WINAPI_FIXTURE := $(LYNXER_DIR)/examples/winapi.lynx
LYNXER_WINAPI_PIPE_FIXTURE := $(LYNXER_DIR)/examples/winapi_pipe.lynx
# `winreg` is a Windows-only module, so its fixture has the same gate.
LYNXER_WINREG_FIXTURE := $(LYNXER_DIR)/examples/winreg_basic.lynx
LYNXER_WINPIPE_FIXTURE := $(LYNXER_DIR)/examples/winpipe_basic.lynx
# `watch` works on Windows but `watchFd` has no pollable descriptor there, so
# its cross-platform fixture stays POSIX-only and this one covers Windows.
LYNXER_WINWATCH_FIXTURE := $(LYNXER_DIR)/examples/winwatch.lynx
# `builtin_ffi*` load `libc.so.6` by name and `ffiLoadLibrary` fails hard when
# the library is absent; `builtin_async` drives `filesystemOpen`, part of the
# POSIX-only managed built-in family. Neither can run on Windows.
LYNXER_MILESTONE7_NEW_FIXTURES := $(filter-out $(addprefix $(LYNXER_DIR)/examples/,builtin_ffi.lynx builtin_ffi_errors.lynx builtin_async.lynx),$(LYNXER_MILESTONE7_NEW_FIXTURES))
else
LYNXER_EXIT_FIXTURES := sys_exit cli_exit
LYNXER_EXIT_THREAD_FIXTURES := sys_exit_thread sys_exit_worker
LYNXER_WINAPI_FIXTURE :=
LYNXER_WINAPI_PIPE_FIXTURE :=
LYNXER_WINREG_FIXTURE :=
LYNXER_WINPIPE_FIXTURE :=
LYNXER_WINWATCH_FIXTURE :=
endif

# Recipe shorthands: the interpreter, and the temp-file prefix for the suite.
CLYX := ./$(LYNXER_TARGET)
CLYX_TMP := $(LYNXER_DIR)/.lynxer
# Throwaway install prefix for the `--install` gate: `lynxer --install` refuses
# to touch the real /usr here, so the whole flow runs without root.
LYNXER_INSTALL_PREFIX := $(CLYX_TMP)_install_prefix
LYNXER_INSTALLED_BIN := $(LYNXER_INSTALL_PREFIX)/bin/$(notdir $(LYNXER_TARGET))
# Canonical syscall target of this host. Portable syscall fixtures carry
# an __ARCH__ token in the architecture-specific module import.
#
# The architecture comes from the C++ compiler's target triple rather than
# `uname -m`: in MSYS2's CLANGARM64 environment the MSYS2 runtime is x86_64, so
# `uname -m` reports `x86_64` even though the build targets AArch64. Falls back
# to `uname` when the compiler cannot be queried (for example `make clean` on a
# host without it).
SYSCALL_OS := Linux
SYSCALL_ARCH := $(shell $(LYNXER_CXX) -dumpmachine 2>/dev/null | sed -e 's/^x86_64.*/amd64/' -e 's/^aarch64.*/arm64/')
ifeq ($(strip $(SYSCALL_ARCH)),)
SYSCALL_ARCH := $(shell uname -m | sed -e 's/^x86_64$$/amd64/' -e 's/^aarch64$$/arm64/')
endif
SYSCALL_OTHER_ARCH := $(if $(filter amd64,$(SYSCALL_ARCH)),arm64,amd64)

.PHONY: all cargo lynxerToolchain rustToolchain build buildAll buildLynxer buildLynxerArch packageArch buildLynxerArm64 test testAll testLynxer testPackageManifests testLynxerGui testLynxerInstall testLynxerProject testLynxerGlobalDeprecation testLynxerAmd64Syscalls testLynxerArm64Syscalls check checkAll checkLynxerVersion clean cleanLynxer cleanArch cleanAll buildRustLynxer stageRustLynxer distRustLynxer testRustLynxer checkRustLynxer fuzzRustLynxer diffRustLynxer benchRustLynxer lintRustLynxer cleanRustLynxer help
.PHONY: buildStdlib dist sdk benchLynxer testLynxerEmit where checkAur srcinfo debugLynxer debugRustLynxer debugAll distDebug distRustLynxerDebug debugWynxer distWynxerDebug debugBobcat distBobcatDebug
.PHONY: buildWynxer testWynxer checkWynxer cleanWynxer buildBobcat testBobcat checkBobcat cleanBobcat
.PHONY: lint lintWynxer lintBobcat lintPython

# Default suite: Lynxer, Wynxer and the unified Bobcat IDE (both modes).
test: testLynxer testWynxer testBobcat

testAll: test
	@echo "✓ All test suites passed."

testPackageManifests:
	@$(PYTHON) packaging/windows/test-package-manifests.py

# Lint the syntax showcase, then run the suite.
check: testLynxer
	@for file in syntax.lynx; do \
		$(CLYX) --lint "$$file" >/dev/null || exit $$?; \
	done
	@echo "✓ Lynxer checks passed."

# Everything: the default checks plus Wynxer and Bobcat compile/lint checks.
checkAll: check checkWynxer checkBobcat checkAur checkErrorCodes
	@echo "✓ All checks passed."

# Validate every AUR PKGBUILD's shell syntax and refresh the new .SRCINFO
# files. A full `makepkg` build is intentionally not part of `make check`.
checkErrorCodes:
	@bash scripts/check-error-codes.sh

checkAur:
	@for pkg in lynxer lynxer-bin lynxer-rs-bin wynxer bobcat; do \
		(cd packaging/aur/$$pkg && bash -n PKGBUILD) || exit 1; \
	done
	@echo "✓ AUR PKGBUILDs parsed."

srcinfo:
	@for pkg in lynxer-rs-bin wynxer bobcat; do \
		(cd packaging/aur/$$pkg && makepkg --printsrcinfo > .SRCINFO) || exit 1; \
	done
	@echo "✓ .SRCINFO regenerated for lynxer-rs-bin, wynxer and bobcat."

# Conventional alias for a full build.
all: build

# The default build covers Lynxer, Wynxer and Bobcat. Bobcat is one binary
# containing both IDEs, so its iced GUI link is part of the normal build.
build: buildLynxer buildWynxer buildBobcat
	@echo "✓ Full build complete."
	@echo "  Lynxer : $(abspath $(LYNXER_TARGET))"
	@echo "  Wynxer : $(abspath $(WYNXER_BIN))"
	@echo "  Bobcat : $(abspath $(BOBCAT_BIN))"
	@echo "  Run with: ./$(LYNXER_TARGET) <file.lynx>"

buildAll: build
	@echo "✓ All products built."


# ---------------------------------------------------------------------------
# Lynxer: the C++ interpreter, its native (C++) stdlib modules, and the Rust
# stdlib backends. All paths are repo-root relative.
# ---------------------------------------------------------------------------

# The toolchain gate. It is the first prerequisite of every entry point that
# needs Rust, so a missing cargo fails at once with one clear message instead of
# halfway through the C++ compile. It is a phony target (always run) and never a
# prerequisite of a real file, so it cannot force a relink.
lynxerToolchain:
	@command -v $(LYNXER_CARGO) >/dev/null 2>&1 || { \
	echo "lynxer: cargo is required to build Lynxer, but it was not found on PATH."; \
	echo "lynxer: install a Rust toolchain (e.g. rustup) and run make again."; \
	exit 1; }

# A relocatable bundle of the whole runtime - the interpreter, every stdlib
# module, the config, and (on Linux) the embedding runtime and public headers
# beside the binary. A release asset should ship this, not the bare binary,
# so a downloaded copy can import() its stdlib modules. dist/ is gitignored.
DIST_DIR := dist
LYNXER_VERSION := $(shell sed -n 's/^version *= *//p' $(LYNXER_DIR)/lynxer.config 2>/dev/null | head -n1)
LYNXER_DIST_OS := $(if $(LYNXER_ON_WINDOWS),windows,$(shell uname -s 2>/dev/null | tr '[:upper:]' '[:lower:]'))
LYNXER_DIST_ARCH := $(shell uname -m 2>/dev/null || echo unknown)
LYNXER_DIST_NAME := lynxer-$(if $(LYNXER_VERSION),$(LYNXER_VERSION),dev)-$(LYNXER_DIST_OS)-$(LYNXER_DIST_ARCH)
LYNXER_DEBUG_DIST_NAME := lynxer-$(if $(LYNXER_VERSION),$(LYNXER_VERSION),dev)-debug-$(LYNXER_DIST_OS)-$(LYNXER_DIST_ARCH)

RUST_LYNXER_RUNTIME_DIR := $(dir $(RUST_LYNXER_BIN))
RUST_LYNXER_SHARED := $(RUST_LYNXER_RUNTIME_DIR)$(notdir $(LYNXER_SHARED))
RUST_LYNXER_DIST_NAME := lynxer-rs-$(if $(LYNXER_VERSION),$(LYNXER_VERSION),dev)-$(LYNXER_DIST_OS)-$(LYNXER_DIST_ARCH)
RUST_LYNXER_DEBUG_DIST_NAME := lynxer-rs-$(if $(LYNXER_VERSION),$(LYNXER_VERSION),dev)-debug-$(LYNXER_DIST_OS)-$(LYNXER_DIST_ARCH)

WYNXER_DIST_NAME := wynxer-$(if $(LYNXER_VERSION),$(LYNXER_VERSION),dev)-$(LYNXER_DIST_OS)-$(LYNXER_DIST_ARCH)
WYNXER_DEBUG_DIST_NAME := wynxer-$(if $(LYNXER_VERSION),$(LYNXER_VERSION),dev)-debug-$(LYNXER_DIST_OS)-$(LYNXER_DIST_ARCH)
BOBCAT_DIST_NAME := bobcat-$(if $(LYNXER_VERSION),$(LYNXER_VERSION),dev)-$(LYNXER_DIST_OS)-$(LYNXER_DIST_ARCH)
BOBCAT_DEBUG_DIST_NAME := bobcat-$(if $(LYNXER_VERSION),$(LYNXER_VERSION),dev)-debug-$(LYNXER_DIST_OS)-$(LYNXER_DIST_ARCH)

dist: buildLynxer
	@rm -rf $(DIST_DIR)/$(LYNXER_DIST_NAME)
	@mkdir -p $(DIST_DIR)/$(LYNXER_DIST_NAME)
	@cp $(LYNXER_TARGET) $(DIST_DIR)/$(LYNXER_DIST_NAME)/
	@cp -r $(LYNXER_DIR)/stdlib $(DIST_DIR)/$(LYNXER_DIST_NAME)/stdlib
	@if [ -f $(LYNXER_DIR)/lynxer.config ]; then cp $(LYNXER_DIR)/lynxer.config $(DIST_DIR)/$(LYNXER_DIST_NAME)/; fi
	@if [ -f $(LYNXER_SHARED) ]; then cp $(LYNXER_SHARED) $(DIST_DIR)/$(LYNXER_DIST_NAME)/; fi
	@if [ -f $(LYNXER_SHARED_IMPORT) ] && [ "$(LYNXER_SHARED_IMPORT)" != "$(LYNXER_SHARED)" ]; then cp $(LYNXER_SHARED_IMPORT) $(DIST_DIR)/$(LYNXER_DIST_NAME)/; fi
	@for header in $(LYNXER_PUBLIC_HEADERS); do if [ -f $$header ]; then cp $$header $(DIST_DIR)/$(LYNXER_DIST_NAME)/; fi; done
	@tar -C $(DIST_DIR) -czf $(DIST_DIR)/$(LYNXER_DIST_NAME).tar.gz $(LYNXER_DIST_NAME)
	@echo "OK: bundle at $(DIST_DIR)/$(LYNXER_DIST_NAME).tar.gz"

# Debug bundle: debug interpreter + stdlib/config (same layout as dist).
distDebug: debugLynxer buildStdlib
	@rm -rf $(DIST_DIR)/$(LYNXER_DEBUG_DIST_NAME)
	@mkdir -p $(DIST_DIR)/$(LYNXER_DEBUG_DIST_NAME)
	@cp $(LYNXER_DEBUG_TARGET) $(DIST_DIR)/$(LYNXER_DEBUG_DIST_NAME)/lynxer$(if $(LYNXER_ON_WINDOWS),.exe,)
	@cp -r $(LYNXER_DIR)/stdlib $(DIST_DIR)/$(LYNXER_DEBUG_DIST_NAME)/stdlib
	@if [ -f $(LYNXER_DIR)/lynxer.config ]; then cp $(LYNXER_DIR)/lynxer.config $(DIST_DIR)/$(LYNXER_DEBUG_DIST_NAME)/; fi
	@tar -C $(DIST_DIR) -czf $(DIST_DIR)/$(LYNXER_DEBUG_DIST_NAME).tar.gz $(LYNXER_DEBUG_DIST_NAME)
	@echo "OK: debug bundle at $(DIST_DIR)/$(LYNXER_DEBUG_DIST_NAME).tar.gz"

# Binary plus every stdlib module, C++ and Rust alike.
buildLynxer: lynxerToolchain $(LYNXER_TARGET) $(LYNXER_NATIVE_BUILT) $(LYNXER_SHARED_BUILT) sdk
	@echo "✓ Lynxer build complete: $(LYNXER_TARGET)"
	@version="$$($(CLYX) --version)"; \
	echo "Lynxer version: $$version"; \
	if [ "$$version" = "Lynxer 0.1.9b1" ]; then \
		echo "error: forbidden Lynxer version 'Lynxer 0.1.9b1' detected; aborting."; \
		exit 1; \
	fi
# Debug counterpart of buildLynxer: interpreter only (-O0 -g, asserts on),
# no stdlib modules or SDK. Output: lynxer/build/debug/lynxer.
debugLynxer: lynxerToolchain $(LYNXER_DEBUG_TARGET)
	@echo "✓ Lynxer debug build complete: $(abspath $(LYNXER_DEBUG_TARGET))"
	@"$(LYNXER_DEBUG_TARGET)" --version
# Every stdlib module on its own: both the C++ native modules and the Rust
# backends, without building the interpreter, embedding runtime or SDK. Cargo
# is still required (and gated) because the Rust backends are built by cargo.
# This is exactly the $(LYNXER_NATIVE_BUILT) set used by buildLynxer.
buildStdlib: lynxerToolchain $(LYNXER_NATIVE_BUILT)
	@echo "✓ Lynxer stdlib built: $(words $(LYNXER_NATIVE_BUILT)) modules"
	@echo "  C++ native modules : $(words $(LYNXER_NATIVE_MODULES))"
	@echo "  Rust-backed modules: $(words $(LYNXER_RUST_MODULES))"
	@echo "  Output directory   : $(abspath $(LYNXER_DIR)/stdlib)"

# Process-level performance report. The runner compiles two temporary samples
# and compares optimized/unoptimized interpreter runs with standalone startup.
BENCH_RUNS ?= 9
BENCH_WARMUPS ?= 2
BENCH_LOOP_COUNT ?= 100000
BENCH_JSON ?=
benchLynxer: $(LYNXER_TARGET)
	$(PYTHON) benchmarks/bench.py --lynxer "$(CLYX)" --runs $(BENCH_RUNS) --warmups $(BENCH_WARMUPS) --loop-count $(BENCH_LOOP_COUNT) $(if $(BENCH_JSON),--json "$(BENCH_JSON)",)

# The embedding SDK staged for consumers: runtime, import library and public
# headers under lynxer/build/sdk. Libraries built by `--emit-library` compile
# against these artifacts. Also installed by `--install`.
LYNXER_SDK_DIR := $(LYNXER_DIR)/build/sdk
ifeq ($(LYNXER_BUILD_SHARED),1)
sdk: lynxerToolchain $(LYNXER_SHARED_BUILT)
	@mkdir -p $(LYNXER_SDK_DIR)/include $(LYNXER_SDK_DIR)/lib $(LYNXER_SDK_DIR)/bin
	@cp $(LYNXER_PUBLIC_HEADERS) $(LYNXER_SDK_DIR)/include/
	@cp $(LYNXER_SHARED) $(LYNXER_SDK_DIR)/$(if $(LYNXER_ON_WINDOWS),bin,lib)/
	@if [ -f $(LYNXER_SHARED_IMPORT) ] && [ "$(LYNXER_SHARED_IMPORT)" != "$(LYNXER_SHARED)" ]; then cp $(LYNXER_SHARED_IMPORT) $(LYNXER_SDK_DIR)/lib/; fi
	@echo "✓ Lynxer embedding SDK staged in $(LYNXER_SDK_DIR)"
else
sdk:
	@echo "lynxer: embedding SDK is unavailable on this host"
endif

# ---------------------------------------------------------------------------
# Wynxer (web language) and Bobcat (standalone IDEs) — both are independent
# Rust projects. `lynxerToolchain` also gates these, but `rustToolchain` gives
# them a message that does not mention the interpreter.
# ---------------------------------------------------------------------------

rustToolchain:
	@command -v $(LYNXER_CARGO) >/dev/null 2>&1 || { \
	echo "make: cargo is required to build Wynxer and Bobcat, but it was not found on PATH."; \
	echo "make: install a Rust toolchain (e.g. rustup) and run make again."; \
	exit 1; }

# Rust Lynxer: the interpreter rewrite. It reuses the Rust lexer/ABI crates and
# can load the same native stdlib modules as the C++ interpreter.
buildRustLynxer: rustToolchain
	$(RUST_LYNXER_CARGO) build --release --manifest-path $(RUST_LYNXER_MANIFEST) $(RUST_LYNXER_TARGET_FLAG)
	@echo "✓ Rust Lynxer build complete: $(abspath $(RUST_LYNXER_BIN))"

# Debug counterpart of buildRustLynxer: Cargo debug profile (-O0 + debuginfo).
debugRustLynxer: rustToolchain
	$(RUST_LYNXER_CARGO) build --manifest-path $(RUST_LYNXER_MANIFEST) $(RUST_LYNXER_TARGET_FLAG)
	@echo "✓ Rust Lynxer debug build complete: $(abspath $(RUST_LYNXER_DEBUG_BIN))"

# Both debug builds.
debugAll: debugLynxer debugRustLynxer

# Pure-Rust interpreter: no C++ tool ABI, no liblynxer bundling.
stageRustLynxer: buildRustLynxer
	@echo "✓ Rust Lynxer staged: $(abspath $(RUST_LYNXER_BIN))"

distRustLynxer: buildRustLynxer
	@mkdir -p $(DIST_DIR)
	@rm -rf $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME)
	@mkdir -p $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME)/stdlib
	@cp $(RUST_LYNXER_BIN) $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME)/
	@cp -r $(LYNXER_DIR)/stdlib/*.lynx $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME)/stdlib/
	@cp $(LYNXER_DIR)/stdlib/*.so $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME)/stdlib/ 2>/dev/null || true
	@cp $(LYNXER_DIR)/stdlib/*.dll $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME)/stdlib/ 2>/dev/null || true
	@if [ -f $(LYNXER_DIR)/lynxer.config ]; then cp $(LYNXER_DIR)/lynxer.config $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME)/; fi
	@tar -C $(DIST_DIR) -czf $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME).tar.gz $(RUST_LYNXER_DIST_NAME)
	@echo "OK: Rust Lynxer bundle at $(DIST_DIR)/$(RUST_LYNXER_DIST_NAME).tar.gz"

distRustLynxerDebug: debugRustLynxer
	@mkdir -p $(DIST_DIR)
	@rm -rf $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME)
	@mkdir -p $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME)/stdlib
	@cp $(RUST_LYNXER_DEBUG_BIN) $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME)/lynxer-rs$(if $(LYNXER_ON_WINDOWS),.exe,)
	@cp -r $(LYNXER_DIR)/stdlib/*.lynx $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME)/stdlib/ 2>/dev/null || true
	@cp $(LYNXER_DIR)/stdlib/*.so $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME)/stdlib/ 2>/dev/null || true
	@cp $(LYNXER_DIR)/stdlib/*.dll $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME)/stdlib/ 2>/dev/null || true
	@if [ -f $(LYNXER_DIR)/lynxer.config ]; then cp $(LYNXER_DIR)/lynxer.config $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME)/; fi
	@tar -C $(DIST_DIR) -czf $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME).tar.gz $(RUST_LYNXER_DEBUG_DIST_NAME)
	@echo "OK: Rust Lynxer debug bundle at $(DIST_DIR)/$(RUST_LYNXER_DEBUG_DIST_NAME).tar.gz"

testRustLynxer: rustToolchain
	$(RUST_LYNXER_CARGO) test --manifest-path $(RUST_LYNXER_MANIFEST) $(RUST_LYNXER_TARGET_FLAG)
	@echo "✓ Rust Lynxer tests passed."

checkRustLynxer: buildRustLynxer buildLynxer buildStdlib
	@"$(RUST_LYNXER_BIN)" --version
	@python3 $(RUST_LYNXER_DIR)/scripts/parity.py

fuzzRustLynxer: buildRustLynxer buildLynxer
	@python3 $(RUST_LYNXER_DIR)/scripts/fuzz_parser.py --iterations 200 --seed 1 --cpp

diffRustLynxer: buildRustLynxer buildLynxer
	@python3 $(RUST_LYNXER_DIR)/scripts/differential.py --count 100 --seed 1

benchRustLynxer: buildRustLynxer buildLynxer
	@python3 $(RUST_LYNXER_DIR)/scripts/bench.py --cpp "$(CLYX)" --rust "$(RUST_LYNXER_BIN)" 

lintRustLynxer: rustToolchain
	$(RUST_LYNXER_CARGO) clippy --manifest-path $(RUST_LYNXER_MANIFEST) $(RUST_LYNXER_TARGET_FLAG) --all-targets -- -D warnings
	@echo "✓ Rust Lynxer lint clean."

cleanRustLynxer:
	@rm -rf $(RUST_LYNXER_DIR)/target
	@echo "✓ Cleaned Rust Lynxer build artifacts."

buildWynxer: rustToolchain
	$(WYNXER_CARGO) build --release --manifest-path $(WYNXER_DIR)/Cargo.toml
	@echo "✓ Wynxer build complete: $(abspath $(WYNXER_BIN))"

debugWynxer: rustToolchain
	$(WYNXER_CARGO) build --manifest-path $(WYNXER_DIR)/Cargo.toml
	@echo "✓ Wynxer debug build complete: $(abspath $(WYNXER_DEBUG_BIN))"

distWynxerDebug: debugWynxer
	@mkdir -p $(DIST_DIR)
	@rm -rf $(DIST_DIR)/$(WYNXER_DEBUG_DIST_NAME)
	@mkdir -p $(DIST_DIR)/$(WYNXER_DEBUG_DIST_NAME)
	@cp $(WYNXER_DEBUG_BIN) $(DIST_DIR)/$(WYNXER_DEBUG_DIST_NAME)/
	@tar -C $(DIST_DIR) -czf $(DIST_DIR)/$(WYNXER_DEBUG_DIST_NAME).tar.gz $(WYNXER_DEBUG_DIST_NAME)
	@echo "OK: Wynxer debug bundle at $(DIST_DIR)/$(WYNXER_DEBUG_DIST_NAME).tar.gz"

testWynxer: rustToolchain
	$(WYNXER_CARGO) test --manifest-path $(WYNXER_DIR)/Cargo.toml
	@echo "✓ Wynxer tests passed."

checkWynxer: rustToolchain buildWynxer
	@"$(WYNXER_BIN)" --version
	@count="$$("$(WYNXER_BIN)" elements | wc -l)"; \
	test "$$count" -eq 56 || { echo "wynxer: expected 56 element kinds, got $$count"; exit 1; }
	@"$(WYNXER_BIN)" check $(WYNXER_DIR)/examples >/dev/null
	@"$(WYNXER_BIN)" build $(WYNXER_DIR)/examples >/dev/null
	@echo "✓ Wynxer checks passed."

cleanWynxer:
	@rm -rf $(WYNXER_TARGET_DIR) $(WYNXER_DIR)/examples/build
	@echo "✓ Cleaned Wynxer build artifacts."

# Bobcat: one binary, one workspace, both IDEs.
buildBobcat: rustToolchain
	$(WYNXER_CARGO) build --release --workspace --manifest-path $(BOBCAT_MANIFEST)
	@echo "✓ Bobcat build complete: $(abspath $(BOBCAT_BIN))"

debugBobcat: rustToolchain
	$(WYNXER_CARGO) build --workspace --manifest-path $(BOBCAT_MANIFEST)
	@echo "✓ Bobcat debug build complete: $(abspath $(BOBCAT_DEBUG_BIN))"

distBobcatDebug: debugBobcat
	@mkdir -p $(DIST_DIR)
	@rm -rf $(DIST_DIR)/$(BOBCAT_DEBUG_DIST_NAME)
	@mkdir -p $(DIST_DIR)/$(BOBCAT_DEBUG_DIST_NAME)
	@cp $(BOBCAT_DEBUG_BIN) $(DIST_DIR)/$(BOBCAT_DEBUG_DIST_NAME)/
	@tar -C $(DIST_DIR) -czf $(DIST_DIR)/$(BOBCAT_DEBUG_DIST_NAME).tar.gz $(BOBCAT_DEBUG_DIST_NAME)
	@echo "OK: Bobcat debug bundle at $(DIST_DIR)/$(BOBCAT_DEBUG_DIST_NAME).tar.gz"

testBobcat: rustToolchain
	$(WYNXER_CARGO) test --workspace --manifest-path $(BOBCAT_MANIFEST)
	@echo "✓ Bobcat tests passed."

checkBobcat: rustToolchain
	$(WYNXER_CARGO) check --workspace --manifest-path $(BOBCAT_MANIFEST)
	@echo "✓ Bobcat checks passed."

cleanBobcat:
	@rm -rf $(BOBCAT_DIR)/target $(BOBCAT_DIR)/cli/target $(BOBCAT_DIR)/ide/target
	@echo "✓ Cleaned Bobcat build artifacts."

# Lint every component with warnings-as-errors. C++ is already built with
# -Wall -Wextra -pedantic, so `make buildLynxer` covers its compiler warnings;
# these targets add Clippy for the Rust crates and a syntax/style pass for the
# Python tooling.
lint: lintWynxer lintBobcat lintPython
	@echo "✓ All lint checks passed."

lintWynxer: rustToolchain
	$(WYNXER_CARGO) clippy --manifest-path $(WYNXER_DIR)/Cargo.toml --all-targets -- -D warnings
	@echo "✓ Wynxer lint clean."

lintBobcat: rustToolchain
	$(WYNXER_CARGO) clippy --workspace --manifest-path $(BOBCAT_MANIFEST) --all-targets -- -D warnings
	@echo "✓ Bobcat lint clean."

lintPython:
	@python3 -m compileall -q site scripts
	@if command -v ruff >/dev/null 2>&1; then \
		ruff check site scripts lynxer/*.py; \
	else \
		echo "ruff not on PATH; compileall passed (style pass skipped)"; \
	fi

# ARM64 (aarch64) binary. Requires aarch64-linux-gnu-g++ installed.
buildLynxerArm64: lynxerToolchain $(LYNXER_TARGET)-arm64 $(LYNXER_NATIVE_BUILT)
	@echo "✓ Lynxer ARM64 build complete: $(LYNXER_TARGET)-arm64"

# Arch Linux package (amd64). Builds Lynxer, stages the payload and wraps it
# using .github/scripts/build-arch-package.sh (requires root for pacman/makepkg).
buildLynxerArch: buildLynxer
	@arch="$$(uname -m)"; \
	mkdir -p "$(CURDIR)/dist/payload/$$arch"; \
	rm -rf "$(CURDIR)/dist/payload/$$arch"/*; \
	cp -a "$(CURDIR)/lynxer/." "$(CURDIR)/dist/payload/$$arch"/; \
	LYNXER_EXPECTED_ARCH="$$arch" LYNXER_SRC_ROOT="$(CURDIR)" bash "$(CURDIR)/.github/scripts/build-arch-package.sh"

# Package an already-staged Lynxer payload (dist/payload/<arch>) into an Arch
# package. Used by CI after downloading the compiled binary.
packageArch:
	@arch="$$(uname -m)"; \
	LYNXER_EXPECTED_ARCH="$$arch" LYNXER_SRC_ROOT="$(CURDIR)" bash "$(CURDIR)/.github/scripts/build-arch-package.sh"

# The Rust backends and the native-call engine on their own. Cargo is required:
# a missing toolchain or a failed build is a hard error, never a silent skip.
cargo: lynxerToolchain $(LYNXER_RUST_MODULES) $(LYNXER_FFI_STATICLIB)
	@echo "✓ Lynxer Rust backends ready ($(LYNXER_RUST_TARGET_DIR))"

# Tests for the Rust migration slices (see docs/rust-migration.md). These are
# pure Rust crates, independent of the stdlib backends built by `cargo`.
testRustMigration: lynxerToolchain
	$(LYNXER_CARGO) test -p lynxer_optimizer --manifest-path $(LYNXER_RUST_DIR)/Cargo.toml
	@echo "✓ Rust migration slices passed."

# Windows amd64/ARM64 fixture parity (see todo.md). Reports PASS/FAIL/SKIP /
# NOT RUN without claiming a green result for a fixture that did not execute.
checkWindowsParity:
	@bash scripts/windows-parity.sh

# Compare the C++ interpreter against the Rust config/lexer slices on every
# example fixture. Hard-fails on any difference.
checkRustSlices: lynxer/lynxer
	@bash scripts/rust-slice-parity.sh

# Optional WASM target build. Skips with a clear message when the target is
# not installed, so this never breaks the default build.
buildWynxerWasm: lynxerToolchain
	@if rustup target list --installed | grep -q wasm32-unknown-unknown; then \
		$(WYNXER_CARGO) build --release --target wasm32-unknown-unknown \
			--manifest-path $(WYNXER_DIR)/wasm/Cargo.toml; \
		cp $(WYNXER_DIR)/wasm/target/wasm32-unknown-unknown/release/wynxer_wasm.wasm \
		   $(WYNXER_DIR)/app.wasm; \
		$(WYNXER_CARGO) test --manifest-path $(WYNXER_DIR)/wasm/Cargo.toml; \
		echo "✓ Wynxer WASM runtime ready ($(WYNXER_DIR)/app.wasm)"; \
	else \
		echo "Wynxer: wasm32-unknown-unknown not installed; run 'rustup target add wasm32-unknown-unknown'"; \
	fi

testWynxerWasm: lynxerToolchain
	$(WYNXER_CARGO) test --manifest-path $(WYNXER_DIR)/wasm/Cargo.toml

# Headless-browser E2E. Skips cleanly when no browser can dump a DOM.
testWynxerE2E:
	@bash $(WYNXER_DIR)/tests/e2e.sh

# The interpreter links the native-call engine, so `cargo` is a hard build
# dependency: `-lpthread -ldl -lm` are the Rust runtime's. Windows builds the
# vendored libffi into the staticlib, so it needs no `-lffi`; POSIX links the
# system libffi through `LYNXER_PLATFORM_LIBS`.
$(LYNXER_OPTIMIZER_STATICLIB): $(LYNXER_DIR)/rust/optimizer/src/lib.rs $(LYNXER_DIR)/rust/optimizer/Cargo.toml
	@command -v $(LYNXER_CARGO) >/dev/null 2>&1 || { echo "lynxer: cargo is required to build the Rust optimizer"; exit 1; }
	RUSTFLAGS="-C relocation-model=pic $(LYNXER_ISA_RUSTFLAGS)" $(LYNXER_CARGO) build -p lynxer_optimizer --release \
	    --manifest-path $(LYNXER_RUST_MANIFEST) --target-dir $(LYNXER_RUST_TARGET_DIR)

$(LYNXER_CONFIG_STATICLIB): $(LYNXER_DIR)/rust/config/src/lib.rs $(LYNXER_DIR)/rust/config/Cargo.toml
	@command -v $(LYNXER_CARGO) >/dev/null 2>&1 || { echo "lynxer: cargo is required to build the Rust config port"; exit 1; }
	RUSTFLAGS="-C relocation-model=pic $(LYNXER_ISA_RUSTFLAGS)" $(LYNXER_CARGO) build -p lynxer_config --release \
	    --manifest-path $(LYNXER_RUST_MANIFEST) --target-dir $(LYNXER_RUST_TARGET_DIR)

$(LYNXER_LEXER_STATICLIB): $(LYNXER_DIR)/rust/lexer/src/lib.rs $(LYNXER_DIR)/rust/lexer/Cargo.toml
	@command -v $(LYNXER_CARGO) >/dev/null 2>&1 || { echo "lynxer: cargo is required to build the Rust lexer port"; exit 1; }
	RUSTFLAGS="-C relocation-model=pic $(LYNXER_ISA_RUSTFLAGS)" $(LYNXER_CARGO) build -p lynxer_lexer --release \
	    --manifest-path $(LYNXER_RUST_MANIFEST) --target-dir $(LYNXER_RUST_TARGET_DIR)

$(LYNXER_TARGET): $(LYNXER_OBJECTS) $(LYNXER_FFI_STATICLIB) $(LYNXER_OPTIMIZER_STATICLIB) $(LYNXER_CONFIG_STATICLIB) $(LYNXER_LEXER_STATICLIB)
	$(LYNXER_CXX) $(LYNXER_CXXFLAGS) $(LYNXER_EXE_LDFLAGS) $(LYNXER_OBJECTS) $(LYNXER_FFI_STATICLIB) $(LYNXER_OPTIMIZER_STATICLIB) $(LYNXER_CONFIG_STATICLIB) $(LYNXER_LEXER_STATICLIB) -o $@ \
	    $(LYNXER_PLATFORM_LIBS) $(LYNXER_FFI_LINK_LIBS)

# Debug interpreter: same link as the release target, minus gc-sections/LTO.
$(LYNXER_DEBUG_TARGET): $(LYNXER_DEBUG_OBJECTS) $(LYNXER_FFI_STATICLIB) $(LYNXER_OPTIMIZER_STATICLIB) $(LYNXER_CONFIG_STATICLIB) $(LYNXER_LEXER_STATICLIB)
	@mkdir -p $(dir $@)
	$(LYNXER_CXX) $(LYNXER_DEBUG_CXXFLAGS) $(LYNXER_DEBUG_OBJECTS) $(LYNXER_FFI_STATICLIB) $(LYNXER_OPTIMIZER_STATICLIB) $(LYNXER_CONFIG_STATICLIB) $(LYNXER_LEXER_STATICLIB) -o $@ \
	    $(LYNXER_PLATFORM_LIBS) $(LYNXER_FFI_LINK_LIBS)

# The embedding runtime: the same objects without `main.o`. Windows uses a
# DEF file and produces a MinGW import library; ELF uses a version script.
ifeq ($(LYNXER_ON_WINDOWS),1)
$(LYNXER_SHARED): $(LYNXER_SHARED_OBJECTS) $(LYNXER_FFI_STATICLIB) $(LYNXER_OPTIMIZER_STATICLIB) $(LYNXER_CONFIG_STATICLIB) $(LYNXER_LEXER_STATICLIB) $(LYNXER_SHARED_EXPORTS)
	$(LYNXER_CXX) $(LYNXER_CXXFLAGS) -shared $(LYNXER_SHARED_OBJECTS) $(LYNXER_FFI_STATICLIB) $(LYNXER_OPTIMIZER_STATICLIB) $(LYNXER_CONFIG_STATICLIB) $(LYNXER_LEXER_STATICLIB) -o $@ \
	    $(LYNXER_SHARED_EXPORTS) -Wl,--exclude-all-symbols -Wl,--out-implib=$(LYNXER_SHARED_IMPORT) \
	    $(LYNXER_PLATFORM_LIBS) $(LYNXER_FFI_LINK_LIBS)
$(LYNXER_SHARED_IMPORT): $(LYNXER_SHARED)
	@test -f $@ || { rm -f $(LYNXER_SHARED); $(MAKE) --no-print-directory $(LYNXER_SHARED); }
else
$(LYNXER_SHARED): $(LYNXER_SHARED_OBJECTS) $(LYNXER_FFI_STATICLIB) $(LYNXER_OPTIMIZER_STATICLIB) $(LYNXER_CONFIG_STATICLIB) $(LYNXER_LEXER_STATICLIB) $(LYNXER_SHARED_EXPORTS)
	$(LYNXER_CXX) $(LYNXER_CXXFLAGS) -shared $(LYNXER_SHARED_OBJECTS) $(LYNXER_FFI_STATICLIB) $(LYNXER_OPTIMIZER_STATICLIB) $(LYNXER_CONFIG_STATICLIB) $(LYNXER_LEXER_STATICLIB) -o $@ \
	    -Wl,--version-script=$(LYNXER_SHARED_EXPORTS) -Wl,-soname,liblynxer.so \
	    $(LYNXER_PLATFORM_LIBS) $(LYNXER_FFI_LINK_LIBS)
endif

# The ARM64 interpreter links the same Rust native-call engine, so the host must
# be able to produce an aarch64 staticlib. Native aarch64 (the ARM CI runner) is
# the supported path: an amd64 cargo builds an amd64 engine, which cannot be
# linked into an arm64 binary. Fail with that explanation rather than a
# confusing linker error.
$(LYNXER_TARGET)-arm64: $(LYNXER_OBJECTS_ARM64) $(LYNXER_FFI_STATICLIB)
	@command -v aarch64-linux-gnu-g++ >/dev/null || { echo "error: aarch64-linux-gnu-g++ not found"; exit 1; }
	@if [ "$$(uname -m)" != "aarch64" ]; then \
	echo "error: cannot link the aarch64 native-call engine from $$(uname -m)."; \
	echo "hint: build on an aarch64 host, or point LYNXER_FFI_STATICLIB at an aarch64 liblynxer_ffi.a."; \
	exit 1; fi
	@aarch64-linux-gnu-g++ $(filter-out -march=x86-64 -flto,$(LYNXER_CXXFLAGS)) -Wl,--gc-sections $(filter %.o-arm64,$^) $(LYNXER_FFI_STATICLIB) -o $@ -static-libstdc++ -static-libgcc -lpthread -ldl -lm -lffi

$(LYNXER_DIR)/%.o: $(LYNXER_DIR)/%.cpp $(LYNXER_HEADERS) $(LYNXER_FFI_ABI_HEADER)
	$(LYNXER_CXX) $(LYNXER_CXXFLAGS) -c $< -o $@

$(LYNXER_DEBUG_DIR)/%.o: $(LYNXER_DIR)/%.cpp $(LYNXER_HEADERS) $(LYNXER_FFI_ABI_HEADER)
	@mkdir -p $(dir $@)
	$(LYNXER_CXX) $(LYNXER_DEBUG_CXXFLAGS) -c $< -o $@

$(LYNXER_DIR)/%.o-arm64: $(LYNXER_DIR)/%.cpp $(LYNXER_HEADERS) $(LYNXER_FFI_ABI_HEADER)
	@command -v aarch64-linux-gnu-g++ >/dev/null || { echo "error: aarch64-linux-gnu-g++ not found"; exit 1; }
	@aarch64-linux-gnu-g++ $(filter-out -march=x86-64,$(LYNXER_CXXFLAGS)) -c $< -o $@

# Remaining C++ stdlib modules, compiled to lynxer/stdlib/<name>.so.
$(LYNXER_DIR)/stdlib/%.so: $(LYNXER_DIR)/stdlib/%.cpp
	$(LYNXER_CXX) -std=c++17 -O2 -Wall -Wextra -pedantic -fPIC $(LYNXER_ISA_CXXFLAGS) -shared $< -o $@ $(LYNXER_MODULE_LDFLAGS)

# GTK/Qt stdlib backends (require system dev packages).
$(LYNXER_DIR)/stdlib/gtk.so: $(LYNXER_DIR)/stdlib/gtk.cpp
	$(LYNXER_CXX) -std=c++17 -O2 -Wall -Wextra -pedantic -fPIC $(LYNXER_ISA_CXXFLAGS) -shared $< -o $@ $(LYNXER_MODULE_LDFLAGS) $$(pkg-config --cflags --libs gtk+-3.0)

$(LYNXER_DIR)/stdlib/qt.so: $(LYNXER_DIR)/stdlib/qt.cpp
	$(LYNXER_CXX) -std=c++17 -O2 -Wall -Wextra -pedantic -fPIC $(LYNXER_ISA_CXXFLAGS) -shared $< -o $@ $(LYNXER_MODULE_LDFLAGS) $$(pkg-config --cflags --libs Qt5Widgets)

$(LYNXER_DIR)/stdlib/gtk.so.rust: $(LYNXER_RUST_DIR)/gtk/src/lib.rs $(LYNXER_RUST_DIR)/gtk/build.rs $(LYNXER_RUST_DIR)/gtk/Cargo.toml
	$(LYNXER_CARGO) build --release --manifest-path $(LYNXER_RUST_DIR)/gtk/Cargo.toml --target-dir $(LYNXER_RUST_TARGET_DIR)/gtk
	cp $(LYNXER_RUST_TARGET_DIR)/gtk/release/$(LYNXER_CDYLIB_PREFIX)lynxer_gtk$(LYNXER_CDYLIB_SUFFIX) $(LYNXER_DIR)/stdlib/gtk.so

$(LYNXER_DIR)/stdlib/qt.so.rust: $(LYNXER_RUST_DIR)/qt/src/lib.rs $(LYNXER_RUST_DIR)/qt/src/qt_shim.cpp $(LYNXER_RUST_DIR)/qt/build.rs $(LYNXER_RUST_DIR)/qt/Cargo.toml
	$(LYNXER_CARGO) build --release --manifest-path $(LYNXER_RUST_DIR)/qt/Cargo.toml --target-dir $(LYNXER_RUST_TARGET_DIR)/qt
	cp $(LYNXER_RUST_TARGET_DIR)/qt/release/$(LYNXER_CDYLIB_PREFIX)lynxer_qt$(LYNXER_CDYLIB_SUFFIX) $(LYNXER_DIR)/stdlib/qt.so

$(LYNXER_DIR)/stdlib/slint.so.rust: $(LYNXER_RUST_DIR)/slint/src/lib.rs $(LYNXER_RUST_DIR)/slint/Cargo.toml
	$(LYNXER_CARGO) build --release --manifest-path $(LYNXER_RUST_DIR)/slint/Cargo.toml --target-dir $(LYNXER_RUST_TARGET_DIR)/slint
	cp $(LYNXER_RUST_TARGET_DIR)/slint/release/$(LYNXER_CDYLIB_PREFIX)lynxer_slint$(LYNXER_CDYLIB_SUFFIX) $(LYNXER_DIR)/stdlib/slint.so

.PHONY: buildGtkStdlib buildQtStdlib buildSlintStdlib buildGtkStdlibRust buildQtStdlibRust buildSlintStdlibRust
buildGtkStdlib: $(LYNXER_DIR)/stdlib/gtk.so
buildQtStdlib: $(LYNXER_DIR)/stdlib/qt.so
buildSlintStdlib: $(LYNXER_DIR)/stdlib/slint.so
buildGtkStdlibRust: $(LYNXER_DIR)/stdlib/gtk.so.rust
buildQtStdlibRust: $(LYNXER_DIR)/stdlib/qt.so.rust
buildSlintStdlibRust: $(LYNXER_DIR)/stdlib/slint.so.rust

# Rust backends: self-contained cdylibs exporting lynxer_module_init_v1 and
# their ops, copied to lynxer/stdlib/<name>.so for the interpreter to dlopen.
# Cargo is required; a failure stops the whole build. The 27 modules that share
# the lynxer_stdlib package are built by one `--examples` invocation, and json
# by a second one so its serde_json features stay isolated (see rust/Cargo.toml).
$(LYNXER_RUST_STDLIB_STAMP): $(LYNXER_RUST_SOURCES)
	@command -v $(LYNXER_CARGO) >/dev/null 2>&1 || { echo "lynxer: cargo is required to build the Rust backends"; exit 1; }
	RUSTFLAGS="-C relocation-model=pic $(LYNXER_ISA_RUSTFLAGS)" $(LYNXER_CARGO) build -p lynxer_stdlib --examples --release \
	    --manifest-path $(LYNXER_RUST_MANIFEST) --target-dir $(LYNXER_RUST_TARGET_DIR)
	RUSTFLAGS="-C relocation-model=pic $(LYNXER_ISA_RUSTFLAGS)" $(LYNXER_CARGO) build -p lynxer_json --release \
	    --manifest-path $(LYNXER_RUST_MANIFEST) --target-dir $(LYNXER_RUST_TARGET_DIR)
	@mkdir -p $(dir $@)
	@touch $@

# Cargo puts the example cdylibs in release/examples/; the json package is a
# normal cdylib, so its artifact is in release/.
define LYNXER_RUST_MODULE_RULE
$(LYNXER_DIR)/stdlib/$(1).so: $(LYNXER_RUST_STDLIB_STAMP)
	@test -f $(LYNXER_RUST_TARGET_DIR)/release/examples/$(LYNXER_CDYLIB_PREFIX)lynxer_$(1)$(LYNXER_CDYLIB_SUFFIX) || { echo "lynxer: cargo did not produce $(LYNXER_RUST_TARGET_DIR)/release/examples/$(LYNXER_CDYLIB_PREFIX)lynxer_$(1)$(LYNXER_CDYLIB_SUFFIX)"; ls $(LYNXER_RUST_TARGET_DIR)/release/examples/ | grep -i 'lynxer_$(1)' || true; exit 1; }
	cp $(LYNXER_RUST_TARGET_DIR)/release/examples/$(LYNXER_CDYLIB_PREFIX)lynxer_$(1)$(LYNXER_CDYLIB_SUFFIX) $$@
endef
$(foreach name,$(filter-out json,$(LYNXER_RUST_MODULE_NAMES)),$(eval $(call LYNXER_RUST_MODULE_RULE,$(name))))

$(LYNXER_DIR)/stdlib/json.so: $(LYNXER_RUST_STDLIB_STAMP)
	@test -f $(LYNXER_RUST_TARGET_DIR)/release/$(LYNXER_CDYLIB_PREFIX)lynxer_json$(LYNXER_CDYLIB_SUFFIX) || { echo "lynxer: cargo did not produce $(LYNXER_RUST_TARGET_DIR)/release/$(LYNXER_CDYLIB_PREFIX)lynxer_json$(LYNXER_CDYLIB_SUFFIX)"; ls $(LYNXER_RUST_TARGET_DIR)/release/ | grep -i 'lynxer_json' || true; exit 1; }
	cp $(LYNXER_RUST_TARGET_DIR)/release/$(LYNXER_CDYLIB_PREFIX)lynxer_json$(LYNXER_CDYLIB_SUFFIX) $@

# The native-call engine: a Rust staticlib linked into the interpreter, not a
# stdlib module. It is required, so a missing cargo is a hard error. `cargo
# rustc --print native-static-libs` both produces the archive and reports the
# native libraries the final C++ link must add (see LYNXER_FFI_NATIVE_LIBS).
$(LYNXER_FFI_STATICLIB): $(LYNXER_RUST_SOURCES) $(LYNXER_FFI_ABI_HEADER)
	@command -v $(LYNXER_CARGO) >/dev/null 2>&1 || { echo "lynxer: cargo is required to build the native-call engine"; exit 1; }
	@mkdir -p $(dir $(LYNXER_FFI_BUILD_LOG))
	@RUSTFLAGS="-C relocation-model=pic $(LYNXER_ISA_RUSTFLAGS)" $(LYNXER_CARGO) --color never rustc -p lynxer_ffi --release \
	    --manifest-path $(LYNXER_RUST_MANIFEST) --target-dir $(LYNXER_RUST_TARGET_DIR) \
	    -- --print native-static-libs > $(LYNXER_FFI_BUILD_LOG) 2>&1 \
	    || { cat $(LYNXER_FFI_BUILD_LOG); exit 1; }
	@cat $(LYNXER_FFI_BUILD_LOG)
	@sed -n 's/.*native-static-libs: //p' $(LYNXER_FFI_BUILD_LOG) | sed -E 's/\x1B\[[0-9;]*m//g' | tail -n 1 > $(LYNXER_FFI_NATIVE_LIBS)
	@test -s $(LYNXER_FFI_NATIVE_LIBS) || rm -f $(LYNXER_FFI_NATIVE_LIBS)

$(LYNXER_SIGNATURE_MODULE): $(LYNXER_SIGNATURE_SOURCE) $(LYNXER_DIR)/ffi_abi.h $(LYNXER_DIR)/stdlib/lynxer_native_abi.h
	$(LYNXER_CXX) -std=c++17 -O2 -Wall -Wextra -pedantic -fPIC -shared $< -o $@

# The Lynxer suite: static module/backend contract check, then the
# interpreter, compiled-executable and bundled-executable parity gates.
# Export-to-C ABI: build a shared library (plus its generated header) from a
# program's `export`s and drive it from a C++ consumer and a Python ctypes
# consumer, then check that invalid exports are rejected with located errors.
LYNXER_EXPORT_FIXTURE := $(LYNXER_DIR)/examples/export_basic.lynx
LYNXER_EXPORT_DIR := $(CLYX_TMP)_exportdir
LYNXER_EXPORT_LIBRARY := $(LYNXER_EXPORT_DIR)/libexport_basic.so
LYNXER_EXPORT_HEADER := $(LYNXER_EXPORT_DIR)/libexport_basic.h
LYNXER_EXPORT_TEST := $(CLYX_TMP)_export_test

testLynxerEmit: lynxerToolchain $(LYNXER_TARGET) $(LYNXER_SHARED) $(LYNXER_NATIVE_BUILT)
	@# Build from a throwaway copy of the source, then delete it and run the
	@# consumers from /tmp. The emitted library embeds the program, so it must
	@# work with neither the .lynx source nor the build directory in reach.
	@mkdir -p $(LYNXER_EXPORT_DIR)
	@cp $(LYNXER_EXPORT_FIXTURE) $(CLYX_TMP)_export_src.lynx
	@$(CLYX) --emit-library $(CLYX_TMP)_export_src.lynx -o $(LYNXER_EXPORT_LIBRARY)
	@rm -f $(CLYX_TMP)_export_src.lynx
	@test -f $(LYNXER_EXPORT_HEADER) || { echo "emit-library did not write $(LYNXER_EXPORT_HEADER)"; exit 1; }
	@grep -q 'echoBytes' $(LYNXER_EXPORT_HEADER) || { echo "generated header is missing an export"; exit 1; }
	@# The checked-in golden header the fixture includes must stay in sync with
	@# what the generator produces.
	@diff -u $(LYNXER_DIR)/examples/libexport_basic.h $(LYNXER_EXPORT_HEADER) > /dev/null || { echo "generated header differs from lynxer/examples/libexport_basic.h"; diff -u $(LYNXER_DIR)/examples/libexport_basic.h $(LYNXER_EXPORT_HEADER); exit 1; }
	@nm -D --defined-only $(LYNXER_EXPORT_LIBRARY) | grep -q ' T add' || { echo "emitted library is missing the 'add' export"; exit 1; }
	@if nm -D --defined-only $(LYNXER_EXPORT_LIBRARY) | grep -q 'lynxer_embed_'; then echo "emitted library leaks embedding symbols"; exit 1; fi
	@$(LYNXER_CXX) -std=c++17 -O2 -I$(LYNXER_DIR) $(LYNXER_DIR)/examples/export_test.cpp $(LYNXER_EXPORT_LIBRARY) -o $(LYNXER_EXPORT_TEST) -Wl,-rpath,$(CURDIR)/$(LYNXER_EXPORT_DIR)
	@cd /tmp && $(CURDIR)/$(LYNXER_EXPORT_TEST)
	@cd /tmp && $(PYTHON) $(CURDIR)/$(LYNXER_DIR)/examples/export_test.py $(CURDIR)/$(LYNXER_EXPORT_LIBRARY)
	@echo "emitted library (with generated header) ran from /tmp with its source removed"
	@# The compiled runtime is mandatory: a missing liblynxer.so must be a clear
	@# failure, not a compiler error.
	@if $(CLYX) --emit-library $(LYNXER_EXPORT_FIXTURE) --runtime /nonexistent/liblynxer.so -o $(CLYX_TMP)_bad.so 2>$(CLYX_TMP)_export_err.log; then echo "expected a missing runtime to fail"; exit 1; fi
	@grep -q "build Lynxer first" $(CLYX_TMP)_export_err.log || { echo "missing-runtime error is unclear"; cat $(CLYX_TMP)_export_err.log; exit 1; }
	@printf '%s\n' 'export "cdecl:value(value)" f(any x) -> any { return x; }' > $(CLYX_TMP)_export_err.lynx
	@if $(CLYX) --emit-library $(CLYX_TMP)_export_err.lynx -o $(CLYX_TMP)_bad.so 2>$(CLYX_TMP)_export_err.log; then echo "expected the 'value' export to be rejected"; exit 1; fi
	@grep -q "do not support the 'value' type" $(CLYX_TMP)_export_err.log || { echo "unexpected error for a 'value' export"; cat $(CLYX_TMP)_export_err.log; exit 1; }
	@printf '%s\n' 'export "cdecl:int64(...)" f(int a) -> int { return a; }' > $(CLYX_TMP)_export_err.lynx
	@if $(CLYX) --emit-library $(CLYX_TMP)_export_err.lynx -o $(CLYX_TMP)_bad.so 2>$(CLYX_TMP)_export_err.log; then echo "expected the packed export to be rejected"; exit 1; fi
	@grep -q "packed signatures" $(CLYX_TMP)_export_err.log || { echo "unexpected error for a packed export"; cat $(CLYX_TMP)_export_err.log; exit 1; }
	@printf '%s\n' 'export "cdecl:int64(int64)" f(int a, int b) -> int { return a + b; }' > $(CLYX_TMP)_export_err.lynx
	@if $(CLYX) --emit-library $(CLYX_TMP)_export_err.lynx -o $(CLYX_TMP)_bad.so 2>$(CLYX_TMP)_export_err.log; then echo "expected the arity mismatch to be rejected"; exit 1; fi
	@grep -q "parameter(s)" $(CLYX_TMP)_export_err.log || { echo "unexpected error for an arity mismatch"; cat $(CLYX_TMP)_export_err.log; exit 1; }
	@printf '%s\n' 'export "cdecl:cstring(cstring)" f(int a) -> str { return ""; }' > $(CLYX_TMP)_export_err.lynx
	@if $(CLYX) --emit-library $(CLYX_TMP)_export_err.lynx -o $(CLYX_TMP)_bad.so 2>$(CLYX_TMP)_export_err.log; then echo "expected the type mismatch to be rejected"; exit 1; fi
	@grep -q "does not match C type" $(CLYX_TMP)_export_err.log || { echo "unexpected error for a type mismatch"; cat $(CLYX_TMP)_export_err.log; exit 1; }
	@printf '%s\n' 'export "cdecl:int64(int64)" f(int a = 1) -> int { return a; }' > $(CLYX_TMP)_export_err.lynx
	@if $(CLYX) --emit-library $(CLYX_TMP)_export_err.lynx -o $(CLYX_TMP)_bad.so 2>$(CLYX_TMP)_export_err.log; then echo "expected the default parameter to be rejected"; exit 1; fi
	@grep -q "default value" $(CLYX_TMP)_export_err.log || { echo "unexpected error for a default parameter"; cat $(CLYX_TMP)_export_err.log; exit 1; }
	@rm -f $(CLYX_TMP)_export_err.lynx $(CLYX_TMP)_export_err.log $(LYNXER_EXPORT_TEST) $(CLYX_TMP)_bad.so
	@rm -rf $(LYNXER_EXPORT_DIR)
	@echo "lynxer export ABI test passed"

testLynxer: lynxerToolchain $(LYNXER_TARGET) $(LYNXER_NATIVE_BUILT) $(LYNXER_SIGNATURE_MODULE) testLynxerInstall testLynxerProject testLynxerGlobalDeprecation $(LYNXER_EMIT_TEST) testPackageManifests checkLynxerVersion
	@command -v $(PYTHON) >/dev/null 2>&1 || { echo "lynxer: $(PYTHON) not found; Python 3 is required for $(LYNXER_CONTRACT_CHECK)"; exit 1; }
	@$(PYTHON) $(LYNXER_CONTRACT_CHECK)
	@printf 'Lynxer\n' > $(CLYX_TMP)_stdin
	@output="$$($(CLYX) $(LYNXER_DIR)/examples/hello.lynx < $(CLYX_TMP)_stdin)"; \
	case "$$output" in \
	*"Hello, Lynxer!") ;; \
	*) echo "expected greeting 'Hello, Lynxer!', received: $$output"; exit 1;; \
	esac
	@output="$$($(CLYX) $(LYNXER_CONDITION_FIXTURE))"; \
	expected="$$(printf 'if branch\nelse branch')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected condition output:"; \
	printf '%s\n' "$$expected"; \
	echo "received condition output:"; \
	printf '%s\n' "$$output"; \
	exit 1; \
	fi
	@output="$$($(CLYX) $(LYNXER_COMMENT_FIXTURE))"; \
	expected="$$(printf '3\n/// this is string content, not a comment')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected comment output:"; \
	printf '%s\n' "$$expected"; \
	echo "received comment output:"; \
	printf '%s\n' "$$output"; \
	exit 1; \
	fi
	@output="$$($(CLYX) $(LYNXER_LOOP_FIXTURE))"; \
	expected="$$(printf 'while 0\nwhile 2\nfor 0\nfor 1\ndoWhile 1\ndoWhile 3\niterate 0\niterate 1\nforever 2')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected loop output:"; \
	printf '%s\n' "$$expected"; \
	echo "received loop output:"; \
	printf '%s\n' "$$output"; \
	exit 1; \
	fi
	@output="$$($(CLYX) $(LYNXER_INPUTLN_FIXTURE) < $(CLYX_TMP)_stdin)"; \
	expected="$$(printf 'Hello, world!\nLynxer')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected inputln output:"; printf '%s\n' "$$expected"; \
	echo "received inputln output:"; printf '%s\n' "$$output"; exit 1; fi
	@set +e; \
	output="$$($(CLYX) $(LYNXER_ENTRY_POINT_ERROR_FIXTURE) 2>&1)"; \
	status=$$?; \
	set -e; \
expected="program must define fn main()"; \
	case "$$output" in *"$$expected"*) ;; \
	*) echo "expected main enforcement: $$expected"; \
	echo "received (status $$status): $$output"; exit 1;; \
	esac; \
	if [ "$$status" -ne 1 ]; then \
	echo "expected main enforcement: $$expected"; \
	echo "received (status $$status): $$output"; \
	exit 1; \
	fi
	@printf 'Alice\nsecret\n42\n2.5\n\ny\nn\n2\n0,2\n1\nline one\nline two\n.\n' > $(CLYX_TMP)_tui_stdin; \
	output="$$($(CLYX) $(LYNXER_TUI_FIXTURE) < $(CLYX_TMP)_tui_stdin 2>&1)"; \
	status=$$?; \
	if [ $$status -ne 0 ]; then \
	echo "tui fixture failed (status $$status)"; \
	printf '%s\n' "$$output"; rm -f $(CLYX_TMP)_tui_stdin; exit 1; fi; \
	expected_output="$$(cat $(LYNXER_TUI_FIXTURE:.lynx=.expected))"; \
	if [ "$$output" != "$$expected_output" ]; then \
	echo "tui fixture output mismatch"; \
	echo "expected:"; printf '%s\n' "$$expected_output"; \
	echo "received:"; printf '%s\n' "$$output"; \
	rm -f $(CLYX_TMP)_tui_stdin; exit 1; fi; \
	rm -f $(CLYX_TMP)_tui_stdin
	@output="$$($(CLYX) $(LYNXER_MILESTONE4_FIXTURE))"; \
	expected="$$(printf "2\\n7\\n5\\n-3\\n-6\\n-8\\n-7\\n12\\n4\\n32\\n-3\\nfalse\\ntrue\\ntrue\\nelif\\ncase\\ncaught: Cannot convert 'not an integer' to int\\n\\033")"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected milestone4 output:"; printf '%s\n' "$$expected"; \
	echo "received milestone4 output:"; printf '%s\n' "$$output"; exit 1; fi
	@output="$$($(CLYX) $(LYNXER_MILESTONE4_PATTERN_FIXTURE))"; \
	if [ "$$output" != "2" ]; then \
	echo "expected milestone4 pattern output: 2"; \
	echo "received: $$output"; exit 1; fi
	@set +e; \
	output="$$($(CLYX) $(LYNXER_ERROR_FIXTURE) 2>&1)"; \
	status=$$?; \
	set -e; \
expected="lynxer: $(LYNXER_ERROR_FIXTURE):4:8: [LE056 variableUnknown] unknown variable 'missing'"; \
	case "$$output" in "$$expected"*) ;; \
	*) echo "expected source-located error: $$expected"; \
	echo "received (status $$status): $$output"; exit 1;; \
	esac; \
	if [ "$$status" -ne 1 ]; then \
	echo "expected source-located error: $$expected"; \
	echo "received (status $$status): $$output"; \
	exit 1; \
	fi
	@set +e; \
	output="$$($(CLYX) $(LYNXER_MODULE_ERROR_FIXTURE) 2>&1)"; \
	status=$$?; \
	set -e; \
expected="lynxer: $(LYNXER_MODULE_ERROR_LIB):7:19: [LE000 charAtIndexIsOutOfRange] charAt() index is out of range"; \
	case "$$output" in "$$expected"*) ;; \
	*) echo "expected module-located error: $$expected"; \
	echo "received (status $$status): $$output"; exit 1;; \
	esac; \
	if [ "$$status" -ne 1 ]; then \
	echo "expected module-located error: $$expected"; \
	echo "received (status $$status): $$output"; \
	exit 1; \
	fi
	@output="$$($(CLYX) $(LYNXER_DIR)/examples/builtins.lynx)"; \
	expected="$$(printf '99 3.14 true\n42 3\n1.5\n[0, 1, 2, 3, 4]\n[2, 3, 4, 5, 6, 7]\n[0, 2, 4, 6, 8]\n[10, 9, 8, 7, 6, 5, 4, 3, 2, 1]\n[]\n[0, 2, 4, 6, 8]\n[5, 3, 9, 1, 7]\n7 [5, 3, 9, 1, 7]\n7\n[100, 3, 9, 1, 7]\n[3, 9]\ntrue false\n2 -1\n5-3-9-1-7\ntrue true false\n25 5\n[1, 3, 5, 7, 9] [9, 7, 5, 3, 1]\n[7, 1, 9, 3, 5]\n1 9\n[5, 3] [1, 7]\n5 7\n1\n[5, 3, 9, 1, 7, 8, 8]\n[5, 50, 3, 9, 1, 7]\n[1, 2, 3, 4]\n[8]\n[x, x, x]\n[{"a": 1, "b": "a"}, {"a": 2, "b": "b"}]\n[1, "two", true, null]\n{"name": "Ada", "age": 36}\n[a, b, c]\ntrue\n(10, 20) (1, two, 3)\n3 two 3\ntrue 0\n(10,)\n[10, 20] (4, 5)\n(10, 20, 1, two, 3)\n1\n1 3\n[10, 20]\n(20, 10)\n(1, 2, 3) (3, 2, 1)\n10 20 30\ntrue true\n(1, 2)\n3\n({"a": 1, "b": "a"}, {"a": 2, "b": "b"})\n10-20\nint float str\nbool none list\n5 5\nMISSING sentinel <sentinel>\n<object> object\n42\n-7\n200\n305419896\n4 8 2\nHello, Ada!\nAda is 36\n40\nno {name} interpolation here\nprintf: Ada is 36\nprintlnf: 40\nprintf escapes: {name} and Ada\nprintf mixed: 36 and Ada\nheld {name}\nnested {name}\n3')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected builtins output:"; \
	printf '%s\n' "$$expected"; \
	echo "received builtins output:"; \
	printf '%s\n' "$$output"; \
	exit 1; \
	fi
	@for fixture in hello conditions loops comments builtins milestone4 milestone5 milestone5_codeblocks; do \
	$(CLYX) $(LYNXER_DIR)/examples/$$fixture.lynx < $(CLYX_TMP)_stdin > $(CLYX_TMP)_direct.out 2>$(CLYX_TMP)_direct.err; \
	direct_status=$$?; \
	if ! $(CLYX) --compile-legacy $(LYNXER_DIR)/examples/$$fixture.lynx $(CLYX_TMP)_compiled > /dev/null; then \
	echo "compile failed for $$fixture"; exit 1; fi; \
	$(CLYX_TMP)_compiled < $(CLYX_TMP)_stdin > $(CLYX_TMP)_compiled.out 2>$(CLYX_TMP)_compiled.err; \
	compiled_status=$$?; \
	if ! diff -q $(CLYX_TMP)_direct.out $(CLYX_TMP)_compiled.out > /dev/null || \
	   ! diff -q $(CLYX_TMP)_direct.err $(CLYX_TMP)_compiled.err > /dev/null || \
	   [ "$$direct_status" -ne "$$compiled_status" ]; then \
	echo "compiled-executable parity failed for $$fixture"; \
	diff $(CLYX_TMP)_direct.out $(CLYX_TMP)_compiled.out | head -5; \
	exit 1; \
	fi; \
	done
	@for fixture in $(LYNXER_EXIT_FIXTURES); do \
	run="$(LYNXER_DIR)/examples/$$fixture.lynx"; \
	for mode in direct compiled; do \
	if [ "$$mode" = compiled ]; then \
	if ! $(CLYX) --compile-legacy "$$run" $(CLYX_TMP)_exit_test > /dev/null; then \
	echo "compile failed for $$fixture"; exit 1; fi; \
	executable="$(CLYX_TMP)_exit_test"; \
	else executable="$(CLYX)"; fi; \
	set +e; \
	"$$executable" "$$run" > $(CLYX_TMP)_exit.out 2>&1; \
	status=$$?; \
	set -e; \
	expected="$$(printf 'before %s.exit' "$${fixture%_exit}")"; \
	if [ "$$status" -ne 23 ] || [ "$$(cat $(CLYX_TMP)_exit.out)" != "$$expected" ]; then \
	echo "$$mode $$fixture failed (status $$status):"; \
	cat $(CLYX_TMP)_exit.out; rm -f $(CLYX_TMP)_exit.out $(CLYX_TMP)_exit_test; exit 1; fi; \
	done; \
	done; \
	rm -f $(CLYX_TMP)_exit.out $(CLYX_TMP)_exit_test
	@for fixture in $(LYNXER_EXIT_THREAD_FIXTURES); do \
	for mode in direct compiled; do \
	run="$(LYNXER_DIR)/examples/$$fixture.lynx"; \
	if [ "$$mode" = compiled ]; then \
	if ! $(CLYX) --compile-legacy "$$run" $(CLYX_TMP)_exit_test > /dev/null; then \
	echo "compile failed for $$fixture"; exit 1; fi; \
	executable="$(CLYX_TMP)_exit_test"; \
	else executable="$(CLYX)"; fi; \
	set +e; \
	"$$executable" "$$run" > $(CLYX_TMP)_exit.out 2>&1; \
	status=$$?; \
	set -e; \
	if [ "$$fixture" = sys_exit_thread ]; then \
	expected="$$(printf 'before sys.exit\nthread cleanup completed')"; exit_status=23; \
	else expected="$$(printf 'before worker\nworker requesting exit')"; exit_status=31; fi; \
	if [ "$$status" -ne "$$exit_status" ] || [ "$$(cat $(CLYX_TMP)_exit.out)" != "$$expected" ]; then \
	echo "$$mode $$fixture failed (status $$status):"; \
	cat $(CLYX_TMP)_exit.out; rm -f $(CLYX_TMP)_exit.out $(CLYX_TMP)_exit_test; exit 1; fi; \
	done; \
	done; \
	rm -f $(CLYX_TMP)_exit.out $(CLYX_TMP)_exit_test
	@for fixture in $(LYNXER_PARITY_FIXTURES); do \
	run="$(LYNXER_DIR)/examples/$$fixture.lynx"; \
	if grep -q '__ARCH__' "$$run"; then \
	sed -e "s/__ARCH__/$(SYSCALL_ARCH)/g" -e "s/__OS__/$(SYSCALL_OS)/g" "$$run" > $(CLYX_TMP)_arch.lynx; \
	run="$(CLYX_TMP)_arch.lynx"; fi; \
	LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 LYNXER_SOUND_NULL=1 $(CLYX) "$$run" < /dev/null > $(CLYX_TMP)_direct.out 2>&1; \
	direct_status=$$?; \
		if ! $(CLYX) --compile-legacy "$$run" $(CLYX_TMP)_compiled > /dev/null; then \
	echo "compile failed for $$fixture (imports)"; exit 1; fi; \
	LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 LYNXER_SOUND_NULL=1 $(CLYX_TMP)_compiled < /dev/null > $(CLYX_TMP)_compiled.out 2>&1; \
	compiled_status=$$?; \
	if ! diff -q $(CLYX_TMP)_direct.out $(CLYX_TMP)_compiled.out > /dev/null || \
	   [ "$$direct_status" -ne "$$compiled_status" ]; then \
	echo "compiled import parity failed for $$fixture"; \
	diff $(CLYX_TMP)_direct.out $(CLYX_TMP)_compiled.out | head -5; \
	exit 1; \
	fi; \
	rm -f $(CLYX_TMP)_arch.lynx; \
	done
		@$(CLYX) --compile-legacy $(LYNXER_DIR)/examples/hello.lynx $(CLYX_TMP)_bundled > /dev/null; \
	bundled_output="$$($(CLYX_TMP)_bundled < $(CLYX_TMP)_stdin)"; \
	case "$$bundled_output" in \
	*"Hello, Lynxer!") ;; \
	*) echo "bundled executable output mismatch: $$bundled_output"; exit 1;; \
	esac
		@$(CLYX) --compile-legacy $(LYNXER_DIR)/examples/bundle_app.lynx $(LYNXER_DIR)/examples/bundle_extras/greeter.lynx $(LYNXER_DIR)/examples/bundle_extras/counter.lynx -o $(CLYX_TMP)_multi > /dev/null; \
	multi_output="$$($(CLYX_TMP)_multi)"; \
	expected="$$(printf 'hello, LYNXER!\n1,2,3')"; \
	if [ "$$multi_output" != "$$expected" ]; then \
	echo "multi-file bundle output mismatch:"; printf '%s\n' "$$multi_output"; exit 1; fi
		@$(CLYX) --compile-legacy $(LYNXER_DIR)/examples/bundle_assets.lynx --include $(LYNXER_DIR)/examples/bundle_extras/message.txt -o $(CLYX_TMP)_assets > /dev/null; \
	assets_output="$$($(CLYX_TMP)_assets)"; \
	expected="$$(printf '[message.txt]\nbundled payload')"; \
	if [ "$$assets_output" != "$$expected" ]; then \
	echo "included data file output mismatch:"; printf '%s\n' "$$assets_output"; exit 1; fi
	@printf 'CLYXC\x00\x01\x01not-real-bytecode' > $(CLYX_TMP)_bad.lynxc; \
	if $(CLYX) $(CLYX_TMP)_bad.lynxc > /dev/null 2>$(CLYX_TMP)_bad.err; then \
	echo "legacy bytecode file was accepted"; exit 1; \
	fi; \
	grep -q "no longer supported" $(CLYX_TMP)_bad.err || { echo "bytecode removal error missing"; exit 1; }; \
	rm -f $(CLYX_TMP)_bad.lynxc $(CLYX_TMP)_bad.err $(CLYX_TMP)_direct.out $(CLYX_TMP)_direct.err \
	$(CLYX_TMP)_compiled.out $(CLYX_TMP)_compiled.err $(CLYX_TMP)_compiled $(CLYX_TMP)_bundled \
	$(CLYX_TMP)_multi $(CLYX_TMP)_assets
	@output="$$($(CLYX) $(LYNXER_DIR)/examples/milestone3.lynx)"; \
	expected="$$(printf '9\nAda\n90\n5\nEngineer\n6\n42\n1\n0\n255\n-12\n0.25\nA\n[1, 2, 3]\n(left, 2)')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected milestone3 output:"; \
	printf '%s\n' "$$expected"; \
	echo "received milestone3 output:"; \
	printf '%s\n' "$$output"; \
	exit 1; \
	fi
	@output="$$($(CLYX) $(LYNXER_DIR)/examples/m3_scalars.lynx)"; \
	expected="$$(printf '3.5\nZ\n1\n0\n255\n-128\n-300\n100000\n5000000000\n200\n60000\n3000000000\n9000000000\n1.5\n2.25\n[1, 2, 3]\n(10, 20)\n42\n9')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected m3_scalars output:"; \
	printf '%s\n' "$$expected"; \
	echo "received m3_scalars output:"; \
	printf '%s\n' "$$output"; \
	exit 1; \
	fi
	@output="$$($(CLYX) $(LYNXER_DIR)/examples/m3_scope.lynx)"; \
	expected="$$(printf '1')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected m3_scope output (flat per-function scope):"; \
	printf '%s\n' "$$expected"; \
	echo "received m3_scope output:"; \
	printf '%s\n' "$$output"; \
	exit 1; \
	fi
	@set +e; \
	output="$$($(CLYX) $(LYNXER_DIR)/examples/m3_errors.lynx 2>&1)"; \
	status=$$?; \
	set -e; \
expected="lynxer: $(LYNXER_DIR)/examples/m3_errors.lynx:4:5: [LE000 valueIsOutOfRangeForType] value 200 is out of range for type 'int8'"; \
	case "$$output" in "$$expected"*) ;; \
	*) echo "expected out-of-range error: $$expected"; \
	echo "received (status $$status): $$output"; exit 1;; \
	esac; \
	if [ "$$status" -ne 1 ]; then \
	echo "expected out-of-range error: $$expected"; \
	echo "received (status $$status): $$output"; \
	exit 1; \
	fi
	@set +e; \
	output="$$($(CLYX) $(LYNXER_DIR)/examples/m3_const.lynx 2>&1)"; \
	status=$$?; \
	set -e; \
expected="lynxer: $(LYNXER_DIR)/examples/m3_const.lynx:5:5: [LE000 variableIsConstantAndCannotBeReassigned] variable 'frozen' is constant and cannot be reassigned"; \
	case "$$output" in "$$expected"*) ;; \
	*) echo "expected const reassignment error: $$expected"; \
	echo "received (status $$status): $$output"; exit 1;; \
	esac; \
	if [ "$$status" -ne 1 ]; then \
	echo "expected const reassignment error: $$expected"; \
	echo "received (status $$status): $$output"; \
	exit 1; \
	fi
	@set +e; \
	output="$$($(CLYX) $(LYNXER_DIR)/examples/m3_vargroup.lynx 2>&1)"; \
	status=$$?; \
	set -e; \
expected="lynxer: $(LYNXER_DIR)/examples/m3_vargroup.lynx:8:5: [LE000 dictVargroupAndLegacyClassFieldAssignmentRequiresAnExplicitType] Dict/vargroup and legacy class-field assignment requires an explicit type"; \
	case "$$output" in "$$expected"*) ;; \
	*) echo "expected vargroup explicit-type error: $$expected"; \
	echo "received (status $$status): $$output"; exit 1;; \
	esac; \
	if [ "$$status" -ne 1 ]; then \
	echo "expected vargroup explicit-type error: $$expected"; \
	echo "received (status $$status): $$output"; \
	exit 1; \
	fi
	@output="$$($(CLYX) $(LYNXER_MILESTONE5_FIXTURE))"; \
	expected="$$(printf '5\n7\n25')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected milestone5 output:"; printf '%s\n' "$$expected"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi
	@output="$$($(CLYX) $(LYNXER_MILESTONE5_CODEBLOCK_FIXTURE))"; \
	expected="$$(printf 'one\ntwo\nsaved\nafter')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected milestone5 codeblock output:"; printf '%s\n' "$$expected"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi
	@for fixture in $(LYNXER_SUPER_FIXTURE) $(LYNXER_TEMPLATE_FIXTURE) $(LYNXER_FUNCTION_VALUE_FIXTURE) $(LYNXER_TRY_FINALLY_FIXTURE) $(LYNXER_CATCH_ERROR_CODE_FIXTURE); do \
	$(CLYX) "$$fixture" > $(CLYX_TMP)_feature.out 2>&1; \
	if [ $$? -ne 0 ]; then \
	echo "feature fixture failed: $$fixture"; cat $(CLYX_TMP)_feature.out; \
	rm -f $(CLYX_TMP)_feature.out; exit 1; fi; \
	if ! diff -u "$${fixture%.lynx}.expected" $(CLYX_TMP)_feature.out; then \
	echo "feature fixture output mismatch: $$fixture"; \
	rm -f $(CLYX_TMP)_feature.out; exit 1; fi; \
	done; rm -f $(CLYX_TMP)_feature.out
	@$(CLYX) $(LYNXER_FUNCTION_DEPRECATIONS_FIXTURE) \
	> $(CLYX_TMP)_function_deprecations.out \
	2> $(CLYX_TMP)_function_deprecations.err || { \
	echo "function deprecation fixture failed"; \
	cat $(CLYX_TMP)_function_deprecations.out $(CLYX_TMP)_function_deprecations.err; \
	rm -f $(CLYX_TMP)_function_deprecations.out $(CLYX_TMP)_function_deprecations.err; exit 1; }
	@if ! diff -u $(LYNXER_FUNCTION_DEPRECATIONS_FIXTURE:.lynx=.expected) \
	$(CLYX_TMP)_function_deprecations.out; then \
	echo "function declaration fixture output mismatch"; \
	rm -f $(CLYX_TMP)_function_deprecations.out $(CLYX_TMP)_function_deprecations.err; exit 1; fi
	@if [ "$$(grep -c 'warning\[.*deprecatedFunctionDeclaration\]' $(CLYX_TMP)_function_deprecations.err)" -ne 4 ] || \
	! grep -Fq "'global' function declarations are deprecated; use 'fn'" $(CLYX_TMP)_function_deprecations.err || \
	! grep -Fq "'func' function declarations are deprecated; use 'fn'" $(CLYX_TMP)_function_deprecations.err || \
	! grep -Fq "'local' function declarations are deprecated; use 'fn'" $(CLYX_TMP)_function_deprecations.err; then \
	echo "missing legacy function declaration warnings"; \
	cat $(CLYX_TMP)_function_deprecations.err; \
	rm -f $(CLYX_TMP)_function_deprecations.out $(CLYX_TMP)_function_deprecations.err; exit 1; fi
	@$(CLYX) --lint $(LYNXER_FUNCTION_DEPRECATIONS_FIXTURE) \
	> $(CLYX_TMP)_function_deprecations_lint.out \
	2> $(CLYX_TMP)_function_deprecations_lint.err || { \
	echo "function declaration lint failed"; \
	cat $(CLYX_TMP)_function_deprecations_lint.out $(CLYX_TMP)_function_deprecations_lint.err; \
	rm -f $(CLYX_TMP)_function_deprecations_lint.out $(CLYX_TMP)_function_deprecations_lint.err; exit 1; }
	@if ! grep -Fq '(4 warning(s))' $(CLYX_TMP)_function_deprecations_lint.out || \
	[ "$$(grep -c 'warning\[.*deprecatedFunctionDeclaration\]' $(CLYX_TMP)_function_deprecations_lint.err)" -ne 4 ]; then \
	echo "expected lint to count all four legacy function warnings"; \
	cat $(CLYX_TMP)_function_deprecations_lint.out $(CLYX_TMP)_function_deprecations_lint.err; \
	rm -f $(CLYX_TMP)_function_deprecations_lint.out $(CLYX_TMP)_function_deprecations_lint.err; exit 1; fi
	@rm -f $(CLYX_TMP)_function_deprecations.out $(CLYX_TMP)_function_deprecations.err \
	$(CLYX_TMP)_function_deprecations_lint.out $(CLYX_TMP)_function_deprecations_lint.err
	@$(CLYX) $(LYNXER_CLASS_TEMPLATE_DEPRECATIONS_FIXTURE) \
	> $(CLYX_TMP)_class_template.out 2> $(CLYX_TMP)_class_template.err || { \
	echo "class/template fixture failed"; \
	cat $(CLYX_TMP)_class_template.out $(CLYX_TMP)_class_template.err; \
	rm -f $(CLYX_TMP)_class_template.out $(CLYX_TMP)_class_template.err; exit 1; }
	@if ! diff -u $(LYNXER_CLASS_TEMPLATE_DEPRECATIONS_FIXTURE:.lynx=.expected) \
	$(CLYX_TMP)_class_template.out || \
	[ "$$(grep -c 'warning\[.*deprecatedClassDeclaration\]' $(CLYX_TMP)_class_template.err)" -ne 1 ] || \
	! grep -Fq "'class' declarations are deprecated; use 'template'" $(CLYX_TMP)_class_template.err; then \
	echo "expected a working template and one deprecated class warning"; \
	cat $(CLYX_TMP)_class_template.out $(CLYX_TMP)_class_template.err; \
	rm -f $(CLYX_TMP)_class_template.out $(CLYX_TMP)_class_template.err; exit 1; fi
	@rm -f $(CLYX_TMP)_class_template.out $(CLYX_TMP)_class_template.err
	@set +e; \
	output="$$($(CLYX) --lint $(LYNXER_LINT_FIXTURE) 2>&1)"; \
	status=$$?; \
	set -e; \
	if [ "$$status" -ne 1 ]; then \
	echo "expected --lint to fail the static-analysis fixture (status $$status)"; \
	printf '%s\n' "$$output"; exit 1; fi; \
	for expected in "unused variable 'unused'" \
	"initializer for 'count' has type 'str'" \
	"converts 'float' to 'int'" \
	"unreachable statement"; do \
	if ! printf '%s\n' "$$output" | grep -Fq "$$expected"; then \
	echo "missing lint diagnostic: $$expected"; printf '%s\n' "$$output"; exit 1; fi; \
	done
	@$(PYTHON) $(LYNXER_DEBUGGER_TEST) --lynxer $(LYNXER_TARGET) --fixture $(LYNXER_DEBUGGER_FIXTURE)
	@$(PYTHON) $(LYNXER_LSP_TEST) --lynxer $(LYNXER_TARGET)
	@output="$$($(CLYX) $(LYNXER_PATH_IMPORT_FIXTURE))"; \
	expected="$$(cat $(LYNXER_PATH_IMPORT_FIXTURE:.lynx=.expected))"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected path-import output:"; printf '%s\n' "$$expected"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi
	@output="$$($(CLYX) $(LYNXER_MACRO_FIXTURE))"; \
	expected="$$(cat $(LYNXER_MACRO_FIXTURE:.lynx=.expected))"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected macro output:"; printf '%s\n' "$$expected"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi
	@set +e; output="$$($(CLYX) --lint $(LYNXER_DIR)/examples/macros_private_import.lynx 2>&1)"; status=$$?; set -e; \
	if [ "$$status" -ne 1 ] || ! printf '%s' "$$output" | grep -q "unknown macro 'privatePrint'"; then \
	echo "private macro unexpectedly visible to importer:"; printf '%s\n' "$$output"; exit 1; fi
	@output="$$($(CLYX) $(LYNXER_MILESTONE6_FIXTURE))"; \
	expected="$$(printf '6\n42\n6\n6\n7\n\033[31mok\033[0m\ntrue\ncba\n4')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected milestone6 output:"; printf '%s\n' "$$expected"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi
	@output="$$($(CLYX) $(LYNXER_MILESTONE6_MATH_FIXTURE))"; \
	expected="$$(printf '3\n0\ntrue\ntrue\ntrue is now a string.\n42 is a integer.\nint is the type of number.')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected native math output:"; printf '%s\n' "$$expected"; \
	echo "received native math output:"; printf '%s\n' "$$output"; exit 1; fi
	@if [ -n "$(LYNXER_NATIVE_STDLIB_FIXTURE)" ]; then \
	output="$$($(CLYX) $(LYNXER_NATIVE_STDLIB_FIXTURE))"; \
	expected="$$(printf '3.141592653589793\n180\ntrue\ntrue\ntrue\nlinux')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected native stdlib output:"; printf '%s\n' "$$expected"; \
	echo "received native stdlib output:"; printf '%s\n' "$$output"; exit 1; fi; \
	fi
	@if [ -n "$(LYNXER_WINAPI_FIXTURE)" ]; then \
	run="$(CLYX_TMP)_winapi.lynx"; \
	sed -e "s/__ARCH__/$(SYSCALL_ARCH)/g" -e "s/__OS__/$(SYSCALL_OS)/g" "$(LYNXER_WINAPI_FIXTURE)" > "$$run"; \
	output="$$($(CLYX) "$$run")"; \
	expected_output="$$(cat $(LYNXER_WINAPI_FIXTURE:.lynx=.expected))"; \
	rm -f "$$run"; \
	if [ "$$output" != "$$expected_output" ]; then \
	echo "winAPI fixture output mismatch"; \
	echo "expected:"; printf '%s\n' "$$expected_output"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi; \
	fi
	@if [ -n "$(LYNXER_WINAPI_PIPE_FIXTURE)" ]; then \
	output="$$($(CLYX) $(LYNXER_WINAPI_PIPE_FIXTURE))"; \
	expected_output="$$(cat $(LYNXER_WINAPI_PIPE_FIXTURE:.lynx=.expected))"; \
	if [ "$$output" != "$$expected_output" ]; then \
	echo "winAPI named-pipe fixture output mismatch"; \
	echo "expected:"; printf '%s\n' "$$expected_output"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi; \
	fi
	@if [ -n "$(LYNXER_WINREG_FIXTURE)" ]; then \
	output="$$($(CLYX) $(LYNXER_WINREG_FIXTURE))"; \
	expected_output="$$(cat $(LYNXER_WINREG_FIXTURE:.lynx=.expected))"; \
	if [ "$$output" != "$$expected_output" ]; then \
	echo "winreg fixture output mismatch"; \
	echo "expected:"; printf '%s\n' "$$expected_output"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi; \
	fi
	@if [ -n "$(LYNXER_WINPIPE_FIXTURE)" ]; then \
	output="$$($(CLYX) $(LYNXER_WINPIPE_FIXTURE))"; \
	expected_output="$$(cat $(LYNXER_WINPIPE_FIXTURE:.lynx=.expected))"; \
	if [ "$$output" != "$$expected_output" ]; then \
	echo "winpipe fixture output mismatch"; \
	echo "expected:"; printf '%s\n' "$$expected_output"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi; \
	fi
	@if [ -n "$(LYNXER_WINWATCH_FIXTURE)" ]; then \
	output="$$($(CLYX) $(LYNXER_WINWATCH_FIXTURE))"; \
	expected_output="$$(cat $(LYNXER_WINWATCH_FIXTURE:.lynx=.expected))"; \
	if [ "$$output" != "$$expected_output" ]; then \
	echo "winwatch fixture output mismatch"; \
	echo "expected:"; printf '%s\n' "$$expected_output"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi; \
	fi
	@list_output="$$(cd /tmp && "$(CURDIR)/$(LYNXER_TARGET)" --list-stdlibs)"; \
	for module in syscalls winapi; do \
	if printf '%s\n' "$$list_output" | grep -Fqx "  $$module"; then \
	echo "deprecated combined stdlib is still exposed: $$module"; exit 1; fi; \
	done
	@for spec in "linux_wrong_arch:Linux" "winapi_wrong_arch:Windows"; do \
	fixture=$${spec%%:*}; expected=$${spec#*:}; \
	run="$(CLYX_TMP)_$${fixture}.lynx"; \
	sed "s/__OTHER_ARCH__/$(SYSCALL_OTHER_ARCH)/g" "$(LYNXER_DIR)/examples/$${fixture}.lynx" > "$$run"; \
	if output="$$($(CLYX) "$$run" 2>&1)"; then status=0; else status=$$?; fi; \
	rm -f "$$run"; \
	if [ $$status -eq 0 ] || ! printf '%s\n' "$$output" | grep -q "requires a $$expected "; then \
	echo "$$fixture did not reject the mismatched host:"; printf '%s\n' "$$output"; exit 1; fi; \
	if printf '%s\n' "$$output" | grep -q 'deprecatedWinApiBuiltin'; then \
	echo "architecture-specific module called a deprecated WinAPI builtin:"; printf '%s\n' "$$output"; exit 1; fi; \
	done
	@echo "architecture module host-guard tests passed"
	@if output="$$($(CLYX) $(LYNXER_DIR)/examples/winapi_legacy_deprecation.lynx 2>&1)"; then status=0; else status=$$?; fi; \
	if [ $$status -eq 0 ] || ! printf '%s\n' "$$output" | grep -q 'warning\[.*deprecatedWinApiBuiltin\]'; then \
	echo "legacy WinAPI calls did not produce the deprecation warning:"; printf '%s\n' "$$output"; exit 1; fi
	@if [ -n "$(LYNXER_PROGRAM_ARGS_FIXTURE)" ]; then \
	output="$$(LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 $(CLYX) $(LYNXER_PROGRAM_ARGS_FIXTURE) alpha "beta gamma" 2>&1)"; \
	expected="$$(cat $(LYNXER_PROGRAM_ARGS_FIXTURE:.lynx=.expected))"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected program-args output:"; printf '%s\n' "$$expected"; \
	echo "received program-args output:"; printf '%s\n' "$$output"; exit 1; fi; \
	fi
	@output="$$($(CLYX) $(LYNXER_SIGNATURE_FIXTURE))"; \
	expected="$$(printf '7\n2.5\nzero\n2\nhi€\n7\n9\ncopy\n4\n1\n---\n6\n1.25\n4\n6.5\n4\n3.5\n1.500000\n2.75\nabcd\n3.75\nabc\nab5\nabc5\n7\nn12\n3\n9\n10\n10\n0\n42\n5\nABC')"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "expected native signature output:"; printf '%s\n' "$$expected"; \
	echo "received native signature output:"; printf '%s\n' "$$output"; exit 1; fi
	@output="$$($(CLYX) $(LYNXER_DIR)/examples/native_aggregate.lynx)"; \
	expected="$$(cat $(LYNXER_DIR)/examples/native_aggregate.expected)"; \
	if [ "$$output" != "$$expected" ]; then \
	echo "native typed aggregate round-trip mismatch:"; \
	echo "expected: $$expected"; echo "received: $$output"; exit 1; fi
	@list_output="$$(cd /tmp && "$(CURDIR)/$(LYNXER_TARGET)" --list-stdlibs)"; \
	for module in $(LYNXER_LIST_STDLIB_MODULES); do \
	if ! printf '%s\n' "$$list_output" | grep -Fqx "  $$module"; then \
	echo "stdlib listing is missing module: $$module"; exit 1; fi; \
	done
	@for fixture in $(LYNXER_STDLIB_FIXTURES) $(LYNXER_DEPRECATED_FIXTURES); do \
	expected="$${fixture%.lynx}.expected"; \
	if [ ! -f "$$expected" ]; then \
	echo "missing expected output for $$fixture"; exit 1; fi; \
	LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 LYNXER_SOUND_NULL=1 $(CLYX) "$$fixture" > $(CLYX_TMP)_stdlib.out 2>&1; \
	if [ $$? -ne 0 ]; then \
	echo "stdlib fixture failed: $$fixture"; cat $(CLYX_TMP)_stdlib.out; \
	rm -f $(CLYX_TMP)_stdlib.out; exit 1; fi; \
	if ! diff -u "$$expected" $(CLYX_TMP)_stdlib.out > $(CLYX_TMP)_stdlib.diff; then \
	echo "stdlib fixture output mismatch: $$fixture"; \
	cat $(CLYX_TMP)_stdlib.diff; \
	rm -f $(CLYX_TMP)_stdlib.out $(CLYX_TMP)_stdlib.diff; exit 1; fi; \
	done; \
	rm -f $(CLYX_TMP)_stdlib.out $(CLYX_TMP)_stdlib.diff
	@if [ -z "$(HAVE_TLS_TOOLS)" ]; then \
	echo "lynxer: skipping $(notdir $(LYNXER_SERVER_TLS_FIXTURE)): needs curl and openssl on PATH"; \
	else \
	LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 $(CLYX) $(LYNXER_SERVER_TLS_FIXTURE) > $(CLYX_TMP)_tls.out 2>&1; \
	if [ $$? -ne 0 ]; then \
	echo "stdlib fixture failed: $(LYNXER_SERVER_TLS_FIXTURE)"; cat $(CLYX_TMP)_tls.out; \
	rm -f $(CLYX_TMP)_tls.out; exit 1; fi; \
	if ! diff -u $(LYNXER_SERVER_TLS_FIXTURE:.lynx=.expected) $(CLYX_TMP)_tls.out; then \
	echo "stdlib fixture output mismatch: $(LYNXER_SERVER_TLS_FIXTURE)"; \
	rm -f $(CLYX_TMP)_tls.out; exit 1; fi; \
	rm -f $(CLYX_TMP)_tls.out; fi
	@for fixture in $(LYNXER_MILESTONE7_NEW_FIXTURES) $(LYNXER_OWNERSHIP_FIXTURES) $(LYNXER_TUPLE_FIXTURES) $(LYNXER_RANGE_FIXTURES) $(LYNXER_LOWLEVEL_FIXTURES) $(LYNXER_MODULE_EXAMPLE_FIXTURES) $(LYNXER_FEATURE_FIXTURES); do \
	expected="$${fixture%.lynx}.expected"; \
	if [ ! -f "$$expected" ]; then \
	echo "missing expected output for $$fixture"; exit 1; fi; \
	run="$$fixture"; \
	if grep -q '__ARCH__' "$$fixture"; then \
	run="$(CLYX_TMP)_arch.lynx"; \
	sed -e "s/__ARCH__/$(SYSCALL_ARCH)/g" -e "s/__OS__/$(SYSCALL_OS)/g" "$$fixture" > "$$run"; fi; \
	output="$$($(CLYX) "$$run" 2>&1)"; \
	status=$$?; \
	rm -f $(CLYX_TMP)_arch.lynx; \
	expected_output="$$(cat "$$expected")"; \
	if [ $$status -ne 0 ]; then \
	echo "builtin fixture failed: $$fixture"; printf '%s\n' "$$output"; \
	exit 1; fi; \
	if [ "$$output" != "$$expected_output" ]; then \
	echo "builtin fixture output mismatch: $$fixture"; \
	echo "expected:"; printf '%s\n' "$$expected_output"; \
	echo "received:"; printf '%s\n' "$$output"; exit 1; fi; \
	done
	@$(CLYX) $(LYNXER_OPTIMIZER_FIXTURE) > $(CLYX_TMP)_opt.out 2>&1; \
	if [ $$? -ne 0 ]; then \
	echo "optimizer fixture failed: $(LYNXER_OPTIMIZER_FIXTURE)"; \
	cat $(CLYX_TMP)_opt.out; rm -f $(CLYX_TMP)_opt.out; exit 1; fi; \
	if ! diff -u $(LYNXER_OPTIMIZER_EXPECTED) $(CLYX_TMP)_opt.out; then \
	echo "optimizer fixture output mismatch"; rm -f $(CLYX_TMP)_opt.out; exit 1; fi
	@$(CLYX) --no-opt $(LYNXER_OPTIMIZER_FIXTURE) > $(CLYX_TMP)_noopt.out 2>&1; \
	if ! diff -u $(CLYX_TMP)_opt.out $(CLYX_TMP)_noopt.out; then \
	echo "optimized and --no-opt runs of the optimizer fixture differ"; \
	rm -f $(CLYX_TMP)_opt.out $(CLYX_TMP)_noopt.out; exit 1; fi; \
	rm -f $(CLYX_TMP)_opt.out $(CLYX_TMP)_noopt.out
	@LYNXER_OPT_REPORT=1 $(CLYX) $(LYNXER_OPTIMIZER_FIXTURE) > /dev/null 2> $(CLYX_TMP)_opt.report; \
	if ! grep -Eq 'constant folds=[1-9][0-9]*' $(CLYX_TMP)_opt.report || \
	   ! grep -Eq 'short-circuits=[1-9][0-9]*' $(CLYX_TMP)_opt.report || \
	   ! grep -Eq 'dead branches=[1-9][0-9]*' $(CLYX_TMP)_opt.report; then \
	echo "optimizer did not exercise every transformation class:"; \
	cat $(CLYX_TMP)_opt.report; rm -f $(CLYX_TMP)_opt.report; exit 1; fi; \
	rm -f $(CLYX_TMP)_opt.report
	@$(CLYX) $(LYNXER_OPTIMIZER_DEPRECATED_FIXTURE) > $(CLYX_TMP)_dep.out 2> $(CLYX_TMP)_dep.err; \
	if [ "$$(cat $(CLYX_TMP)_dep.out)" != "1" ]; then \
	echo "deprecated operator result changed under optimization"; \
	rm -f $(CLYX_TMP)_dep.out $(CLYX_TMP)_dep.err; exit 1; fi; \
	if ! grep -q "operator '&' is deprecated" $(CLYX_TMP)_dep.err; then \
	echo "optimizer swallowed the deprecation warning"; \
	rm -f $(CLYX_TMP)_dep.out $(CLYX_TMP)_dep.err; exit 1; fi; \
	rm -f $(CLYX_TMP)_dep.out $(CLYX_TMP)_dep.err
	@cp $(LYNXER_FORMATTER_INPUT) $(CLYX_TMP)_format.lynx; \
	$(CLYX) --format $(CLYX_TMP)_format.lynx > /dev/null || \
	{ echo "lynxer --format failed on the formatter fixture"; \
	rm -f $(CLYX_TMP)_format.lynx; exit 1; }; \
	if ! diff -u $(LYNXER_FORMATTER_EXPECTED) $(CLYX_TMP)_format.lynx; then \
	echo "formatter output mismatch"; rm -f $(CLYX_TMP)_format.lynx; exit 1; fi; \
	cp $(CLYX_TMP)_format.lynx $(CLYX_TMP)_format2.lynx; \
	$(CLYX) --format $(CLYX_TMP)_format2.lynx > /dev/null || \
	{ echo "second --format pass failed"; exit 1; }; \
	if ! diff -u $(CLYX_TMP)_format.lynx $(CLYX_TMP)_format2.lynx; then \
	echo "formatter is not idempotent"; \
	rm -f $(CLYX_TMP)_format.lynx $(CLYX_TMP)_format2.lynx; exit 1; fi; \
	$(CLYX) $(CLYX_TMP)_format.lynx > /dev/null || \
	{ echo "formatted file does not run"; exit 1; }; \
	cp $(LYNXER_FORMATTER_INPUT) $(CLYX_TMP)_oneline.lynx; \
	$(CLYX) --format-oneline $(CLYX_TMP)_oneline.lynx > /dev/null || \
	{ echo "lynxer --format-oneline failed"; exit 1; }; \
	if [ "$$(wc -l < $(CLYX_TMP)_oneline.lynx)" -ne 0 ]; then \
	echo "one-line formatter left newlines in the file"; \
	rm -f $(CLYX_TMP)_oneline.lynx; exit 1; fi; \
	$(CLYX) $(CLYX_TMP)_oneline.lynx > /dev/null || \
	{ echo "one-line formatted file does not run"; exit 1; }; \
	rm -f $(CLYX_TMP)_format.lynx $(CLYX_TMP)_format2.lynx $(CLYX_TMP)_oneline.lynx
	@$(CLYX) --validate-executeable > /dev/null || \
	{ echo "lynxer --validate-executeable reported a failure:"; \
	$(CLYX) --validate-executeable; exit 1; }
	@if [ -n "$(LYNXER_STDLIB_TEST_ALL)" ]; then \
	LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 LYNXER_SOUND_NULL=1 LYNXER_SKIP_DISPLAY=$(LYNXER_SKIP_DISPLAY) $(CLYX) $(LYNXER_STDLIB_TEST_ALL) > $(CLYX_TMP)_stdlib_all.out 2>&1; \
	if [ $$? -ne 0 ]; then \
	echo "consolidated stdlib test failed: $(LYNXER_STDLIB_TEST_ALL)"; \
	cat $(CLYX_TMP)_stdlib_all.out; \
	rm -f $(CLYX_TMP)_stdlib_all.out; exit 1; fi; \
	rm -f $(CLYX_TMP)_stdlib_all.out; \
	fi
	@LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 $(CLYX) $(LYNXER_DIR)/examples/game_clicker.lynx >/dev/null 2>&1 || \
	{ echo "example failed: $(LYNXER_DIR)/examples/game_clicker.lynx"; exit 1; }
	@rm -f $(CLYX_TMP)_stdin $(CLYX_TMP)_tui_stdin
	@echo "lynxer smoke test passed"

ifeq ($(LYNXER_RUST),1)
testLynxer: testRustLynxer checkRustLynxer
endif

# Run bounded, real-window graphics and game smoke tests. The caller must
# provide an X11 display with an OpenGL implementation (CI uses Xvfb + Mesa).
testLynxerGui: lynxerToolchain $(LYNXER_TARGET) $(LYNXER_NATIVE_BUILT)
	@test -n "$$DISPLAY" || { echo "lynxer: testLynxerGui requires an X11 display"; exit 1; }
	@for fixture in $(LYNXER_GUI_FIXTURES); do \
	expected="$${fixture%.lynx}.expected"; \
	output="$(CLYX_TMP)_gui.out"; \
	if ! timeout 30s env LYNXER_GRAPHICS_HEADLESS=0 LYNXER_GAME_HEADLESS=0 $(CLYX) "$$fixture" > "$$output" 2>&1; then \
	echo "windowed GUI fixture failed: $$fixture"; cat "$$output"; rm -f "$$output"; exit 1; fi; \
	if ! diff -u "$$expected" "$$output"; then \
	echo "windowed GUI fixture output mismatch: $$fixture"; rm -f "$$output"; exit 1; fi; \
	rm -f "$$output"; \
	done; \
	rm -f "$(CLYX_TMP)_gui.out"
	@echo "lynxer windowed GUI smoke tests passed"

# `lynxer --install` must produce a self-contained tree that resolves its
# stdlib from any working directory. The default prefix is /usr and needs root,
# so this gate installs into a throwaway prefix and drives the installed symlink
# from /tmp, where none of the repository's own stdlib paths exist.
# `lynxer --init` scaffolds a project; --build compiles into build/ and --run
# builds and executes it. Every artifact must stay inside build/.
# `global.` is no longer supported. Source runs and --lint must reject it with
# `deprecatedGlobalPrefix`; plain builtin/module calls work without the prefix.
testLynxerGlobalDeprecation: $(LYNXER_TARGET)
	@src="$(CLYX_TMP)_global_prefix.lynx"; \
	tooling="$(CLYX_TMP)_global_tooling.lynx"; \
	cleanup() { rm -f "$$src" "$$tooling" \
	$(CLYX_TMP)_gp.out $(CLYX_TMP)_gp.err \
	$(CLYX_TMP)_gp_lint.out $(CLYX_TMP)_gp_lint.err \
	$(CLYX_TMP)_gp_mod.out $(CLYX_TMP)_gp_mod.err; }; \
	printf 'fn setup(){ int total = 7; }\nfn main(){ println(global.total); global.println("ok"); }\n' > "$$src"; \
	if $(CLYX) "$$src" > $(CLYX_TMP)_gp.out 2> $(CLYX_TMP)_gp.err; then \
		echo "global-prefix program should have failed"; cleanup; exit 1; fi; \
	if ! grep -Fq "deprecatedGlobalPrefix" $(CLYX_TMP)_gp.err; then \
		echo "expected deprecatedGlobalPrefix error on a source run"; cat $(CLYX_TMP)_gp.err; cleanup; exit 1; fi; \
	if ! grep -Fq "no longer supported" $(CLYX_TMP)_gp.err; then \
		echo "global-prefix error did not explain removal"; cat $(CLYX_TMP)_gp.err; cleanup; exit 1; fi; \
	if $(CLYX) --lint "$$src" > $(CLYX_TMP)_gp_lint.out 2> $(CLYX_TMP)_gp_lint.err; then :; else :; fi; \
	if ! grep -Fq "deprecatedGlobalPrefix" $(CLYX_TMP)_gp_lint.err; then \
		echo "--lint did not report the global-prefix error"; cat $(CLYX_TMP)_gp_lint.err; cleanup; exit 1; fi; \
	printf 'fn setup(){ import("typing"); }\nfn main(){ println("ok"); }\n' > "$$tooling"; \
	if ! $(CLYX) "$$tooling" > $(CLYX_TMP)_gp_mod.out 2> $(CLYX_TMP)_gp_mod.err; then \
		echo "stdlib import without global. prefix failed"; cat $(CLYX_TMP)_gp_mod.err; cleanup; exit 1; fi; \
	if [ -s $(CLYX_TMP)_gp_mod.err ]; then \
		echo "stdlib import emitted unexpected diagnostics"; cat $(CLYX_TMP)_gp_mod.err; cleanup; exit 1; fi; \
	if [ "$$(cat $(CLYX_TMP)_gp_mod.out)" != "ok" ]; then \
		echo "stdlib import produced unexpected output"; cleanup; exit 1; fi; \
	cleanup; \
	echo "global-prefix removal passed."

testLynxerProject: $(LYNXER_TARGET)
	@project="$(CLYX_TMP)_project"; \
	suffix="$(if $(LYNXER_ON_WINDOWS),.exe,)"; \
	rm -rf "$$project"; mkdir -p "$$project"; \
	lynxer="$(abspath $(CLYX))"; \
	if ! (cd "$$project" && "$$lynxer" --init demo > /dev/null); then \
		echo "lynxer --init failed"; exit 1; fi; \
	for file in README src/main.lynx lynxer.config .gitignore build; do \
		if [ ! -e "$$project/$$file" ]; then \
			echo "lynxer --init did not create $$file"; rm -rf "$$project"; exit 1; fi; \
	done; \
	if ! grep -q '^entry = src/main.lynx' "$$project/lynxer.config"; then \
		echo "project config has no entry"; rm -rf "$$project"; exit 1; fi; \
	if ! grep -q '^build/' "$$project/.gitignore"; then \
		echo "project .gitignore does not ignore build/"; rm -rf "$$project"; exit 1; fi; \
	if ! (cd "$$project" && "$$lynxer" --build > /dev/null); then \
		echo "lynxer --build failed"; rm -rf "$$project"; exit 1; fi; \
	if [ ! -x "$$project/build/demo$$suffix" ]; then \
		echo "lynxer --build did not produce build/demo$$suffix"; rm -rf "$$project"; exit 1; fi; \
	output="$$(cd "$$project" && "$$lynxer" --run 2>/dev/null)"; \
	status=$$?; \
	if [ "$$status" -ne 0 ]; then \
		echo "lynxer --run exited $$status"; rm -rf "$$project"; exit 1; fi; \
	if ! printf '%s\n' "$$output" | grep -Fxq "Hello, Lynxer!"; then \
		echo "lynxer --run output mismatch: $$output"; rm -rf "$$project"; exit 1; fi; \
	stray="$$(cd "$$project" && find . -maxdepth 1 -type f ! -name README ! -name .gitignore ! -name lynxer.config -print)"; \
	if [ -n "$$stray" ]; then \
		echo "build artifacts escaped build/: $$stray"; rm -rf "$$project"; exit 1; fi; \
	if (cd "$$project" && "$$lynxer" --init demo > /dev/null 2>&1); then \
		echo "lynxer --init overwrote an existing project"; rm -rf "$$project"; exit 1; fi; \
	mkdir -p "$$project/empty"; \
	if (cd "$$project/empty" && "$$lynxer" --build > /dev/null 2>&1); then \
		echo "lynxer --build succeeded without lynxer.config"; rm -rf "$$project"; exit 1; fi; \
	rm -rf "$$project"; \
	echo "OK: Lynxer project commands passed."

testLynxerInstall: lynxerToolchain $(LYNXER_TARGET) $(LYNXER_NATIVE_BUILT)
	@rm -rf $(LYNXER_INSTALL_PREFIX)
	@printf 'fn setup(){ import("math"); }\nfn main(){ println(math.sqrt(9)); }\n' > $(CLYX_TMP)_install.lynx
	@LYNXER_PREFIX="$(CURDIR)/$(LYNXER_INSTALL_PREFIX)" $(CLYX) --install > /dev/null
	@if [ ! -x "$(CURDIR)/$(LYNXER_INSTALLED_BIN)" ]; then \
	echo "install did not create $(LYNXER_INSTALLED_BIN)"; exit 1; fi
	@output="$$(cd /tmp && "$(CURDIR)/$(LYNXER_INSTALLED_BIN)" "$(CURDIR)/$(CLYX_TMP)_install.lynx")"; \
	if [ "$$output" != "3" ]; then \
	echo "installed interpreter did not resolve imports from /tmp: $$output"; \
	rm -f $(CLYX_TMP)_install.lynx; exit 1; fi
	@listing="$$(cd /tmp && "$(CURDIR)/$(LYNXER_INSTALLED_BIN)" --list-stdlibs)"; \
	if ! printf '%s\n' "$$listing" | grep -Fqx "  math"; then \
	echo "installed --list-stdlibs did not find the stdlib"; \
	rm -f $(CLYX_TMP)_install.lynx; exit 1; fi
	@LYNXER_PREFIX="$(CURDIR)/$(LYNXER_INSTALL_PREFIX)" $(CLYX) --uninstall > /dev/null
	@if [ -e "$(CURDIR)/$(LYNXER_INSTALLED_BIN)" ] || [ -e "$(CURDIR)/$(LYNXER_INSTALL_PREFIX)/lib/lynxer" ]; then \
	echo "uninstall left files under $(LYNXER_INSTALL_PREFIX)"; exit 1; fi
	@rm -rf $(LYNXER_INSTALL_PREFIX)
	@rm -f $(CLYX_TMP)_install.lynx
	@echo "lynxer install test passed"

# Architecture-specific syscall gates. `uname -m` is asserted so the AMD64 and
# ARM64 CI jobs each run the matching fixture and a mistake fails loudly rather
# than testing the wrong architecture.
testLynxerAmd64Syscalls: lynxerToolchain $(LYNXER_TARGET)
	@test "$$(uname -m)" = "x86_64" || \
	{ echo "lynxer: $(notdir $(LYNXER_AMD64_SYSCALL_FIXTURE)) requires an x86_64 host (uname -m = $$(uname -m))"; exit 1; }
	@$(CLYX) $(LYNXER_AMD64_SYSCALL_FIXTURE) > $(CLYX_TMP)_amd64_syscalls.out 2>&1; \
	status=$$?; \
	if [ $$status -ne 0 ]; then \
	echo "amd64 syscall fixture failed (status $$status)"; \
	cat $(CLYX_TMP)_amd64_syscalls.out; \
	rm -f $(CLYX_TMP)_amd64_syscalls.out; exit 1; fi; \
	if ! diff -u $(LYNXER_AMD64_SYSCALL_FIXTURE:.lynx=.expected) $(CLYX_TMP)_amd64_syscalls.out; then \
	echo "amd64 syscall fixture output mismatch"; \
	rm -f $(CLYX_TMP)_amd64_syscalls.out; exit 1; fi; \
	rm -f $(CLYX_TMP)_amd64_syscalls.out
	@echo "lynxer amd64 syscall fixture passed"

testLynxerArm64Syscalls: lynxerToolchain $(LYNXER_TARGET)
	@test "$$(uname -m)" = "aarch64" || \
	{ echo "lynxer: $(notdir $(LYNXER_ARM64_SYSCALL_FIXTURE)) requires an aarch64 host (uname -m = $$(uname -m))"; exit 1; }
	@$(CLYX) $(LYNXER_ARM64_SYSCALL_FIXTURE) > $(CLYX_TMP)_arm64_syscalls.out 2>&1; \
	status=$$?; \
	if [ $$status -ne 0 ]; then \
	echo "arm64 syscall fixture failed (status $$status)"; \
	cat $(CLYX_TMP)_arm64_syscalls.out; \
	rm -f $(CLYX_TMP)_arm64_syscalls.out; exit 1; fi; \
	if ! diff -u $(LYNXER_ARM64_SYSCALL_FIXTURE:.lynx=.expected) $(CLYX_TMP)_arm64_syscalls.out; then \
	echo "arm64 syscall fixture output mismatch"; \
	rm -f $(CLYX_TMP)_arm64_syscalls.out; exit 1; fi; \
	rm -f $(CLYX_TMP)_arm64_syscalls.out
	@echo "lynxer arm64 syscall fixture passed"

clean:
	@find . -name '__pycache__' -type d -exec rm -rf {} + 2>/dev/null || true
	@find . -name '*.pyc' -delete 2>/dev/null || true
	@rm -f $(CLYX_TMP)_* 2>/dev/null || true
	@echo "✓ Cleaned transient files."

cleanLynxer:
	@rm -f $(LYNXER_TARGET) $(LYNXER_TARGET)-arm64 $(LYNXER_OBJECTS) $(LYNXER_OBJECTS_ARM64)
	@rm -f $(LYNXER_FFI_BUILD_LOG) $(LYNXER_FFI_NATIVE_LIBS)
	@rm -f $(LYNXER_NATIVE_MODULES) $(LYNXER_SIGNATURE_MODULE) $(LYNXER_SHARED) $(LYNXER_SHARED_IMPORT) $(CLYX_TMP)_*
	@rm -rf $(LYNXER_INSTALL_PREFIX)
	@rm -f $(LYNXER_DIR)/stdlib/ffi.so
	@rm -rf $(LYNXER_DIR)/build $(LYNXER_RUST_DIR)/target $(LYNXER_RUST_DIR)/*/target
	@echo "✓ Cleaned Lynxer build artifacts."

# Arch packaging artifacts: the staged payload and packages produced by
# buildLynxerArch/packageArch (dist/), stale Arch packaging files from older
# flows, and makepkg's src/pkg trees plus package/tarball outputs under
# packaging/aur. Tracked files (PKGBUILD, .SRCINFO) are never touched.
cleanArch:
	@rm -rf $(DIST_DIR)/packages $(DIST_DIR)/payload $(DIST_DIR)/pkg $(DIST_DIR)/src
	@rm -f $(DIST_DIR)/PKGBUILD $(DIST_DIR)/lynxer-*.pkg.tar.*
	@find packaging/aur -mindepth 2 -maxdepth 2 -type d \( -name src -o -name pkg \) -exec rm -rf {} + 2>/dev/null || true
	@find packaging/aur -mindepth 2 -maxdepth 2 -type f \( -name '*.pkg.tar.*' -o -name '*.tar.gz' -o -name '*.tar.zst' -o -name '*.tar.xz' -o -name '*.zip' \) -delete 2>/dev/null || true
	@echo "✓ Cleaned Arch packaging artifacts."

cleanAll: clean cleanLynxer cleanArch cleanWynxer cleanBobcat
	@echo "✓ Cleaned all generated build artifacts."

# Print the absolute path of every produced artifact.
where:
	@echo "Lynxer build outputs (absolute paths):"
	@echo "  Interpreter executable : $(abspath $(LYNXER_TARGET))"
	@echo "  Debug interpreter      : $(abspath $(LYNXER_DEBUG_TARGET))"
	@echo "  Rust debug interpreter : $(abspath $(RUST_LYNXER_DEBUG_BIN))"
	@echo "  ARM64 interpreter      : $(abspath $(LYNXER_TARGET)-arm64)"
	@echo "  Embedding SDK          : $(abspath $(LYNXER_SDK_DIR))"
	@echo "  Runtime bundle         : $(abspath $(DIST_DIR)/$(LYNXER_DIST_NAME).tar.gz)"
	@echo "  Arch package payload   : $(abspath $(DIST_DIR)/payload)/<arch>"
	@echo "  Arch packages          : $(abspath $(DIST_DIR)/packages)/<arch>"
	@echo "  Stdlib modules         : $(abspath $(LYNXER_DIR)/stdlib)"
	@echo "Sister projects:"
	@echo "  Wynxer binary          : $(abspath $(WYNXER_BIN))"
	@echo "  Bobcat CLI IDE         : $(abspath $(BOBCAT_CLI_BIN))"
	@echo "  Bobcat GUI IDE         : $(abspath $(BOBCAT_IDE_BIN))"

help:
	@echo "Lynxer - make targets"
	@echo ""
	@echo "Build:"
	@echo "  make build / make all                  Build Lynxer + Wynxer + Bobcat"
	@echo "  make buildLynxer                       Same as build (C++ + Rust backends)"
	@echo "  make buildStdlib                       Build only the stdlib modules (C++ + Rust)"
	@echo "  make buildLynxerArm64                  Cross-build the aarch64 interpreter"
	@echo "  make buildLynxerArch                   Build an Arch Linux package (needs root)"
	@echo "  make cargo                             Build only the Rust backends + FFI engine"
	@echo "  make dist                              Bundle a relocatable runtime into dist/"
	@echo "  make sdk                               Stage the embedding SDK headers/libs"
	@echo "  make buildWynxer                       Build the Wynxer web language (release)"
	@echo "  make buildRustLynxer                   Build the Rust interpreter port"
	@echo "  make debugLynxer                       Build the C++ interpreter (debug, -O0 -g)"
	@echo "  make debugRustLynxer                   Build the Rust interpreter port (debug)"
	@echo "  make debugAll                          Build both debug interpreters"
	@echo "  make stageRustLynxer                   Build and stage the Rust port binary"
	@echo "  make distRustLynxer                    Bundle the standalone Rust port into dist/"
	@echo "  make testRustLynxer                    Run the Rust port's tests"
	@echo "  make checkRustLynxer                   Build both interpreters and run the parity harness"
	@echo "  make diffRustLynxer                    Differential-test generated programs against C++"
	@echo "  make buildBobcat                       Build the unified Bobcat IDE (terminal + GUI)"
	@echo "  make buildAll                          Everything (same as build)"
	@echo ""
	@echo "Test / check:"
	@echo "  make test / make testLynxer            Suite: Lynxer + Wynxer + Bobcat"
	@echo "  make testAll                          All suites (same as test)"
	@echo "  make testWynxer                       Wynxer unit tests"
	@echo "  make testBobcat                       Bobcat workspace tests"
	@echo "  make check                             Lint syntax.lynx, then run the suite"
	@echo "  make checkAll                          All checks (Lynxer + Wynxer + Bobcat)"
	@echo "  make lint                              Clippy (-D warnings) + Python lint"
	@echo "  make checkAur                          Validate all AUR PKGBUILDs"
	@echo "  make testRustMigration                 Rust migration slice tests"
	@echo "  make checkWindowsParity                Windows fixture parity report"
	@echo "  make testLynxerGui                     Graphics fixtures (needs a display)"
	@echo "  make testLynxerInstall                 --install into a throwaway prefix"
	@echo "  make testLynxerProject                --init / --build / --run project workflow"
	@echo "  make testLynxerGlobalDeprecation      global. prefix removal/rejection"
	@echo "  make testLynxerAmd64Syscalls           amd64 syscall fixtures (x86_64 host)"
	@echo "  make testLynxerArm64Syscalls           arm64 syscall fixtures (aarch64 host)"
	@echo "  make testPackageManifests              Windows package manifest renderer"
	@echo "  make benchLynxer                       Performance report"
	@echo ""
	@echo "Clean:"
	@echo "  make clean                             Remove transient files"
	@echo "  make cleanLynxer                       Remove Lynxer build artifacts"
	@echo "  make cleanArch                         Remove Arch packaging artifacts"
	@echo "  make cleanAll                          Remove all generated artifacts"
	@echo "  make cleanWynxer                       Remove Wynxer target/ and example build/"
	@echo "  make cleanBobcat                       Remove both Bobcat target/ directories"
	@echo ""
	@echo "Information:"
	@echo "  make where                             Print the absolute path of every output"
	@echo "  make help                              Show this help (bare 'make' does this too)"
	@echo ""
	@echo "Where the executable is:"
	@echo "  $(abspath $(LYNXER_TARGET))"
	@echo "  Run: ./$(LYNXER_TARGET) <file.lynx>"
	@echo ""
	@echo "Lynxer source commands:"
	@echo "  ./lynxer/lynxer --version"
	@echo "  ./lynxer/lynxer --init [name]        (scaffold a Lynxer project)"
	@echo "  ./lynxer/lynxer --build              (compile the project into build/)"
	@echo "  ./lynxer/lynxer --run                (build and run the project)"
	@echo "  ./lynxer/lynxer --format <file.lynx>"
	@echo "  ./lynxer/lynxer --format-oneline <file.lynx>"
	@echo "  ./lynxer/lynxer --ast <file.lynx>"
	@echo "  ./lynxer/lynxer --lint <file.lynx>"
	@echo ""
	@echo "Sister project commands:"
	@echo "  $(abspath $(WYNXER_BIN)) init [name]   (scaffold a Wynxer project)"
	@echo "  $(abspath $(WYNXER_BIN)) build [path]  (generate HTML/JS/CSS)"
	@echo "  $(abspath $(WYNXER_BIN)) --add <pkg>   (npm install + .wynxcfg)"
	@echo "  $(abspath $(BOBCAT_CLI_BIN)) [file]    (terminal IDE)"
	@echo "  $(abspath $(BOBCAT_IDE_BIN))           (GUI IDE)"

checkLynxerVersion: $(LYNXER_TARGET)
	@version="$$($(CLYX) --version)"; \
	echo "Lynxer version: $$version"; \
	if [ "$$version" = "Lynxer 0.1.9b1" ]; then \
		echo "error: forbidden Lynxer version 'Lynxer 0.1.9b1' detected; aborting."; \
		exit 1; \
	fi
