"""Move lowered parts (lowered/<name>.rs) of a hub crate back into the core lowered directory.
usage: lowback.py <short> <name> [<name> ...]"""
import os, re, subprocess, sys
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
crate = REPO + '/crates/s3lite-' + sys.argv[1] + '/src/lowered'
core = REPO + '/crates/s3lite-service-core/src/cmd/lowered'
names = sys.argv[2:]
cm = open(crate + '/mod.rs', encoding='utf8', newline='').read().split('\n')
keep, taken = [], []
for line in cm:
    m = re.match(r'^(pub(?:\(crate\))?\s+)?(?:mod|use) (\w+)(?:::\*)?;$', line.strip())
    if m and m.group(2) in names:
        taken.append(line.strip())
    else:
        keep.append(line)
open(crate + '/mod.rs', 'w', encoding='utf8', newline='').write('\n'.join(keep))
for n in names:
    subprocess.check_call(['git', 'mv', crate + '/' + n + '.rs', core + '/' + n + '.rs'], cwd=REPO)
old = open(core + '/mod.rs', encoding='utf8', newline='').read()
open(core + '/mod.rs', 'w', encoding='utf8', newline='').write(old.rstrip('\n') + '\n' + '\n'.join(taken) + '\n')
print('moved back', names)
