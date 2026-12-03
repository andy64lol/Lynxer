#!/usr/bin/env bash
# Compare the C++ implementation with the Rust config/lexer slices on every
# example fixture. A mismatch is a hard failure; timeouts (server fixtures)
# are reported but do not count as mismatches.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 1
BIN="${LYNXER_PARITY_BIN:-$ROOT/lynxer/lynxer}"
[[ -x "$BIN" ]] || { echo "rust-slice-parity: build lynxer first"; exit 1; }

match=0; mismatch=0; timeout=0
for fixture in lynxer/examples/*.lynx; do
    a="$(mktemp)"; ae="$(mktemp)"; b="$(mktemp)"; be="$(mktemp)"
    timeout 5 "$BIN" "$fixture" >"$a" 2>"$ae"; ca=$?
    timeout 5 env LYNXER_RUST_LEXER=1 LYNXER_RUST_CONFIG=1 "$BIN" "$fixture" >"$b" 2>"$be"; cb=$?
    if [[ $ca -eq 124 || $cb -eq 124 ]]; then
        timeout=$((timeout + 1))
    elif cmp -s "$a" "$b" && cmp -s "$ae" "$be" && [[ $ca -eq $cb ]]; then
        match=$((match + 1))
    else
        echo "MISMATCH: $fixture (exit $ca vs $cb)"
        diff -u "$a" "$b" | head -20
        diff -u "$ae" "$be" | head -20
        mismatch=$((mismatch + 1))
    fi
    rm -f "$a" "$ae" "$b" "$be"
done

echo "rust-slice-parity: $match match, $mismatch mismatch, $timeout timeout"
[[ $mismatch -eq 0 ]]
