# Wynxer release checklist

Mirror of the Lynxer release flow, adapted for a Rust crate that generates a
single CLI binary.

## Bump

1. Update `version` in `wynxer/Cargo.toml` and in `wynxer/README.md`.
2. Update `pkgver` in `packaging/aur/wynxer/PKGBUILD`, reset `pkgrel=1`, and
   regenerate `packaging/aur/wynxer/.SRCINFO` with `make srcinfo`.
3. Update any version strings in `docs/wynxer*.md`.
4. Commit with a message like `Bump Wynxer to 0.1.1`.

## Verify before tagging

```sh
make testWynxer
make lintWynxer
make buildWynxer
./wynxer/target/release/wynxer --version
./wynxer/target/release/wynxer check wynxer/examples
./wynxer/target/release/wynxer --wpf wynxer/examples/syntax.wpf
```

## Tag and release

```sh
git tag v<version>
git push origin v<version>
```

The `wynxer-release.yml` workflow builds Linux/Windows on amd64/arm64, runs
the tests, and attaches the binaries to the GitHub release. Publish the AUR
source package afterwards using `packaging/aur/publish-aur.sh` (needs the
owner's SSH key).

## Notes

- Wynxer is not yet published to crates.io or npm; those are tracked as
  optional follow-ups in `todo.md`.
- Do not bump the Lynxer version as part of a Wynxer release.
