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

Multiple conditions can be listed in one clause (all must be true):

```lynx
fn sum(int a, int b) -> int
    require(a > 0, b > 0)
    ensure(result > a, result > b)
{
    return a + b;
}
```

- `require(<bool expr>[, ...])` is evaluated after arguments are bound, before the function body.
- `ensure(<bool expr>[, ...])` is evaluated before the function returns (after normal completion or `return`).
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

It also works on member/field access expressions (returns `false` when the field/member is missing instead of erroring):

```lynx
struct Point { int x; int y; }
fn main() {
    Point p = new Point(1, 2);
    if (p.x exists) { println("has x"); }
    dict d = { int a = 1 };
    if (d.a exists) { println("has a"); }
    return 0;
}
```

- `name exists`: true if a variable binding named `name` exists (type is not checked).
- `type name exists`: true if `name` exists and its current value matches `type`.
- `expr.field exists`: evaluates the access and returns `true` if it exists; returns `false` for missing field/member cases.
- A moved binding still counts as existing; typed checks may read the value and follow normal moved-read rules.
- The native compiler (`--compile`) supports name-form `exists` in the supported subset (static scope/name checks).
