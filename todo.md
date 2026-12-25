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

- [ ] Parse `require(<bool expr>)` and `ensure(<bool expr>)` contract clauses on function declarations.
- [ ] Define contract evaluation order (require before body; ensure before return / on function exit).
- [ ] Define scope/binding rules for `ensure` (which names are visible, including return value/local names as intended).
- [ ] Implement runtime checks in C++ interpreter.
- [ ] Implement runtime checks in Rust interpreter (`lynxer-rs`) with parity.
- [ ] Add clear diagnostics for invalid contract syntax/usage.
- [ ] Add tests/fixtures (pass/fail cases) and parity coverage.
- [ ] Update docs (`syntax.lynx`, language docs, site).

### 2. Existence check (`exists`)

Add an existence/value-presence check expression.

Syntax (type optional):

```lynx
int age exists
age exists
```

- `int age exists`: checks whether an `int` variable named `age` exists.
- `age exists`: checks whether a variable named `age` exists (no type check).

- [ ] Define semantics precisely (what "exists" means: declared/initialized/non-null/non-sentinel; and behavior for invalid use).
- [ ] Parse `exists` expression form (both `age exists` and `type age exists`).
- [ ] Implement evaluation in C++ interpreter.
- [ ] Implement evaluation in Rust interpreter (`lynxer-rs`) with parity.
- [ ] Add diagnostics for malformed usage.
- [ ] Add tests/fixtures and parity coverage.
- [ ] Update docs (`syntax.lynx`, language docs, site).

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

- [ ] Define SIMD scope/API (vector types, constructors, lane ops, load/store, masks, supported operations/targets).
- [ ] Design representation and lowering strategy (interpreter + native compiler).
- [ ] Implement C++ interpreter support.
- [ ] Implement Rust interpreter (`lynxer-rs`) support with parity.
- [ ] Implement native compiler/codegen support (x86-64/AArch64 where applicable).
- [ ] Add tests/benchmarks and docs.

## Done

- Previous native-compiler/CI/release TODOs completed (see git history).

## Planning rule

Keep a task only while implementation is intended. Keep hardware, security,
platform-policy, compatibility and deliberate semantic constraints outside this
plan in [docs/removed-features.md](docs/removed-features.md), not as implied
future work.
