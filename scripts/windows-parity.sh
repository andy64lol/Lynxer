#!/usr/bin/env bash
# Compare interpreted and compiled Windows runs for the Makefile's curated
# parity fixtures. Other example files include expected-error and CLI tests;
# they belong to the dedicated test targets, not this parity check.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 1

INTERPRETER="${LYNXER_WINDOWS_EXE:-lynxer/lynxer.exe}"
# `wine` on a POSIX host, or `direct` on a real Windows runner.
RUNNER="${LYNXER_WINDOWS_RUNNER:-wine}"
TIMEOUT="${LYNXER_PARITY_TIMEOUT:-20}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

fixtures="$(make -s --no-print-directory LYNXER_HOST_OS=windows \
    --eval='print-windows-parity:;@printf "%s\n" "$(LYNXER_PARITY_FIXTURES)"' \
    print-windows-parity)" || {
    echo "windows parity: could not read LYNXER_PARITY_FIXTURES from Makefile" >&2
    exit 1
}

if [[ ! -x "$INTERPRETER" && ! -f "$INTERPRETER" ]]; then
    echo "windows parity: no Windows binary at $INTERPRETER" >&2
    exit 1
fi
if [[ "$RUNNER" != direct ]] && ! command -v "$RUNNER" >/dev/null 2>&1; then
    echo "windows parity: runner '$RUNNER' is not installed" >&2
    exit 1
fi
if [[ -z "$fixtures" ]]; then
    echo "windows parity: Makefile returned no fixtures" >&2
    exit 1
fi

run_binary() {
    local binary="$1" fixture="$2" output="$3"
    local command=()
    if [[ "$RUNNER" == direct ]]; then
        command=("$binary" "$fixture")
    else
        command=("$RUNNER" "$binary" "$fixture")
    fi

    if command -v timeout >/dev/null 2>&1; then
        LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 \
            timeout "$TIMEOUT" "${command[@]}" </dev/null >"$output" 2>&1
    else
        LYNXER_GAME_HEADLESS=1 LYNXER_GRAPHICS_HEADLESS=1 \
            "${command[@]}" </dev/null >"$output" 2>&1
    fi
}

compile_fixture() {
    local fixture="$1" executable="$2" output="$3"
    local command=("$INTERPRETER" --compile-legacy "$fixture" "$executable")
    if [[ "$RUNNER" != direct ]]; then
        command=("$RUNNER" "${command[@]}")
    fi

    if command -v timeout >/dev/null 2>&1; then
        timeout "$TIMEOUT" "${command[@]}" >"$output" 2>&1
    else
        "${command[@]}" >"$output" 2>&1
    fi
}

printf '%-42s %s\n' 'FIXTURE' 'STATUS'
printf '%-42s %s\n' '------------------------------------------' '--------------'

passed=0
failed=0

for stem in $fixtures; do
    fixture="lynxer/examples/$stem.lynx"
    compiled="$WORK/$stem.exe"
    direct_output="$WORK/$stem.direct.out"
    compiled_output="$WORK/$stem.compiled.out"
    compile_output="$WORK/$stem.compile.out"

    if [[ ! -f "$fixture" ]]; then
        printf '%-42s %s\n' "$stem" 'FAIL (fixture missing)'
        failed=$((failed + 1))
        continue
    fi

    if run_binary "$INTERPRETER" "$fixture" "$direct_output"; then
        direct_status=0
    else
        direct_status=$?
    fi

    if compile_fixture "$fixture" "$compiled" "$compile_output"; then
        :
    else
        compile_status=$?
        printf '%-42s %s\n' "$stem" "FAIL (compile status $compile_status)"
        sed -n '1,12p' "$compile_output"
        failed=$((failed + 1))
        continue
    fi

    if run_binary "$compiled" "$fixture" "$compiled_output"; then
        compiled_status=0
    else
        compiled_status=$?
    fi

    if [[ "$direct_status" -eq "$compiled_status" ]] && cmp -s "$direct_output" "$compiled_output"; then
        printf '%-42s %s\n' "$stem" 'PASS'
        passed=$((passed + 1))
    else
        printf '%-42s %s\n' "$stem" "FAIL (direct=$direct_status, compiled=$compiled_status)"
        diff -u "$direct_output" "$compiled_output" | sed -n '1,16p' || true
        failed=$((failed + 1))
    fi
done

printf '\nSummary: %d pass, %d fail.\n' "$passed" "$failed"
[[ "$failed" -eq 0 ]]
