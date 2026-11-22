import os
"""Widen the visibility of items that a dependent crate could not reach.
usage: widen.py <check.json> [...]     env WIDEN_FROM=<crate dir name> (default s3lite-service-core) for the name search
Handles E0603 E0624 E0616 E0451 (definition spans of the notes) and `cannot find X in this scope` (name search in WIDEN_FROM)."""
import json, os, re, sys, collections

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
BS = chr(92)
NL = chr(10)
KW = r'(?:async\s+|const\s+|unsafe\s+|extern\s+"[^"]*"\s+)*(?:fn|struct|enum|trait|type|static|const|mod|use|union|macro_rules!)\b'
ITEM = re.compile(r'^(\s*)(pub\s*\([^)]*\)\s+|pub\s+)?(%s)' % KW)
FIELD = re.compile(r'^(\s*)(pub\s*\([^)]*\)\s+|pub\s+)?([a-z_][A-Za-z_0-9]*)\s*:')
DEF = re.compile(r'^([ \t]*)(pub\s*\([^)]*\)\s+|pub\s+)?((?:async\s+|const\s+|unsafe\s+)*(?:fn|struct|enum|trait|type|static|const|union|mod)\s+(\w+))', re.M)

files = sys.argv[1:]
edits = collections.defaultdict(set)
fieldwant = []
names = set()
unresolved = []
RX_NAMES = [
    re.compile(r'cannot find (?:function|type|value|struct, variant or union type|macro|trait|attribute macro|derive macro) `(\w+)` in this scope'),
    re.compile(r'cannot find (?:type|function|value) `(\w+)` in (?:module|crate) `[\w:]+`'),
    re.compile(r'failed to resolve: use of undeclared type `(\w+)`'),
    re.compile(r'failed to resolve: use of unresolved module or unlinked crate `(\w+)`'),
    re.compile(r'cannot find (?:module or crate|type) `(\w+)` in this scope'),
    re.compile(r'(?:method|associated function) `(\w+)` is private'),
    re.compile(r'(?:type|struct|function|constant|static|enum|trait|type alias|unit struct|tuple struct) `(?:[\w:]+::)?(\w+)` is private'),
]

for jf in files:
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
        if d.get('level') != 'error':
            continue
        code = (d.get('code') or {}).get('code')
        msg = d['message']
        for rx in RX_NAMES:
            mm = rx.match(msg)
            if mm:
                names.add(mm.group(1))
        if code in ('E0603', 'E0624', 'E0616', 'E0451'):
            found = False
            for ch in d.get('children', []):
                for s in ch.get('spans', []):
                    lab = (s.get('label') or '')
                    if 'defined here' in lab or 'private' in lab or 'declared here' in lab:
                        fn = s['file_name'].replace(BS, '/')
                        if fn.startswith('crates/') or fn.startswith('src/'):
                            edits[fn].add(s['line_start'] - 1)
                            found = True
            if not found:
                mm = re.match(r'field `(\w+)` of (?:struct|union) `([\w:]+)` is private', msg)
                if mm:
                    fieldwant.append((mm.group(2).split('::')[-1], mm.group(1)))
                else:
                    unresolved.append(msg)

changed = 0
modified = set()


def in_trait_block(ls, idx):
    # a method of a trait or of a trait impl cannot carry a visibility qualifier
    if not ls[idx].startswith(' ') and not ls[idx].startswith(chr(9)):
        return False
    k = idx - 1
    while k >= 0:
        l = ls[k]
        if l and not l[0].isspace() and l[0] not in '}/#)':
            return bool(re.match(r'^(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?(?:impl.*\sfor\s|trait\s)', l))
        k -= 1
    return False


def widen_line(l):
    m = ITEM.match(l) or FIELD.match(l)
    if not m:
        return None
    vis = m.group(2)
    if vis and vis.strip() == 'pub':
        return l
    start = m.end(1)
    rest = l[m.end(2):] if vis else l[start:]
    return l[:start] + 'pub ' + rest


for fn, idxs in edits.items():
    path = os.path.join(REPO, fn)
    if not os.path.exists(path):
        continue
    ls = open(path, encoding='utf8', newline='').read().split(NL)
    for i in idxs:
        nl = None if in_trait_block(ls, i) else widen_line(ls[i])
        if nl is None and in_trait_block(ls, i):
            continue
        if nl is None:
            unresolved.append('%s:%d %s' % (fn, i + 1, ls[i].strip()[:80]))
        elif nl != ls[i]:
            ls[i] = nl
            changed += 1
    open(path, 'w', encoding='utf8', newline='').write(NL.join(ls))
    modified.add(path.replace(BS, '/'))

found_names = set()
names -= set(filter(None, os.environ.get('WIDEN_SKIP', 'new,build,default,from,clone,map').split(',')))
if names:
    src_root = REPO + '/crates/' + os.environ.get('WIDEN_FROM', 's3lite-service-core') + '/src'
    for root, dirs, fs in os.walk(src_root):
        for f in fs:
            if not f.endswith('.rs'):
                continue
            p = os.path.join(root, f)
            tx = open(p, encoding='utf8', errors='ignore', newline='').read()
            ls = None
            ch = False
            for m in DEF.finditer(tx):
                nm = m.group(4)
                if nm not in names:
                    continue
                vis = m.group(2)
                if vis and vis.strip() == 'pub':
                    found_names.add(nm)
                    modified.add(p.replace(BS, '/'))
                    continue
                modified.add(p.replace(BS, '/'))
                if ls is None:
                    ls = tx.split(NL)
                ln = tx[:m.start(3)].count(NL)
                nl = None if in_trait_block(ls, ln) else widen_line(ls[ln])
                if nl is not None and nl != ls[ln]:
                    ls[ln] = nl
                    ch = True
                    changed += 1
                    found_names.add(nm)
            if ch:
                open(p, 'w', encoding='utf8', newline='').write(NL.join(ls))
                modified.add(p.replace(BS, '/'))

# private fields known only by the struct name
if fieldwant:
    want = collections.defaultdict(set)
    for s, f in fieldwant:
        want[s].add(f)
    for root, dirs, fs in os.walk(REPO + '/crates'):
        dirs[:] = [d for d in dirs if d not in ('target',)]
        for f in fs:
            if not f.endswith('.rs'):
                continue
            p = os.path.join(root, f)
            tx = open(p, encoding='utf8', errors='ignore', newline='').read()
            for s, fset in want.items():
                for sm in re.finditer(r'^[ \t]*(?:pub(?:\([^)]*\))?\s+)?struct\s+%s\b[^;{]*\{' % re.escape(s), tx, re.M):
                    ls = tx.split(NL)
                    start = tx[:sm.end()].count(NL)
                    depth = 0
                    k = sm.end() - 1
                    while k < len(tx):
                        if tx[k] == '{':
                            depth += 1
                        elif tx[k] == '}':
                            depth -= 1
                            if depth == 0:
                                break
                        k += 1
                    end = tx[:k].count(NL)
                    ch = False
                    for i in range(start, end + 1):
                        fm = FIELD.match(ls[i])
                        if fm and fm.group(3) in fset and not (fm.group(2) and fm.group(2).strip() == 'pub'):
                            ls[i] = ls[i][:fm.end(1)] + 'pub ' + ls[i][(fm.end(2) if fm.group(2) else fm.end(1)):]
                            ch = True
                            changed += 1
                    if ch:
                        open(p, 'w', encoding='utf8', newline='').write(NL.join(ls))
                        tx = NL.join(ls)

def flip(path, depth=0):
    # make `pub(crate) use <module>::*;` of the parent chain `pub use` again
    if depth > 8:
        return 0
    d, f = os.path.split(path)
    mod = f[:-3]
    if mod == 'mod':
        mod = os.path.basename(d)
        d = os.path.dirname(d)
    elif mod in ('lib', 'main'):
        return 0
    cands = [os.path.join(d, 'mod.rs'), d + '.rs']
    n = 0
    for c in cands:
        c = c.replace(BS, '/')
        if not os.path.exists(c) or c == path:
            continue
        tx = open(c, encoding='utf8', newline='').read()
        new = re.sub(r'^pub\(crate\)(\s+use\s+%s::\*;)' % re.escape(mod), lambda m: 'pub' + m.group(1), tx, flags=re.M)
        if new != tx:
            open(c, 'w', encoding='utf8', newline='').write(new)
            n += 1
        return n + flip(c, depth + 1)
    return n


flipped = 0
for pth in sorted(modified):
    flipped += flip(pth)
print('globs flipped', flipped)
print('widened', changed, '| names searched', len(names), 'found', len(found_names), '| unresolved', len(unresolved))
print('names not found in', os.environ.get('WIDEN_FROM', 's3lite-service-core') + ':', sorted(names - found_names)[:60])
for u in unresolved[:20]:
    print('  ', u)
