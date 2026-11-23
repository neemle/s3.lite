"""Copy the `use` statements of source files into a destination file (after its header), skipping duplicates and `use super::*`.
usage: addimports.py <dest.rs> <src.rs> [<src.rs> ...]"""
import re, sys
dest, srcs = sys.argv[1], sys.argv[2:]
USE = re.compile(r'^(?:pub(?:\([^)]*\))?\s+)?use\s[^;]*;', re.M | re.S)
d = open(dest, encoding='utf8', newline='').read()
have = set(re.sub(r'\s+', ' ', m.group(0)) for m in USE.finditer(d))
add = []
for s in srcs:
    t = open(s, encoding='utf8', newline='').read()
    for m in USE.finditer(t):
        u = re.sub(r'\s+', ' ', m.group(0))
        if u in have or u.startswith('use super::*') or u.startswith('pub use'):
            continue
        have.add(u)
        add.append(m.group(0))
i = d.find('use super::*;')
i = d.find('\n', i) + 1 if i >= 0 else 0
d = d[:i] + '\n'.join(add) + '\n' + d[i:]
open(dest, 'w', encoding='utf8', newline='').write(d)
print(dest, len(add), 'imports added')
