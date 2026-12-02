#!/usr/bin/env bash
# Track Windows test parity across amd64 / arm64, as tracked in todo.md.
#
# Reads the intentional skip list from docs/windows.md, runs a locally
# cross-linked interpreter under Wine when one is available, and prints a
# per-fixture status table. It never claims a green result for a fixture that
# was not actually executed — skipped means skipped.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 1

INTERPRETER="${LYNXER_WINDOWS_EXE:-lynxer/lynxer.exe}"
# `wine` on a POSIX host, or `direct` on a real Windows runner where the .exe
# can be launched natively from MSYS2 / Git Bash.
RUNNER="${LYNXER_WINDOWS_RUNNER:-wine}"
REPORT="$(mktemp)"

run_fixture() {
    local command=()
    if [[ "$RUNNER" == "direct" ]]; then
        command=("$INTERPRETER" "$1")
    else
        command=("$RUNNER" "$INTERPRETER" "$1")
    fi
    # Server fixtures would otherwise wait forever. Bound each run when the
    # coreutils `timeout` helper is available (MSYS2 and POSIX both have it).
    if command -v timeout >/dev/null 2>&1; then
        timeout "${LYNXER_PARITY_TIMEOUT:-20}" "${command[@]}"
    else
        "${command[@]}"
    fi
}

printf '%-42s %s\n' 'FIXTURE' 'STATUS'
printf '%-42s %s\n' '------------------------------------------' '--------------'

skipped=0
passed=0
failed=0
not_run=0

# The Makefile variable is the source of truth for which fixtures Windows
# intentionally skips; docs/windows.md explains each one.
skip_list="$(sed -n '/^LYNXER_WINDOWS_SKIP_STEMS :=/,/^$/p' Makefile \
    | tr -d '\\' | tr '[:space:]' '\n' \
    | grep -E '^[A-Za-z0-9_]+$' | grep -vE '^LYNXER|^SKIP|^STEMS' | sort -u)"

for fixture in lynxer/examples/*.lynx; do
    stem="$(basename "$fixture" .lynx)"
    if printf '%s\n' "$skip_list" | grep -qx "$stem"; then
        printf '%-42s %s\n' "$stem" 'SKIP (documented)'
        skipped=$((skipped + 1))
        continue
    fi
    if [[ ! -x "$INTERPRETER" && ! -f "$INTERPRETER" ]]; then
        printf '%-42s %s\n' "$stem" 'NOT RUN (no Windows binary)'
        not_run=$((not_run + 1))
        continue
    fi
    if [[ "$RUNNER" != "direct" ]] && ! command -v "$RUNNER" >/dev/null 2>&1; then
        printf '%-42s %s\n' "$stem" 'NOT RUN (no Wine runner)'
        not_run=$((not_run + 1))
        continue
    fi
    if run_fixture "$fixture" >"$REPORT" 2>&1; then
        printf '%-42s %s\n' "$stem" 'PASS'
        passed=$((passed + 1))
    else
        printf '%-42s %s\n' "$stem" 'FAIL'
        failed=$((failed + 1))
    fi
done

printf '\nSummary: %d pass, %d fail, %d documented skips, %d not run.\n' \
    "$passed" "$failed" "$skipped" "$not_run"
printf 'Documented skips: %s\n' "$(printf '%s' "$skip_list" | paste -sd, -)"

rm -f "$REPORT"
# Only fail when something actually ran and failed.
[[ "$failed" -eq 0 ]]
