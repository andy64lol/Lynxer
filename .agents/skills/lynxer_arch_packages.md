---
name: lynxer-arch-packages
description: Download Lynxer, Bobcat and Wynxer Arch packages from GitHub Actions, verify them, stage them in andy-repo/tmp and publish them through andy-repo/scripts/publish.sh with explicit permission.
---

# Lynxer Arch packages → andy-repo

Use this skill when the user asks to "get the Arch packages", "send them to
andy-repo", or republish Lynxer/Bobcat/Wynxer to the personal Arch repository.

Publishing changes a public package repository. Staging is safe; publishing is
not. Never run `publish.sh` without explicit permission for the exact packages
being published.

## What CI produces

`lynxer-ci.yml` builds three Arch packages per architecture:

| Package | Artifact name | Job |
| --- | --- | --- |
| Lynxer | `lynxer-arch-x86_64`, `lynxer-arch-aarch64` | `Lynxer and packages on linux-*` |
| Bobcat | `bobcat-arch-x86_64`, `bobcat-arch-aarch64` | `Bobcat and Wynxer Arch packages on linux-*` |
| Wynxer | `wynxer-arch-x86_64`, `wynxer-arch-aarch64` | `Bobcat and Wynxer Arch packages on linux-*` |

Each artifact is a zip containing another zip named
`<pkgname>-<pkgver>-<pkgrel>-<arch>.zip`, which contains the package archive:

- `x86_64` → `.pkg.tar.zst`
- `aarch64` → `.pkg.tar.xz`

Bobcat and Wynxer package versions come from `bobcat/Cargo.toml` and
`wynxer/Cargo.toml`. Lynxer's version comes from `lynxer/lynxer.config`.

## 1. Find the right run

```bash
git rev-parse HEAD
gh run list --limit 5 --json databaseId,headSha,status,conclusion
```

Pick the run whose `headSha` is the release commit (or the latest pushed
commit that contains the packaging changes). A tag run uses the workflow as it
existed at that tag, so if packaging changed after tagging, use a `main` run
instead.

Wait for it without polling in a loop:

```bash
gh run watch <run-id> --exit-status
```

## 2. Download and unwrap

Prefer the official downloader:

```bash
gh run download <run-id> -n lynxer-arch-x86_64 -D "dist/arch-<version>/x86_64"
```

GitHub's artifact CDN is flaky on large packages. If `gh run download` or
`curl` fails with `connection reset by peer` / `Recv failure`, use a resumable
loop instead of restarting from zero:

```bash
url=$(gh api repos/andy64lol/Lynxer/actions/runs/<run-id>/artifacts --paginate \
  -q '.artifacts[] | select(.name=="lynxer-arch-x86_64") | .archive_download_url')

for attempt in $(seq 1 25); do
  if curl -fsSL --http1.1 -C - --max-time 300 \
      -H "Authorization: Bearer $(gh auth token)" \
      "$url" -o artifact.zip; then
    break
  fi
done
unzip -t artifact.zip
```

Always `unzip -t` before extracting; a truncated zip still looks like a file.

Unwrap both zip levels:

```bash
unzip -o artifact.zip -d out
unzip -o out/*.zip -d out
```

## 3. Verify before staging

```bash
pacman -Qip out/*.pkg.tar.zst | sed -n '1,6p'
sha256sum out/*.pkg.tar.*
```

Check the package name, the exact version + `pkgrel=1`, and the architecture.

Then extract the payload and confirm the binary reports the same version:

| Package | Command | Expected |
| --- | --- | --- |
| Lynxer | `usr/lib/lynxer/lynxer --version` | `Lynxer <version>` |
| Bobcat | `usr/bin/bobcat --version` | `Bobcat <version>` |
| Wynxer | `usr/bin/wynxer --version` | `wynxer <version>` |

Do not stage a package if the version string disagrees with its metadata.

Prefer the CI artifact over a locally rebuilt package. Only fall back to
building locally if the download is impossible, and say clearly in the report
that the package was rebuilt locally and how it differs (for example, the
x86_64 package built from the release bundle).

## 4. Stage in andy-repo

`andy-repo` lives beside the Lynxer checkout. Its `tmp/` directory is the
staging area; `packages/` and the pacman databases are managed by
`scripts/publish.sh` and the database workflows.

```bash
cp -v <verified-package> ../andy-repo/tmp/
ls -lh ../andy-repo/tmp/
sha256sum ../andy-repo/tmp/<pkgname>-*
```

Keep the archive extension the repository expects: `.pkg.tar.zst` for x86_64,
`.pkg.tar.xz` for aarch64.

## 5. Publish (permission required)

Only after the user explicitly asks to publish:

```bash
cd ../andy-repo
git status --porcelain          # must be clean apart from tmp/untracked
git pull --ff-only
scripts/publish.sh --dry-run tmp/<archive> [tmp/<archive> ...]
scripts/publish.sh tmp/<archive> [tmp/<archive> ...]
```

`publish.sh` relabels packages to the next `pkgrel`, writes `packages/`,
updates docs and pushes. It refuses a dirty tree or a branch out of sync with
`origin`. Do not edit `packages/` or run `repo-add` by hand; the
`update-x86_64-db.yml` / `update-aarch64-db.yml` workflows rebuild the
databases.

## Gotchas

- GitHub artifacts do not preserve executable bits. Scripts must test `-f` and
  let `install -m 0755` set the mode; never test `-x` on a downloaded payload.
- `archlinux:latest` is x86_64-only. aarch64 packaging runs in an
  ArchLinuxARM chroot on `ubuntu-24.04-arm`; the host needs `libarchive-tools`
  or GNU `tar` for the root filesystem, and the chroot needs
  `pacman-key --init && pacman-key --populate archlinuxarm`.
- The `lynxer-bin` AUR package expects Linux `.zip` release bundles. Current
  releases publish bare ELF binaries, so updating it needs a release-asset
  decision first; do not pin it to a version whose assets do not exist.
- `lynxer` source AUR packages pin a full commit hash. Use the full
  40-character SHA, not a short one.
- Do not publish `0.1.9b3` packages when the user asked for `0.1.9b3.1`.
  Verify the version in the filename and in `pacman -Qip`.

## Checklist

- [ ] Run identified by `headSha`, and every needed job is green.
- [ ] Artifact zip passes `unzip -t`.
- [ ] Package metadata version/arch matches the request.
- [ ] Payload binary `--version` matches.
- [ ] sha256sums recorded.
- [ ] Packages copied to `../andy-repo/tmp/`.
- [ ] Publish only with explicit permission, after a `--dry-run`.
