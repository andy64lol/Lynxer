# `gtk`

GTK3 GUI bindings (optional native C++ backend).

## Backends

- C++: `lynxer/stdlib/gtk.cpp` (optional, built via pkg-config `gtk+-3.0`)
- Rust: `lynxer/rust/gtk/` (optional separate crate)

## Build

Requires `pkg-config` and GTK3 dev packages (`gtk+-3.0`).

```bash
make buildGtkStdlib        # C++ backend
make buildGtkStdlibRust    # Rust backend
```

The backend is not built by default CI/build targets; the wrapper is installed as `lynxer/stdlib/gtk.lynx`.

## API

| Function | Description |
| --- | --- |
| `available() -> bool` | Backend is present. |
| `init() -> int` | Initialize GTK (idempotent). |
| `mainIterationDo(bool blocking) -> int` | Pump one GTK main iteration. |
| `eventsPending() -> bool` | Whether GTK events are pending. |
| `windowNew(str title, int width, int height) -> int` | Create top-level window handle. |
| `windowShow/hide/close(int handle) -> int` | Window visibility/lifecycle. |
| `windowSetTitle(int handle, str title) -> int` | Set window title. |
| `windowSetDefaultSize(int handle, int w, int h) -> int` | Set default size. |
| `boxNew(str orientation, int spacing) -> int` | Create `GtkBox` (`"vertical"`/`"horizontal"`). |
| `containerAdd(int container, int widget) -> int` | Add widget to container. |
| `labelNew(str text) -> int` | Create label. |
| `labelSetText/getText(...)` | Label text access. |
| `buttonNew(str label) -> int` | Create button. |
| `buttonGetLabel(int handle) -> str` | Button label. |
| `buttonWasClicked(int handle) -> bool` | Edge-triggered click flag (clears on read). |
| `entryNew() -> int` | Create text entry. |
| `entrySetText/getText(...)` | Entry text access. |
| `widgetShowAll(int handle) -> int` | Show widget tree. |
| `widgetDestroy(int handle) -> int` | Destroy widget handle. |
| `widgetSetSensitive(int handle, bool sensitive) -> int` | Enable/disable widget. |

## Notes

- Handles are integer IDs owned by the backend, not pointers.
- No Lynx callback support; poll with `mainIterationDo()` and `buttonWasClicked()`.
- Failures return `0`/`""`/`false` in-band.
