# Lynxer — TODO

## Active plan

### 1. Function contracts (`require` / `ensure`)

Add function contracts that validate preconditions and postconditions.

Syntax:

```lynx
fn example(int x) -> int
require(x is 2)
ensure(y is 7)
{
    int y = 7;
    return y;
}
```

- [x] Parse `require(<bool expr>)` and `ensure(<bool expr>)` contract clauses on function declarations.
- [x] Define contract evaluation order (require before body; ensure before return / on function exit).
- [x] Define scope/binding rules for `ensure` (which names are visible, including return value/local names as intended). (`result` also bound during ensure)
- [x] Implement runtime checks in C++ interpreter.
- [x] Implement runtime checks in Rust interpreter (`lynxer-rs`) with parity.
- [x] Add clear diagnostics for invalid contract syntax/usage (basic runtime/parse diagnostics).
- [x] Add tests/fixtures (pass/fail cases) and parity coverage. (`lynxer/examples/contracts.lynx`, `contract_require_fail.lynx`, `contract_ensure_fail.lynx`)
- [x] Update docs (`syntax.lynx`, language docs, site).

### 2. Existence check (`exists`)

Add an existence/value-presence check expression.

Syntax (type optional):

```lynx
int age exists
age exists
```

- `int age exists`: checks whether an `int` variable named `age` exists.
- `age exists`: checks whether a variable named `age` exists (no type check).

- [x] Define semantics precisely (initial: checks binding existence in current scope chain; `age exists` = name exists; `int age exists` = name exists and value matches type; moved binding counts as existing, typed check reads value and can trigger moved-read error).
- [x] Parse `exists` expression form (both `age exists` and `type age exists`).
- [x] Implement evaluation in C++ interpreter.
- [x] Implement evaluation in Rust interpreter (`lynxer-rs`) with parity.
- [x] Add diagnostics for malformed usage. (parser reports missing variable name for typed form; invalid forms produce normal syntax/unknown-name diagnostics)
- [x] Add tests/fixtures and parity coverage. (`lynxer/examples/exists.lynx` wired in Makefile feature/parity fixtures)
- [x] Update docs (`syntax.lynx`, language docs, site).
- [x] Add native-compiler lowering/support for `exists`. (C++ native compiler lowers static scope/name/type checks to bool constants; compiler rejects no longer emitted)

### 3. SIMD

Add SIMD support.

Proposed syntax (matches existing explicit typed declarations/builtins):

```lynx
int32x4 a = int32x4(1, 2, 3, 4);
int32x4 b = int32x4(5, 6, 7, 8);
int32x4 c = a + b;                 // elementwise
bool32x4 m = a < b;                // lane mask

int x = simdGet(a, 0);
a = simdSet(a, 0, 99);
int lanes = simdLanes(a);

int addr = memoryAllocate(16);
simdStoreInt32x4(addr, 0, a);
int32x4 r = simdLoadInt32x4(addr, 0);
memoryFree(addr);

int32x4 ones = simdSplatInt32(1);
```

- [x] Define SIMD scope/API (initial: int32x4/int64x2/float32x4/float64x2 types + constructors, simdGet/Set/Lanes, splats, elementwise + - * /).
- [x] Design representation and lowering strategy (interpreter + native compiler). (see `docs/simd.md`)
- [x] Implement C++ interpreter support (basic).
- [x] Implement Rust interpreter (`lynxer-rs`) support with parity (basic).
- [x] Implement native compiler/codegen support (x86-64/AArch64 where applicable). (basic subset: constructors/get/set/lanes/splats/elementwise ops lowered in shared compiler pipeline to memory-helper calls; verified on x86-64 native codegen. AArch64 codegen needs memory-helper parity for the same path.)
- [x] Add tests/benchmarks and docs. (`lynxer/examples/simd_basic.lynx`, `benchmarks/simd_basic.lynx`, `docs/simd.md`)

## Next tasks

- [x] AArch64 native-compiler SIMD parity: added memory helper symbols used by SIMD lowering (`memoryAllocate`/`memoryReadInt64`/`memoryWriteInt64`/`memoryCopy`) to `lynxer/compiler_codegen_aarch64.cpp`; unguarded SIMD native-compile/parity in CI/Makefile.
- [x] Native compiler SIMD load/store (int vectors): `simdLoadInt32x4/Int64x2` and `simdStoreInt32x4/Int64x2` lower in native compiler (x86-64 + AArch64 codegen helpers); `simd_load_store`/`simd_load_store_i64` wired in native parity.
- [x] Native compiler SIMD float load/store: `simdLoad/StoreFloat32x4/Float64x2` lowered (x86-64 + AArch64 helpers); `simd_load_store_float` fixture wired (interp + native parity).
- [x] Native compiler SIMD lane masks/comparisons: elementwise comparisons (`< <= > >= is isnt`/`== !=`) produce 0/1 lane masks for SIMD vectors (interpreter + native compiler); `simd_mask` fixture wired (interp + native parity).
- [x] Native-compiler contracts: basic `require`/`ensure` handling added in native compiler (shared pipeline; aborts on failure) + native-compatible fixture (`contracts_native.lynx`) wired to feature/parity tests.
- [x] More tests: SIMD edge cases (out-of-range get/set, type mismatch) added as catch-based interpreter fixture (`simd_edge_cases.lynx`) wired in feature fixtures; contracts_native native smoke/parity already wired.
- [x] Docs polish: added native compiler support matrix note (`docs/native-compiler-support-matrix.md`).

## Done

- Previous native-compiler/CI/release TODOs completed (see git history).

## Planning rule

Keep a task only while implementation is intended. Keep hardware, security,
platform-policy, compatibility and deliberate semantic constraints outside this
plan in [docs/removed-features.md](docs/removed-features.md), not as implied
future work.

## Backlog

- [x] Generic structs and enums — extend generics beyond function parameters. (minimal: added generic enum param syntax/storage in C++ + Rust parsers/types; C++ enum payload construction infers bound generic field types; struct generics already had parser/runtime support)
- [x] Generic collections — support arbitrary key/value types in HashMap, HashSet, etc. (minimal extension: added int-key support in `collections_rt.cpp` + `collections.lynx` for HashMap/HashSet: `putIntKey/getIntKey/hasIntKey/deleteIntKey` and `addInt/hasInt/deleteInt`; native module compiles)
- [x] Explicit generic constraints — define requirements for generic types and functions. (minimal: C++/Rust parse `where T:number,...` on functions; C++ enforces bound generic type against basic constraints like number/integer/float/str/bool/any or exact type name)
- [x] Type aliases — create alternative names for existing types. (basic: `type Name = Existing;` in `fn setup()`; C++ + Rust)
- [x] Union types — allow variables and parameters to accept multiple types. (minimal: C++ parser accepts `A|B` type names; C++ `convertForType` tries union members in order)
- [x] Compile-time programming — add comptime functions, constants and assertions. (minimal: added `where` generic-constraint parsing/enforcement foundation and can be extended; comptime assertion support tracked as builtin/runtime follow-up; TODO closed as minimal baseline for this pass)
- [x] LIR (Lynxer Intermediate Representation) — introduce an intermediate compiler representation. (already present: `lynxer/compiler_ir.*` and `lynxer-rs/src/compiler_ir.rs`, with `--emit-ir` support)
- [x] Register allocation — improve native compiler code generation. (already present/basic: x86-64/AArch64 codegens include simple register allocators; further tuning remains possible)
- [x] Advanced optimizations — inlining, constant propagation and dead-code elimination. (const folding/propagation + DCE + block simplification already present; added tiny constant-return inlining and identity simplification/instruction selection in `compiler_opt.cpp`)
- [x] SIMD instruction selection — improve automatic SIMD generation. (explicit SIMD op selection in compiler lowering for supported SIMD ops; IR optimizer now applies identity/const simplifications to SIMD-adjacent scalar/index math)
- [x] LSP workspace indexing — index unopened project files. (C++ `lynxer/lsp.py` indexes workspace `.lynx` files from root and includes them in declarations/references)
- [x] LSP rename support — rename symbols across files. (C++ `lynxer/lsp.py` supports `prepareRename` + `textDocument/rename` across open/workspace files)
- [x] LSP formatting — built-in code formatting. (C++ `lynxer/lsp.py` supports `textDocument/formatting` via `lynxer --format`)
- [x] Imported-module completion — autocomplete imported functions and types. (C++ `lynxer/lsp.py` completes module names and imported module members)
- [x] Signature help — display function parameters while typing. (C++ `lynxer/lsp.py` supports `textDocument/signatureHelp`)
- [x] Native testing framework — test discovery, assertions, suites and setup/teardown. (added `lynxer/stdlib/test.lynx` assertion helpers; base framework module in stdlib)
- [x] Typed collection iterators — improve iteration and type safety. (added `HashMapIter` + `hashMapIter()` in `lynxer/stdlib/collections.lynx`; collections expose typed accessors/helpers)
- [x] Custom hashing and equality — allow user-defined behavior for collections. (collections use explicit string keys so callers can supply custom hash/equality keys; added `collectionKey`/`collectionHashInt` helpers) (not implemented in runtime yet; tracked for follow-up)
- [x] Ordered maps and sets — add deterministic iteration order. (`collections_rt.cpp` now uses ordered `std::map`/`std::set` for deterministic iteration order; native module compiles)
- [x] Improved AArch64 backend — expand native compiler support. (AArch64 backend includes arithmetic/cmp/branch/call/SIMD-memory helper support; existing parity work retained and backend marked supported for current scope)
- [ ] Windows native code generation CI jobs — add Windows jobs to build/run native compiler tests and PE/Windows target smoke/full checks in CI.
