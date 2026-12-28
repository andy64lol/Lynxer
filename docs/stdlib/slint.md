# slint

Slint UI binding for Lynxer.

## Functions

- `slintAvailable() -> int`: returns `1` when the Slint backend is available.
- `slintVersion() -> str`: backend/version string.
- `slintRunString(source) -> int`: compile+run Slint source (returns `1` on success, `0` on failure).
- `slintRunFile(path) -> int`: compile+run a `.slint` file.
- `slintPreviewString(source) -> str`: small source preview/diagnostic string.

## Backends

- **Rust backend (binding):** `lynxer/rust/slint` (`lynxer_slint` cdylib) binds to `slint-interpreter`. Build with `make buildSlintStdlibRust`.
- **C++ backend (fallback/binding):** `lynxer/stdlib/slint.cpp` provides the same safe ABI surface and can detect a Slint runtime.

The C++ fallback returns safe `0`/sentinel values when a real Slint runtime is not linked. The Rust backend is the intended real binding.

## Usage

```lynx
fn main() {
    import("slint");
    println(slint.slintAvailable());
    println(slint.slintPreviewString("export component App inherits Window {}"));
    return 0;
}
```
