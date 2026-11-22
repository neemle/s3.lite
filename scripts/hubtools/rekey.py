import os
"""Re-key the coverage and clippy baselines mechanically after files moved between crates (same numbers).
usage: rekey.py <base-commit>     (renames are read from `git diff -M --name-status <base> HEAD`)"""
import json, os, re, subprocess, sys, collections

REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
base = sys.argv[1]
MOVES = {'iam': 's3lite-iam', 'notification': 's3lite-notify-svc', 'site_replication': 's3lite-site-repl', 'site_replication_metadata': 's3lite-site-repl',
         'site_replication_metrics': 's3lite-site-repl', 'site_replication_metrics_gen': 's3lite-site-repl', 'site_replication_utils': 's3lite-site-repl',
         'site_replication_utils_gen': 's3lite-site-repl'}
CORE_CMD = 'crates/s3lite-service-core/src/cmd/'


def map_path(p):
    if not p.startswith(CORE_CMD):
        return p
    rest = p[len(CORE_CMD):]
    stem = rest.split('/')[0]
    if stem.endswith('.rs'):
        stem = stem[:-3]
    if stem in MOVES:
        return 'crates/' + MOVES[stem] + '/src/' + rest
    return p


# clippy
cp = os.path.join(REPO, 'arch/clippy_baseline.json')
c = json.load(open(cp, encoding='utf8'))
nc = {}
moved = 0
for k, v in c.items():
    path, _, lint = k.partition('|')
    np = map_path(path)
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


def load(crate):
    p = os.path.join(covdir, crate + '.json')
    if crate not in tables:
        if os.path.exists(p):
            tables[crate] = json.load(open(p, encoding='utf8'))
        else:
            tables[crate] = None
    return tables[crate]


src = load('s3lite-service-core')
template = {k: v for k, v in src.items() if k not in ('gated_files', 'lines', 'functions', 'regions', 'branches', 'files', 'inline_test_modules', 'unwrap_expect')}
changed = set()
for path in list(src['files'].keys()):
    np = map_path(path)
    if np == path:
        continue
    dst_crate = crate_of(np)
    if dst_crate == 's3lite-service-core':
        src['files'][np] = src['files'].pop(path)
        continue
    dst = load(dst_crate)
    if dst is None:
        dst = dict(template)
        dst['crate'] = dst_crate
        dst.update({'gated_files': [], 'lines': {}, 'functions': {}, 'regions': {}, 'branches': {}, 'files': {}, 'inline_test_modules': 0, 'unwrap_expect': 0})
        tables[dst_crate] = dst
    dst['files'][np] = src['files'].pop(path)
    changed.add(dst_crate)
    changed.add('s3lite-service-core')
for gf in list(src['gated_files']):
    np = map_path(gf)
    if np == gf:
        continue
    src['gated_files'].remove(gf)
    dst_crate = crate_of(np)
    if dst_crate == 's3lite-service-core':
        src['gated_files'].append(np)
        continue
    dst = load(dst_crate)
    if dst is not None:
        dst['gated_files'].append(np)
        changed.add(dst_crate)
for crate in changed:
    t = tables[crate]
    for key, idx in (('lines', 'lines'), ('functions', 'functions'), ('regions', 'regions'), ('branches', 'branches')):
        cov = sum(v[idx][0] for v in t['files'].values())
        tot = sum(v[idx][1] for v in t['files'].values())
        old = t.get(key, {})
        t[key] = dict(old) if old else {}
        t[key]['covered'] = cov
        if 'total' in old or not old:
            t[key]['total'] = tot
    t['gated_files'] = sorted(set(t['gated_files']))
    t['files'] = dict(sorted(t['files'].items()))
    json.dump(t, open(os.path.join(covdir, crate + '.json'), 'w', encoding='utf8', newline=''), indent=1)
    open(os.path.join(covdir, crate + '.json'), 'a', encoding='utf8', newline='').write('\n')
    print('coverage', crate, len(t['files']), 'files', t['lines'])
