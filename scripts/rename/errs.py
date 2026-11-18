#!/usr/bin/env python3
"""Summarise `cargo check --message-format=json` output (file argument or stdin): errors per crate and per rustc code,
the most frequent message shapes, and (with -v) every error with its primary location.
usage: errs.py chk.json [-v] [--crate NAME] [--code E0425]"""
import collections, json, re, sys

args = [a for a in sys.argv[1:] if not a.startswith('-')]
verbose = '-v' in sys.argv
crate_f = sys.argv[sys.argv.index('--crate') + 1] if '--crate' in sys.argv else None
code_f = sys.argv[sys.argv.index('--code') + 1] if '--code' in sys.argv else None
src = open(args[0], encoding='utf8', errors='replace') if args else sys.stdin
per_crate = collections.Counter()
per_code = collections.Counter()
shapes = collections.Counter()
seen = set()
rows = []
for line in src:
    if not line.startswith('{'):
        continue
    try:
        j = json.loads(line)
    except Exception:
        continue
    if j.get('reason') != 'compiler-message':
        continue
    m = j['message']
    if m.get('level') != 'error':
        continue
    code = (m.get('code') or {}).get('code') or '-'
    msg = m.get('message', '')
    if msg.startswith('aborting due to') or 'previous error' in msg:
        continue
    pri = next((s for s in m.get('spans', []) if s.get('is_primary')), None)
    loc = '%s:%s:%s' % (pri['file_name'], pri['line_start'], pri['column_start']) if pri else '?'
    target = j.get('target', {}).get('name', '?')
    key = (loc, msg)
    if key in seen:
        continue
    seen.add(key)
    if crate_f and crate_f not in target:
        continue
    if code_f and code != code_f:
        continue
    per_crate[target] += 1
    per_code[code] += 1
    shapes[(code, re.sub(r'`[^`]*`', '`_`', msg))] += 1
    rows.append((target, code, loc, msg, [c.get('message', '') for c in m.get('children', [])][:2]))
print('errors: %d' % len(rows))
print('per crate:', dict(per_crate.most_common()))
print('per code:', dict(per_code.most_common(30)))
print('top shapes:')
for (c, s), n in shapes.most_common(30):
    print('%6d %s %s' % (n, c, s))
if verbose:
    for r in rows:
        print('\t'.join([r[0], r[1], r[2], r[3]] + r[4]))
