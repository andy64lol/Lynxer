# Native compiler (`--compile` rewrite)

Status: **in progress (Job 1 / M1 foundation)**. This replaces the current
bundle-the-interpreter `--compile` path with direct native machine-code
generation.

## Pipeline

```
source
  -> lexer/parser (existing front end, `lexer.cpp`/`parser.cpp`)
  -> AST (existing `ast.hpp`)
  -> semantic validation (compiler pass; reuses language rules, no interpreter execution)
  -> Lynxer IR (architecture-independent, SSA-ish/simple three-address blocks)
  -> IR optimizations (const fold, dead code, block simplify)
  -> target lowering (x86-64 or AArch64)
  -> machine code + data layout
  -> ELF64 executable writer
```

The interpreter (`runtime.cpp`) remains the reference executor. The native
compiler consumes AST and emits executables; it does not embed the interpreter.

## IR

Defined in `lynxer/compiler_ir.hpp`.

- **Module**: functions + string/data table + entry symbol.
- **Function**: name, params, return type, basic blocks.
- **Basic block**: label, ordered instructions, terminator.
- **Values**: virtual registers (`%rN`) plus typed immediates.
- **Types (initial)**: `i64`, `f64`, `bool`, `ptr` (opaque runtime object),
  `void`. Higher-level Lynxer values lower to runtime calls/boxed values.

Initial instructions (M1 subset):
- `const_i64`, `const_f64`, `const_bool`, `const_str` (string table id)
- `add/sub/mul/div/mod/neg` (typed)
- `cmp_*` producing `bool`
- `call` (direct symbol / builtin id), `ret`
- `br`, `cbr`
- `load_local`, `store_local` (lowered before regalloc or kept as stack slots)

The IR is dumpable (`--emit-ir` / debug dump) for testing.

## Value representation (native)

Native code uses two layers:

- **Unboxed fast path** for known primitive locals/temps: `i64` for `int/bool/bit/byte/numBool`-range values as appropriate, `f64` for `float`, pointers for strings/objects.
- **Boxed Lynxer value** for dynamic/`any`/unknown cases: a tagged value struct
  compatible with the Lynxer runtime ABI (`tag + payload`). Runtime helpers
  (`lynx_rt_*`) allocate, box/unbox, perform dynamic operations, and raise
  errors.

M1 uses unboxed integers/bools and runtime calls for strings/print.

## Runtime errors

Compiled code never silently ignores runtime failures. Operations that can fail
(type mismatch, divide/mod by zero, invalid cast, out-of-bounds, bad call)
lower to checks that call `lynx_rt_error(code, message, file, line, col)`.
`lynx_rt_error` prints a Lynxer-formatted diagnostic and exits with non-zero
status (same message/code contract as the interpreter).

## Backend separation

- Front end / AST / optimizer: existing shared code.
- `compiler_*` files: IR, lowering, semantic checks, pipeline.
- `codegen_x86_64.*`, `codegen_aarch64.*`: instruction encoding + frame/call lowering.
- `elf_writer.*`: ELF64 object/executable emission.
- `runtime_native/` (or linked runtime lib): small C ABI runtime for builtins,
  strings, memory, errors; compiled executables may link/static-include this.

The existing bundling compiler (`makeBundlePayload`/`writeBundledExecutable`)
remains only until the native path reaches feature parity for supported
targets, then is removed (phase 9).
