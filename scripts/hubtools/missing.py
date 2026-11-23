"""Names the compiler could not find, with the number of places and the files: the work list of a move.
usage: missing.py <check.json> [<crate-name-filter>]"""
import json, re, sys, collections
RX = [re.compile(r'unresolved import `(?:[\w:]+::)?(\w+)`'),
      re.compile(r'cannot find (?:function|type|value|struct, variant or union type|macro|trait|attribute macro|derive macro|struct) `(\w+)`'),
      re.compile(r'cannot find (?:type|function|value|macro) `(\w+)` in (?:module|crate) `[\w:]+`'),
      re.compile(r'failed to resolve: use of undeclared type `(\w+)`'),
      re.compile(r'no method named `(\w+)` found'),
      re.compile(r'no (?:function or associated item|variant or associated item) named `(\w+)` found'),
      re.compile(r'no field `(\w+)` on type'),
      re.compile(r'(?:method|associated function|function|struct|type|constant|static|enum|trait|module|unit struct|tuple struct|type alias) `(\w+)` is private')]
names = collections.defaultdict(lambda: [0, set()])
seen = set()
for l in open(sys.argv[1], encoding='utf8', errors='ignore'):
    if not l.startswith('{'):
        continue
    try:
        m = json.loads(l)
    except Exception:
        continue
    if m.get('reason') != 'compiler-message':
        continue
    d = m['message']
    if d.get('level') != 'error':
        continue
    sp = [s for s in d.get('spans', []) if s.get('is_primary')]
    if not sp:
        continue
    key = (sp[0]['file_name'], sp[0]['line_start'], sp[0]['column_start'], d['message'])
    if key in seen:
        continue
    seen.add(key)
    for rx in RX:
        mm = rx.search(d['message'])
        if mm:
            n = mm.group(1)
            names[n][0] += 1
            names[n][1].add(sp[0]['file_name'].split('/')[-1][:40])
            break
    else:
        names['?' + d['message'][:60]][0] += 1
        names['?' + d['message'][:60]][1].add(sp[0]['file_name'].split('/')[-1][:40])
for n, (c, fs) in sorted(names.items(), key=lambda x: -x[1][0]):
    print(c, n, ' | ', ' '.join(sorted(fs)[:3]))
