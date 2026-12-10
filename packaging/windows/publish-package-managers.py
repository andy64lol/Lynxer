#!/usr/bin/env python3
"""Stage winget / Scoop / Chocolatey submissions from rendered manifests.

This does not guess: with no tokens or ``--apply`` it only stages a directory
of ready-to-commit changes and prints the exact commands for each repository.
With ``--apply`` and the matching token set it commits and pushes a branch in
each checkout, after which a PR can be opened by hand (or by CI with ``gh``).

    python3 packaging/windows/publish-package-managers.py \
        --version 0.1.9b3.1 --manifests packaging/windows/manifests \
        --target dist/package-manager-submissions
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
from pathlib import Path

TARGETS = {
    "winget": "https://github.com/microsoft/winget-pkgs",
    "scoop": "https://github.com/ScoopInstaller/Main",
    "chocolatey": "https://github.com/chocolatey-packages",
}


def stage(manifests: Path, target: Path, version: str) -> list[Path]:
    """Copy the rendered manifests into per-target staging directories."""
    staged: list[Path] = []
    # The renderer writes winget manifests under
    # <output>/winget/manifests/a/<publisher>/<package>/<version>/.
    winget_relative = Path("winget/manifests/a/andy64lol/Lynxer") / version
    winget = target / winget_relative
    scoop = target / "scoop" / "bucket"
    choco = target / "chocolatey" / "automatic" / "lynxer"

    for yaml in sorted(manifests.rglob("andy64lol.Lynxer*.yaml")):
        destination = target / yaml.relative_to(manifests)
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(yaml, destination)
    winget.mkdir(parents=True, exist_ok=True)
    staged.append(winget)

    scoop.mkdir(parents=True, exist_ok=True)
    scoop_manifest = manifests / "scoop" / "lynxer.json"
    if scoop_manifest.is_file():
        shutil.copy2(scoop_manifest, scoop / "lynxer.json")
    staged.append(scoop)

    choco.mkdir(parents=True, exist_ok=True)
    choco_source = manifests / "chocolatey"
    if choco_source.is_dir():
        for item in choco_source.rglob("*"):
            if item.is_file():
                destination = choco / item.relative_to(choco_source)
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(item, destination)
    staged.append(choco)
    return staged


def apply(staged: list[Path], version: str) -> None:
    """Commit and push each staged target when its token is configured."""
    for path, (name, repository) in zip(staged, TARGETS.items()):
        token_variable = f"{name.upper()}_PUBLISH_TOKEN"
        token = os.environ.get(token_variable)
        if not token:
            print(f"publish: {name}: {token_variable} not set; skipped")
            continue
        if not (path / ".git").is_dir():
            print(f"publish: {name}: {path} is not a checkout; cannot push")
            continue
        branch = f"lynxer-{version}"
        subprocess.run(["git", "-C", str(path), "checkout", "-B", branch], check=True)
        subprocess.run(["git", "-C", str(path), "add", "-A"], check=True)
        subprocess.run(
            ["git", "-C", str(path), "commit", "-m", f"lynxer {version}"],
            check=True,
        )
        remote = repository.replace("https://", f"https://x-access-token:{token}@")
        subprocess.run(
            ["git", "-C", str(path), "push", "-f", "origin", branch],
            check=True,
            env={**os.environ, "GIT_CONFIG_COUNT": "1",
                 "GIT_CONFIG_KEY_0": f"remote.origin.url",
                 "GIT_CONFIG_VALUE_0": f"{remote}.git"},
        )
        print(f"publish: {name}: pushed {branch}")

        # A token that can push can usually open the PR too. If gh is present
        # and the repo is a fork with a base branch, open one; otherwise leave
        # the pushed branch for a manual PR.
        if shutil.which("gh") is None:
            print(f"publish: {name}: gh not installed; open the PR by hand")
            continue
        pr = subprocess.run(
            ["gh", "pr", "create", "--repo", repository, "--head", branch,
             "--title", f"Lynxer {version}",
             "--body", f"Automated package-manager update for Lynxer {version}."],
            check=False,
            capture_output=True,
            text=True,
            env={**os.environ, "GH_TOKEN": token},
        )
        if pr.returncode == 0:
            print(f"publish: {name}: {pr.stdout.strip()}")
        else:
            print(f"publish: {name}: PR not opened ({pr.stderr.strip() or 'manual step'})")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--manifests", type=Path,
                        default=Path("packaging/windows/manifests"))
    parser.add_argument("--target", type=Path,
                        default=Path("dist/package-manager-submissions"))
    parser.add_argument("--apply", action="store_true",
                        help="commit and push staged checkouts (needs tokens)")
    args = parser.parse_args()

    staged = stage(args.manifests, args.target, args.version)
    print(f"publish: staged manifests in {args.target}")
    for path, (name, repository) in zip(staged, TARGETS.items()):
        print(f"  {name:12} {path}  -> {repository}")
    if args.apply:
        apply(staged, args.version)
    else:
        print("publish: dry run (pass --apply with a checkout per target to push)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
