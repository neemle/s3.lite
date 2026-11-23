"""Adds `<use line>` at the top of every file in which the compiler cannot find `<Name>`: addname.py <check.json> <Name> '<use line>' [--apply]"""
import json, re, sys, os
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.'))
js, name, use = sys.argv[1], sys.argv[2], sys.argv[3]
files = set()
for line in open(js, encoding='utf8', errors='ignore'):
    if not line.startswith('{'):
        continue
    try:
        m = json.loads(line)
    except Exception:
        continue
    if m.get('reason') != 'compiler-message':
        continue
    d = m['message']
    if d.get('level') != 'error' or ('`%s`' % name) not in d['message'] or 'cannot find' not in d['message']:
        continue
    for s in d.get('spans', []):
        if s.get('is_primary'):
            files.add(s['file_name'])
for f in sorted(files):
    p = os.path.join(REPO, f)
    t = open(p, encoding='utf8', newline='').read()
    if use in t:
        continue
    # after the leading inner-attribute / doc-comment block, before the first `use`
    m = re.search(r'(?m)^use ', t)
    pos = m.start() if m else 0
    nl = '\r\n' if '\r\n' in t else '\n'
    t = t[:pos] + use + nl + t[pos:]
    open(p, 'w', encoding='utf8', newline='').write(t)
    print('import added', f)
