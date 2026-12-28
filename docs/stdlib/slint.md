# slint

Slint UI bindings (native backend).

## Import

```lynx
import("slint");
```

## Availability

- C++ backend (`lynxer/stdlib/slint.cpp`) is built as a normal stdlib module.
- Runtime availability depends on whether the backend was built with Slint support (`LYNXER_HAS_SLINT`). In this default build it reports unavailable and returns safe sentinel values.

## API

- `available() -> bool`
- `version() -> str`
- `runString(str source) -> int` (returns 0 on unavailable/failure)
- `runFile(str path) -> int` (returns 0 on unavailable/failure)
- `previewString(str source) -> str` (returns a small deterministic preview like `len=...;first=...`)

## Example

```lynx
fn setup(){ import("slint"); }
fn main(){
    println(slint.previewString("Hello Slint"));
    println(slint.available());
    return 0;
}
```
