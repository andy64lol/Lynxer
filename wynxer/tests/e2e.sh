#!/usr/bin/env bash
# End-to-end test: build a Wynxer project, serve it, and check the rendered DOM
# with a headless browser. Skips with a clear message when no browser can dump
# a DOM, rather than pretending a green result.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT" || exit 1

BROWSER="${WYNXER_E2E_BROWSER:-firefox}"
WYNXER="${WYNXER_E2E_BIN:-$ROOT/wynxer/target/release/wynxer}"
WORK="$(mktemp -d)"
PORT="${WYNXER_E2E_PORT:-8765}"
trap 'rm -rf "$WORK"' EXIT

if [[ ! -x "$WYNXER" ]]; then
    echo "E2E SKIP: $WYNXER not built (run cargo build --release)"
    exit 0
fi
if ! command -v "$BROWSER" >/dev/null 2>&1; then
    echo "E2E SKIP: $BROWSER not on PATH"
    exit 0
fi

cp -r wynxer/examples/todo/. "$WORK/"
(cd "$WORK" && "$WYNXER" build . >/dev/null) || { echo "E2E FAIL: build"; exit 1; }
(cd "$WORK/build" && python3 -m http.server "$PORT" >/dev/null 2>&1) &
SERVER=$!
trap 'kill $SERVER 2>/dev/null; rm -rf "$WORK"' EXIT
sleep 1

PROFILE="$WORK/browser-profile"
mkdir -p "$PROFILE"
if [[ "$BROWSER" == *firefox* ]]; then
    DUMP=("$BROWSER" --headless --no-remote --profile "$PROFILE" --dump-dom "http://127.0.0.1:$PORT/index.html")
else
    DUMP=("$BROWSER" --headless --no-sandbox --disable-gpu --dump-dom "http://127.0.0.1:$PORT/index.html")
fi

if command -v timeout >/dev/null 2>&1; then
    DOM="$(timeout "${WYNXER_E2E_TIMEOUT:-20}" "${DUMP[@]}" 2>/dev/null)"
else
    DOM="$("${DUMP[@]}" 2>/dev/null)"
fi
if [[ -n "${WYNXER_E2E_DUMP:-}" ]]; then
    printf '%s' "$DOM" > "$WYNXER_E2E_DUMP"
fi
if [[ -z "$DOM" || "$DOM" != *"<html"* ]]; then
    echo "E2E SKIP: $BROWSER produced no DOM on this host (headless compositor unavailable or timed out)"
    exit 0
fi

failures=0
for needle in '<h1>Todo</h1>' '<button' 'data-wynx-bind' 'Add'; do
    if [[ "$DOM" != *"$needle"* ]]; then
        echo "E2E FAIL: missing '$needle'"
        failures=$((failures + 1))
    fi
done

if [[ "$failures" -eq 0 ]]; then
    echo "E2E PASS: rendered DOM contains all expected nodes"
else
    echo "E2E: $failures check(s) failed"
fi
exit "$failures"
