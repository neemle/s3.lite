"""Cut named items (and their impl blocks) out of a hub crate back into a core stem file.
usage: pullback.py <crate-src-dir> <dest-file> <name> [<name> ...]
A name is a fn/const/static/struct/enum/type/trait; for types, `impl X` / `impl Trait for X` blocks are cut as well."""
import os, re, subprocess, sys

src_dir, dest = sys.argv[1], sys.argv[2]
names = sys.argv[3:]
BS = chr(92)
DEF = re.compile(r'^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+|unsafe\s+|const\s+)*(?:fn|const|static|struct|enum|type|trait)\s+(\w+)', re.M)
where = {}
for root, dirs, files in os.walk(src_dir):
    for f in files:
        if not f.endswith('.rs'):
            continue
        p = os.path.join(root, f)
        t = open(p, encoding='utf8', errors='ignore', newline='').read()
        for m in DEF.finditer(t):
            where.setdefault(m.group(1), []).append(p)
missing = []
for n in names:
    ps = where.get(n)
    if not ps:
        missing.append(n)
        continue
    for p in ps:
        args = [sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'cutitem.py'), p, dest, n]
        t = open(p, encoding='utf8', errors='ignore', newline='').read()
        # a type: also its impl blocks
        if re.search(r'^(?:pub(?:\([^)]*\))?\s+)?(?:struct|enum|type)\s+%s\b' % re.escape(n), t, re.M):
            args.append('impl:' + n)
        subprocess.check_call(args)
print('missing', missing)
