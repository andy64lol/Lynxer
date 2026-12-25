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

### 2. Existence check (`type variable exists`)

Add an existence/value-presence check expression.

Syntax:

```lynx
int age exists
```

- [ ] Define semantics precisely (what "exists" means: declared/initialized/non-null/non-sentinel; and behavior for invalid use).
- [ ] Parse `exists` expression form.
- [ ] Implement evaluation in C++ interpreter.
- [ ] Implement evaluation in Rust interpreter (`lynxer-rs`) with parity.
- [ ] Add diagnostics for malformed usage.
- [ ] Add tests/fixtures and parity coverage.
- [ ] Update docs (`syntax.lynx`, language docs, site).

## Done

- Previous native-compiler/CI/release TODOs completed (see git history).

## Planning rule

Keep a task only while implementation is intended. Keep hardware, security,
platform-policy, compatibility and deliberate semantic constraints outside this
plan in [docs/removed-features.md](docs/removed-features.md), not as implied
future work.
