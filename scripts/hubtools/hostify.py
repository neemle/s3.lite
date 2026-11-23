"""Free functions that take `app: &'static AppState` and use it only for the node facts and settings that portify.py knows take
`host: HostPorts` instead; the callers pass `HostPorts::of(<arg>)`. Functions with a workspace-unique name only; dry run by default.
usage: hostify.py [--apply] [--crates a,b]"""
import os, re, sys, collections
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
apply = '--apply' in sys.argv
only = set('s3lite-' + c for c in sys.argv[sys.argv.index('--crates') + 1].split(',')) if '--crates' in sys.argv else None
FNDEF = re.compile(r'^[ \t]*(?:pub(?:\([a-z]+\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)\s*(<[^>]*>)?\s*\(', re.M)
PARAM = re.compile(r"(\b\w+)\s*:\s*&\s*'static\s+AppState\b")
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from hostrules import rules
def read(p): return open(p, encoding='utf8', newline='').read()
files = {}
for root in ['crates']:
    for r, d, fs in os.walk(os.path.join(REPO, root)):
        d[:] = [x for x in d if x not in ('target', 'node_modules')]
        for f in fs:
            if f.endswith('.rs'):
                p = os.path.join(r, f).replace(chr(92), '/'); files[p] = read(p)
allfn = collections.Counter()
for t in files.values():
    for m in re.finditer(r'\bfn\s+(\w+)\b', t): allfn[m.group(1)] += 1
def mp(t, i):
    depth = 0
    for j in range(i, len(t)):
        c = t[j]
        if c in '([{': depth += 1
        elif c in ')]}':
            depth -= 1
            if depth == 0: return j
    return -1
def split_args(s):
    out, depth, cur = [], 0, ''
    for c in s:
        if c in '([{': depth += 1
        if c in ')]}': depth -= 1
        if c == ',' and depth == 0: out.append(cur); cur = ''
        else: cur += c
    out.append(cur); return out
cands = {}
for p, t in files.items():
    crate = p.split('/crates/')[1].split('/')[0]
    if only and crate not in only: continue
    if crate in ('s3lite-app', 's3lite-testkit', 's3lite-http') or '/tests/' in p or p.endswith('tests.rs') or p.endswith('_tests.rs') or 'app_state' in p: continue
    cut = t.find('#[cfg(test)]')
    for m in FNDEF.finditer(t):
        if 0 <= cut < m.start(): continue
        name = m.group(1)
        if allfn[name] != 1: continue
        po = m.end() - 1; pc = mp(t, po)
        if pc < 0: continue
        params = split_args(t[po + 1:pc])
        idx = None
        for k, prm in enumerate(params):
            pm = PARAM.search(prm)
            if pm and prm.strip().startswith(pm.group(1)): idx = k; var = pm.group(1); break
        if idx is None: continue
        bo = t.find('{', pc); semi = t.find(';', pc)
        if bo < 0 or (0 <= semi < bo): continue
        be = mp(t, bo); body = t[bo:be + 1]
        nb = body; n = 0
        for rx, fn in rules(var):
            nb, k = re.subn(rx, fn, nb); n += k
        if n == 0 or re.search(r'(?<![\w.])%s\b' % re.escape(var), nb) or re.search(r'\bhost\b', body) or re.search(r'\bhost\b', t[po:pc]):
            continue
        cands[name] = dict(path=p, crate=crate, idx=idx, var=var, po=po, pc=pc, bo=bo, be=be, nb=nb, n=n)
print(len(cands), 'candidates', dict(collections.Counter(c['crate'] for c in cands.values())), 'reads', sum(c['n'] for c in cands.values()))
if not apply: sys.exit(0)
edits = collections.defaultdict(list)
for name, c in cands.items():
    t = files[c['path']]
    params = split_args(t[c['po'] + 1:c['pc']])
    params[c['idx']] = re.sub(r"(\b\w+)\s*:\s*&\s*'static\s+AppState\b", 'host: HostPorts', params[c['idx']], count=1)
    edits[c['path']] += [(c['po'] + 1, c['pc'], ','.join(params)), (c['bo'], c['be'] + 1, c['nb'])]
for p, es in edits.items():
    t = files[p]
    for a, b, r in sorted(es, key=lambda x: -x[0]): t = t[:a] + r + t[b:]
    files[p] = t
names = sorted(cands, key=len, reverse=True)
rx = re.compile(r'(?<![\w:.])(?:[\w:]+::)?(%s)\s*\(' % '|'.join(re.escape(n) for n in names))
ncall = 0
for p, t in list(files.items()):
    out = []
    for m in rx.finditer(t):
        c = cands[m.group(1)]
        if re.search(r'\bfn\s+$', t[max(0, m.start() - 12):m.start()]): continue
        po = m.end() - 1; pc = mp(t, po)
        if pc < 0: continue
        args = split_args(t[po + 1:pc])
        if c['idx'] >= len(args): continue
        a = args[c['idx']]; lead = a[:len(a) - len(a.lstrip())]
        core = a.strip()
        args[c['idx']] = lead + 'HostPorts::of(%s)' % core
        out.append((po + 1, pc, ','.join(args))); ncall += 1
    for a, b, r in sorted(out, key=lambda x: -x[0]): t = t[:a] + r + t[b:]
    files[p] = t
for p, t in files.items():
    open(p, 'w', encoding='utf8', newline='').write(t)
print('applied', len(cands), 'functions,', ncall, 'call sites')
