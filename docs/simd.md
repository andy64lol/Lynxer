# SIMD

Lynxer provides basic fixed-width SIMD vector types and builtins.

## Types

- `int32x4`
- `int64x2`
- `float32x4`
- `float64x2`

## Constructors and operations

```lynx
int32x4 a = int32x4(1, 2, 3, 4);
int32x4 b = int32x4(5, 6, 7, 8);
int32x4 c = a + b;                 // elementwise
bool32x4 m = a < b;                // lane mask (interpreter support)

int x = simdGet(a, 0);
a = simdSet(a, 0, 99);
int lanes = simdLanes(a);

int32x4 ones = simdSplatInt32(1);
```

Supported builtins (initial): `int32x4/int64x2/float32x4/float64x2`,
`simdGet`, `simdSet`, `simdLanes`, `simdSplatInt32/64/Float32/64`,
and elementwise `+ - * /` on matching SIMD values.

## Representation and lowering strategy

### Interpreter (C++ and Rust)

- SIMD values are represented as runtime values carrying a lane-type tag and a fixed-size lane array.
- Constructors/splats validate lane count and lane value types.
- `simdGet/simdSet/simdLanes` operate on lane indices with bounds checks.
- Elementwise operators validate matching SIMD shapes/types and produce a new SIMD value.

### Native compiler

- Current native compiler subset does not lower SIMD vector types/builtins yet.
- Planned lowering strategy: represent SIMD vectors as typed aggregate temporaries (or stack slots) with explicit lane load/store operations; lower elementwise ops to per-lane scalar IR sequences first (correctness baseline), then add target-specific vector instruction selection (x86-64 SSE/AVX, AArch64 NEON) as an optimization pass.
- Until codegen support lands, SIMD programs should be run via the interpreter (`lynxer file.lynx`) rather than `--compile`.

## Status

- C++ interpreter: basic support implemented.
- Rust interpreter (`lynxer-rs`): basic support implemented with parity.
- Native compiler: not supported yet.
