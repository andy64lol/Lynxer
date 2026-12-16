#!/usr/bin/env python3
"""Windows WinAPI parity tests for `lynxer` and `lynxer-rs`.

Runs the programs under lynxer/tests/winapi/ through both interpreters and
requires byte-identical stdout, stderr and exit status. Programs use `{arch}`
as a placeholder for the host architecture's winAPI module name.

On non-Windows hosts this exits successfully with a skip message, because the
winAPI modules host-guard themselves there.
"""
from __future__ import annotations

import argparse
import os
import pathlib
import platform
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
TESTS = ROOT / "lynxer" / "tests" / "winapi"

ENV = dict(
    os.environ,
    LYNXER_GAME_HEADLESS="1",
    LYNXER_GRAPHICS_HEADLESS="1",
    LYNXER_SOUND_NULL="1",
    LYNXER_SKIP_DISPLAY="1",
)
ENV.pop("DISPLAY", None)
ENV.pop("WAYLAND_DISPLAY", None)
ENV.pop("FORCE_COLOR", None)
ENV.pop("CLICOLOR_FORCE", None)
ENV.pop("NO_COLOR", None)
ENV["LYNXER_COLOR"] = "never"


def run(binary: pathlib.Path, fixture: pathlib.Path):
    result = subprocess.run(
        [str(binary), str(fixture)],
        capture_output=True,
        env=ENV,
        cwd=ROOT,
        timeout=60,
    )
    return result.stdout, result.stderr, result.returncode


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cpp", default=str(ROOT / "lynxer" / "lynxer.exe"))
    parser.add_argument(
        "--rust", default=str(ROOT / "lynxer-rs" / "target" / "release" / "lynxer-rs.exe")
    )
    args = parser.parse_args()
    if os.name != "nt":
        print("winapi tests: skipped (Windows only)")
        return 0

    machine = platform.machine().lower()
    arch = "arm64" if machine in ("aarch64", "arm64") else "amd64"
    cpp = pathlib.Path(args.cpp)
    rust = pathlib.Path(args.rust)
    for binary in (cpp, rust):
        if not binary.is_file():
            print(f"winapi tests: missing {binary}", file=sys.stderr)
            return 2

    failures = 0
    fixtures = sorted(TESTS.glob("*.lynx"))
    for source in fixtures:
        rendered = source.with_suffix(".tmp.lynx")
        rendered.write_text(source.read_text().replace("{arch}", arch))
        try:
            left = run(cpp, rendered)
            right = run(rust, rendered)
        finally:
            rendered.unlink(missing_ok=True)
        if left != right:
            failures += 1
            print(f"FAIL {source.name}: interpreters differ")
            for label, result in (("cpp", left), ("rust", right)):
                print(f"  {label}: exit={result[2]}")
                print(f"  {label}: stdout={result[0].decode('utf-8', 'replace')!r}")
                print(f"  {label}: stderr={result[1].decode('utf-8', 'replace')!r}")
            continue
        if left[2] != 0:
            failures += 1
            print(f"FAIL {source.name}: both interpreters exited {left[2]}")
            print(f"  stderr={left[1].decode('utf-8', 'replace')!r}")
            continue
        lines = left[0].decode("utf-8", "replace").splitlines()
        if not lines or any(line not in ("true", "false") for line in lines):
            failures += 1
            print(f"FAIL {source.name}: unexpected output {lines!r}")
            continue
        print(f"PASS {source.name}: {len(lines)} assertions identical")

    print(f"winapi tests: {len(fixtures) - failures} passed, {failures} failed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
