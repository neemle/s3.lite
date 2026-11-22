import os
"""Fix the remaining unused-import / empty-glob warnings of a cargo json check by hand rules.
usage: fixwarn.py <check.json>"""
import json, os, re, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
NL = chr(10)
seen = set()
todo = {}
for line in open(sys.argv[1], encoding='utf8', errors='ignore'):
    if not line.startswith('{'):
        continue
    m = json.loads(line)
    if m.get('reason') != 'compiler-message':
        continue
    d = m['message']
    if d['level'] != 'warning' or not d['spans']:
        continue
    sp = d['spans'][0]
    if not (d['message'].startswith('unused import') or d['message'].startswith("glob import doesn't reexport")):
        continue
    key = (sp['file_name'], sp['line_start'])
    if key in seen:
        continue
    seen.add(key)
    todo.setdefault(sp['file_name'], []).append((sp['line_start'], d['message']))
for fn, items in todo.items():
    path = os.path.join(REPO, fn)
    ls = open(path, encoding='utf8', newline='').read().split(NL)
    has_tests = any('cfg(test)' in l or l.startswith('mod tests') for l in ls) or fn.endswith('tests.rs')
    for ln, msg in sorted(items, reverse=True):
        l = ls[ln - 1]
        s = l.strip()
        if msg.startswith("glob import doesn't reexport") and s.startswith('pub use '):
            ls[ln - 1] = l.replace('pub use ', 'pub(crate) use ', 1)
        elif s.startswith('use ') or s.startswith('pub use '):
            if s.endswith(';') and has_tests and '/src/' in fn and not fn.endswith('tests.rs'):
                ls.insert(ln - 1, '#[cfg(test)]')
            elif s.endswith(';'):
                ls[ln - 1] = '//DELETE'
            else:
                print('multi-line use, fix by hand', fn, ln)
        else:
            print('unhandled', fn, ln, s[:80])
    ls = [l for l in ls if l != '//DELETE']
    open(path, 'w', encoding='utf8', newline='').write(NL.join(ls))
    print(fn, len(items))
