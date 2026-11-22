import os, re, sys, collections

ROOT = os.path.abspath(os.environ.get('HUBS_REPO', '.')) + '/crates/s3lite-service-core/src'
ITEM = re.compile(r'^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:unsafe\s+)?(?:async\s+)?(?:const\s+)?(?:fn|struct|enum|trait|type|static|const|union)\s+([A-Za-z_][A-Za-z_0-9]*)|^\s*macro_rules!\s+([A-Za-z_][A-Za-z_0-9]*)', re.M)
TOK = re.compile(r'[A-Za-z_][A-Za-z_0-9]*')
BS = chr(92)


def stem_of(path):
    rel = os.path.relpath(path, ROOT).replace(BS, '/')
    parts = rel.split('/')
    if parts[0] == 'cmd' and len(parts) > 1:
        s = parts[1]
        if s.endswith('.rs'):
            s = s[:-3]
        return 'cmd/' + s
    second = ''
    if len(parts) > 1:
        second = parts[1][:-3] if parts[1].endswith('.rs') else parts[1]
    return parts[0] + '/' + second


files = {}
for r, d, fs in os.walk(ROOT):
    for f in fs:
        if f.endswith('.rs'):
            p = os.path.join(r, f)
            files[p] = open(p, encoding='utf8', errors='ignore').read()
defs = collections.defaultdict(set)
bystem = collections.defaultdict(list)
for p, t in files.items():
    s = stem_of(p)
    bystem[s].append(p)
    for m in ITEM.finditer(t):
        n = m.group(1) or m.group(2)
        defs[n].add(s)


def refs(stems):
    stems = set(stems)
    out = collections.Counter()
    for s in stems:
        for p in bystem[s]:
            toks = set(TOK.findall(files[p]))
            for n in toks:
                if n in defs and not (defs[n] & stems) and len(n) > 3:
                    for d in defs[n]:
                        out[(n, d)] += 1
    return out


if __name__ == '__main__':
    stems = sys.argv[1:]
    out = refs(stems)
    perstem = collections.Counter()
    for (n, d), c in out.items():
        perstem[d] += 1
    print('distinct outward names:', len(out))
    for d, c in perstem.most_common(40):
        print(c, d)
