#!/usr/bin/env python3
"""Census of the reads of configuration and runtime state (DOS-106): `<x>.rt.<field>` and `<x>.cfg.<field>` of AppState slices
per consumer crate and field, plus clocks (`now()` of the wall/monotonic clocks) and randomness (`rand::`) in production code.

    python -I scripts/hubtools/census_config.py [--fields] [--kinds] [--json out.json]
"""
import collections, json, os, re, sys
ROOT = os.environ.get("HUBS_REPO") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SLICE = re.compile(r"\b(?:app|state|st|s|self|deps|ctx|a|app_state|app_ref)?\.?(rt|cfg)\.([a-z_][a-z_0-9]*)")
SLICE2 = re.compile(r"\.(rt|cfg)\.([a-z_][a-z_0-9]*)")
CLOCK = re.compile(r"\b(SystemTime::now|Instant::now|Utc::now|now_utc|OffsetDateTime::now_utc|time::now|UNIX_EPOCH|tokio::time::Instant::now|unix_nano|unix_now|now_unix)\b")
RAND = re.compile(r"\b(rand::|thread_rng|rand_core|OsRng|StdRng|getrandom|ThreadRng|random\(\))")
KIND = {}
STARTUP = "certs_ca_dir certs_dir config_dir default_certs_ca_dir default_certs_dir default_config_dir default_config_dir_warning_once domain_i_ps domain_names endpoints inplace_update_disabled is_dist_erasure is_erasure is_erasure_sd is_testing is_tls local_node_name local_node_name_hex node_names_hex nodes public_certs root_c_as server_ctxt srv_addr srv_endpoint srv_endpoint_url srv_host srv_port tcp_options tls_certs deployment_id_ptr dynamic_api_port enable_sync_boot fso_sync is_cicd proxy_endpoints root_disk_threshold srv_client version_unix print_endpoint_error_state sys_dirs_cell meta_prefix_cell sys_dirs meta_prefix deployment_id".split()
RELOAD = "server_config server_config_mu api_config bucket_federation config_sys drive_config etcd_client site storage_class auto_encryption compress_config compress_config_mu dns_config kms".split()
def kind(slice_, field):
    if slice_ == "cfg":
        return "hot-reloadable settings" if field in RELOAD else "other cfg"
    return "process facts / startup settings" if field in STARTUP else "other rt"
def walk():
    for name in sorted(os.listdir(os.path.join(ROOT, "crates"))):
        src = os.path.join(ROOT, "crates", name, "src")
        for r, dirs, files in os.walk(src):
            dirs[:] = [d for d in dirs if d not in ("tests", "testkit")]
            for f in files:
                if f.endswith(".rs") and not f.endswith("_tests.rs") and f != "tests.rs":
                    yield name, os.path.join(r, f)
def main():
    by_crate = collections.defaultdict(collections.Counter); by_field = collections.defaultdict(collections.Counter)
    by_kind = collections.Counter(); clocks = collections.Counter(); rands = collections.Counter()
    for crate, path in walk():
        text = open(path, encoding="utf8", errors="ignore").read()
        cut = text.find("#[cfg(test)]")
        if cut >= 0: text = text[:cut]
        for sl, fld in SLICE2.findall(text):
            by_crate[crate][sl] += 1; by_field[(sl, fld)][crate] += 1; by_kind[kind(sl, fld)] += 1
        clocks[crate] += len(CLOCK.findall(text)); rands[crate] += len(RAND.findall(text))
    print("== by consumer crate (rt / cfg / clock reads / randomness)")
    tot = collections.Counter()
    for c in sorted(set(by_crate) | set(k for k in clocks if clocks[k]) | set(k for k in rands if rands[k]), key=lambda c: -(by_crate[c]["rt"] + by_crate[c]["cfg"])):
        print("%-28s rt %4d  cfg %4d  clock %4d  rand %3d" % (c, by_crate[c]["rt"], by_crate[c]["cfg"], clocks[c], rands[c]))
        tot["rt"] += by_crate[c]["rt"]; tot["cfg"] += by_crate[c]["cfg"]; tot["clock"] += clocks[c]; tot["rand"] += rands[c]
    print("total", dict(tot))
    print("== by kind"); [print("%-36s %5d" % kv) for kv in by_kind.most_common()]
    if "--fields" in sys.argv:
        print("== by field")
        for (sl, fld), cs in sorted(by_field.items(), key=lambda kv: -sum(kv[1].values())):
            print("%-4s %-28s %4d  %s" % (sl, fld, sum(cs.values()), dict(cs.most_common(6))))
    if "--json" in sys.argv:
        out = sys.argv[sys.argv.index("--json") + 1]
        json.dump({"fields": {"%s.%s" % k: dict(v) for k, v in by_field.items()}}, open(out, "w"), indent=1)
main()
