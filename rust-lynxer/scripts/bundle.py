#!/usr/bin/env python3
"""Package `lynxer-rust` with the C++ runtime it reuses.

The Rust binary loads `liblynxer.so`/`lynxer.dll` for the `--debug`, `--lint`,
`--format` and `--validate-executeable` tool ABI, and resolves its standard
library beside the executable. A downloaded copy therefore needs the runtime,
the config, the stdlib modules and the public headers in the same directory.
"""
from __future__ import annotations

import argparse
import os
import shutil
import sys
from pathlib import Path


def fail(message: str) -> int:
    print(f"bundle-rust-lynxer: {message}", file=sys.stderr)
    return 1


def copy_file(source: Path, destination: Path) -> None:
    if not source.is_file():
        raise FileNotFoundError(source)
    shutil.copy2(source, destination)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--name", required=True, help="bundle directory/file name")
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--library", required=True, type=Path)
    parser.add_argument("--config", required=True, type=Path)
    parser.add_argument("--stdlib", required=True, type=Path)
    parser.add_argument("--headers", nargs="*", default=[], type=Path)
    parser.add_argument("--dist", default="dist", type=Path)
    args = parser.parse_args()

    if not args.binary.is_file():
        return fail(f"missing Rust binary: {args.binary}")
    if not args.library.is_file():
        return fail(f"missing C++ runtime: {args.library}")
    if not args.config.is_file():
        return fail(f"missing config: {args.config}")
    if not args.stdlib.is_dir():
        return fail(f"missing stdlib directory: {args.stdlib}")

    bundle = args.dist / args.name
    shutil.rmtree(bundle, ignore_errors=True)
    bundle.mkdir(parents=True)

    try:
        copy_file(args.binary, bundle / args.binary.name)
        copy_file(args.library, bundle / args.library.name)
        copy_file(args.config, bundle / args.config.name)
        shutil.copytree(args.stdlib, bundle / "stdlib")
        for header in args.headers:
            copy_file(header, bundle / header.name)
    except (FileNotFoundError, OSError) as exc:
        return fail(str(exc))

    archive_format = "zip" if os.name == "nt" else "gztar"
    archive = shutil.make_archive(
        str(args.dist / args.name), archive_format, root_dir=args.dist, base_dir=args.name
    )
    print(f"bundle-rust-lynxer: {archive}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
