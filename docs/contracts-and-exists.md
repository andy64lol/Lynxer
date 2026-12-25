# Contracts and Exists

## Function contracts

Lynxer supports `require` (precondition) and `ensure` (postcondition) clauses on functions.

```lynx
fn example(int x) -> int
require(x is 2)
ensure(y is 7)
{
    int y = 7;
    return y;
}
```

- `require(<bool expr>)` is evaluated after arguments are bound, before the function body.
- `ensure(<bool expr>)` is evaluated before the function returns (after normal completion or `return`).
- Contracts run in the function scope, so they can see parameters and locals.
- `result` is also bound to the return value during `ensure` checks (unless a local named `result` already exists).
- A failed contract raises a runtime error.

## Exists check

`exists` checks whether a variable binding exists.

```lynx
int age = 15;
println(age exists);      // true
println(int age exists);  // true (name + type)
println(str age exists);  // false (type mismatch)
println(nope exists);     // false
```

- `name exists`: true if a variable binding named `name` exists (type is not checked).
- `type name exists`: true if `name` exists and its current value matches `type`.
- A moved binding still counts as existing; typed checks may read the value and follow normal moved-read rules.
- The native compiler (`--compile`) supports `exists` in the supported subset (static scope/name checks).
