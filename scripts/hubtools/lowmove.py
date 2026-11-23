"""Move lowered parts (core cmd/lowered/<name>.rs) into the lowered directory of a hub crate (inverse of lowback.py).
usage: lowmove.py <short> <name> [<name> ...]"""
import os, re, subprocess, sys
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
crate = REPO + '/crates/s3lite-' + sys.argv[1] + '/src'
core = REPO + '/crates/s3lite-service-core/src/cmd/lowered'
names = sys.argv[2:]
cm = open(core + '/mod.rs', encoding='utf8', newline='').read().split('\n')
keep, taken = [], []
for line in cm:
    m = re.match(r'^(pub(?:\(crate\))?\s+)?(?:mod|use) (\w+)(?:::\*)?;$', line.strip())
    if m and m.group(2) in names:
        taken.append(line.strip())
    else:
        keep.append(line)
open(core + '/mod.rs', 'w', encoding='utf8', newline='').write('\n'.join(keep))
os.makedirs(crate + '/lowered', exist_ok=True)
for n in names:
    subprocess.check_call(['git', 'mv', core + '/' + n + '.rs', crate + '/lowered/' + n + '.rs'], cwd=REPO)
mp = crate + '/lowered/mod.rs'
old = open(mp, encoding='utf8', newline='').read() if os.path.exists(mp) else ''
open(mp, 'w', encoding='utf8', newline='').write(old.rstrip('\n') + '\n' + '\n'.join(taken) + '\n')
lib = open(crate + '/lib.rs', encoding='utf8', newline='').read()
if 'mod lowered;' not in lib:
    open(crate + '/lib.rs', 'w', encoding='utf8', newline='').write(lib.rstrip('\n') + '\n\npub(crate) mod lowered;\npub use lowered::*;\n')
print('moved', names, 'into', crate)
