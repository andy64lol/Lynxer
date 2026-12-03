#!/usr/bin/env bash
# Verify every stable diagnostic code in lynxer/error.hpp is documented in
# docs/errorlist.md and listed in lynxer/errorcodes.txt. Drift is a hard error.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

python3 - <<'PY'
import re, sys

header = open('lynxer/error.hpp').read()
doc = open('docs/errorlist.md').read()
listed = set(open('lynxer/errorcodes.txt').read().split())

body = header[header.index('diagnosticCodeForMessage'):header.index('std::string code;')]
codes = set(re.findall(r'return "([A-Za-z][A-Za-z0-9]*)"', body))
codes.add('runtimeError')  # fallback branch

documented = set(re.findall(r'^\| `([A-Za-z][A-Za-z0-9]*)` \|', doc, re.M))

missing_doc = sorted(codes - documented)
missing_list = sorted(codes - listed)
extra_doc = sorted(documented - codes)
extra_list = sorted(listed - codes)

if missing_doc or missing_list or extra_doc or extra_list:
    print('error code drift:')
    if missing_doc: print('  missing in docs/errorlist.md:', ', '.join(missing_doc))
    if missing_list: print('  missing in lynxer/errorcodes.txt:', ', '.join(missing_list))
    if extra_doc: print('  undocumented in error.hpp:', ', '.join(extra_doc))
    if extra_list: print('  extra in errorcodes.txt:', ', '.join(extra_list))
    sys.exit(1)

print(f'error codes: {len(codes)} stable codes documented and listed')
PY
