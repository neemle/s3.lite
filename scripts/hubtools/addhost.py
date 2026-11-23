"""Adds `host: HostPorts` to the structs that the compiler reports as having no field `host` (after portify.py rewrote
`self.app.rt.x` to `self.host.node.x()`): the field goes after the `app` field of the struct, every struct literal of the type
gets `host: HostPorts::of(<its app expression>)`. usage: addhost.py <check.json> [--apply]"""
import json, re, sys, os, collections
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.'))
apply = '--apply' in sys.argv
types = collections.Counter()
for line in open(sys.argv[1], encoding='utf8', errors='ignore'):
    if not line.startswith('{'):
        continue
    try:
        m = json.loads(line)
    except Exception:
        continue
    if m.get('reason') != 'compiler-message':
        continue
    d = m['message']
    mm = re.match(r"no field `host` on type `(?:&(?:'\w+ )?)*(?:(?:std::sync::)?Arc<)?(?:[\w:]+::)?(\w+)(?:<[^>]*>)?>?`", d['message'])
    if mm:
        types[mm.group(1)] += 1
print(dict(types))
files = []
for r, ds, fs in os.walk(os.path.join(REPO, 'crates')):
    ds[:] = [x for x in ds if x != 'target']
    for f in fs:
        if f.endswith('.rs'):
            files.append(os.path.join(r, f))
src = {p: open(p, encoding='utf8', newline='').read() for p in files}
def match_brace(t, i):
    depth = 0
    for j in range(i, len(t)):
        if t[j] == '{': depth += 1
        elif t[j] == '}':
            depth -= 1
            if depth == 0: return j
    return -1
for ty in types:
    deffile = None
    for p, t in src.items():
        m = re.search(r'(?m)^\s*(?:pub(?:\([a-z]+\))?\s+)?struct\s+%s\b(?:<[^>]*>)?\s*\{' % ty, t)
        if m:
            deffile = (p, m); break
    if not deffile:
        print('no struct', ty); continue
    p, m = deffile
    t = src[p]
    end = match_brace(t, m.end() - 1)
    body = t[m.end():end]
    am = re.search(r"(?m)^(\s*)(pub(?:\([a-z]+\))?\s+)?app:\s*&[^,\n]*,\n", body)
    if not am:
        print('no app field in', ty, p); continue
    vis = am.group(2) or ''
    ins = '%s%shost: HostPorts,\n' % (am.group(1), vis)
    if 'host:' in body:
        print('has host', ty); continue
    nb = body[:am.end()] + ins + body[am.end():]
    src[p] = t[:m.end()] + nb + t[end:]
    # literals
    cnt = 0
    for q, tq in list(src.items()):
        out = []; pos = 0
        for lm in re.finditer(r'(?<![\w:])(?:[\w:]+::)?%s\s*\{' % ty, tq):
            s = lm.end() - 1
            if re.search(r'(?:struct|impl(?:<[^>]*>)?(?:\s+\w+\s+for)?|->)\s+$', tq[max(0, lm.start() - 60):lm.start()]):
                continue
            e = match_brace(tq, s)
            if e < 0: continue
            lit = tq[s + 1:e]
            if 'host:' in lit or '..' in lit.split('\n')[0] and False:
                continue
            m1 = re.search(r'(?:^|[\s,])app(?::\s*([^,\n]+?))?\s*(?=,|$|\n)', lit)
            if not m1:
                continue
            expr = (m1.group(1) or 'app').strip()
            out.append((s + 1, 'host: HostPorts::of(%s), ' % expr))
            cnt += 1
        for pos, text in sorted(out, reverse=True):
            tq = tq[:pos] + text + tq[pos:]
        src[q] = tq
    print(ty, 'literals', cnt, os.path.relpath(p, REPO))
if apply:
    for p, t in src.items():
        open(p, 'w', encoding='utf8', newline='').write(t)
