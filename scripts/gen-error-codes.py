#!/usr/bin/env python3
"""Generate lynxer/errorcodes.hpp from lynxer/errorcodes.txt.

The named codes in lynxer/error.hpp stay the source of truth for message
classification; this file gives each one a stable LE### number and the reverse
lookup used by `catch (LE###)`.
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "lynxer" / "errorcodes.txt"
HEADER = ROOT / "lynxer" / "errorcodes.hpp"


def render(codes: list[str]) -> str:
    lines = [
        "#pragma once",
        "",
        "// Stable numeric diagnostic codes (LE001 ...). Generated from",
        "// lynxer/errorcodes.txt by scripts/gen-error-codes.py.",
        "// The named codes in error.hpp remain the primary category names;",
        "// these numbers give each diagnostic a short, greppable identifier.",
        "// Both spellings work in `catch`, e.g. catch (LE001) and",
        "// catch (binaryOperatorUnsupported).",
        "",
        "#include <string>",
        "",
        "namespace lynxer {",
        "",
        "inline const char* leCodeFor(const std::string& name) {",
    ]
    lines += [f'    if (name == "{name}") return "LE{i:03d}";'
              for i, name in enumerate(codes, 1)]
    lines += [
        '    return "LE000";',
        "}",
        "",
        "inline std::string namedCodeFor(const std::string& code) {",
    ]
    lines += [f'    if (code == "LE{i:03d}") return "{name}";'
              for i, name in enumerate(codes, 1)]
    lines += [
        "    return code;",
        "}",
        "",
        "// True when either spelling refers to the same diagnostic category.",
        "inline bool diagnosticCodesMatch(const std::string& left,",
        "                                 const std::string& right) {",
        "    return namedCodeFor(left) == namedCodeFor(right);",
        "}",
        "",
        "inline std::string displayCode(const std::string& name) {",
        '    return std::string(leCodeFor(name)) + " " + name;',
        "}",
        "",
        "} // namespace lynxer",
        "",
    ]
    return "\n".join(lines)


def main() -> int:
    codes = sorted(set(SOURCE.read_text(encoding="utf-8").split()))
    expected = render(codes)
    if "--check" in sys.argv:
        if HEADER.read_text(encoding="utf-8") != expected:
            print("lynxer/errorcodes.hpp is out of date; run scripts/gen-error-codes.py")
            return 1
        return 0
    HEADER.write_text(expected, encoding="utf-8")
    print(f"wrote {HEADER.relative_to(ROOT)} ({len(codes)} codes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
