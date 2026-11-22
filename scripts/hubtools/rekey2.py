"""Re-key the coverage and clippy baselines mechanically after files moved between crates (same numbers), from the renames
git detects.
usage: rekey2.py <base-commit>     (the moves are read from `git diff -M --name-status <base> HEAD`; run from the repository root)"""
import json, os, re, subprocess, sys

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
base = sys.argv[1]
out = subprocess.check_output(['git', '-c', 'diff.renameLimit=30000', 'diff', '-M30%', '--name-status', base, 'HEAD'], cwd=REPO).decode('utf8')
moves = {}
for line in out.splitlines():
    parts = line.split('\t')
    if parts[0].startswith('R') and len(parts) == 3 and parts[1].endswith('.rs') and parts[2].endswith('.rs'):
        moves[parts[1]] = parts[2]
print('renamed rust files', len(moves))

# clippy
cp = os.path.join(REPO, 'arch/clippy_baseline.json')
c = json.load(open(cp, encoding='utf8'))
nc = {}
moved = 0
for k, v in c.items():
    path, _, lint = k.partition('|')
    np = moves.get(path, path)
    if np != path:
        moved += 1
    nc[np + '|' + lint] = v
json.dump(nc, open(cp, 'w', encoding='utf8', newline=''), indent=1, sort_keys=True)
open(cp, 'a', encoding='utf8', newline='').write('\n')
print('clippy keys moved', moved)

# coverage
covdir = os.path.join(REPO, 'arch/coverage')


def crate_of(path):
    m = re.match(r'crates/([^/]+)/', path)
    return m.group(1) if m else None


tables = {}
for f in os.listdir(covdir):
    if f.endswith('.json'):
        tables[f[:-5]] = json.load(open(os.path.join(covdir, f), encoding='utf8'))
template = {k: v for k, v in tables['s3lite-service-core'].items() if k not in ('gated_files', 'lines', 'functions', 'regions', 'branches', 'files', 'inline_test_modules', 'unwrap_expect')}
changed = set()
for crate, t in list(tables.items()):
    for path in list(t['files'].keys()):
        np = moves.get(path)
        if np is None:
            continue
        dst_crate = crate_of(np)
        if dst_crate is None:
            continue
        if dst_crate not in tables:
            dst = dict(template)
            dst['crate'] = dst_crate
            dst.update({'gated_files': [], 'lines': {}, 'functions': {}, 'regions': {}, 'branches': {}, 'files': {}, 'inline_test_modules': 0, 'unwrap_expect': 0})
            tables[dst_crate] = dst
        tables[dst_crate]['files'][np] = t['files'].pop(path)
        changed.add(dst_crate)
        changed.add(crate)
    for gf in list(t.get('gated_files', [])):
        np = moves.get(gf)
        if np is None:
            continue
        dst_crate = crate_of(np)
        t['gated_files'].remove(gf)
        if dst_crate not in tables:
            continue
        tables[dst_crate]['gated_files'].append(np)
        changed.add(dst_crate)
        changed.add(crate)
for crate in changed:
    t = tables[crate]
    for key in ('lines', 'functions', 'regions', 'branches'):
        cov = sum(v[key][0] for v in t['files'].values())
        tot = sum(v[key][1] for v in t['files'].values())
        old = t.get(key, {})
        t[key] = dict(old) if old else {}
        t[key]['covered'] = cov
        if 'total' in old or not old:
            t[key]['total'] = tot
    t['gated_files'] = sorted(set(t.get('gated_files', [])))
    t['files'] = dict(sorted(t['files'].items()))
    p = os.path.join(covdir, crate + '.json')
    json.dump(t, open(p, 'w', encoding='utf8', newline=''), indent=1)
    open(p, 'a', encoding='utf8', newline='').write('\n')
    print('coverage', crate, len(t['files']), 'files', t['lines'])
