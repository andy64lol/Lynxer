# Original Lynxer surface: status

The original interpreter exposed a larger built-in and module surface than the
standalone C++ runtime. This page catalogues it so programs and notes written
against the original have somewhere to look, and records what has since been
brought across. [limitations.md](limitations.md) documents current runtime and
standard-library constraints.

Three statuses are used:

- **Implemented** — the name works today; the notes point at the current
  built-ins.
- **Not implemented** — the name is recognised and fails with
  `<name>() is not supported in Lynxer yet`.
- **Not planned** — a deliberate, permanent non-goal.

## Pointers and raw addresses

The original had C-style address and function-pointer built-ins.

| Name | Status | Notes |
| --- | --- | --- |
| `getAddress(value)` | Implemented | Validates an integer as a live native allocation |
| `getAddressValue(address)` | Implemented | Reads an `int64` from the address |
| `modifyAddressValue(address, value)` | Implemented | Writes an `int64` to the address |
| `functionAddress` / `nativeFunctionAddress` | Implemented | Typed non-zero function address (`functionAddress` is a declared type) |
| `nativeCall(address, signature, arguments)` | Implemented | Calls a function pointer through the small integer ABI |
| `nativeHandleAllocate/Address/Free/IsAlive` | Implemented | Owned native handles (see below) |

Addresses are plain integers, as the original documented, and the raw forms
are implemented. `nativeCall` restricts signatures to the shapes the runtime
supports and cannot make an arbitrary ABI safe — an invalid address can still
crash the process. Prefer the structured built-ins when they fit — typed blocks
(`memoryBlockAllocate`/`memoryBlockGet`/`memoryBlockSet`), native structs
(`nativeStructAllocate`/`nativeStructGet`/`nativeStructSet` over a layout
string), and owned handles (`nativeHandleAllocate`/`nativeHandleAddress`/
`nativeHandleFree`); see [builtins.md](builtins.md#native-memory).

## Advanced memory layout

The original could model typed blocks and C structs directly in the allocator.
All of it is implemented, including page protection and atomic/volatile access.

| Family | Status | Notes |
| --- | --- | --- |
| `memoryBlockAllocate/View/Get/Set/Length` | Implemented | Typed blocks: an element type and count |
| `memoryArrayAllocate/View/Get/Set/Length`, `memoryViewGet/Set/Length` | Implemented | Aliases of the block API |
| `memoryStructSize/FieldOffset/FieldSize/Alignment/FieldCount/FieldType/Allocate/Get/Set` | Implemented | Layout-string struct helpers |
| `nativeStruct*`, `nativeTypeAlignment` | Implemented | Aliases of the `memoryStruct*` / `memoryTypeAlignment` names |
| `memoryProtect` | Implemented | Change page protection (POSIX, page-granular) |

A layout is a comma-separated `type name` list, e.g. `"int32 id, float64
score"`; see [builtins.md](builtins.md#native-memory).

## Native synchronization

| Family | Status | Notes |
| --- | --- | --- |
| `nativeMutexCreate/Lock/TryLock/Unlock/Close` | Implemented | Non-recursive; only the owning thread may unlock |
| `nativeConditionCreate/Wait/Notify/NotifyAll/Close` | Implemented | The caller must hold the mutex for every operation |
| `nativeSemaphoreCreate/Wait/TryWait/Post/Close` | Implemented | Closing is refused while a thread waits |

**Caveat:** Lynxer evaluates on one interpreter thread under a single lock, and
these handles sit on top of the cooperative [`nativeThread*`](builtins.md#native-threads)
model. A blocking wait releases the interpreter lock so another thread can run,
but a wait on a resource no other thread will release deadlocks. See
[builtins.md](builtins.md#native-synchronization).

## Async

The `async*` family is **implemented**: `asyncRun`, `asyncGather`, `asyncSleep`,
the `asyncPoll*` set, and the timer/wakeup built-ins. The `async` *language*
syntax also exists — a local `async name(params){...}` definition called as
`async.name(args)` — but it is eager, not a coroutine. `asyncRun` starts
thread-backed tasks; `await` joins a task handle, and `asyncGather` joins the
handles it receives. Tasks interleave at blocking or yield points, while the
global interpreter lock prevents simultaneous Lynxer evaluation. See
[async.md](async.md) and
[builtins.md](builtins.md#async).

## Python bridging

| Name | Status | Notes |
| --- | --- | --- |
| `rawPy`, `rawPyx`, `cleanRawPyxCache`, `embedPy` | Not planned | Embedded CPython/Cython |

**Why:** Lynxer does not ship or link a Python runtime. Anything that depended on
`rawPy { }` — including the original `tkinter` modules and tuple interop — has no
direct equivalent. `turtle` is separately implemented over `graphics`.

## FFI and native-module handles

| Family | Status | Notes |
| --- | --- | --- |
| `nativeModuleLoad/Name/Function/Constant/Type/Error/Dependencies/Close` | Implemented | Dynamic discovery over the same ABI as `importAs` |
| `ffiLoadLibrary`, `ffiLookup`, `ffiCloseLibrary`, `ffiCall`, `ffiCallback`, `ffiFreeCallback` | Implemented | C++ front end (`lynxer/builtins.cpp`) over the Rust `libffi` engine (`lynxer/rust/ffi`) |

Native code is reached through the documented
[native-module ABI](native-module-abi.md): an `.so` exporting
`lynxer_module_init_v1` is imported by name (`importAs("libx.so", "x")`), or
loaded explicitly with `nativeModuleLoad` and inspected by name. Both share the
same loader and registration rules; the `ffi*` family is the plain-symbol
alternative. See [builtins.md](builtins.md#explicit-native-module-handles).

## Modules not ported

| Module | Status | Replacement |
| --- | --- | --- |
| `venv` | Not planned | None — a virtual environment is a CPython concept |
| `tkinter`, `tkinterPlus` | Declined | No second GUI stack beside `graphics` (**L16** in `todo.md`) |
| `turtle` | Implemented | [`turtle`](stdlib/turtle.md), drawn through `graphics` |
| `http`, `net` | Superseded | [`network`](stdlib/network.md) + [`server`](stdlib/server.md) |
| `mathPlus` | Merged | [`math`](stdlib/math.md) (the float `sign` is `signFloat`) |

## Toolchain surface removed

| Feature | Status | Replacement |
| --- | --- | --- |
| Bytecode (`.lynxc`, `--view-bytecode`, `--benchmark-compile`, `--no-cache`) | Removed | `--compile-legacy` produces a standalone bundled executable; `--compile` is native codegen |
| Python `migration/` guide | Removed | The language reference in [language.md](language.md) |
| Python-only build paths (`clynxer/`, PyInstaller targets) | Removed | `make buildLynxer` and the root `Makefile` |

## Quick map: original → now

| Original | Now |
| --- | --- |
| `getAddress` / `getAddressValue` / `modifyAddressValue` | Implemented (addresses are integers) |
| `nativeFunctionAddress` / `nativeCall` | Implemented (`nativeCall` over the small integer ABI) |
| `nativeHandle*` | Implemented under the same names |
| `nativeMutex*` / `Condition*` / `Semaphore*` | Implemented (cooperative handles) |
| `async*` | Implemented (thread-backed tasks, serialized evaluation under the GIL) |
| `rawPy` / `embedPy` | None (no CPython) |
| `nativeModule*` handles | Implemented (`importAs("<name>.so", …)` is the usual route) |
| `tkinter` / `tkinterPlus` | Declined (no second GUI toolkit) |
| `turtle` | Implemented over `graphics` |
| `venv` | None (CPython-only feature) |

## See also

- [limitations.md](limitations.md) — current runtime and standard-library constraints.
- [builtins.md](builtins.md) — every built-in the interpreter does implement.
- [native-module-abi.md](native-module-abi.md) — calling native code.
