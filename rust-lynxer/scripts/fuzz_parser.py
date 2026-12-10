#!/usr/bin/env python3
"""Fuzz the Rust (and optionally C++) Lynxer parser with truncated/garbage input.

Both parsers must reject bad input with a source-located error and must not
panic/crash (non-signal exit).
"""
from __future__ import annotations

import argparse
import os
import random
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
EXAMPLES = ROOT / "lynxer" / "examples"
RUST_BIN = ROOT / "rust-lynxer" / "target" / "release" / ("lynxer-rust.exe" if os.name == "nt" else "lynxer-rust")
CPP_BIN = ROOT / "lynxer" / ("lynxer.exe" if os.name == "nt" else "lynxer")

GARBAGE = [
    "",
    "\0",
    "\xff\xfe\x00",
    "fn main(){",
    "fn main(){ println(\"hi\") ",
    "import(\"",
    "if (true) {",
    "for (int i = 0; i < 10; i++ { println(i); }",
    "struct A { int x; } fn main(){ A(",
    "\"unterminated",
    "'c",
    "////doc\nfn main(){}",
    "1e999999999999999999999999999999",
    "(((((((((((((((((((((",
    "}}}}}}}}}}}}}}}}}}}}",
    "fn setup(){} fn main(){ switch(1){ case(1){ println(1); } }",
    "fn setup(){} fn main(){ if (true) { println(1); } elif",
    "fn setup(){} fn main(){ for (int i = 0; i < ; i = i + 1) {} }",
    "fn setup(){} fn main(){ int x = ; }",
    "fn setup(){} fn main(){ return",
    "fn setup(){} fn main(){ doWhile () { } }",
    "fn setup(){} fn main(){ switch (1) { case () { } } }",
    "struct { int x; }",
    "fn setup(){} fn main(){ println(1 2 3); }",
    "inter\"{unterminated",
    "fn setup(){} fn main(){ \"\\q\"; }",
]


def is_source_located(text: str) -> bool:
    # Accept common forms: "file:line:col:" (including Windows "C:\...:line:col:"),
    # "line N, column M", "LE..." with location.
    parts = text.replace("\n", ":").split(":")
    for i in range(len(parts) - 2):
        if parts[i + 1].strip().isdigit() and parts[i + 2].strip().isdigit():
            return True
    lowered = text.lower()
    return ("line" in lowered and "column" in lowered) or "line " in lowered


def run_parser(cmd: list[str], source: bytes) -> subprocess.CompletedProcess[bytes]:
    env = dict(os.environ)
    if Path(cmd[0]).resolve() == RUST_BIN.resolve():
        # Exercise the Rust fallback instead of delegating to a C++ binary.
        env["LYNXER_RUST_NO_DELEGATE"] = "1"
    with tempfile.NamedTemporaryFile(suffix=".lynx", delete=False) as handle:
        handle.write(source)
        name = handle.name
    try:
        return subprocess.run(cmd + [name], stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=10, env=env)
    finally:
        try:
            os.unlink(name)
        except OSError:
            pass


def mutate(data: bytes, rng: random.Random) -> bytes:
    if not data:
        return rng.randbytes(rng.randint(0, 64))
    choice = rng.randrange(5)
    b = bytearray(data)
    if choice == 0 and len(b) > 0:  # truncate
        return bytes(b[: rng.randrange(0, len(b))])
    if choice == 1 and len(b) > 0:  # flip byte
        i = rng.randrange(len(b)); b[i] ^= rng.randrange(1, 256); return bytes(b)
    if choice == 2:  # insert garbage
        i = rng.randrange(len(b) + 1)
        junk = rng.randbytes(rng.randint(1, 16))
        return bytes(b[:i] + junk + b[i:])
    if choice == 3 and len(b) > 1:  # delete range
        i = rng.randrange(len(b)); j = rng.randrange(i, min(len(b), i + 32)); return bytes(b[:i] + b[j:])
    # repeat chunk
    i = rng.randrange(len(b)); j = rng.randrange(i, min(len(b), i + 32)); return bytes(b[:i] + b[i:j] * rng.randint(2, 8) + b[i:])


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--iterations", type=int, default=200)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--cpp", action="store_true", help="also fuzz C++ lynxer if present")
    args = parser.parse_args()

    rng = random.Random(args.seed)
    corpus: list[bytes] = [g.encode("utf-8", errors="ignore") for g in GARBAGE]
    for path in sorted(EXAMPLES.glob("*.lynx"))[:20]:
        try:
            corpus.append(path.read_bytes())
        except OSError:
            pass

    targets: list[tuple[str, list[str]]] = [
        ("rust-lint", [str(RUST_BIN), "--lint"]),
        ("rust-format", [str(RUST_BIN), "--format"]),
    ]
    if args.cpp and CPP_BIN.exists():
        targets.extend([
            ("cpp-lint", [str(CPP_BIN), "--lint"]),
            ("cpp-format", [str(CPP_BIN), "--format"]),
        ])

    failures = 0
    for name, cmd in targets:
        if not Path(cmd[0]).exists():
            print(f"skip {name}: {cmd[0]} not found")
            continue
        for i in range(args.iterations):
            base = corpus[rng.randrange(len(corpus))]
            data = mutate(base, rng)
            proc = run_parser(cmd, data)
            if proc.returncode < 0:
                print(f"FAIL {name}: signal {-proc.returncode} on iteration {i}")
                failures += 1
                break
            if proc.returncode == 0:
                continue
            err = proc.stderr.decode("utf-8", errors="replace")
            out = proc.stdout.decode("utf-8", errors="replace")
            combined = err + "\n" + out
            # Must not panic/crash.
            if "panicked at" in combined.lower() or "thread 'main' panicked" in combined.lower():
                print(f"FAIL {name}: panic on iteration {i}\n{combined[:500]}")
                failures += 1
                break
            # IO read errors (e.g. invalid UTF-8 file) are acceptable non-parser failures.
            if "could not read" in combined.lower():
                continue
            if not is_source_located(combined) and combined.strip():
                print(f"FAIL {name}: non-located error on iteration {i}\n{combined[:500]}")
                failures += 1
                break
        else:
            print(f"ok {name}: {args.iterations} cases, no panic/non-located errors")

    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
