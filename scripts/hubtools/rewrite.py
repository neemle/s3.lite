import os
"""Regex rewrites over the workspace sources. usage: rewrite.py <spec.json>   spec: {"skip":[path fragments], "subs":[[regex, repl], ...]}"""
import json, os, re, sys

BS = chr(92)
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
spec = json.load(open(sys.argv[1], encoding='utf8'))
skip = spec.get('skip', [])
only = spec.get('only', [])
n = 0
for root in ['crates', 'tests', 'src']:
    for r, d, fs in os.walk(os.path.join(REPO, root)):
        for f in fs:
            if not f.endswith('.rs'):
                continue
            p = os.path.join(r, f).replace(BS, '/')
            if any(s in p for s in skip):
                continue
            if only and not any(s in p for s in only):
                continue
            t = open(p, encoding='utf8', newline='').read()
            o = t
            for a, b in spec['subs']:
                t = re.sub(a, b, t, flags=re.M)
            if t != o:
                open(p, 'w', encoding='utf8', newline='').write(t)
                n += 1
                print(p.replace(REPO + '/', ''))
print(n, 'files')
