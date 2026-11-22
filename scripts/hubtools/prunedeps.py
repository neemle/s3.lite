"""Drop the dependencies of a new hub crate that its sources never name (textual scan, conservative).
usage: prunedeps.py <crate-dir-name> [<crate-dir-name> ...]"""
import os, re, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/') + '/crates/'
NL = chr(10)
for crate in sys.argv[1:]:
    cdir = REPO + crate
    text = ''
    for root, dirs, files in os.walk(cdir + '/src'):
        for f in files:
            if f.endswith('.rs'):
                text += open(os.path.join(root, f), encoding='utf8', errors='ignore').read()
    for extra in ('tests', 'benches'):
        for root, dirs, files in os.walk(cdir + '/' + extra):
            for f in files:
                if f.endswith('.rs'):
                    text += open(os.path.join(root, f), encoding='utf8', errors='ignore').read()
    toml = open(cdir + '/Cargo.toml', encoding='utf8', newline='').read()
    out = []
    section = ''
    dropped = []
    for line in toml.split(NL):
        m = re.match(r'^\[(.+)\]$', line.strip())
        if m:
            section = m.group(1)
        dm = re.match(r'^([A-Za-z0-9_-]+)\s*=', line)
        if dm and section in ('dependencies', 'dev-dependencies') and dm.group(1) != 's3lite-service-core':
            name = dm.group(1)
            ident = name.replace('-', '_')
            if not re.search(r'\b%s\b' % re.escape(ident), text):
                # proc-macro style names that appear only in attributes, features and the like are kept by hand
                dropped.append(name)
                continue
        out.append(line)
    open(cdir + '/Cargo.toml', 'w', encoding='utf8', newline='').write(NL.join(out))
    print(crate, 'dropped', len(dropped), dropped)
