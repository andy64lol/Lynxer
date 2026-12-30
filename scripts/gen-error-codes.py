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


def is_warning(name: str) -> bool:
    if name.startswith("deprecated") or name == "setupFunctionMissing":
        return True
    if name.startswith("lint"):
        # lintTypeMismatch is reported as an error; the others are warnings.
        return name != "lintTypeMismatch"
    return False


def code_for(name: str, warning_index: int, error_index: int) -> str:
    if is_warning(name):
        return f"LW{warning_index:03d}"
    return f"LE{error_index:03d}"


def render(codes: list[str]) -> str:
    mapping: list[tuple[str, str]] = []
    w = 0
    e = 0
    for name in codes:
        if is_warning(name):
            w += 1
            mapping.append((name, f"LW{w:03d}"))
        else:
            e += 1
            mapping.append((name, f"LE{e:03d}"))

    lines = [
        "#pragma once",
        "",
        "// Stable numeric diagnostic codes (LE### errors, LW### warnings). Generated from",
        "// lynxer/errorcodes.txt by scripts/gen-error-codes.py.",
        "// The named codes in error.hpp remain the primary category names;",
        "// these numbers give each diagnostic a short, greppable identifier.",
        "// Both spellings work in `catch` for error codes, e.g. catch (LE001) and",
        "// catch (binaryOperatorUnsupported).",
        "",
        "#include <string>",
        "",
        "namespace lynxer {",
        "",
        "inline const char* leCodeFor(const std::string& name) {",
    ]
    lines += [f'    if (name == "{name}") return "{code}";'
              for name, code in mapping]
    lines += [
        '    return "LE000";',
        "}",
        "",
        "inline std::string namedCodeFor(const std::string& code) {",
    ]
    lines += [f'    if (code == "{code}") return "{name}";'
              for name, code in mapping]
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
        "inline bool isKnownDiagnosticCode(const std::string& name) {",
        '    return std::string(leCodeFor(name)) != "LE000" || name == "LE000";',
        "}",
        "",
        "inline std::string displayCode(const std::string& name) {",
        "    const std::string mapped = leCodeFor(name);",
        "    if (mapped == \"LE000\" && name != \"LE000\") {",
        "        // Custom/user code (e.g. GE001) is displayed as-is; unknown",
        "        // fallback diagnostic names keep the LE000 prefix.",
        "        bool userCode = !name.empty();",
        "        for (char c : name) { if (!( (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') )) { userCode = false; break; } }",
        "        if (userCode) return name;",
                '        return std::string("LE000 ") + name;', 
        "    }",
        "    return mapped + \" \" + name;",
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
