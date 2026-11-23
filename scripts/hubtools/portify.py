"""Rewrites reads of the config/runtime slices to the ports of s3lite-ports hubs::node and the ConfigViews of the settings
(DOS-106): `<recv>.rt.is_dist_erasure.load(..)` -> `<base>.node.is_dist_erasure()`, `<recv>.cfg.storage_class.read()` ->
`<base>.storage_class.snapshot()` ... where <base> is the receiver with the `--drop` suffix removed (`self.app` -> `self`).
usage: portify.py [--apply] --recv REGEX [--drop SUFFIX] [--node NAME] [--only RULES] [--sc NAME] [--drive NAME] [--site NAME]
       (--crates a,b | --files f1,f2)   dry run by default; prints the number of rewrites per file.
Rules (--only, comma separated, default all): mode, name, endpoints, transport, domains, site, sc, drive, compress."""
import os, re, sys, argparse
ap = argparse.ArgumentParser()
ap.add_argument('--apply', action='store_true')
ap.add_argument('--recv', required=True)
ap.add_argument('--drop', default='')
ap.add_argument('--node', default='node')
ap.add_argument('--sc', default='storage_class')
ap.add_argument('--drive', default='drive_config')
ap.add_argument('--site', default='site')
ap.add_argument('--kms', default='host.kms')
ap.add_argument('--dns', default='host.dns')
ap.add_argument('--api', default='host.api')
ap.add_argument('--sconf', default='host.server_config')
ap.add_argument('--only', default='mode,name,endpoints,transport,domains,site,sc,drive')
ap.add_argument('--crates', default='')
ap.add_argument('--files', default='')
ap.add_argument('--tests', action='store_true')
a = ap.parse_args()
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.'))
R = '(?P<r>%s)' % a.recv
N = a.node
rules = {
    'mode': [(r'%s\.rt\.(is_dist_erasure|is_erasure|is_erasure_sd|is_testing|is_cicd)\.load\([^()]*\)' % R, lambda m: '%s.%s.%s()' % (base(m), N, m.group(2)))],
    'transport': [(r'%s\.rt\.is_tls\.load\([^()]*\)' % R, lambda m: '%s.%s.is_tls()' % (base(m), N)),
                  (r'%s\.rt\.(srv_port|srv_addr|srv_endpoint|srv_host)\.read\(\)(?:\.clone\(\))?' % R, lambda m: '%s.%s.%s()' % (base(m), N, m.group(2)))],
    'name': [(r'%s\.rt\.local_node_name\.read\(\)(?:\.clone\(\))?' % R, lambda m: '%s.%s.local_node_name()' % (base(m), N)),
             (r'%s\.rt\.local_node_name_hex\.read\(\)(?:\.clone\(\))?' % R, lambda m: '%s.%s.local_node_name_hex()' % (base(m), N)),
             (r'%s\.rt\.(deployment_id|sys_dirs|meta_prefix)\(\)' % R, lambda m: '%s.%s.%s()' % (base(m), N, m.group(2)))],
    'endpoints': [(r'%s\.rt\.endpoints\.read\(\)(?:\.clone\(\))?' % R, lambda m: '%s.%s.endpoints()' % (base(m), N)),
                  (r'%s\.rt\.proxy_endpoints\.read\(\)(?:\.clone\(\))?' % R, lambda m: '%s.%s.proxy_endpoints()' % (base(m), N))],
    'domains': [(r'%s\.rt\.domain_names\.read\(\)(?:\.clone\(\))?' % R, lambda m: '%s.%s.domain_names()' % (base(m), N))],
    'site': [(r'%s\.cfg\.site\.read\(\)' % R, lambda m: '%s.%s.snapshot()' % (base(m), a.site))],
    'sc': [(r'%s\.cfg\.storage_class\.read\(\)' % R, lambda m: '%s.%s.snapshot()' % (base(m), a.sc))],
    'kms': [(r'%s\.cfg\.kms\.(read|as_ref|is_some|is_none|clone)\(\)' % R, lambda m: '%s.%s.%s()' % (base(m), a.kms, m.group(2)))],
    'dns': [(r'%s\.cfg\.dns_config\.(read|as_ref|is_some|is_none|clone)\(\)' % R, lambda m: '%s.%s.%s()' % (base(m), a.dns, m.group(2))),
            (r'%s\.cfg\.dns_config(?=\.(?:list_all|put|delete|get))' % R, lambda m: '%s.%s' % (base(m), a.dns))],
    'api': [(r'%s\.cfg\.api_config\.(permit_root_access|get_cluster_deadline|get_requests_pool_capacity|get_requests_pool|get_cors_allow_origins|odirect_enabled|get_list_quorum|is_sync_events_enabled|get_object_max_versions|get_transition_workers)\(\)' % R, lambda m: '%s.%s.snapshot().%s()' % (base(m), a.api, m.group(2)))],
    'sconf': [(r'%s\.cfg\.server_config\.read\(\)\.clone\(\)' % R, lambda m: '(*%s.%s.snapshot()).clone()' % (base(m), a.sconf)),
              (r'%s\.cfg\.server_config\.read\(\)' % R, lambda m: '%s.%s.snapshot()' % (base(m), a.sconf))],
    'drive': [(r'%s\.cfg\.drive_config\.read\(\)' % R, lambda m: '%s.%s.snapshot()' % (base(m), a.drive))],
}
def base(m):
    r = m.group('r')
    return r[:-len(a.drop)] if a.drop and r.endswith(a.drop) else r
active = [x for k in a.only.split(',') for x in rules.get(k, [])]
files = []
if a.files:
    files = [os.path.join(REPO, f) for f in a.files.split(',')]
else:
    for c in a.crates.split(','):
        for r, d, fs in os.walk(os.path.join(REPO, 'crates', 's3lite-' + c, 'src')):
            d[:] = [x for x in d if a.tests or x not in ('tests', 'testkit')]
            for f in fs:
                if f.endswith('.rs') and (a.tests or not (f.endswith('_tests.rs') or f == 'tests.rs')):
                    files.append(os.path.join(r, f))
total = 0
for p in files:
    t = open(p, encoding='utf8', newline='').read()
    cut = t.find('#[cfg(test)]')
    head, tail = (t[:cut], t[cut:]) if cut >= 0 and not a.tests else (t, '')
    n = 0
    for rx, fn in active:
        head, k = re.subn(rx, fn, head)
        n += k
    if n:
        total += n
        print('%4d %s' % (n, os.path.relpath(p, REPO)))
        if a.apply:
            open(p, 'w', encoding='utf8', newline='').write(head + tail)
print('total', total)
