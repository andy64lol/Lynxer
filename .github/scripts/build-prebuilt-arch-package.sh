#!/usr/bin/env bash
set -euo pipefail

# Build a CI-only Arch package from an already-built payload binary.
#
# Usage: build-prebuilt-arch-package.sh <pkgname> <pkgver> <arch> <binary> <template>
#
# The workflow downloads the Linux amd64/arm64 artifact produced by the Bobcat
# or Wynxer job and passes the binary here. Nothing is compiled: the binary,
# docs and license are installed verbatim, mirroring packaging/aur/.
#
# Runs as root inside the archlinux container; when invoked as a regular user
# (local validation) makepkg runs directly as that user.

pkgname=${1:?package name is required}
pkgver=${2:?package version is required}
arch=${3:?package architecture is required}
binary=${4:?payload binary is required}
template=${5:?PKGBUILD template is required}

src_root=${GITHUB_WORKSPACE:-$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)}
build_dir="/tmp/${pkgname}-arch-package"

if [[ ! -x "$binary" ]]; then
  printf 'Payload binary is missing or not executable: %s\n' "$binary" >&2
  exit 1
fi
if [[ ! -f "$template" ]]; then
  printf 'PKGBUILD template not found: %s\n' "$template" >&2
  exit 1
fi
for tool in makepkg fakeroot; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    printf 'Required packaging tool %s is missing.\n' "$tool" >&2
    exit 1
  fi
done

rm -rf "$build_dir"
install -d "$build_dir" "$build_dir/payload"
install -m 0755 "$binary" "$build_dir/payload/$pkgname"
install -m 0644 "$src_root/LICENSE" "$build_dir/LICENSE"

case "$pkgname" in
  bobcat)
    install -m 0644 "$src_root/README.md" "$build_dir/README.md"
    install -m 0644 "$src_root/bobcat/README.md" "$build_dir/package-README.md"
    install -m 0644 "$src_root/docs/bobcat.md" "$build_dir/bobcat.md"
    install -m 0644 "$src_root/docs/bobcat-cli.md" "$build_dir/bobcat-cli.md"
    install -m 0644 "$src_root/docs/bobcat-ide.md" "$build_dir/bobcat-ide.md"
    ;;
  wynxer)
    install -m 0644 "$src_root/README.md" "$build_dir/README.md"
    install -m 0644 "$src_root/wynxer/README.md" "$build_dir/package-README.md"
    cp -a "$src_root/wynxer/docs" "$build_dir/docs"
    cp -a "$src_root/wynxer/examples" "$build_dir/examples"
    ;;
  *)
    printf 'Unsupported package: %s\n' "$pkgname" >&2
    exit 1
    ;;
esac

sed "s/__PKGVER__/$pkgver/g" "$template" > "$build_dir/PKGBUILD"
if grep -q '__PKGVER__' "$build_dir/PKGBUILD"; then
  printf 'Failed to substitute the package version.\n' >&2
  exit 1
fi

if [[ $EUID -eq 0 ]]; then
  if ! id builder >/dev/null 2>&1; then
    useradd --create-home --shell /bin/bash builder
  fi
  chown -R builder:builder "$build_dir"
  su builder -s /bin/bash -c "cd '$build_dir' && makepkg --noconfirm --nodeps"
else
  (cd "$build_dir" && makepkg --noconfirm --nodeps)
fi

shopt -s nullglob
packages=(
  "$build_dir"/"$pkgname"-*-"$arch".pkg.tar.zst
  "$build_dir"/"$pkgname"-*-"$arch".pkg.tar.xz
)
shopt -u nullglob

if (( ${#packages[@]} != 1 )); then
  printf 'Expected one %s %s package, found %s.\n' "$pkgname" "$arch" "${#packages[@]}" >&2
  find "$build_dir" -maxdepth 1 -type f -name '*.pkg.tar.*' -print >&2
  exit 1
fi
if [[ "${packages[0]}" != *"$pkgname-$pkgver-"* ]]; then
  printf 'Built package name does not contain %s-%s: %s\n' "$pkgname" "$pkgver" "${packages[0]}" >&2
  exit 1
fi

case "$pkgname" in
  bobcat) expected_version="Bobcat $pkgver" ;;
  wynxer) expected_version="wynxer $pkgver" ;;
  *)
    printf 'Unsupported package: %s\n' "$pkgname" >&2
    exit 1
    ;;
esac
built_version="$("$build_dir/payload/$pkgname" --version)"
if [[ "$built_version" != "$expected_version" ]]; then
  printf 'Payload version %q does not match expected %q.\n' \
    "$built_version" "$expected_version" >&2
  exit 1
fi
printf 'Payload version: %s\n' "$built_version"

# The package must contain the exact artifact the workflow produced.
check_dir=$(mktemp -d)
case "${packages[0]}" in
  *.zst) tar --zstd -xf "${packages[0]}" -C "$check_dir" ;;
  *)     tar -xf "${packages[0]}" -C "$check_dir" ;;
esac
if ! cmp -s "$build_dir/payload/$pkgname" "$check_dir/usr/bin/$pkgname"; then
  printf 'Packaged binary is not byte-for-byte the build artifact.\n' >&2
  rm -rf "$check_dir"
  exit 1
fi
rm -rf "$check_dir"

output_dir="$src_root/dist/packages/$arch"
install -d "$output_dir"
rm -f "$output_dir/$pkgname"-*.pkg.tar.*
install -m 0644 "${packages[0]}" "$output_dir/"
printf 'Built package: %s\n' "$output_dir/$(basename "${packages[0]}")"
