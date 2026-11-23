"""Put the inner doc comments of a file back on top (addimports into a file without `use super::*` puts uses first) and drop duplicate uses.
usage: fixhead.py <file.rs> [...]"""
import sys
for p in sys.argv[1:]:
    t = open(p, encoding='utf8', newline='').read()
    L = t.split('\n')
    docs = [l for l in L if l.startswith('//!') or l.startswith('#![')]
    rest = [l for l in L if not (l.startswith('//!') or l.startswith('#!['))]
    seen = set(); out = []
    for l in rest:
        if l.startswith('use '):
            if l.strip() in seen:
                continue
            seen.add(l.strip())
        out.append(l)
    open(p, 'w', encoding='utf8', newline='').write('\n'.join(docs + [''] + out))
