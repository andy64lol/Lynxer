#!/usr/bin/env python3
"""Collect Lynxer, Bobcat and Wynxer artifacts into release assets."""

import os
import shutil
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


ROOT = Path(__file__).resolve().parents[2]
ARTIFACTS = ROOT / "dist" / "artifacts"
OUTPUT = ROOT / "dist" / "release-assets"
TARGETS = ("linux-amd64", "linux-arm64", "windows-amd64", "windows-arm64")


def fail(message: str) -> int:
    print(f"prepare-release-assets: {message}", file=sys.stderr)
    return 1


def artifact(name: str) -> Path:
    path = ARTIFACTS / name
    if not path.is_dir():
        raise FileNotFoundError(f"missing artifact directory: {name}")
    return path


def one_file(directory: Path, name: str) -> Path:
    matches = [path for path in directory.rglob(name) if path.is_file()]
    if len(matches) != 1:
        raise FileNotFoundError(
            f"expected one {name} in {directory.name}, found {len(matches)}"
        )
    return matches[0]


def copy_artifact_file(artifact_name: str, source_name: str, asset_name: str) -> None:
    source = one_file(artifact(artifact_name), source_name)
    shutil.copy2(source, OUTPUT / asset_name)


def add_linux_runtime(target: str) -> None:
    source = artifact(f"lynxer-{target}")
    files = sorted(path for path in source.rglob("*") if path.is_file())
    if not files or len([path for path in files if path.name == "lynxer"]) != 1:
        raise FileNotFoundError(f"incomplete Lynxer runtime artifact for {target}")

    archive_path = OUTPUT / f"lynxer-{target}-runtime.zip"
    with ZipFile(archive_path, "w", compression=ZIP_DEFLATED) as archive:
        for path in files:
            relative = Path("lynxer") / path.relative_to(source)
            info = ZipInfo.from_file(path, relative.as_posix())
            if path.name == "lynxer":
                info.external_attr = 0o100755 << 16
            archive.writestr(info, path.read_bytes(), compress_type=ZIP_DEFLATED)


def copy_arch_package(arch: str) -> None:
    source = artifact(f"lynxer-arch-{arch}")
    zips = sorted(path for path in source.rglob("*.zip") if path.is_file())
    if len(zips) != 1:
        raise FileNotFoundError(
            f"expected one Lynxer Arch package in {source.name}, found {len(zips)}"
        )
    shutil.copy2(zips[0], OUTPUT / zips[0].name)


def main() -> int:
    tag = os.environ.get("RELEASE_TAG", "")
    if not tag.startswith("v"):
        return fail("RELEASE_TAG must start with v")

    shutil.rmtree(OUTPUT, ignore_errors=True)
    OUTPUT.mkdir(parents=True, exist_ok=True)
    try:
        add_linux_runtime("linux-amd64")
        add_linux_runtime("linux-arm64")
        copy_arch_package("x86_64")
        copy_arch_package("aarch64")

        for target in TARGETS:
            if target.startswith("windows-"):
                copy_artifact_file(
                    f"lynxer-{target}",
                    f"lynxer-{target}.zip",
                    f"lynxer-{target}.zip",
                )

            suffix = ".exe" if target.startswith("windows-") else ""
            for product in ("bobcat-cli", "bobcat-ide"):
                copy_artifact_file(
                    f"bobcat-{target}",
                    f"{product}{suffix}",
                    f"{product}-{target}{suffix}",
                )
            copy_artifact_file(
                f"wynxer-{target}",
                f"wynxer{suffix}",
                f"wynxer-{target}{suffix}",
            )
    except (FileNotFoundError, OSError) as exc:
        return fail(str(exc))

    assets = sorted(OUTPUT.iterdir())
    if len(assets) != 18:
        return fail(f"expected 18 product assets, staged {len(assets)}")

    print(f"Prepared {len(assets)} release assets:")
    for path in assets:
        print(f"  {path.name}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
