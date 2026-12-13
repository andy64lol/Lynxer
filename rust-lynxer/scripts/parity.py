#!/usr/bin/env python3
"""Parity harness for the Rust interpreter against the C++ interpreter.

Runs every `lynxer/examples/*.lynx` fixture that has a `.expected` file through
both binaries and compares stdout, stderr and exit status. Fixtures listed in
`allowlist.json` are known to diverge while features land; a fixture that
starts passing is reported so its entry can be removed, and an unlisted failure
fails the harness.
"""
from __future__ import annotations

import json
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
CPP = ROOT / "lynxer" / ("lynxer.exe" if os.name == "nt" else "lynxer")
RUST = ROOT / "rust-lynxer" / "target" / "release" / (
    "lynxer-rust.exe" if os.name == "nt" else "lynxer-rust"
)
RUST_DEBUG = ROOT / "rust-lynxer" / "target" / "debug" / (
    "lynxer-rust.exe" if os.name == "nt" else "lynxer-rust"
)
if not RUST.exists() and RUST_DEBUG.exists():
    RUST = RUST_DEBUG
ALLOWLIST = ROOT / "rust-lynxer" / "allowlist.json"
ALLOWLIST_WINDOWS = ROOT / "rust-lynxer" / "allowlist-windows.json"

ENV = dict(
    os.environ,
    LYNXER_GAME_HEADLESS="1",
    LYNXER_GRAPHICS_HEADLESS="1",
    LYNXER_SOUND_NULL="1",
    LYNXER_SKIP_DISPLAY="1",
)
ENV.pop("DISPLAY", None)
ENV.pop("WAYLAND_DISPLAY", None)


def run(binary: pathlib.Path, fixture: pathlib.Path) -> tuple[bytes, bytes, int]:
    try:
        # Match `make testLynxer`: fixtures that load assets or shared objects
        # with `lynxer/examples/...` paths expect the repository root as cwd.
        result = subprocess.run(
            [str(binary), str(fixture.resolve())],
            capture_output=True,
            env=ENV,
            timeout=30,
            cwd=ROOT,
        )
    except subprocess.TimeoutExpired:
        return b"", b"<timeout>", -1
    return result.stdout, result.stderr, result.returncode


def main() -> int:
    for binary in (CPP, RUST):
        if not binary.is_file():
            print(f"parity: missing binary {binary}", file=sys.stderr)
            return 2
    allow = set(json.loads(ALLOWLIST.read_text()))
    if os.name == "nt" and ALLOWLIST_WINDOWS.exists():
        allow |= set(json.loads(ALLOWLIST_WINDOWS.read_text()))
    # Arch-specific syscall fixtures: the "wrong arch" fixture is expected to
    # fail on the other arch, but its error formatting may differ by port.
    import platform
    machine = platform.machine().lower()
    arch_allow = set()
    if machine in ("aarch64", "arm64"):
        arch_allow.add("amd64Syscalls.lynx")
    elif machine in ("x86_64", "amd64", "x64"):
        arch_allow.add("arm64Syscalls.lynx")
    if os.name == "nt":
        arch_allow.update({"amd64Syscalls.lynx", "arm64Syscalls.lynx"})
    effective_allow = allow | arch_allow

    passed = 0
    differing = 0
    unexpected: list[str] = []
    stale: list[str] = []
    for fixture in sorted((ROOT / "lynxer" / "examples").glob("*.lynx")):
        if not fixture.with_suffix(".expected").is_file():
            continue
        left = run(CPP, fixture)
        right = run(RUST, fixture)
        if left == right:
            passed += 1
            if fixture.name in allow:
                stale.append(fixture.name)
            continue
        differing += 1
        if fixture.name not in effective_allow:
            unexpected.append(fixture.name)
            reasons = []
            if left[0] != right[0]:
                reasons.append("stdout")
            if left[1] != right[1]:
                reasons.append("stderr")
            if left[2] != right[2]:
                reasons.append(f"exit {left[2]}!={right[2]}")
            detail = ",".join(reasons) if reasons else "diff"
            message = right[1].decode("utf-8", "replace").strip().splitlines()
            hint = message[0] if message else (right[0].decode("utf-8", "replace").strip().splitlines()[:1] or ["output differs"])[0]
            print(f"UNEXPECTED {fixture.name} [{detail}]: {hint}")

    print(f"parity: {passed} identical, {differing} known-different, "
          f"{len(unexpected)} unexpected, {len(stale)} stale allowlist entries")
    if stale:
        print("Now passing (remove from allowlist.json): " + ", ".join(stale))
    return 1 if unexpected else 0


if __name__ == "__main__":
    sys.exit(main())
