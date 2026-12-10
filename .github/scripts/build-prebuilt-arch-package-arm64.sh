#!/usr/bin/env bash
set -euo pipefail

# Build the Bobcat and Wynxer Arch packages inside an ArchLinuxARM chroot.
# The official archlinux container image is x86_64-only, so the aarch64 runner
# bootstraps the Arch Linux ARM root filesystem and runs the prebuilt packaging
# script there, exactly like build-arch-package-arm64.sh does for Lynxer.

rootfs="${RUNNER_TEMP:?RUNNER_TEMP is required}/bobcat-wynxer-archlinuxarm-rootfs"
rootfs_archive="${RUNNER_TEMP}/ArchLinuxARM-aarch64-latest.tar.gz"
rootfs_url=https://ca.us.mirror.archlinuxarm.org/os/ArchLinuxARM-aarch64-latest.tar.gz

cleanup() {
  sudo chroot "$rootfs" /usr/bin/env GNUPGHOME=/etc/pacman.d/gnupg gpgconf --kill all >/dev/null 2>&1 || true

  for mount_path in run sys proc dev src; do
    target="$rootfs/$mount_path"
    if mountpoint -q "$target"; then
      sudo umount -l "$target" || true
    fi
  done

  if mountpoint -q "$rootfs"; then
    sudo umount -l "$rootfs" || true
  fi

  sudo rm -rf "$rootfs" "$rootfs_archive"
}
trap cleanup EXIT

sudo mkdir -p "$rootfs"
curl --fail --location --retry 3 --retry-delay 2 "$rootfs_url" --output "$rootfs_archive"
sudo bsdtar -xpf "$rootfs_archive" -C "$rootfs"

# Pacman needs the chroot root to appear as a mount point for its disk-space check.
sudo mount --bind "$rootfs" "$rootfs"

sudo rm -f "$rootfs/etc/resolv.conf"
sudo cp --dereference /etc/resolv.conf "$rootfs/etc/resolv.conf"
sudo mkdir -p "$rootfs/src" "$rootfs/dev" "$rootfs/proc" "$rootfs/sys" "$rootfs/run"

sudo mount --bind "$GITHUB_WORKSPACE" "$rootfs/src"
sudo mount --bind /dev "$rootfs/dev"
sudo mount --make-rslave "$rootfs/dev"
sudo mount -t proc proc "$rootfs/proc"
sudo mount --bind /sys "$rootfs/sys"
sudo mount --make-rslave "$rootfs/sys"
sudo mount --bind /run "$rootfs/run"

# Arch Linux ARM's generic root filesystem requires its own pacman keyring setup.
sudo chroot "$rootfs" /bin/bash -e -c 'pacman-key --init && pacman-key --populate archlinuxarm'
sudo chroot "$rootfs" /bin/bash -e -c '
  pacman -Syu --noconfirm
  pacman -S --needed --noconfirm base-devel zstd python
  cd /src
  bobcat_version="$(sed -n "s/^version *= *\"\(.*\)\"/\1/p" bobcat/Cargo.toml | head -n1)"
  wynxer_version="$(sed -n "s/^version *= *\"\(.*\)\"/\1/p" wynxer/Cargo.toml | head -n1)"
  bash .github/scripts/build-prebuilt-arch-package.sh \
    bobcat "$bobcat_version" aarch64 \
    dist/payload/bobcat/bobcat .github/arch-package/bobcat-PKGBUILD.in
  bash .github/scripts/build-prebuilt-arch-package.sh \
    wynxer "$wynxer_version" aarch64 \
    dist/payload/wynxer/wynxer .github/arch-package/wynxer-PKGBUILD.in
  python3 .github/scripts/zip-arch-package.py bobcat aarch64
  python3 .github/scripts/zip-arch-package.py wynxer aarch64
'
