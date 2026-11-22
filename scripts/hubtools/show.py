"""Print the rendered compiler errors of a cargo json file that contain a substring.
usage: show.py <check.json> <substring> [max]"""
import json, sys
n = 0
lim = int(sys.argv[3]) if len(sys.argv) > 3 else 3
for l in open(sys.argv[1], encoding='utf8', errors='ignore'):
    if not l.startswith('{'):
        continue
    m = json.loads(l)
    if m.get('reason') == 'compiler-message' and m['message']['level'] == 'error' and sys.argv[2] in m['message']['rendered']:
        print(m['message']['rendered'][:1500])
        n += 1
        if n >= lim:
            break
