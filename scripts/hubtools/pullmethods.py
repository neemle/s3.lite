"""Move single methods of an extension trait back into an inherent `impl <Type>` block of another (lower) crate.
usage: pullmethods.py <src-crate> <dst-crate> <dst-module> <Type> <method> [<method> ...]
The method is cut from the trait declaration and from the `impl <Trait> for <Type>` block that traitify.py made; it is appended to
`impl <Type> { ... }` in <dst-module> (created and registered when new) with `pub` in front of `fn`; the `use` lines of the origin file are copied."""
import os, re, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
src_s, dst_s, dst_mod, ty = sys.argv[1:5]
names = sys.argv[5:]
SRC = REPO + '/crates/s3lite-' + src_s + '/src'
DST = REPO + '/crates/s3lite-' + dst_s + '/src'
files = []
for r, d, fs in os.walk(SRC):
    for f in fs:
        if f.endswith('.rs'):
            files.append(os.path.join(r, f))
files.sort()
text = {p: open(p, encoding='utf8', newline='').read() for p in files}
USE = re.compile(r'^use\s[^;]*;', re.M | re.S)
chunks = []
uses = []


def find_method(t, name, start=0):
    m = re.compile(r'^    (?:pub\s+)?(?:async\s+)?fn\s+%s\b' % re.escape(name), re.M).search(t, start)
    return m


for name in names:
    done = False
    for p in files:
        t = text[p]
        # trait declaration: a line `    ... fn name(...);` (ends with `;` before a body)
        while True:
            mt = re.search(r'^((?:    (?:///|//|#\[)[^\n]*\n)*)    (?:pub\s+)?(?:async\s+)?fn\s+%s\b[^{;]*;\n' % re.escape(name), t, re.M)
            if not mt:
                break
            # make sure it is inside a trait generated for Type: the `impl X for Type` exists in this file
            if not re.search(r'^impl \w+ for %s \{' % re.escape(ty), t, re.M):
                break
            t = t[: mt.start()] + t[mt.end():]
            # the implementation inside `impl <Trait> for Type`
            mi = re.search(r'^((?:    (?:///|//|#\[)[^\n]*\n)*)    (?:pub\s+)?(?:async\s+)?fn\s+%s\b' % re.escape(name), t, re.M)
            if not mi:
                raise SystemExit('trait item without impl: %s in %s' % (name, p))
            # body end: the line `    }` at indent 4
            j = t.index('\n    }\n', mi.start()) + len('\n    }\n')
            body = t[mi.start(): j]
            # a one-line fn ending with `}` on its own line is handled by the same search (indent 4 close)
            t = t[: mi.start()] + t[j:].lstrip('\n')
            body = re.sub(r'^(    )(async fn|fn)', r'\1pub \2', body, count=1, flags=re.M) if not re.search(r'^    pub ', body, re.M) else body
            chunks.append(body.rstrip('\n'))
            done = True
            text[p] = t
            open(p, 'w', encoding='utf8', newline='').write(t)
            for m in USE.finditer(t):
                if m.group(0) not in uses:
                    uses.append(m.group(0))
            break
        if done:
            break
    if not done:
        print('NOT FOUND:', name)
dst = DST + '/' + dst_mod + '.rs'
if os.path.exists(dst):
    cur = open(dst, encoding='utf8', newline='').read()
    new = False
else:
    cur = ''
    new = True
head = '' if not new else '\n'.join(uses) + '\nuse super::*;\n\n'
block = 'impl %s {\n%s\n}\n' % (ty, '\n\n'.join(chunks))
open(dst, 'w', encoding='utf8', newline='').write(head + cur + ('\n' if cur else '') + block)
if new:
    lib = DST + '/lib.rs'
    lt = open(lib, encoding='utf8', newline='').read()
    if 'pub mod %s;' % dst_mod not in lt:
        open(lib, 'w', encoding='utf8', newline='').write(lt.rstrip('\n') + '\npub mod %s;\npub use %s::*;\n' % (dst_mod, dst_mod))
print('moved', len(chunks), 'methods to', dst_s + '/' + dst_mod)
