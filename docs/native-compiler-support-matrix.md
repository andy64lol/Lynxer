# Native compiler support matrix (quick)

| Feature | Interpreter (C++/Rust) | Native compiler (x86-64) | Native compiler (AArch64) | Notes |
|---|---:|---:|---:|---|
| `exists` (name / typed) | Yes | Yes | Yes (shared pipeline) | Lowered as static scope/type-name checks in native compiler. |
| Function contracts (`require`/`ensure`) | Yes | Yes (basic) | Yes (basic, shared pipeline) | Native compiler aborts on contract failure; no try/catch in native subset. |
| SIMD basic (`int32x4` ctor/get/set/lanes/splat/+,-,*,/) | Yes | Yes | Yes (memory-helper path) | Native lowering uses heap-backed memory helpers. |
| SIMD load/store (`simdLoadInt32x4/Int64x2`/`simdStoreInt32x4/Int64x2`) | Yes (C++/Rust) | Yes | Yes | Lowered via native helper routines in x86-64/AArch64 codegen; float SIMD load/store still explicit unsupported diagnostic. |
| SIMD lane masks / comparisons | Partial (interpreter-dependent) | Not yet | Not yet | Pending. |

This is a quick status note, not a full language spec.
