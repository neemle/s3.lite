"""Apply the `use` insertions the compiler suggests for errors ("trait X is implemented but not in scope", "consider importing").
usage: fiximports.py <check.json> [--any]    (the tree must be exactly the one that was checked; first suggestion per diagnostic;
  --any also accepts MaybeIncorrect suggestions of `cannot find ...` errors, otherwise only trait-in-scope ones)"""
import json, os, sys, collections
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
edits = collections.defaultdict(dict)
anyk = '--any' in sys.argv
for line in open(sys.argv[1], encoding='utf8', errors='ignore'):
    if not line.startswith('{'):
        continue
    try:
        m = json.loads(line)
    except Exception:
        continue
    if m.get('reason') != 'compiler-message' or m['message']['level'] != 'error':
        continue
    d = m['message']
    for ch in d.get('children', []):
        txt = ch.get('message', '')
        ok = ('in scope' in txt and 'import' in txt) or (anyk and ('import' in txt))
        if not ok:
            continue
        for s in ch.get('spans', []):
            r = s.get('suggested_replacement')
            if r and r.startswith('use ') and not s['file_name'].startswith('/') and ':' not in s['file_name'][:3]:
                edits[s['file_name'].replace(chr(92), '/')][(s['byte_start'], r)] = 1
                break
        break
n = 0
for fn, es in edits.items():
    p = REPO + '/' + fn
    b = open(p, 'rb').read()
    seen = set()
    for off, r in sorted(es, reverse=True):
        if r in seen:
            continue
        seen.add(r)
        b = b[:off] + r.encode('utf8') + b[off:]
        n += 1
    open(p, 'wb').write(b)
print(n, 'imports in', len(edits), 'files')
