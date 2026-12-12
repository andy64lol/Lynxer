#!/usr/bin/env python3
"""Differential testing for the Rust interpreter against the C++ reference.

Unlike `parity.py` (which replays checked-in fixtures), this generates random
but syntactically valid Lynxer programs and compares both interpreters'
stdout, stderr and exit status. Any divergence is reported with the generated
source so it can be minimized and turned into a fixture.

Usage:
    python3 rust-lynxer/scripts/differential.py --count 200 --seed 1
    python3 rust-lynxer/scripts/differential.py --count 50 --keep-failures /tmp/diff
"""
from __future__ import annotations

import argparse
import os
import pathlib
import random
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
CPP = ROOT / "lynxer" / ("lynxer.exe" if os.name == "nt" else "lynxer")
RUST = ROOT / "rust-lynxer" / "target" / "release" / (
    "lynxer-rust.exe" if os.name == "nt" else "lynxer-rust"
)

ENV = dict(
    os.environ,
    LYNXER_GAME_HEADLESS="1",
    LYNXER_GRAPHICS_HEADLESS="1",
    LYNXER_SOUND_NULL="1",
    LYNXER_SKIP_DISPLAY="1",
    LYNXER_RUST_NO_DELEGATE="1",
)
ENV.pop("DISPLAY", None)
ENV.pop("WAYLAND_DISPLAY", None)


# Fixed programs where the reference parser emits warnings before a later
# syntax error. Both interpreters must print the same warnings *and* error.
WARNING_CASES = [
    "global setup(){}\nglobal main(){\n    int x = ;\n}\n",
    "global setup(){}\nglobal main(){\n    println(1 == 1);\n    fn broken( {\n}\n",
    "global setup(){}\nglobal main(){\n    println(1 ^ 2);\n    struct {\n}\n",
]


class ProgramGenerator:
    """Emits small deterministic programs using a safe subset of the language."""

    def __init__(self, rng: random.Random) -> None:
        self.rng = rng
        self.int_vars: list[str] = []
        self.float_vars: list[str] = []
        self.helper: str | None = None
        self.local_helper: str | None = None
        self.counter = 0

    def fresh(self, prefix: str) -> str:
        self.counter += 1
        return f"{prefix}{self.counter}"

    def int_literal(self) -> int:
        return self.rng.randint(-9, 20)

    def int_expr(self, depth: int = 0) -> str:
        rng = self.rng
        if depth >= 2 or rng.random() < 0.35:
            if depth < 2 and self.helper is not None and rng.random() < 0.15:
                return f"{self.helper}({self.int_expr(depth + 1)}, {self.int_expr(depth + 1)})"
            if depth < 2 and self.local_helper is not None and rng.random() < 0.15:
                return f"{self.local_helper}({self.int_expr(depth + 1)})"
            if self.int_vars and rng.random() < 0.5:
                return rng.choice(self.int_vars)
            return str(self.int_literal())
        op = rng.choice(
            ["+", "-", "*", "/%", "bitxor", "bitand", "bitor", "bitleft", "bitright"]
        )
        left = self.int_expr(depth + 1)
        right = self.int_expr(depth + 1)
        if op == "/%":
            right = str(rng.choice([1, 2, 3, 4, 5, -2]))
        elif op in ("bitxor", "bitand", "bitor"):
            right = str(rng.randint(0, 7))
        elif op == "bitleft":
            right = str(rng.randint(0, 5))
        elif op == "bitright":
            right = str(rng.randint(0, 5))
        elif op == "*":
            # Keep magnitudes bounded so outputs stay short and fast.
            return f"({left} * {rng.randint(-3, 3)})"
        return f"({left} {op} {right})"

    def float_expr(self, depth: int = 0) -> str:
        rng = self.rng
        if depth >= 2 or rng.random() < 0.4:
            if self.float_vars and rng.random() < 0.5:
                return rng.choice(self.float_vars)
            if rng.random() < 0.1:
                return rng.choice(["0.00", "-0.00"])
            return f"{rng.uniform(-5.0, 10.0):.2f}"
        op = rng.choice(["+", "-", "*", "/"])
        left = self.float_expr(depth + 1)
        right = self.float_expr(depth + 1)
        if op == "/":
            right = f"{rng.choice([0.5, 1.0, 2.0, 4.0, -2.0]):.2f}"
        return f"({left} {op} {right})"

    def string_expr(self) -> str:
        rng = self.rng
        if rng.random() < 0.3:
            return f'inter"s{rng.randint(0, 9)}={{{self.int_expr(1)}}}"'
        parts = [f'"s{rng.randint(0, 99)}"']
        if rng.random() < 0.6:
            parts.append(self.int_expr(1))
        if rng.random() < 0.3:
            parts.append(f'"tail{rng.randint(0, 9)}"')
        return " + ".join(parts)

    def bool_expr(self) -> str:
        rng = self.rng
        if rng.random() < 0.2:
            return rng.choice(["true", "false"])
        a = self.int_expr(1)
        b = self.int_expr(1)
        op = rng.choice(["<", ">", "<=", ">=", "is", "isnt"])
        if rng.random() < 0.3:
            compound = rng.choice(["and", "or"])
            return f"({a} {op} {b} {compound} {a} isnt {b})"
        if rng.random() < 0.15:
            return f"(not ({a} {op} {b}))"
        return f"({a} {op} {b})"

    def statement(self, depth: int) -> list[str]:
        rng = self.rng
        choice = rng.random()
        if depth < 2 and choice < 0.18:
            # if / elif / else with single-statement bodies
            lines = [f"if ({self.bool_expr()}) {{"]
            lines += ["    " + s for s in self.statement(depth + 1)]
            lines.append("}")
            if rng.random() < 0.4:
                lines.append(f"elif ({self.bool_expr()}) {{")
                lines += ["    " + s for s in self.statement(depth + 1)]
                lines.append("}")
            lines.append("else {")
            lines += ["    " + s for s in self.statement(depth + 1)]
            lines.append("}")
            return lines
        if depth < 2 and choice < 0.30:
            i = self.fresh("i")
            limit = rng.randint(1, 4)
            lines = [f"for (int {i} = 0; {i} < {limit}; {i} = {i} + 1) {{"]
            lines.append(f"    println({i});")
            lines += ["    " + s for s in self.statement(depth + 1)]
            lines.append("}")
            return lines
        if depth < 2 and choice < 0.38:
            v = self.fresh("w")
            limit = rng.randint(1, 4)
            lines = [f"int {v} = 0;", f"while ({v} < {limit}) {{", f"    {v} = {v} + 1;"]
            lines += ["    " + s for s in self.statement(depth + 1)]
            lines.append("}")
            self.int_vars.append(v)
            return lines
        if depth < 2 and choice < 0.46:
            v = self.fresh("d")
            limit = rng.randint(1, 4)
            lines = [f"int {v} = 0;", f"doWhile ({v} < {limit}) {{", f"    {v} = {v} + 1;"]
            lines.append(f"    println({v});")
            lines.append("}")
            self.int_vars.append(v)
            return lines
        if depth < 2 and choice < 0.5:
            count = rng.randint(-1, 4)
            lines = [f"iterate ({count}) {{"]
            lines += ["    " + s for s in self.statement(depth + 1)]
            lines.append("}")
            return lines
        if depth < 2 and choice < 0.53:
            cases = sorted(rng.sample(range(0, 6), rng.randint(1, 3)))
            lines = [f"switch ({self.int_expr(1)}) {{"]
            for value in cases:
                lines.append(f"    case ({value}) {{")
                lines += ["        " + s for s in self.statement(depth + 1)]
                lines.append("    }")
            lines.append("    default() {")
            lines += ["        " + s for s in self.statement(depth + 1)]
            lines.append("    }")
            lines.append("}")
            return lines
        if choice < 0.5:
            name = self.fresh("v")
            self.int_vars.append(name)
            keyword = "const int" if rng.random() < 0.2 else "int"
            return [f"{keyword} {name} = {self.int_expr()};"]
        if choice < 0.57:
            name = self.fresh("f")
            self.float_vars.append(name)
            return [f"float {name} = {self.float_expr()};"]
        if choice < 0.62:
            name = self.fresh("L")
            items = ", ".join(f"int {self.int_expr(1)}" for _ in range(rng.randint(1, 4)))
            return [f"list {name} = [{items}];", f"println({name});"]
        if choice < 0.67:
            name = self.fresh("T")
            items = ", ".join(self.int_expr(1) for _ in range(rng.randint(2, 3)))
            return [f"tuple {name} = ({items});", f"println({name});"]
        if choice < 0.76:
            return [f"println({self.int_expr()});"]
        if choice < 0.83:
            return [f"println({self.float_expr()});"]
        if choice < 0.88:
            return [f"println({self.string_expr()});"]
        if choice < 0.91:
            op = rng.choice(["is", "isnt"])
            return [f'println("s{rng.randint(0, 9)}" {op} "s{rng.randint(0, 9)}");']
        if choice < 0.94:
            op = rng.choice(["is", "isnt"])
            return [f"println({self.float_expr(1)} {op} {self.float_expr(1)});"]
        if choice < 0.97:
            z = self.fresh("z")
            err = self.fresh("err")
            return [
                f"try {{ int {z} = 1 /% 0; println({z}); }}"
                f" catch (str {err}) {{ println(\"caught\"); }}",
            ]
        return [f"println({self.bool_expr()});"]

    def program(self) -> str:
        self.int_vars = []
        self.float_vars = []
        self.helper = None
        self.local_helper = None
        self.counter = 0
        rng = self.rng
        lines = ["fn setup(){}"]
        if rng.random() < 0.5:
            self.helper = "h1"
            op = rng.choice(["+", "-", "*", "bitxor"])
            lines.append(
                f"fn {self.helper}(int p0, int p1) -> int {{ return (p0 {op} p1); }}"
            )
        lines.append("fn main(){")
        if rng.random() < 0.5:
            self.local_helper = "l1"
            op = rng.choice(["+", "-", "*", "bitxor"])
            delta = rng.randint(-5, 5)
            lines.append(
                f"    fn {self.local_helper}(int p0) -> int {{ return (p0 {op} {delta}); }}"
            )
        for _ in range(rng.randint(3, 9)):
            lines += ["    " + s for s in self.statement(0)]
        lines.append("}")
        return "\n".join(lines) + "\n"


def run(binary: pathlib.Path, fixture: pathlib.Path) -> tuple[bytes, bytes, int]:
    try:
        result = subprocess.run(
            [str(binary), str(fixture)],
            capture_output=True,
            env=ENV,
            timeout=20,
            cwd=ROOT,
        )
    except subprocess.TimeoutExpired:
        return b"", b"<timeout>", -1
    return result.stdout, result.stderr, result.returncode


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--count", type=int, default=100)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument(
        "--keep-failures",
        type=pathlib.Path,
        default=None,
        help="directory to write diverging generated programs into",
    )
    args = parser.parse_args()

    for binary in (CPP, RUST):
        if not binary.is_file():
            print(f"differential: missing binary {binary}", file=sys.stderr)
            return 2

    rng = random.Random(args.seed)
    failures = 0
    tmp = ROOT / "rust-lynxer" / ".differential.tmp.lynx"
    try:
        for index, source in enumerate(WARNING_CASES):
            tmp.write_text(source, encoding="utf-8")
            left = run(CPP, tmp)
            right = run(RUST, tmp)
            if left == right:
                continue
            failures += 1
            print(f"WARNING-PARITY DIVERGENCE #{index}:")
            print(source)
            print(f"  cpp : exit={left[2]} stdout={left[0]!r} stderr={left[1]!r}")
            print(f"  rust: exit={right[2]} stdout={right[0]!r} stderr={right[1]!r}")

        for index in range(args.count):
            source = ProgramGenerator(rng).program()
            tmp.write_text(source, encoding="utf-8")
            left = run(CPP, tmp)
            right = run(RUST, tmp)
            if left == right:
                continue
            failures += 1
            print(f"DIVERGENCE #{index} (seed={args.seed}):")
            print(source)
            print(f"  cpp : exit={left[2]} stdout={left[0]!r} stderr={left[1]!r}")
            print(f"  rust: exit={right[2]} stdout={right[0]!r} stderr={right[1]!r}")
            if args.keep_failures is not None:
                args.keep_failures.mkdir(parents=True, exist_ok=True)
                target = args.keep_failures / f"divergence-{args.seed}-{index}.lynx"
                target.write_text(source, encoding="utf-8")
            if failures >= 10:
                print("stopping after 10 divergences")
                break
    finally:
        try:
            tmp.unlink()
        except OSError:
            pass

    print(f"differential: {args.count} programs, {failures} divergence(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
