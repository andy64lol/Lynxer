# Native compiler support matrix (quick)

| Feature | Interpreter (C++/Rust) | Native compiler (x86-64) | Native compiler (AArch64) | Windows (x64/ARM64 PE) | Notes |
|---|---:|---:|---:|---:|---|
| `exists` (name / typed) | Yes | Yes | Yes (shared pipeline) | Partial | Lowered as static scope/type-name checks in native compiler. |
| Function contracts (`require`/`ensure`) | Yes | Yes (basic) | Yes (basic, shared pipeline) | Partial | Native compiler aborts on contract failure; no try/catch in native subset. |
| SIMD basic (`int32x4` ctor/get/set/lanes/splat/+,-,*,/) | Yes | Yes | Yes (memory-helper path) | Partial (x64 memory helpers added) | Native lowering uses heap-backed memory helpers. |
| SIMD load/store (`simdLoad/StoreInt32x4/Int64x2/Float32x4/Float64x2`) | Yes (C++/Rust) | Yes | Yes | Partial | Lowered via native helper routines in x86-64/AArch64 codegen (float load/store round-trips raw lane bits). |
| SIMD lane masks / comparisons | Partial (interpreter-dependent) | Not yet | Not yet | Not yet | Pending. |

Notes:
- Windows PE backends exist (`--arch windows-x64` / `--arch windows-arm64`). Windows x64 native codegen now includes memory helper routines for the memory/SIMD lowering path; runtime parity is still less tested than Linux targets.
- This is a quick status note, not a full language spec.
