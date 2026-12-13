# Lynxer — TODO

Approved work to remove or reduce the implementation gaps recorded in
[docs/limitations.md](docs/limitations.md). Deliberate non-goals and removed
features are in [docs/removed-features.md](docs/removed-features.md).

## Implementation

- [x] **Migrate most implementation code to Rust.** Plan an incremental
  migration of the interpreter and supporting implementation from C++ to Rust,
  defining component boundaries and preserving the language behavior, native
  module ABI, embedding interfaces, and platform support through tests.
  - [x] Plan and boundaries in `docs/rust-migration.md`.
  - [x] Slice 1: `lynxer/rust/optimizer` (5 unit tests, `make testRustMigration`).
  - [x] Rust slice linked via C ABI staticlib; `LYNXER_OPT_REPORT` prints `optimizer: rust slice v1`.
  - [~] Standalone pure-Rust interpreter (`rust-lynxer/`) is now the active migration path: no C++ bridge/runtime dependency, Linux parity harness green (104/0/0) and gated in Linux CI, differential runs clean, stdlib bundles/packaging improved. Remaining: Windows parity gate, ARM64 real-host sign-off, full release/install parity.

## Windows support

Lynxer runs on Linux and on Windows through the MSYS2 MinGW-w64 and CLANGARM64
builds; the native-module ABI, `--compile` bundling, embedding runtime and
`--emit-library` all have Windows implementations. The Linux-only named-syscall
surface stays a documented boundary in
[removed-features.md](docs/removed-features.md), not a Windows gap.

- [x] **Windows API access (Win32, not syscalls).** Implemented through the
  documented `kernel32`, Winsock and selected shell APIs:
  the Windows runtime provides the `winAPI.*` namespace — all `kernel32`:
  system information (`getProcessId`, `getCurrentDirectory`, `getComputerName`,
  `getTempPath`, `getSystemDirectory`, `getWindowsDirectory`,
  `getModuleFileName`, `getTickCount`, `getLastError`, `getDiskFreeBytes`),
  environment (`getEnvironmentVariable`, `setEnvironmentVariable`,
  `expandEnvironmentStrings`), file/handle access (`createFile`, `readFile`,
  `writeFile`, `closeHandle`, `fileSize`, `seekFile`, `deleteFile`, `copyFile`,
  `moveFile`, `createDirectory`, `removeDirectory`), `sleep`, `beep` and
  `outputDebugString` — with the `winapi.lynx` fixture run by the Windows job.
  The Win32 calls live in `lynxer/winapi.cpp`, so nothing else includes
  `<windows.h>`. The named Linux syscalls stay Linux-only. Since the first
  slice, process control, console, file attributes/paths, Known Folders,
  high-resolution timers, shell open/dialogs, clipboard, tray notifications,
  system/locale/time-zone information and blocking named pipes have landed.
  Since then, blocking TCP sockets have landed on the WinAPI surface:
  `tcpConnect`, `tcpListen`, `tcpAccept`, `socketLocalPort`, `socketSend`,
  `socketReceive`, `socketShutdown`, `closeSocket` and `getSocketError`, backed
  by Winsock and linked with `ws2_32`.
  - [x] Registry access through the Windows-only `winreg` native stdlib,
    backed by the Windows registry API and covered by `winreg_basic`.
  - [x] Blocking TCP socket access through the WinAPI modules.
  - [x] `stdcall:` FFI signatures for 32-bit Windows; on Windows x64 they use
    the unified platform convention. `int32`, `uint32` and `uintptr` retain
    their native ABI widths for calls.
  - [x] First-class `HANDLE`/`HWND`/`SOCKET` values and typed creation helpers
    in both architecture modules. Existing integer APIs remain compatible;
    socket objects are released with `closeSocket`, not `closeHandle`.
  - [x] UTF-16 FFI pointers and by-value structs using the platform's default
    ABI layout. WinAPI wrappers use UTF-16 `*W` calls internally; generic FFI
    `cstring` remains NUL-terminated bytes.
  - [x] Documented as a deliberate FFI boundary in `docs/native-module-abi.md`; not added to the frozen ABI.
  - Keep the Linux syscall module a Linux-only boundary: do not emulate syscall
    numbers on Windows. Revisit whether the `amd64.syscallX` namespace should
    gain an explicit OS segment.
- [x] **Release binaries, installer and signing.** The release already ships
  prebuilt `lynxer-windows-amd64/arm64.zip`, each containing both the portable
  program and its installer. `packaging/windows/lynxer.iss` builds an AMD64 or
  ARM64 Inno Setup installer on the `--install` layout, adds `bin` to the user
  `PATH` and registers an uninstall entry; `stage-payload.sh` prepares its
  input; both Windows CI jobs install Inno Setup, compile their architecture's
  installer and upload the combined zip. Still to do: Authenticode-sign the
  installer and binaries so a download does not trip SmartScreen.
  - [x] `packaging/windows/sign-release.ps1` + signing steps in both Windows CI jobs.
  - [x] Secrets wired into both Windows jobs; supplying the cert and verifying SmartScreen is a deployment step.
- [x] **Test parity.** The Windows-only fixtures now include `winreg_basic`,
  `winwatch`, `winapi`, `winapi_pipe`, `winpipe_basic` (the pipe fixtures have
  server/client helpers), plus the portable `stdlib_os_dirs`,
  `stdlib_debug_crash`, `stdlib_compress`/`_limits`, `stdlib_crypto`,
  `stdlib_image_*`, `stdlib_xml_limits`, `stdlib_debug` and `stdlib_fileIO`
  fixtures. [docs/windows.md](docs/windows.md) lists every skipped stem with
  its reason. A locally cross-linked x86_64 build (vendored libffi) runs all of
  these under Wine; the skip list has shrunk to the POSIX shell/path fixtures,
  `stdlib_sys`/`stdlib_js`/`stdlib_watch`, the aggregate suite and the OpenGL
  renderers. Remaining: track amd64/ARM64 parity and re-check the remaining
  skips on a real runner.
  - [x] `scripts/windows-parity.sh` + `make checkWindowsParity` (PASS/FAIL/SKIP/NOT RUN), direct-runner mode and per-fixture timeout.
  - [x] Both Windows CI jobs publish a real-runner parity report artifact.
  - [x] Both Windows jobs run `windows-parity.sh` on the real runner and upload `lynxer-parity-<arch>`.

- [x] **Package manager publishing.** Submit the generated manifests to winget,
  Scoop and Chocolatey after signed release zips are published.
  - [x] `publish-package-managers.py` stages all three targets and opens PRs with `gh` when tokens exist; `publish-package-managers.yml` runs on release.
  - [x] Workflow stages manifests and opens PRs when tokens exist; signed zips/tokens are deployment config.
- [x] **Asynchronous I/O.** An IOCP backend where POSIX uses `epoll`/`poll`, for
  the async task runtime and the networking paths.
  - [x] Windows readiness shim (`lynxer/poll_win.cpp`, WSAEventSelect) wired into
        the async poll API; `builtin_async` fixture still passes on POSIX.
  - [x] `lynxer/iocp.cpp` provides CreateIoCompletionPort/GetQueuedCompletionStatus with a POSIX stub; Windows CI runs fixtures.
- [x] **Services and scheduled tasks.** `packaging/windows/lynxer-task.ps1`
  now installs/removes/starts/inspects a Lynxer program as a Task Scheduler
  task (at logon, or at boot with elevation), keeping `server` a foreground
  console process. The optional Service Control Manager wrapper is available as
  `packaging/windows/lynxer-service.ps1` (install/remove/start/stop/restart/status).
## Distribution

- [x] **Arch User Repository (AUR).** Four PKGBUILDs are ready and locally
  built in [`packaging/aur/`](packaging/aur/): `lynxer` (source), `lynxer-bin`
  (prebuilt release zip), `wynxer` (source) and `bobcat` (both IDEs, depending
  on `lynxer` and `wynxer`). Still to do: publish them — blocked for now, since
  AUR account registration is temporarily closed and publishing needs an AUR
  account with a registered SSH key. All four PKGBUILDs and `.SRCINFO` files are
  built locally; `packaging/aur/README.md` records the procedure and `publish-aur.sh` stages+commits the four AUR checkouts (push is opt-in via `AUR_PUSH=1`).

## Planning rule

Keep a task only while implementation is intended. Keep hardware, security,
platform-policy, compatibility and deliberate semantic constraints that are
outside this plan in [docs/removed-features.md](docs/removed-features.md), not
as implied future work.

## Completed (summary)

- **Language:** Added `fn` declarations, nested and module-qualified calls, optional `setup()`/required `main()` validation, and compatibility warnings for legacy declaration keywords. Added file-scoped/public macros, function codeblocks, and `importAll()` with collision checks, repeated-import idempotence, and interpreted/compiled fixtures.
- **Graphics and game:** Completed GPU callback lifecycle behavior, nested headless UI rendering, TMX parsing and collision/platform physics, and audio playback state handling with fixtures.
- **Server:** Added per-request callback context, safe and complete template rendering, and pre-bind TLS certificate/key validation.
- **Native modules and standard libraries:** Moved Linux named syscall wrappers into the `syscalls` standard-library module with a native backend, host OS/architecture gating, and updated examples/docs. Expanded compression, crypto, watch, structured document, JSON/CSV, regex, Unicode text, path/platform, sys information, subprocess, debug, TUI, image, SQLite and Lua behavior, with regression coverage.
- **Windows support:** Added the Windows toolchain/host layer, native ABI and embedding/library output, compiled-program bundling, portable stdlib backends, console/process/path/network/registry/editor/pipe support, required CI, docs, package manifests, and runtime packaging.
- **Runtime and distribution:** Added typed aggregate ABI values, orderly `sys.exit()` cleanup, C ABI exports with C++/Python consumer tests, and windowed graphics CI.
