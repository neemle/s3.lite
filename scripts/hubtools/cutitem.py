"""Cut top-level items (fn, const, static, struct, enum, type, trait, impl X) out of a file and append them to a destination.
usage: cutitem.py <src-file> <dest-file> <name> [<name> ...]
A name `impl:Type` cuts every `impl Type {` / `impl Trait for Type {` block."""
import re, sys

src, dest = sys.argv[1], sys.argv[2]
names = sys.argv[3:]
t = open(src, encoding='utf8', newline='').read()
out = []


def end_of_item(t, start):
    """index after the item that begins at start (balanced braces, or `;` at depth 0)"""
    depth = 0
    paren = 0
    j = start
    in_str = False
    while j < len(t):
        c = t[j]
        if c == '"' and t[j - 1] != chr(92):
            in_str = not in_str
        elif not in_str:
            if c in '([':
                paren += 1
            elif c in ')]':
                paren -= 1
            elif c == '{' :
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


for name in names:
    while True:
        if name.startswith('impl:'):
            ty = name[5:]
            m = re.search(r'^impl(?:<[^>]*>)?\s+(?:[\w:<>, ]+\s+for\s+)?%s(?:<[^>]*>)?\s*\{' % re.escape(ty), t, re.M)
        else:
            m = re.search(r'^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+|unsafe\s+|const\s+)*(?:fn|const|static|struct|enum|type|trait)\s+%s\b' % re.escape(name), t, re.M)
        if not m:
            break
        e = end_of_item(t, m.start())
        cut = with_leading(t, m.start())
        out.append(t[cut:e].rstrip() + '\n')
        t = t[:cut] + t[e:].lstrip('\n')
        if not name.startswith('impl:'):
            break
open(src, 'w', encoding='utf8', newline='').write(t)
open(dest, 'a', encoding='utf8', newline='').write('\n' + '\n'.join(out))
print(src, '->', dest, len(out), 'items')
