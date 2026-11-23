"""Move named top-level items from one engine crate to a (new or existing) top-level file of another one.
usage: pullitems.py <src-crate-short> <dst-crate-short> <dst-module> <name> [<name> ...]
A name is a fn/const/static/struct/enum/type/trait (`impl:Type` cuts every `impl Type {` / `impl Trait for Type {` block, also in other files).
The `use` lines of the origin files are copied to the head of the destination (glob parents become `use super::*;`);
the destination module is registered in the lib.rs of the destination crate (`pub mod x; pub use x::*;`)."""
import os, re, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
src_short, dst_short, dst_mod = sys.argv[1], sys.argv[2], sys.argv[3]
names = sys.argv[4:]
SRC = REPO + '/crates/s3lite-' + src_short + '/src'
DST = REPO + '/crates/s3lite-' + dst_short + '/src'
BS = chr(92)


def end_of_item(t, start):
    depth = 0
    paren = 0
    j = start
    in_str = False
    n = len(t)
    while j < n:
        c = t[j]
        if c == '/' and j + 1 < n and t[j + 1] == '/' and not in_str:
            while j < n and t[j] != '\n':
                j += 1
            continue
        if c == '"' and t[j - 1] != BS:
            in_str = not in_str
        elif not in_str:
            if c in '([':
                paren += 1
            elif c in ')]':
                paren -= 1
            elif c == '{':
                depth += 1
            elif c == '}':
                depth -= 1
                if depth == 0 and paren == 0:
                    return j + 1
            elif c == ';' and depth == 0 and paren == 0:
                return j + 1
        j += 1
    return len(t)


def with_leading(t, start):
    lines = t[:start].split('\n')
    k = len(lines) - 1
    cut = start
    while k > 0:
        prev = lines[k - 1]
        if prev.startswith('//') or prev.startswith('#[') or prev.startswith('///'):
            cut -= len(prev) + 1
            k -= 1
        else:
            break
    return cut


USE = re.compile(r'^(?:pub\s+)?use\s[^;]*;', re.M | re.S)
files = []
for r, d, fs in os.walk(SRC):
    for f in fs:
        if f.endswith('.rs'):
            files.append(os.path.join(r, f))
files.sort()
text = {p: open(p, encoding='utf8', newline='').read() for p in files}
out = []
uses = []
origins = set()
for name in names:
    done = False
    for p in files:
        if os.environ.get('ONLY') and os.environ['ONLY'] not in p:
            continue
        t = text[p]
        while True:
            if name.startswith('impl:'):
                ty = name[5:]
                m = re.search(r'^impl(?:<[^>]*>)?\s+(?:[A-Za-z_:<>, ]+\s+for\s+)?%s(?:<[^>]*>)?\s*(?:where[^{]*)?\{' % re.escape(ty), t, re.M)
            else:
                m = re.search(r'^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+|unsafe\s+|const\s+)*(?:fn|const|static|struct|enum|type|trait|macro_rules!)\s+%s\b' % re.escape(name), t, re.M)
            if not m:
                break
            e = end_of_item(t, m.start())
            cut = with_leading(t, m.start())
            out.append(t[cut:e].rstrip() + '\n')
            t = t[:cut] + t[e:].lstrip('\n')
            origins.add(p)
            done = True
            if not name.startswith('impl:'):
                break
        text[p] = t
    if not done:
        print('NOT FOUND:', name)
for p in origins:
    open(p, 'w', encoding='utf8', newline='').write(text[p])
    orig = text[p]
for p in sorted(origins):
    # use lines of the origin (read the file as it was: its use lines are untouched by the cut)
    for m in USE.finditer(text[p]):
        s = m.group(0)
        if s.startswith('pub '):
            continue
        s = re.sub(r'^use super::super::\*;', 'use super::*;', s)
        if s not in uses:
            uses.append(s)
dst = DST + '/' + dst_mod + '.rs'
new = not os.path.exists(dst)
head = ''
if new:
    head = '#![warn(unused_must_use)]\n' + '\n'.join(u for u in uses) + '\nuse super::*;\n' if False else '\n'.join(uses) + '\n'
    if 'use super::*;' not in head:
        head += 'use super::*;\n'
else:
    cur = open(dst, encoding='utf8', newline='').read()
    add = [u for u in uses if u not in cur]
    head = ''
    if add:
        # prepend new use lines
        open(dst, 'w', encoding='utf8', newline='').write('\n'.join(add) + '\n' + cur)
with open(dst, 'a' if not new else 'w', encoding='utf8', newline='') as fh:
    fh.write(head + '\n' + '\n'.join(out))
if new:
    lib = DST + '/lib.rs'
    lt = open(lib, encoding='utf8', newline='').read()
    if 'pub mod %s;' % dst_mod not in lt:
        lt = lt.rstrip('\n') + '\npub mod %s;\npub use %s::*;\n' % (dst_mod, dst_mod)
        open(lib, 'w', encoding='utf8', newline='').write(lt)
print('moved', len(out), 'items from', src_short, 'to', dst_short + '/' + dst_mod, 'origin files', len(origins))
