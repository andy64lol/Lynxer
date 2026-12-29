# test

Minimal native-testing/assertion helpers for Lynxer programs.

## Import

```lynx
import("test");
```

## Functions

- `assertTrue(bool cond, str msg)` — raises if condition is false.
- `assertFalse(bool cond, str msg)` — raises if condition is true.
- `assertEqInt(int actual, int expected, str msg)` — raises on integer mismatch.
- `assertEqStr(str actual, str expected, str msg)` — raises on string mismatch.
- `assertNotNone(str value, str msg)` — raises when value is empty.

## Example

```lynx
fn main() {
    import("test");
    test.assertTrue(1 == 1, "math works");
    test.assertEqInt(2 + 2, 4, "addition");
    test.assertEqStr("hi", "hi", "strings");
    return 0;
}
```

## Notes

This is a minimal stdlib test helper module (`lynxer/stdlib/test.lynx`). It provides assertion primitives; test discovery/suite runners can be built on top.
