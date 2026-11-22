"""Extract the method signatures of `impl <Type> {` blocks. usage: sigs.py <Type> <root> [<root>...]"""
import os, re, sys, json


def scan_impls(text, typ):
    out = []
    for m in re.finditer(r'^impl(?:<[^>]*>)?\s+' + re.escape(typ) + r'(?:<[^>]*>)?\s*\{', text, re.M):
        i = m.end()
        depth = 1
        j = i
        while j < len(text) and depth:
            c = text[j]
            if c == '{':
                depth += 1
            elif c == '}':
                depth -= 1
            j += 1
        body = text[i:j - 1]
        out.append((m.start(), body))
    return out


FN = re.compile(r'^    (pub(?:\([a-z]+\))?\s+)?((?:async\s+|const\s+|unsafe\s+)*)fn\s+([A-Za-z_0-9]+)', re.M)


def signatures(body):
    res = []
    for m in FN.finditer(body):
        k = m.end()
        depth = 0
        j = k
        angle = 0
        while j < len(body):
            c = body[j]
            if c in '([':
                depth += 1
            elif c in ')]':
                depth -= 1
            elif c == '{' and depth == 0:
                break
            elif c == ';' and depth == 0:
                break
            j += 1
        sig = body[m.start():j].strip()
        sig = re.sub(r'\s+', ' ', sig)
        sig = re.sub(r'\bwhere\b.*$', lambda w: w.group(0), sig)
        res.append({'vis': (m.group(1) or '').strip(), 'name': m.group(3), 'sig': sig})
    return res


if __name__ == '__main__':
    typ = sys.argv[1]
    allsigs = []
    for root in sys.argv[2:]:
        for r, d, fs in os.walk(root):
            for f in fs:
                if f.endswith('.rs'):
                    p = os.path.join(r, f)
                    t = open(p, encoding='utf8', errors='ignore').read()
                    for pos, body in scan_impls(t, typ):
                        for s in signatures(body):
                            s['file'] = p.replace(chr(92), '/')
                            allsigs.append(s)
    json.dump(allsigs, sys.stdout, indent=1)
