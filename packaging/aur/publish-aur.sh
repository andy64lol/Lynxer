#!/usr/bin/env bash
# Copy the maintained PKGBUILD/.SRCINFO pairs into AUR checkouts and commit
# them. Pushing is opt-in because the AUR is git-over-SSH with your registered
# key; nothing here attempts to register an account or guess a key.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SOURCE="$ROOT/packaging/aur"
DEST="${AUR_CHECKOUTS:-$HOME/aur}"
PUSH="${AUR_PUSH:-0}"

for package in lynxer lynxer-bin lynxer-rust-bin wynxer bobcat; do
    checkout="$DEST/$package"
    if [[ ! -d "$checkout/.git" ]]; then
        echo "publish-aur: $checkout is not an AUR checkout; skipping"
        echo "  clone it first: git clone ssh://aur@aur.archlinux.org/$package.git"
        continue
    fi
    cp "$SOURCE/$package/PKGBUILD" "$checkout/PKGBUILD"
    cp "$SOURCE/$package/.SRCINFO" "$checkout/.SRCINFO"
    (
        cd "$checkout"
        git add PKGBUILD .SRCINFO
        if ! git diff --cached --quiet; then
            git commit -m "$package: update package"
        fi
        if [[ "$PUSH" == "1" ]]; then
            git push origin master
        else
            echo "publish-aur: $checkout staged (set AUR_PUSH=1 to push)"
        fi
    )
done
