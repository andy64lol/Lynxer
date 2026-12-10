#!/usr/bin/env python3
"""Bundle one built Arch package into a downloadable ZIP.

Usage: zip-arch-package.py <pkgname> <x86_64|aarch64>
"""

import re
import sys
from pathlib import Path
from zipfile import ZIP_STORED, ZipFile


def main() -> int:
    if len(sys.argv) != 3 or sys.argv[2] not in {"x86_64", "aarch64"}:
        print("Usage: zip-arch-package.py <pkgname> <x86_64|aarch64>", file=sys.stderr)
        return 2

    pkgname = sys.argv[1]
    if not re.fullmatch(r"[a-z0-9][a-z0-9+._-]*", pkgname):
        print(f"Invalid package name: {pkgname}", file=sys.stderr)
        return 2

    arch = sys.argv[2]
    repo_root = Path(__file__).resolve().parents[2]
    package_dir = repo_root / "dist" / "packages" / arch
    package_pattern = re.compile(
        rf"^{re.escape(pkgname)}-[0-9][^-]*-[0-9]+-{re.escape(arch)}\.pkg\.tar\.(?:zst|xz)$"
    )
    packages = sorted(
        path for path in package_dir.glob("*.pkg.tar.*") if package_pattern.fullmatch(path.name)
    )

    if len(packages) != 1:
        print(
            f"Expected one {pkgname} {arch} package in {package_dir}, found {len(packages)}.",
            file=sys.stderr,
        )
        return 1

    package = packages[0]
    package_basename = package.name.split(".pkg.tar.", maxsplit=1)[0]
    zip_path = repo_root / "dist" / f"{package_basename}.zip"
    with ZipFile(zip_path, "w", compression=ZIP_STORED) as archive:
        archive.write(package, arcname=package.name)

    print(f"Created {zip_path} containing {package.name}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
