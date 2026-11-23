"""Narrow free functions that take `app: &AppState` but only read one slice (`app.<slice>.<field>`) to take that slice instead
(the state of one context, not the whole process state); the callers pass `&<arg>.<slice>`.
usage: narrow.py [--apply] [--crates a,b,...]       (dry run by default; free functions with a workspace-unique name only)"""
import os, re, sys, collections
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
SL = 'rt|cfg|iam|buckets|notify|repl|ilm|tiers|batch|scanner|heal|infra|tele|life'
TY = dict(rt='RuntimeState', cfg='ConfigState', iam='IamState', buckets='BucketsState', notify='NotifyState', repl='ReplState', ilm='IlmState',
          tiers='TiersState', batch='BatchState', scanner='ScannerState', heal='HealState', infra='InfraState', tele='TeleState', life='LifeState')
apply = '--apply' in sys.argv
only = None
if '--crates' in sys.argv:
    only = set('s3lite-' + c for c in sys.argv[sys.argv.index('--crates') + 1].split(','))
FNDEF = re.compile(r'^(?:pub(?:\([a-z]+\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)\s*(<[^>]*>)?\s*\(', re.M)
PARAM = re.compile(r'(\b\w+)\s*:\s*&\s*((?:\'static\s+)?)AppState\b')


def read(p):
    return open(p, encoding='utf8', newline='').read()


files = {}
for root in ['crates', 'src', 'tests']:
    for r, d, fs in os.walk(os.path.join(REPO, root)):
        d[:] = [x for x in d if x not in ('target', 'node_modules')]
        for f in fs:
            if f.endswith('.rs'):
                p = os.path.join(r, f).replace(chr(92), '/')
                files[p] = read(p)
defcount = collections.Counter()
for p, t in files.items():
    for m in FNDEF.finditer(t):
        defcount[m.group(1)] += 1
# all fn definitions (also methods) count for uniqueness
allfn = collections.Counter()
for p, t in files.items():
    for m in re.finditer(r'\bfn\s+(\w+)\b', t):
        allfn[m.group(1)] += 1


def match_paren(t, i):
    depth = 0
    j = i
    while j < len(t):
        c = t[j]
        if c in '([{':
            depth += 1
        elif c in ')]}':
            depth -= 1
            if depth == 0:
                return j
        j += 1
    return -1


def split_args(s):
    out, depth, cur = [], 0, ''
    for c in s:
        if c in '([{<' and not (c == '<' and False):
            depth += 1 if c != '<' else 0
        if c in ')]}':
            depth -= 1
        if c == ',' and depth == 0:
            out.append(cur); cur = ''
        else:
            cur += c
    out.append(cur)
    return out


cands = {}
for p, t in files.items():
    crate = p.split('/crates/')[1].split('/')[0] if '/crates/' in p else 's3lite'
    if only and crate not in only:
        continue
    if crate in ('s3lite-app', 's3lite') or '/tests/' in p or p.endswith('tests.rs') or '/testkit' in p:
        continue
    for m in FNDEF.finditer(t):
        name = m.group(1)
        if allfn[name] != 1:
            continue
        po = m.end() - 1
        pc = match_paren(t, po)
        sig = t[po + 1:pc]
        params = split_args(sig)
        idx = None
        for k, prm in enumerate(params):
            pm = PARAM.search(prm)
            if pm and prm.strip().startswith(pm.group(1)):
                idx = k; var = pm.group(1); life = pm.group(2); break
        if idx is None:
            continue
        # body
        bo = t.find('{', pc)
        semi = t.find(';', pc)
        if bo < 0 or (0 <= semi < bo):
            continue
        be = match_paren(t, bo)
        body = t[bo:be + 1]
        slices = set(); bad = False
        for mm in re.finditer(r'(?<![\w.:])%s\b(\.\w+)?(\.\w+)?' % re.escape(var), body):
            a, b = mm.group(1), mm.group(2)
            s = a[1:] if a else ''
            if re.fullmatch(SL, s) and b:
                slices.add(s)
            else:
                bad = True
        if bad or len(slices) != 1:
            continue
        s = next(iter(slices))
        if re.search(r'(?<![\w.:])%s\b(?!\s*\.)' % s, body) or re.search(r'\b(let|mut)\s+%s\b' % s, body) or re.search(r'\|\s*%s\b' % s, body):
            continue
        if re.search(r'\b%s\b' % s, sig):
            continue
        cands[name] = dict(path=p, crate=crate, idx=idx, var=var, life=life, slice=s, po=po, pc=pc, bo=bo, be=be, param=params[idx])
print(len(cands), 'candidate functions in', len(set(c['crate'] for c in cands.values())), 'crates')
by = collections.Counter(c['crate'] for c in cands.values())
print(dict(by))
if not apply:
    sys.exit(0)
# apply definitions (per file, from the end)
edits = collections.defaultdict(list)
for name, c in cands.items():
    p = c['path']; t = files[p]
    new_body = re.sub(r'(?<![\w.:])%s\.(%s)\.' % (re.escape(c['var']), c['slice']), r'%s.' % c['slice'], files[p][c['bo']:c['be'] + 1])
    sig = t[c['po'] + 1:c['pc']]
    params = split_args(sig)
    prm = params[c['idx']]
    params[c['idx']] = re.sub(r'(\b\w+)\s*:\s*&\s*((?:\'static\s+)?)AppState\b', lambda m: '%s: &%s%s' % (c['slice'], m.group(2), TY[c['slice']]), prm, count=1)
    new_sig = ','.join(params)
    edits[p].append((c['po'] + 1, c['pc'], new_sig))
    edits[p].append((c['bo'], c['be'] + 1, new_body))
for p, es in edits.items():
    t = files[p]
    for a, b, r in sorted(es, key=lambda x: -x[0]):
        t = t[:a] + r + t[b:]
    files[p] = t
# callers
ncall = 0
names = sorted(cands, key=len, reverse=True)
rx = re.compile(r'(?<![\w:.])(?:[\w:]+::)?(%s)\s*\(' % '|'.join(re.escape(n) for n in names))
for p, t in list(files.items()):
    out = []; pos = 0
    for m in rx.finditer(t):
        name = m.group(1)
        c = cands[name]
        # skip the definition itself
        if re.search(r'\bfn\s+$', t[max(0, m.start() - 12):m.start()] + ''):
            continue
        po = m.end() - 1
        pc = match_paren(t, po)
        if pc < 0:
            continue
        args = split_args(t[po + 1:pc])
        if c['idx'] >= len(args):
            continue
        a = args[c['idx']]
        core = a.strip()
        if not re.fullmatch(r'&?[\w.()]+', core) or core.startswith('&') and False:
            continue
        base = core.lstrip('&')
        lead = a[:len(a) - len(a.lstrip())]
        args[c['idx']] = lead + '&%s.%s' % (base, c['slice'])
        out.append((po + 1, pc, ','.join(args)))
        ncall += 1
    for a, b, r in sorted(out, key=lambda x: -x[0]):
        t = t[:a] + r + t[b:]
    files[p] = t
for p, t in files.items():
    open(p, 'w', encoding='utf8', newline='').write(t)
print('applied', len(cands), 'functions,', ncall, 'call sites')
