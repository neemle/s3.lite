"""Undo the move of a hub crate created by movecrate.py in this run: stems and lowered parts go back into the core, the crate is deleted.
usage: unmove.py <short> <base-commit>   (mod lines are restored from the base commit's cmd/mod.rs and lowered/mod.rs)"""
import os, re, subprocess, sys, shutil
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
short, base = sys.argv[1], sys.argv[2]
crate = REPO + '/crates/s3lite-' + short
core = REPO + '/crates/s3lite-service-core/src/cmd'
rel = 'crates/s3lite-service-core/src/cmd/'
def show(p):
    return subprocess.check_output(['git', 'show', base + ':' + p], cwd=REPO).decode('utf8')
def rd(p): return open(p, encoding='utf8', newline='').read()
modrs = show(rel + 'mod.rs').split('\n')
lowmod = show(rel + 'lowered/mod.rs').split('\n')
def lines_for(src, name):
    out = []
    for i, l in enumerate(src):
        s = l.strip()
        if re.match(r'^(pub(\([a-z]+\))?\s+)?mod %s;$' % re.escape(name), s):
            out.append(l)
            if i + 1 < len(src) and re.match(r'^pub use %s::\*;$' % re.escape(name), src[i + 1].strip()):
                out.append(src[i + 1])
            if i > 0 and src[i - 1].strip().startswith('#['):
                out.insert(0, src[i - 1])
    return out
add_mod, add_low = [], []
src = crate + '/src'
for f in sorted(os.listdir(src)):
    p = src + '/' + f
    if f in ('lib.rs', 'lowered'):
        continue
    name = f[:-3] if f.endswith('.rs') else f
    if f.endswith('.rs') and os.path.isdir(src + '/' + name):
        continue
    if not os.path.exists(core + '/' + f):
        subprocess.check_call(['git', 'mv', p, core + '/' + f], cwd=REPO)
    ls = lines_for(modrs, name)
    add_mod += ls if ls else ['pub(crate) mod %s;' % name, 'pub use %s::*;' % name]
if os.path.isdir(src + '/lowered'):
    for f in sorted(os.listdir(src + '/lowered')):
        if f == 'mod.rs':
            continue
        name = f[:-3]
        subprocess.check_call(['git', 'mv', src + '/lowered/' + f, core + '/lowered/' + f], cwd=REPO)
        ls = lines_for(lowmod, name)
        add_low += ls if ls else ['mod %s;' % name, 'pub use %s::*;' % name]
t = rd(core + '/mod.rs')
t = t.replace('pub mod heal_types;', '\n'.join(add_mod) + '\npub mod heal_types;', 1)
open(core + '/mod.rs', 'w', encoding='utf8', newline='').write(t)
t = rd(core + '/lowered/mod.rs')
open(core + '/lowered/mod.rs', 'w', encoding='utf8', newline='').write(t.rstrip('\n') + '\n' + '\n'.join(add_low) + '\n')
shutil.rmtree(crate)
print('unmoved', short, len(add_mod), 'mod lines', len(add_low), 'lowered lines')
