"""Stem dependency graph of the core `cmd` namespace and its strongly connected components.
usage: stemgraph.py [scc | out <stem>... | in <stem>... ]   (stems are cmd/<name>; top-level items only, so method names do not add noise)"""
import os, re, sys, collections
ROOT = os.path.abspath(os.environ.get('HUBS_REPO', '.')) + '/crates/s3lite-service-core/src'
TOP = re.compile(r'^(?:pub(?:\([a-z]+\))?\s+)?(?:unsafe\s+)?(?:async\s+)?(?:const\s+)?(?:fn|struct|enum|trait|type|static|union)\s+([A-Za-z_]\w*)|^(?:pub(?:\([a-z]+\))?\s+)?const\s+([A-Z_][A-Z_0-9]*)\s*:|^(?:pub(?:\([a-z]+\))?\s+)?const\s+([A-Za-z_]\w*)\s*:|^\s*macro_rules!\s+(\w+)', re.M)
TOK = re.compile(r'[A-Za-z_]\w*')
BS = chr(92)


_KNOWN = None


def known_stems():
    global _KNOWN
    if _KNOWN is None:
        names = set()
        for f in os.listdir(ROOT + '/cmd'):
            if f == 'lowered' or f == 'mod.rs':
                continue
            names.add(f[:-3] if f.endswith('.rs') else f)
        _KNOWN = sorted(names, key=lambda n: -len(n))
    return _KNOWN


def stem_of(path):
    rel = os.path.relpath(path, ROOT).replace(BS, '/')
    parts = rel.split('/')
    if parts[0] == 'cmd' and len(parts) > 1:
        s = parts[1]
        s = s[:-3] if s.endswith('.rs') else s
        if s == 'lowered' and len(parts) > 2 and parts[2].startswith('cmd_'):
            n = parts[2][4:]
            n = n[:-3] if n.endswith('.rs') else n
            for k in known_stems():
                if n == k or n.startswith(k + '_'):
                    return k
        return s
    return parts[0] + '/' + (parts[1][:-3] if len(parts) > 1 and parts[1].endswith('.rs') else (parts[1] if len(parts) > 1 else ''))


STR = re.compile(r'r#*"(?:.|\n)*?"#*|"(?:[^"\\]|\\.)*"|//[^\n]*', re.S)


def strip(t):
    return STR.sub(' ', t)


def load():
    files = {}
    for r, d, fs in os.walk(ROOT):
        for f in fs:
            if f.endswith('.rs'):
                p = os.path.join(r, f)
                files[p] = strip(open(p, encoding='utf8', errors='ignore').read())
    defs = collections.defaultdict(set)
    bystem = collections.defaultdict(list)
    for p, t in files.items():
        s = stem_of(p)
        bystem[s].append(p)
        # `_gen` / `_tests` / `tests` companions are merged with their owner for the graph
        for m in TOP.finditer(t):
            n = m.group(1) or m.group(2) or m.group(3) or m.group(4)
            if n and len(n) > 2:
                defs[n].add(s)
    return files, defs, bystem


def owner(s):
    for suf in ('_tests', '_gen_tests', '_gen'):
        if s.endswith(suf):
            return s[: -len(suf)]
    return s


def graph(files, defs, bystem, merge=True):
    edges = collections.defaultdict(lambda: collections.defaultdict(set))
    for s, ps in bystem.items():
        a = owner(s) if merge else s
        for p in ps:
            for n in set(TOK.findall(files[p])):
                ds = defs.get(n)
                if not ds:
                    continue
                for d in ds:
                    b = owner(d) if merge else d
                    if a != b:
                        edges[a][b].add(n)
    return edges


def scc(nodes, edges):
    idx = {}; low = {}; st = []; on = set(); out = []; c = [0]
    sys.setrecursionlimit(100000)

    def go(v):
        idx[v] = low[v] = c[0]; c[0] += 1; st.append(v); on.add(v)
        for w in edges.get(v, {}):
            if w not in idx:
                go(w); low[v] = min(low[v], low[w])
            elif w in on:
                low[v] = min(low[v], idx[w])
        if low[v] == idx[v]:
            comp = []
            while True:
                w = st.pop(); on.discard(w); comp.append(w)
                if w == v: break
            out.append(comp)
    for v in nodes:
        if v not in idx:
            go(v)
    return out


if __name__ == '__main__':
    files, defs, bystem = load()
    edges = graph(files, defs, bystem)
    nodes = sorted({owner(s) for s in bystem})
    mode = sys.argv[1] if len(sys.argv) > 1 else 'scc'
    if mode == 'scc':
        comps = scc(nodes, edges)
        comps.sort(key=lambda c: -len(c))
        size = lambda c: sum(sum(len(files[p].split('\n')) for p in bystem[s]) + sum(len(files[p].split('\n')) for t in (s + '_gen', s + '_tests', s + '_gen_tests') for p in bystem.get(t, [])) for s in c)
        for c in comps[:6]:
            print(len(c), 'stems', size(c), 'lines:', ' '.join(sorted(c)) if len(c) < 60 else '(big)')
        print('singletons', sum(1 for c in comps if len(c) == 1))
    elif mode == 'out':
        S = set(sys.argv[2:])
        for a in S:
            for b, ns in sorted(edges[a].items(), key=lambda x: -len(x[1])):
                if b not in S:
                    print(a, '->', b, len(ns), ' '.join(sorted(ns)[:8]))
    elif mode == 'in':
        S = set(sys.argv[2:])
        for a in nodes:
            if a in S: continue
            for b, ns in edges[a].items():
                if b in S:
                    print(a, '->', b, len(ns), ' '.join(sorted(ns)[:10]))

    if mode == 'indeg':
        indeg = collections.Counter(); 
        for a in edges:
            for b in edges[a]: indeg[b] += 1
        size = lambda s: sum(files[p].count(chr(10)) for t in (s, s + '_gen', s + '_tests', s + '_gen_tests') for p in bystem.get(t, []))
        for s in sorted(nodes, key=lambda s: (indeg[s], -size(s))):
            if size(s) > 150: print(indeg[s], size(s), s, 'out', len(edges[s]))
