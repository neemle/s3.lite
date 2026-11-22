"""Cut the `impl <Type> {` blocks (with their leading comment lines) out of files and append them to a destination file.
usage: extractimpl.py <Type> <dest-file> <src-file> [<src-file> ...]"""
import re, sys

typ, dest = sys.argv[1], sys.argv[2]
chunks = []
for src in sys.argv[3:]:
    t = open(src, encoding='utf8', newline='').read()
    while True:
        m = re.search(r'^impl(?:<[^>]*>)?\s+%s(?:<[^>]*>)?\s*\{' % re.escape(typ), t, re.M)
        if not m:
            break
        depth = 0
        j = m.end() - 1
        while j < len(t):
            if t[j] == '{':
                depth += 1
            elif t[j] == '}':
                depth -= 1
                if depth == 0:
                    break
            j += 1
        end = j + 1
        start = m.start()
        # leading comment/attribute lines
        lines_before = t[:start].split('\n')
        k = len(lines_before) - 1  # the (empty) remainder of the current line
        cut = start
        while k > 0:
            prev = lines_before[k - 1]
            if prev.startswith('//') or prev.startswith('#['):
                cut -= len(prev) + 1
                k -= 1
            else:
                break
        chunks.append(t[cut:end] + '\n')
        t = t[:cut] + t[end:]
    open(src, 'w', encoding='utf8', newline='').write(t)
    print(src, 'cut')
open(dest, 'a', encoding='utf8', newline='').write('\n' + '\n'.join(chunks))
print(len(chunks), 'blocks')
