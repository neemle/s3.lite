"""Reads of the wall clock in the engine crates go through the clock of the deps (DOS-106): `Timestamp::now()` / `utc_now()` ->
`self.deps.clock.now()` where the compiler accepts it.
  clockify.py apply <crates,...>        rewrite every occurrence in non-test sources, remember it in .clockify.json
  clockify.py revert <check.json>       put the original text back on every line the compiler rejected"""
import os, re, sys, json
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.'))
MEMO = os.path.join(REPO, '.clockify.json')
MODE = sys.argv[3] if len(sys.argv) > 3 and sys.argv[1] == 'apply' else 'clock'
RX = re.compile(r'\b(?:Timestamp::now|utc_now)\(\)') if MODE == 'clock' else re.compile(r'rand::random::<f64>\(\)|rand::rng\(\)\.random::<f64>\(\)')
REPL = 'self.deps.clock.now()' if MODE == 'clock' else 'self.deps.rng.next_f64()'
cmd = sys.argv[1]
memo = json.load(open(MEMO)) if os.path.exists(MEMO) else {}
if cmd == 'apply':
    for c in sys.argv[2].split(','):
        for r, d, fs in os.walk(os.path.join(REPO, 'crates', 's3lite-' + c, 'src')):
            d[:] = [x for x in d if x not in ('tests', 'testkit')]
            for f in fs:
                if not f.endswith('.rs') or f.endswith('_tests.rs') or f == 'tests.rs': continue
                p = os.path.join(r, f)
                lines = open(p, encoding='utf8', newline='').read().split('\n')
                cut = next((i for i, l in enumerate(lines) if l.strip() == '#[cfg(test)]'), len(lines))
                for i in range(cut):
                    if RX.search(lines[i]) and 'fn ' not in lines[i].split('//')[0][:0]:
                        key = '%s:%d' % (os.path.relpath(p, REPO).replace(chr(92), '/'), i + 1)
                        memo[key] = lines[i]
                        lines[i] = RX.sub(REPL, lines[i])
                open(p, 'w', encoding='utf8', newline='').write('\n'.join(lines))
    json.dump(memo, open(MEMO, 'w'), indent=1)
    print(len(memo), 'lines rewritten')
else:
    bad = set()
    for line in open(sys.argv[2], encoding='utf8', errors='ignore'):
        if not line.startswith('{'): continue
        try: m = json.loads(line)
        except Exception: continue
        if m.get('reason') != 'compiler-message' or m['message'].get('level') != 'error': continue
        for s in m['message'].get('spans', []):
            key = '%s:%d' % (s['file_name'].replace(chr(92), '/'), s['line_start'])
            if key in memo: bad.add(key)
    byfile = {}
    for k in bad:
        f, l = k.rsplit(':', 1); byfile.setdefault(f, []).append(int(l))
    for f, ls in byfile.items():
        p = os.path.join(REPO, f)
        lines = open(p, encoding='utf8', newline='').read().split('\n')
        for l in ls: lines[l - 1] = memo['%s:%d' % (f, l)]
        open(p, 'w', encoding='utf8', newline='').write('\n'.join(lines))
    for k in bad: memo.pop(k)
    json.dump(memo, open(MEMO, 'w'), indent=1)
    print(len(bad), 'reverted,', len(memo), 'remain')
