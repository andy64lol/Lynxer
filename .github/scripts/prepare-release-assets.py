#!/usr/bin/env python3
"""Collect Lynxer, Bobcat and Wynxer artifacts into release assets."""

import os
import shutil
import sys
from pathlib import Path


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


def copy_linux_binary(target: str) -> None:
    """Publish the Linux interpreter itself as a standalone ELF asset.

    The Linux job also builds and tests the Arch package, but Arch packages are
    distributed through the package manager, not the GitHub release.
    """
    source = artifact(f"lynxer-{target}")
    binaries = [
        path for path in source.rglob("lynxer") if path.is_file() and path.name == "lynxer"
    ]
    if len(binaries) != 1:
        raise FileNotFoundError(
            f"expected one lynxer binary in {source.name}, found {len(binaries)}"
        )
    destination = OUTPUT / f"lynxer-{target}"
    shutil.copy2(binaries[0], destination)
    destination.chmod(0o755)


def main() -> int:
    tag = os.environ.get("RELEASE_TAG", "")
    if not tag.startswith("v"):
        return fail("RELEASE_TAG must start with v")

    shutil.rmtree(OUTPUT, ignore_errors=True)
    OUTPUT.mkdir(parents=True, exist_ok=True)
    try:
        copy_linux_binary("linux-amd64")
        copy_linux_binary("linux-arm64")

        for target in TARGETS:
            if target.startswith("windows-"):
                copy_artifact_file(
                    f"lynxer-{target}",
                    f"lynxer-{target}.zip",
                    f"lynxer-{target}.zip",
                )

            suffix = ".exe" if target.startswith("windows-") else ""
            copy_artifact_file(
                f"bobcat-{target}",
                f"bobcat{suffix}",
                f"bobcat-{target}{suffix}",
            )
            copy_artifact_file(
                f"wynxer-{target}",
                f"wynxer{suffix}",
                f"wynxer-{target}{suffix}",
            )
            rust_suffix = ".zip" if target.startswith("windows-") else ".tar.gz"
            copy_artifact_file(
                f"lynxer-rs-{target}",
                f"lynxer-rs-{target}{rust_suffix}",
                f"lynxer-rs-{target}{rust_suffix}",
            )

        debug_arch = {"linux-amd64": "linux-x86_64", "linux-arm64": "linux-aarch64"}
        for target in ("linux-amd64", "linux-arm64"):
            arch = debug_arch[target]
            for component in ("lynxer", "lynxer-rs", "wynxer", "bobcat"):
                copy_artifact_file(
                    f"{component}-debug-{target}",
                    f"{component}-*-debug-{arch}.tar.gz",
                    f"{component}-debug-{target}.tar.gz",
                )
    except (FileNotFoundError, OSError) as exc:
        return fail(str(exc))

    assets = sorted(OUTPUT.iterdir())
    if len(assets) != 24:
        return fail(f"expected 24 product assets, staged {len(assets)}")

    print(f"Prepared {len(assets)} release assets:")
    for path in assets:
        print(f"  {path.name}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
