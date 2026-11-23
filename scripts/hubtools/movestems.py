"""Move whole stems (dir or file) between the src dirs of two engine crates and move their `pub mod` / `pub use` lines.
usage: movestems.py <from-short> <to-short> <stem>[,<stem>...]"""
import os, re, subprocess, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
frm, to = sys.argv[1], sys.argv[2]
stems = [s for s in sys.argv[3].split(',') if s]
FS, TS = REPO + '/crates/s3lite-' + frm + '/src', REPO + '/crates/s3lite-' + to + '/src'


def read(p):
    return open(p, encoding='utf8', newline='').read()


def write(p, t):
    open(p, 'w', encoding='utf8', newline='').write(t)


fl, tl = read(FS + '/lib.rs'), read(TS + '/lib.rs')
add = ''
for s in stems:
    for suffix in ('', '.rs'):
        if os.path.exists(FS + '/' + s + suffix):
            subprocess.check_call(['git', 'mv', FS + '/' + s + suffix, TS + '/' + s + suffix], cwd=REPO)
    m = re.search(r'^((?:#\[cfg[^\n]*\n)?(?:pub(?:\([a-z]+\))?\s+)?mod %s;\n)((?:#\[cfg[^\n]*\n)?(?:pub(?:\([a-z]+\))?\s+)?use %s::[^\n]*;\n)?' % (re.escape(s), re.escape(s)), fl, re.M)
    if m:
        add += m.group(0)
        fl = fl[: m.start()] + fl[m.end():]
    else:
        add += 'pub mod %s;\npub use %s::*;\n' % (s, s)
write(FS + '/lib.rs', fl)
write(TS + '/lib.rs', tl.rstrip('\n') + '\n' + add)
print('moved', stems)
