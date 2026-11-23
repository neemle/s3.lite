"""Move part files of one stem directory of an engine crate into a stem directory of another (or the same) crate.
usage: movefiles.py <from-short> <from-stem> <to-short> <to-stem> <part-prefix>[,<part-prefix>...]
Every file of <from-stem> whose name starts with a prefix moves; the `mod`/`pub use` lines about it move with it (the new stem
mod.rs is created, or extended when the stem exists) and the new stem is registered in the lib.rs of the destination crate
(`pub mod <to-stem>; pub use <to-stem>::*;`). Lines of the old mod.rs that are not about a moved part stay."""
import os, re, subprocess, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
frm, fstem, to, tstem, prefixes = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5].split(',')
FD = REPO + '/crates/s3lite-' + frm + '/src/' + fstem
TD = REPO + '/crates/s3lite-' + to + '/src/' + tstem


def read(p):
    return open(p, encoding='utf8', newline='').read()


def write(p, t):
    open(p, 'w', encoding='utf8', newline='').write(t)


moved = sorted(f[:-3] for f in os.listdir(FD) if f.endswith('.rs') and f != 'mod.rs' and any(f.startswith(p) for p in prefixes))
os.makedirs(TD, exist_ok=True)
for m in moved:
    subprocess.check_call(['git', 'mv', FD + '/' + m + '.rs', TD + '/' + m + '.rs'], cwd=REPO)
old = read(FD + '/mod.rs').split('\n')
keep, take = [], []
for line in old:
    hit = False
    for m in moved:
        if re.search(r'\b%s\b' % re.escape(m), line):
            hit = True
    if hit:
        # attributes directly above travel with the line
        if keep and re.match(r'^\s*#\[cfg', keep[-1]):
            take.append(keep.pop())
        take.append(line)
    else:
        keep.append(line)
write(FD + '/mod.rs', '\n'.join(keep))
newmod = TD + '/mod.rs'
head = '#![warn(unused_must_use)]\n' if not os.path.exists(newmod) else ''
cur = read(newmod) if os.path.exists(newmod) else ''
add = [t for t in take if t not in cur]
# every moved part needs its `mod` line
for m in moved:
    if not any(re.match(r'^(pub(\([a-z]+\))?\s+)?mod %s;' % re.escape(m), t.strip()) for t in take):
        add.insert(0, 'mod %s;' % m)
write(newmod, cur + head + '\n'.join(add) + '\n')
lib = REPO + '/crates/s3lite-' + to + '/src/lib.rs'
lt = read(lib)
if not re.search(r'^pub mod %s;' % re.escape(tstem), lt, re.M):
    write(lib, lt.rstrip('\n') + '\npub mod %s;\npub use %s::*;\n' % (tstem, tstem))
print('moved', len(moved), 'files', moved)
