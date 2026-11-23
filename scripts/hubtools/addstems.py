"""Move more stems of the core `cmd` namespace into an existing hub crate (created by movecrate.py), with the
`lowered/cmd_<stem>*` parts that belong to them.
usage: addstems.py <short> <stem> [<stem> ...]    (stem: dir or file name under core src/cmd, e.g. data_usage or data_usage_utils.rs)
Stems that were moved earlier are skipped, but their lowered parts are still moved.
"""
import os, re, subprocess, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
CORE = REPO + '/crates/s3lite-service-core'
short = sys.argv[1]
stems = sys.argv[2:]
crate = REPO + '/crates/s3lite-' + short


def read(p):
    return open(p, encoding='utf8', newline='').read()


def write(p, t):
    open(p, 'w', encoding='utf8', newline='').write(t)


def git_mv(src, dst):
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    subprocess.check_call(['git', 'mv', src, dst], cwd=REPO)


modrs = read(CORE + '/src/cmd/mod.rs')
lib = read(crate + '/src/lib.rs')
mods = []
for st in stems:
    base = st[:-3] if st.endswith('.rs') else st
    src = CORE + '/src/cmd/' + st
    if base not in mods:
        mods.append(base)
    if not os.path.exists(src):
        continue
    git_mv(src, crate + '/src/' + st)
    if not st.endswith('.rs') and os.path.exists(CORE + '/src/cmd/' + st + '.rs'):
        git_mv(CORE + '/src/cmd/' + st + '.rs', crate + '/src/' + st + '.rs')

# drop the mod lines of the core
out = []
for line in modrs.split('\n'):
    s = line.strip()
    drop = False
    for b in mods:
        if re.match(r'^(pub(\(crate\))?\s+)?mod %s;$' % re.escape(b), s) or re.match(r'^(pub(\(crate\))?\s+)?use %s::\*;$' % re.escape(b), s):
            drop = True
            break
    if not drop:
        out.append(line)
write(CORE + '/src/cmd/mod.rs', '\n'.join(out))

# the lowered parts
lowdir = CORE + '/src/cmd/lowered'
lowmod = read(lowdir + '/mod.rs')
moved_low = []
for f in sorted(os.listdir(lowdir)):
    if not f.endswith('.rs') or f == 'mod.rs':
        continue
    name = f[:-3]
    for b in mods:
        key = 'cmd_' + b
        if name == key or name.startswith(key + '_part_') or name == key + '_gen' or name.startswith(key + '_gen_'):
            moved_low.append(name)
            break
if moved_low:
    cratelow = crate + '/src/lowered'
    os.makedirs(cratelow, exist_ok=True)
    keep = []
    taken = []
    for line in lowmod.split('\n'):
        m = re.match(r'^(pub(?:\(crate\))?\s+)?(?:mod|use) (\w+)(?:::\*)?;$', line.strip())
        if m and m.group(2) in moved_low:
            taken.append(line.strip())
        else:
            keep.append(line)
    write(lowdir + '/mod.rs', '\n'.join(keep))
    for name in moved_low:
        git_mv(lowdir + '/' + name + '.rs', cratelow + '/' + name + '.rs')
    cm = cratelow + '/mod.rs'
    old = read(cm) if os.path.exists(cm) else '// The lowered parts of the stems that live in this crate.\n'
    write(cm, old.rstrip('\n') + '\n' + '\n'.join(taken) + '\n')
    if 'mod lowered;' not in lib:
        lib = lib.rstrip('\n') + '\n\npub(crate) mod lowered;\npub use lowered::*;\n'

for b in mods:
    if re.search(r'^pub mod %s;$' % re.escape(b), lib, re.M):
        continue
    if not (os.path.exists(crate + '/src/' + b) or os.path.exists(crate + '/src/' + b + '.rs')):
        continue
    if b.endswith('_tests'):
        continue
    lib = lib.rstrip('\n') + '\npub mod %s;\npub use %s::*;\n' % (b, b)
write(crate + '/src/lib.rs', lib)
print('moved', len(mods), 'stems and', len(moved_low), 'lowered parts into', crate)
