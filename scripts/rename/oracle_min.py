#!/usr/bin/env python3
"""Reduce `cargo check --message-format=json` output (stdin or file) to the naming-lint definitions: one TSV line per
distinct primary span: code, sort (function, method, variable, ...), name, file, byte_start, byte_end."""
import json, re, sys

src = open(sys.argv[1], encoding='utf8', errors='replace') if len(sys.argv) > 1 else sys.stdin
seen = set()
out = sys.stdout
for line in src:
    if '"non_' not in line:
        continue
    try:
        j = json.loads(line)
    except Exception:
        continue
    if j.get('reason') != 'compiler-message':
        continue
    m = j['message']
    code = (m.get('code') or {}).get('code') or ''
    if not code.startswith('non_'):
        continue
    mm = re.match(r'(.*?) `([^`]*)` should have', m.get('message', ''))
    if not mm:
        continue
    for s in m.get('spans', []):
        if not s.get('is_primary'):
            continue
        key = (s['file_name'], s['byte_start'], mm.group(2))
        if key in seen:
            continue
        seen.add(key)
        out.write('\t'.join([code, mm.group(1), mm.group(2), s['file_name'], str(s['byte_start']), str(s['byte_end'])]) + '\n')
