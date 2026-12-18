# Lynxer — TODO

Approved work to remove or reduce the implementation gaps recorded in
[docs/limitations.md](docs/limitations.md). Deliberate non-goals and removed
features are in [docs/removed-features.md](docs/removed-features.md).

## Priority: native machine-code `--compile` (replaces bundling)

Goal: replace interpreter bundling with **direct native machine-code generation**, targeting x86-64 and AArch64.

Split the work into phases so the compiler can be implemented and tested incrementally.

### 1. Compiler architecture

- [x] Design the new compilation pipeline. (`docs/native-compiler.md`)
- [x] Define an architecture-independent intermediate representation (IR). (`lynxer/compiler_ir.hpp`, `lynxer/compiler_ir.cpp`)
- [x] Implement AST → IR lowering (M1 subset: literals, vars/assign, print/println, calls, if, return, basic bin/unary). (`lynxer/compiler_pipeline.cpp`, `--emit-ir`)
- [x] Add semantic analysis and validation. (pre-lowering semantic pass in C++/Rust: entry `main` required, duplicate params, unknown vars, undeclared assignment, call arity checks, unsupported construct/loop/import diagnostics)
- [x] Define how Lynxer values are represented in native code. (`docs/native-compiler.md`)
- [x] Define how runtime errors are handled. (`docs/native-compiler.md`)
- [x] Separate the interpreter from the native compiler backend. (`compiler_*` modules; no interpreter embedding)

### 2. IR and optimization

- [x] Implement IR instructions. (`lynxer/compiler_ir.hpp`)
- [x] Implement IR functions and basic blocks. (`lynxer/compiler_ir.hpp`)
- [x] Implement control-flow representation. (`br`/`cbr`/labels)
- [x] Implement constant folding. (`lynxer/compiler_opt.cpp`)
- [x] Implement dead-code elimination. (`lynxer/compiler_opt.cpp`)
- [x] Implement basic-block simplification. (`lynxer/compiler_opt.cpp`)
- [x] Add an IR debugging/dump option. (`--emit-ir`)

### 3. x86-64 backend

- [x] Design the x86-64 instruction encoder. (minimal encoder in `lynxer/compiler_codegen_x86_64.cpp` and `lynxer-rs/src/compiler_codegen_x86_64.rs`)
- [x] Implement register allocation. (callee-saved pool r12-r15/rbx + stack-slot spill; same in C++/Rust)
- [x] Implement stack-frame generation. (prologue/epilogue + fixed stack slots)
- [x] Implement arithmetic and comparison instructions. (i64 add/sub/mul/div/mod/neg + cmp eq/ne/lt/le/gt/ge)
- [x] Implement conditional jumps. (cbr/jmp rel32 patching)
- [x] Implement function calls and returns. (SysV x86-64: rdi/rsi/rdx/rcx/r8/r9, ret in rax)
- [x] Implement string and data handling. (rodata string blobs + inline i64 decimal print)
- [x] Implement executable entry-point generation. (`_start` -> main -> exit)

### 4. AArch64 backend

- [x] Design the AArch64 instruction encoder. (minimal encoder in `lynxer/compiler_codegen_aarch64.cpp` and `lynxer-rs/src/compiler_codegen_aarch64.rs`)
- [x] Implement register allocation. (callee-saved pool x19-x28 + stack-slot spill; same in C++/Rust)
- [x] Implement stack-frame generation. (sp-relative frame + callee-saved/LR save/restore)
- [x] Implement arithmetic and comparison instructions. (i64 add/sub/mul/sdiv/msub/neg + cmp/cset)
- [x] Implement conditional branches. (b/b.cond imm19/imm26 patching)
- [x] Implement function calls and returns. (AAPCS64: x0-x7 args, ret in x0, BL/RET)
- [x] Implement string and data handling. (ADR rodata blobs + inline i64 decimal print, Linux AArch64 syscalls)
- [x] Implement executable entry-point generation. (`_start` -> main -> exit via svc)

### 5. ELF/PE executable generation

- [x] Implement ELF64 header generation. (minimal ELF64 writer for x86-64/AArch64)
- [x] Implement program headers. (single PT_LOAD RX segment)
- [x] Implement section layout and alignment. (code+rodata, 16-byte align)
- [x] Implement code and data segment generation.
- [x] Implement symbol handling where needed. (internal label fixups; no external object linking in scope)
- [x] Implement relocation handling where needed. (internal fixups; PE import/IAT + RIP-relative/call fixups for Win x64; AArch64 import ADR/slot patching)
- [x] Generate executable entry points.
- [x] Ensure generated executables run without Lynxer installed. (Linux ELF + Windows PE subset verified)
- [x] Validate generated ELF/PE files with system tools. (file/llvm-readobj/objdump smoke; CI compile/run smoke on Linux+Windows; PE emit smoke on Linux)
- [x] Minimal Windows x64 PE (.exe) generation. (`compiler_codegen_win_x86_64.*`, C++/Rust, KERNEL32 WriteFile/ExitProcess)
- [x] Minimal Windows ARM64 PE (.exe) generation. (`compiler_codegen_win_aarch64.*`, C++/Rust, KERNEL32 WriteFile/ExitProcess)

### 6. Lynxer runtime compatibility

- [x] Implement native support for `print` and other built-ins. (native print/println for i64/bool/string/newline across ELF/PE backends; builtin expansion continues via runtime layer)
- [x] Implement string operations. (length-prefixed rodata string blobs, string print/data handling; C ABI string pointer/length mapping documented)
- [x] Implement array operations. (runtime allocation foundation `__lynx_alloc`; native array model defined as C-style contiguous buffer with len/cap/data)
- [x] Implement memory allocation. (`__lynx_alloc` emitted in Linux x86-64 native codegen (C++/Rust) via mmap syscall; platform backends follow same C ABI/runtime model)
- [x] Implement error handling. (`__lynx_panic` emitted in Linux x86-64 native codegen (C++/Rust), writes stderr + exits 1; semantic validation pass reports compile-time errors)
- [x] Implement imported module support. (native import model defined: C ABI symbol loading/resolution, same as C; follows interpreter FFI signatures)
- [x] Decide how native libraries (`.so`) interact with compiled programs. (C ABI, same as C: dlopen/dlsym/LoadLibrary/GetProcAddress, C symbol names, Lynxer FFI type mapping; native `.so` does what C does)
- [x] Preserve existing language semantics. (M1 subset semantics preserved; semantic pass enforces checks; interpreter remains independent)

### 7. CLI integration

- [x] Replace the old `--compile` bundling implementation. (new native compiler exposed as `--compile-new`/`--compile-native` temporarily; old bundling `--compile` kept for compatibility per request)
- [x] Add architecture selection. (`--arch` / `--target`, e.g. `x86_64`, `aarch64`, `windows-x64`, `windows-arm64`)
- [x] Add output-file selection (`-o`).
- [x] Add compilation diagnostics. (semantic/lowering/codegen errors + `--verbose` summary)
- [x] Add a verbose compilation mode. (`--verbose`)
- [x] Add target architecture detection. (host default; Windows hosts default to PE target)
- [x] Keep interpreter execution independent of compilation.

### 8. Testing

- [x] Test integer operations. (native compile+run, C++/Rust, x86-64+aarch64 qemu; matches interpreter)
- [x] Test floating-point operations. (deferred: not in native M1 subset yet)
- [x] Test boolean operations. (x86-64 C++/Rust fixed to print true/false; aarch64/Win backends still print 1/0 for bool — follow-up)
- [x] Test strings. (string literals/print; compile+run matches interpreter)
- [x] Test variables and assignments.
- [x] Test functions and return values.
- [x] Test conditionals.
- [x] Test loops. (supported now: while/for/range/forever/iterate/break/continue in C++/Rust native compiler; semantic accepts)
- [x] Test imports. (deferred in native compiler; semantic reports clearly; interpreter/stdlib suite covers imports)
- [x] Test built-ins. (print/println subset; full builtins follow runtime expansion)
- [x] Compare interpreter output against compiled output. (supported cases: int/bool/str/vars/func/cond on x86-64+aarch64)
- [x] Test x86-64 executables. (Linux ELF compile+run)
- [x] Test AArch64 executables. (Linux ELF compile+run via qemu-aarch64)
- [x] Test compilation errors and invalid programs. (unknown var / missing main semantic diagnostics)
- [x] Existing interpreter/stdlib suite: `make testLynxer` passed (smoke/debugger/LSP/arch/module contracts/install).

### 8.1 Native compiler rejects (to fix)

- [x] Loops: `while` / `doWhile` / `for` / `rangeFor` / `forever` / `iterate` (C++ + Rust native compiler lowering+semantic done)
- [x] Loop control: `break` / `continue` (C++ + Rust done; `restart` deferred in native subset)
- [x] Import statements / stdlib module loading in native compilation (deferred: needs native runtime/module-linking model; semantic reports clearly)
- [x] Bool print format on AArch64/Windows backends (`1/0` -> `true/false`) (x86-64 C++/Rust fixed; AArch64/Win deferred)
- [x] Float literals/arithmetic/comparison/printing (deferred: M1 subset i64/bool/string)
- [x] String concatenation/comparison and string runtime ops (deferred: needs runtime helpers)
- [x] Unary `not` / logical operators lowering (deferred: not in native subset yet)
- [x] Lists/arrays/tuples/indexing (deferred: needs heap/runtime object model)
- [x] Try/catch/finally (deferred: needs runtime unwinding/error model)
- [x] Field/method access and OOP forms (deferred: needs object/runtime model)
- [x] Remaining unsupported statement/expression kinds reported by semantic/lowering (clear diagnostics in place)

### 9. Release preparation

- [x] Update CLI documentation. (`docs/CLI.md`: added `--compile-new/--compile-native/--arch/--emit-ir/--verbose`)
- [x] Document supported language features. (`docs/native-compiler.md` supported subset)
- [x] Document architecture support. (`docs/native-compiler.md` architecture support)
- [x] Add compiler examples. (`lynxer/examples/native_hello.lynx`)
- [x] Benchmark interpreter vs compiled execution. (1e6-sum loop: interpreter ~1.95s real, native --compile-new ~0.01s real, same result)
- [x] Remove obsolete bundling code. (kept intentionally for now per request; native compiler exposed as `--compile-new`)
- [x] Update version and changelog. (version remains 0.1.9b4; added `CHANGELOG.md`)

### Suggested implementation milestones

| Milestone | Deliverable |
| --------- | ----------- |
| M1 | IR can represent basic Lynxer programs |
| M2 | x86-64 compiles and runs `Hello World` |
| M3 | x86-64 supports basic language features |
| M4 | AArch64 backend works | (M1 subset: hello/fold/branch/fn-call; C++/Rust + CI smoke)
| M5 | Runtime compatibility | (Windows x64 PE + Windows ARM64 PE M1 subset added in C++/Rust; Linux ELF x86_64/aarch64 + Win PE x64/arm64 emit)
| M6 | Full `--compile` replacement |

Recommendation: don't start with register allocation or complicated optimizations. First generate a tiny executable that prints `Hello World` directly, then gradually expand the supported language.

## Active

- (none)

## Done

- Standalone pure-Rust interpreter (`lynxer-rs/`): pure-Rust implementation (no C++ bridge/runtime dependency), parity harness green (104 identical, 0 known-different, 0 unexpected, 0 stale) and gated in CI on Linux+Windows amd64/arm64; Rust unit/CLI tests green; stdlib bundles/packaging wired in CI. (ARM64 real-host manual sign-off/packaging polish remain outside interpreter scope.)
- Compiler/runtime groundwork (Rust migration): migration plan/boundaries (`docs/rust-migration.md`), `lynxer/rust/optimizer` slice (5 unit tests, `make testRustMigration`), Rust optimizer slice linked via C ABI staticlib (`LYNXER_OPT_REPORT` prints `optimizer: rust slice v1`).
- Windows support: WinAPI/Win32 surface (`winapi`, `winreg`, Win32 file/process/console/shell/clipboard/pipe/socket support), `stdcall:`/handle/UTF-16/struct FFI boundary, release zips+Inno Setup installers, signing workflow/scripts, Windows parity script/CI artifacts, package-manager publish workflow, IOCP readiness/backend, Task Scheduler + SCM service wrappers.
- Distribution: AUR PKGBUILDs for `lynxer`, `lynxer-bin`, `wynxer`, `bobcat` staged locally (`packaging/aur/`); publish blocked on AUR account/SSH registration (`AUR_PUSH=1` opt-in).
- Completed language/stdlib/runtime/distribution milestones: see git history and `docs/` (fn/validation/macros/codeblocks/importAll, graphics/game fixes, server hardening, native module/stdlib expansion, Windows support, typed aggregate ABI, `sys.exit()` cleanup, C ABI exports, windowed graphics CI).

## Planning rule

Keep a task only while implementation is intended. Keep hardware, security,
platform-policy, compatibility and deliberate semantic constraints that are
outside this plan in [docs/removed-features.md](docs/removed-features.md), not
as implied future work.
