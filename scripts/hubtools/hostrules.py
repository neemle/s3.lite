"""The rewrite table of hostify.py and lethost.py: reads of `<var>.rt.` / `<var>.cfg.` -> reads through `host` (HostPorts)."""
import re
def rules(v):
    R = re.escape(v)
    return [
        (r'\b%s\.rt\.(is_dist_erasure|is_erasure|is_erasure_sd|is_testing|is_cicd)\.load\([^()]*\)' % R, lambda m: 'host.node.%s()' % m.group(1)),
        (r'\b%s\.rt\.is_tls\.load\([^()]*\)' % R, lambda m: 'host.node.is_tls()'),
        (r'\b%s\.rt\.(srv_port|srv_addr|srv_endpoint|srv_host)\.read\(\)(?:\.clone\(\))?' % R, lambda m: 'host.node.%s()' % m.group(1)),
        (r'\b%s\.rt\.local_node_name\.read\(\)(?:\.clone\(\))?' % R, lambda m: 'host.node.local_node_name()'),
        (r'\b%s\.rt\.local_node_name_hex\.read\(\)(?:\.clone\(\))?' % R, lambda m: 'host.node.local_node_name_hex()'),
        (r'\b%s\.rt\.(deployment_id|sys_dirs|meta_prefix)\(\)' % R, lambda m: 'host.node.%s()' % m.group(1)),
        (r'\b%s\.rt\.endpoints\.read\(\)(?:\.clone\(\))?' % R, lambda m: 'host.node.endpoints()'),
        (r'\b%s\.rt\.proxy_endpoints\.read\(\)(?:\.clone\(\))?' % R, lambda m: 'host.node.proxy_endpoints()'),
        (r'\b%s\.rt\.domain_names\.read\(\)(?:\.clone\(\))?' % R, lambda m: 'host.node.domain_names()'),
        (r'\b%s\.cfg\.site\.read\(\)' % R, lambda m: 'host.site.snapshot()'),
        (r'\b%s\.cfg\.storage_class\.read\(\)' % R, lambda m: 'host.storage_class.snapshot()'),
        (r'\b%s\.cfg\.drive_config\.read\(\)' % R, lambda m: 'host.drive_config.snapshot()'),
        (r'\b%s\.cfg\.kms\.(read|as_ref|is_some|is_none|clone)\(\)' % R, lambda m: 'host.kms.%s()' % m.group(1)),
        (r'\b%s\.cfg\.dns_config\.(read|as_ref|is_some|is_none|clone)\(\)' % R, lambda m: 'host.dns.%s()' % m.group(1)),
        (r'\b%s\.cfg\.api_config\.(permit_root_access|get_cluster_deadline|get_requests_pool_capacity|get_requests_pool|get_cors_allow_origins|odirect_enabled|get_list_quorum|is_sync_events_enabled|get_object_max_versions|get_transition_workers)\(\)' % R, lambda m: 'host.api.snapshot().%s()' % m.group(1)),
        (r'\b%s\.cfg\.server_config\.read\(\)\.clone\(\)' % R, lambda m: '(*host.server_config.snapshot()).clone()'),
        (r'\b%s\.cfg\.server_config\.read\(\)' % R, lambda m: 'host.server_config.snapshot()'),
    ]
