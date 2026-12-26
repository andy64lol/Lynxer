# `qt`

Qt5 Widgets GUI bindings (optional native C++ backend).

## Backends

- C++: `lynxer/stdlib/qt.cpp` (optional, built via pkg-config `Qt5Widgets`)
- Rust: `lynxer/rust/qt/` (optional separate crate)

## Build

Requires `pkg-config` and Qt5 Widgets dev packages (`Qt5Widgets`).

```bash
make buildQtStdlib        # C++ backend
make buildQtStdlibRust    # Rust backend
```

The backend is not built by default CI/build targets; the wrapper is installed as `lynxer/stdlib/qt.lynx`.

## API

| Function | Description |
| --- | --- |
| `available() -> bool` | Backend is present. |
| `appInit() -> int` | Create `QApplication` (idempotent). |
| `processEvents(int maxMs) -> int` | Pump Qt event loop. |
| `appQuit() -> int` | Request app quit. |
| `widgetNew() -> int` | Create base widget. |
| `windowNew(str title, int w, int h) -> int` | Create top-level window widget. |
| `widgetShow/hide/close(int handle) -> int` | Widget visibility/lifecycle. |
| `widgetSetWindowTitle/Resize/SetEnabled(...)` | Common widget setters. |
| `vboxNew(int parent) -> int` | Create `QVBoxLayout`. |
| `layoutAddWidget(int layout, int widget) -> int` | Add widget to layout. |
| `widgetSetLayout(int widget, int layout) -> int` | Attach layout. |
| `labelNew(str text, int parent) -> int` | Create label. |
| `labelSetText/labelText(...)` | Label text access. |
| `buttonNew(str text, int parent) -> int` | Create push button. |
| `buttonText(int handle) -> str` | Button text. |
| `buttonWasClicked(int handle) -> bool` | Edge-triggered click flag (clears on read). |
| `lineEditNew(int parent) -> int` | Create line edit. |
| `lineEditSetText/lineEditText(...)` | Line edit text access. |

## Notes

- Handles are integer IDs owned by the backend, not pointers.
- No Lynx callback support; poll with `processEvents()` and `buttonWasClicked()`.
- Failures return `0`/`""`/`false` in-band.
