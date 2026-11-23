"""Add `use crate::cmd::<Name>;` to the files where the compiler cannot find one of the process-state context types.
usage: addtype.py <check.json> [<crate-path>::<prefix>]    (default prefix crate::cmd)"""
import json, os, re, sys, collections
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
NAMES = set('RuntimeState ConfigState IamState BucketsState NotifyState ReplState IlmState TiersState BatchState ScannerState HealState InfraState TeleState LifeState AppState'.split())
need = collections.defaultdict(set)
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
    mm = re.search(r'cannot find (?:type|struct, variant or union type) `(\w+)` in this scope', d['message'])
    if mm and mm.group(1) in NAMES:
        sp = [s for s in d['spans'] if s['is_primary']]
        if sp:
            need[sp[0]['file_name'].replace(chr(92), '/')].add(mm.group(1))
for fn, names in need.items():
    p = REPO + '/' + fn
    t = open(p, encoding='utf8', newline='').read()
    add = ''.join('use crate::cmd::%s;\n' % n for n in sorted(names) if ('cmd::%s;' % n) not in t)
    i = 0
    m = re.search(r'^use ', t, re.M)
    i = m.start() if m else 0
    t = t[:i] + add + t[i:]
    open(p, 'w', encoding='utf8', newline='').write(t)
print(sum(len(v) for v in need.values()), 'imports in', len(need), 'files')
