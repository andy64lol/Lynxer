#!/usr/bin/env bash
# Verify every stable diagnostic code in lynxer/error.hpp is documented in
# docs/errorlist.md and listed in lynxer/errorcodes.txt. Drift is a hard error.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

python3 scripts/gen-error-codes.py --check

python3 - <<'PY'
import re, sys

header = open('lynxer/error.hpp').read()
doc = open('docs/errorlist.md').read()
listed = set(open('lynxer/errorcodes.txt').read().split())

body = header[header.index('diagnosticCodeForMessage'):header.index('std::string code;')]
codes = set(re.findall(r'return "([A-Za-z][A-Za-z0-9]*)"', body))
codes.add('runtimeError')  # fallback branch

documented = set(re.findall(r'^\| `LE\d{3}` \| `([A-Za-z][A-Za-z0-9]*)` \|', doc, re.M))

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

print(f'Lynxer error codes: {len(codes)} stable codes documented and listed')

# Wynxer WE codes: source enum vs both docs copies
import re as _re
src = open('wynxer/src/errors.rs').read()
doc = open('docs/wynxer-errors.md').read()
second = open('wynxer/docs/errors.md').read()
source_codes = set(_re.findall(r'"(WE\d{3})"', src))
doc_codes = set(_re.findall(r'`(WE\d{3})`', doc))
second_codes = set(_re.findall(r'`(WE\d{3})`', second))
if source_codes != doc_codes or source_codes != second_codes:
    print('Wynxer error code drift:')
    print('  missing in docs:', ', '.join(sorted(source_codes - doc_codes)))
    print('  extra in docs:', ', '.join(sorted(doc_codes - source_codes)))
    print('  missing in wynxer/docs:', ', '.join(sorted(source_codes - second_codes)))
    sys.exit(1)
print(f'Wynxer error codes: {len(source_codes)} stable codes documented')
PY
