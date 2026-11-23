"""Make every `pub(crate)` / `pub(super)` / `pub(in ..)` item of the given crates `pub` (crates of the engine cut call each other).
usage: widenall.py <crate-short> [...]   (the `pub(crate) mod prelude` and `pub(crate) mod cmd` of the name environment stay)"""
import os, re, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
KEEP = re.compile(r'^\s*pub\(crate\) mod (prelude|cmd|lowered)\b')
PAT = re.compile(r'\bpub\((?:crate|super|self|in [a-z_:]+)\)\s+')
n = 0
for short in sys.argv[1:]:
    root = REPO + '/crates/s3lite-' + short + '/src'
    for r, d, fs in os.walk(root):
        for f in fs:
            if not f.endswith('.rs'):
                continue
            p = os.path.join(r, f)
            t = open(p, encoding='utf8', newline='').read()
            out = []
            ch = False
            for line in t.split('\n'):
                if KEEP.match(line):
                    out.append(line)
                    continue
                nl = PAT.sub('pub ', line)
                if nl != line:
                    ch = True
                out.append(nl)
            if ch:
                open(p, 'w', encoding='utf8', newline='').write('\n'.join(out))
                n += 1
print('widened files:', n)
