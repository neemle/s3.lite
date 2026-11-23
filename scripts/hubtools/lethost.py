"""In every function with a parameter `x: &AppState` (any lifetime) whose body reads the node facts/settings through `x.rt.` /
`x.cfg.`: `let host = HostPorts::of(x);` at the start of the body and the reads through `host` (ports and snapshots).
usage: lethost.py [--apply] [--crates a,b]   (the import of HostPorts: addname.py after a compile)"""
import os, re, sys, collections
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
apply = '--apply' in sys.argv
only = set('s3lite-' + c for c in sys.argv[sys.argv.index('--crates') + 1].split(',')) if '--crates' in sys.argv else None
from hostrules import rules
FNDEF = re.compile(r'^[ \t]*(?:pub(?:\([a-z]+\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)\s*(<[^>]*>)?\s*\(', re.M)
PARAM = re.compile(r"(\b\w+)\s*:\s*&\s*(?:'\w+\s+)?AppState\b")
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
total = 0; nfn = 0
for r, d, fs in os.walk(os.path.join(REPO, 'crates')):
    d[:] = [x for x in d if x not in ('target', 'tests', 'testkit')]
    if '/crates/' not in r.replace(chr(92), '/'): continue
    crate = r.replace(chr(92), '/').split('/crates/')[1].split('/')[0]
    if crate in ('s3lite-app', 's3lite-http', 's3lite-testkit', 's3lite-kernel') or (only and crate not in only): continue
    for f in fs:
        p = os.path.join(r, f).replace(chr(92), '/')
        if not f.endswith('.rs') or f.endswith('_tests.rs') or f == 'tests.rs' or 'app_state' in p or p.endswith('hub_ports/host.rs'): continue
        t = open(p, encoding='utf8', newline='').read()
        cut = t.find('#[cfg(test)]')
        head, tail = (t[:cut], t[cut:]) if cut >= 0 else (t, '')
        edits = []
        for m in FNDEF.finditer(head):
            po = m.end() - 1; pc = mp(head, po)
            if pc < 0: continue
            vars_ = [pm.group(1) for prm in split_args(head[po + 1:pc]) for pm in [PARAM.search(prm)] if pm and prm.strip().startswith(pm.group(1))]
            if not vars_: continue
            bo = head.find('{', pc); semi = head.find(';', pc)
            if bo < 0 or (0 <= semi < bo): continue
            be = mp(head, bo)
            body = head[bo:be + 1]
            if re.search(r'\bhost\b', body) or re.search(r'\bhost\b', head[po:pc]): continue
            var = vars_[0]
            nb = body; n = 0
            for rx, fn in rules(var):
                nb, k = re.subn(rx, fn, nb); n += k
            if n == 0: continue
            nb = '{ let host = HostPorts::of(%s);' % var + nb[1:]
            edits.append((bo, be + 1, nb)); total += n; nfn += 1
        if edits:
            for a, b, rp in sorted(edits, key=lambda x: -x[0]): head = head[:a] + rp + head[b:]
            print('%3d %s' % (len(edits), p.split('/crates/')[1]))
            if apply: open(p, 'w', encoding='utf8', newline='').write(head + tail)
print('functions', nfn, 'reads', total)
