import os
"""Apply the machine-applicable suggestions of the warnings of a cargo json check, to the tree exactly as it was checked.
usage: applysugg.py <check.json> [--lint unused_imports,unused_variables,unused_mut,...]"""
import json, os, sys, collections

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
BS = chr(92)
jf = sys.argv[1]
only = None
if '--lint' in sys.argv:
    only = set(sys.argv[sys.argv.index('--lint') + 1].split(','))
edits = collections.defaultdict(set)
count = collections.Counter()


def collect(span_list, out):
    for s in span_list:
        if s.get('suggested_replacement') is not None and s.get('suggestion_applicability') == 'MachineApplicable':
            fn = s['file_name'].replace(BS, '/')
            if fn.startswith('/') or ':' in fn[:3]:
                continue
            out[fn].add((s['byte_start'], s['byte_end'], s['suggested_replacement']))


n = 0
pending = {}
for line in open(jf, encoding='utf8', errors='ignore'):
    if not line.startswith('{'):
        continue
    try:
        m = json.loads(line)
    except Exception:
        continue
    if m.get('reason') != 'compiler-message':
        continue
    d = m['message']
    if d.get('level') != 'warning':
        continue
    code = (d.get('code') or {}).get('code') or ''
    if only is not None and code not in only:
        continue
    tmp = collections.defaultdict(set)
    for ch in d.get('children', []):
        collect(ch.get('spans', []), tmp)
    key = (code, d['message'], tuple(sorted((fn, bs, be) for fn, es in tmp.items() for bs, be, rep in es)))
    count[key] += 1
    pending.setdefault(key, tmp)
    n += 1
SKIP = [s for s in os.environ.get('SKIP', '').split(',') if s]
for key, tmp in pending.items():
    for fn, es in tmp.items():
        if any(s in fn for s in SKIP):
            continue
        in_src = '/src/' in fn
        if in_src and count[key] < 2 and not os.environ.get('FORCE_ONE'):
            continue  # used by the test build of the crate (or the lib build): not dead
        edits[fn] |= es
applied = 0
for fn, es in edits.items():
    path = os.path.join(REPO, fn)
    if not os.path.exists(path):
        continue
    data = open(path, 'rb').read()
    last = len(data) + 1
    ok = True
    for bs, be, rep in sorted(es, reverse=True):
        if be > last:
            continue  # overlapping with an edit already applied
        data = data[:bs] + rep.encode('utf8') + data[be:]
        last = bs
        applied += 1
    open(path, 'wb').write(data)
print('warnings', n, 'edits applied', applied, 'files', len(edits))
