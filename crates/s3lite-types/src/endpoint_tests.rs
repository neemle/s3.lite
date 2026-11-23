//! Endpoint parsing and the views of a cluster's endpoint pools (nodes, local drives, peers, grid hosts, proxies).
use crate::cmd::endpoint::{
    Endpoint, EndpointCtx, EndpointServerPools, EndpointType, Endpoints, PoolEndpoints,
    get_local_peer, get_proxy_endpoint_local_index, get_proxy_endpoints, is_valid_url_endpoint,
    new_endpoint,
};
use crate::cmd::httprange::HTTPRangeSpecMethods;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_kernel::domain::kernel::net::parse_host;
use s3lite_urlkit as url;

fn endpoint(arg: &str) -> Endpoint {
    new_endpoint(arg).unwrap()
}

fn parse_error(arg: &str) -> String {
    new_endpoint(arg).unwrap_err().to_string()
}

/// A URL style endpoint on `host` (with its port) at `path`, placed in the layout at (pool, set, disk).
fn placed(host: &str, path: &str, is_local: bool, (pool_idx, set_idx, disk_idx): (i64, i64, i64)) -> Endpoint {
    let mut result = endpoint(&format!("http://{host}{path}"));
    result.is_local = is_local;
    result.pool_idx = pool_idx;
    result.set_idx = set_idx;
    result.disk_idx = disk_idx;
    result
}

/// A remote endpoint whose host cannot be parsed (a URL with such a host is not an endpoint, so it is set by hand).
fn on_unparsable_host(path: &str) -> Endpoint {
    let mut result = placed("node9:9000", path, false, (1, 0, 2));
    result.url.host = "bad host:9000".to_string();
    result
}

fn pool(cmd_line: &str, set_count: usize, endpoints: Vec<Endpoint>) -> PoolEndpoints {
    PoolEndpoints { cmd_line: cmd_line.to_string(), set_count, drives_per_set: 2, endpoints: Endpoints(endpoints), ..Default::default() }
}

/// Pool 0: two local drives on node1 and two on node2; pool 1: one drive on node1 and one on node3.
fn cluster() -> EndpointServerPools {
    EndpointServerPools(vec![
        pool(
            "http://node{1...2}:9000/d{1...2}",
            2,
            vec![
                placed("node1:9000", "/d1", true, (0, 0, 0)),
                placed("node1:9000", "/d2", true, (0, 0, 1)),
                placed("node2:9000", "/d1", false, (0, 1, 0)),
                placed("node2:9000", "/d2", false, (0, 1, 1)),
            ],
        ),
        pool("http://node{1,3}:9000/d3", 1, vec![placed("node1:9000", "/d3", true, (1, 0, 0)), placed("node3:9000", "/d1", false, (1, 0, 1))]),
    ])
}

#[test]
fn a_path_endpoint_is_local_and_absolute() {
    let path = endpoint("/tmp/disk1");
    assert_eq!((path.type_(), path.is_local, path.string()), (EndpointType::Path, true, "/tmp/disk1".to_string()));
    assert_eq!((path.pool_idx, path.set_idx, path.disk_idx), (-1, -1, -1), "a new endpoint is placed nowhere");
    assert!(!path.https());

    let relative = endpoint("data//d1/../d2");
    assert!(relative.url.path.starts_with('/') && relative.url.path.ends_with("/data/d2"), "{}", relative.url.path);
    assert_eq!(relative.to_string(), relative.url.path, "a path endpoint prints as its path");
}

#[test]
fn a_url_endpoint_keeps_scheme_host_and_a_cleaned_path() {
    let remote = endpoint("https://node-7:9000/data/d1/../d2//");
    assert_eq!((remote.type_(), remote.is_local, remote.https()), (EndpointType::Url, false, true));
    assert_eq!(remote.string(), "https://node-7:9000/data/d2");
    assert_eq!(remote.grid_host(), "https://node-7:9000");
    assert_eq!(remote.to_string(), remote.string());
    assert_eq!((remote.scheme.as_str(), remote.host.as_str()), ("https", "node-7:9000"), "an endpoint derefs to its URL");

    let bare_host = endpoint("http://node-7/d1");
    assert_eq!((bare_host.url.host.as_str(), bare_host.https()), ("node-7", false));

    let zone = endpoint("http://[fe80::1%25eth0]:9000/d1");
    assert_eq!(zone.url.host, "[fe80::1%eth0]:9000", "the zone of an IPv6 host is kept in the endpoint");
}

#[test]
fn endpoint_arguments_that_are_not_endpoints_are_refused_with_the_reason() {
    for arg in ["", "/", "\\"] {
        assert_eq!(parse_error(arg), "empty or root endpoint is not supported", "{arg:?}");
    }
    assert_eq!(parse_error("192.168.1.1"), "invalid URL endpoint format: missing scheme http or https");
    assert_eq!(parse_error("[::1]:9000"), "invalid URL endpoint format: missing scheme http or https");
    for arg in ["ftp://node/d1", "http://user@node/d1", "http://node/d1?x=1", "http://node/d1?", "http://node/d1#part"] {
        assert_eq!(parse_error(arg), "invalid URL endpoint format", "{arg}");
    }
    assert_eq!(parse_error("http://:9000/d1"), "invalid URL endpoint format: empty host name");
    assert_eq!(parse_error("http://node/"), "empty or root path is not supported in URL endpoint");
}

#[test]
fn a_url_endpoint_without_any_path_gets_the_current_directory_as_its_path() {
    // Quirk kept from the Go parser: path.Clean("") is ".", which is neither empty nor the root.
    assert_eq!(endpoint("http://node").url.path, ".");
}

#[test]
fn the_port_of_a_url_endpoint_must_be_a_number_between_one_and_65535() {
    for arg in ["http://node:/d1", "http://node:99999999999999999999/d1"] {
        assert_eq!(parse_error(arg), "invalid URL endpoint format: invalid port number", "{arg}");
    }
    for arg in ["http://node:0/d1", "http://node:65536/d1"] {
        assert_eq!(parse_error(arg), "invalid URL endpoint format: port number must be between 1 to 65535", "{arg}");
    }
    assert!(new_endpoint("http://node:65535/d1").is_ok());
    assert!(parse_error("http://1.2.3.4:5:6/d1").starts_with("invalid URL endpoint format: "), "a host with two ports is refused");
}

#[test]
fn only_http_and_https_urls_without_extras_are_valid_url_endpoints() {
    let plain = url::URL { scheme: "http".into(), host: "node:9000".into(), path: "/d1".into(), ..Default::default() };
    assert!(is_valid_url_endpoint(&plain));
    assert!(is_valid_url_endpoint(&url::URL { scheme: "https".into(), ..plain.clone() }));
    assert!(!is_valid_url_endpoint(&url::URL { scheme: "ftp".into(), ..plain.clone() }));
    assert!(!is_valid_url_endpoint(&url::URL { opaque: "opaque".into(), ..plain.clone() }));
    assert!(!is_valid_url_endpoint(&url::URL { force_query: true, ..plain.clone() }));
    assert!(!is_valid_url_endpoint(&url::URL { raw_query: "a=b".into(), ..plain.clone() }));
    assert!(!is_valid_url_endpoint(&url::URL { fragment: "f".into(), ..plain }));
}

#[test]
fn endpoint_locality_follows_the_host_and_the_server_port() {
    let server = EndpointCtx::default();
    let mut path = endpoint("/tmp/disk1");
    path.is_local = false;
    path.update_is_local(&server).unwrap();
    assert!(!path.is_local, "a path endpoint is not resolved");

    let mut here = endpoint("http://127.0.0.1:9000/d1");
    here.update_is_local(&server).unwrap();
    assert!(here.is_local);
    let mut other_port = endpoint("http://127.0.0.1:9001/d1");
    other_port.update_is_local(&server).unwrap();
    assert!(!other_port.is_local, "another port is another server");
    let mut unresolvable = endpoint("http://no-such-host.invalid:9000/d1");
    assert!(unresolvable.update_is_local(&server).is_err());
}

#[test]
fn nodes_are_the_hosts_of_the_endpoints_with_their_pools() {
    let nodes = cluster().get_nodes();
    let summary: Vec<(String, Vec<i64>, bool, String)> =
        nodes.iter().map(|node| (node.host.clone(), node.pools.clone(), node.is_local, node.grid_host.clone())).collect();
    assert_eq!(
        summary,
        vec![
            ("node1:9000".to_string(), vec![0, 1], true, "http://node1:9000".to_string()),
            ("node2:9000".to_string(), vec![0], false, "http://node2:9000".to_string()),
            ("node3:9000".to_string(), vec![1], false, "http://node3:9000".to_string()),
        ]
    );
    assert_eq!(nodes[0].scheme, "http", "a node derefs to its URL");
}

#[test]
fn pools_count_their_sets_endpoints_and_local_drives() {
    let pools = cluster();
    assert_eq!(pools.es_count(), 3);
    assert_eq!(pools.n_endpoints(), 6);
    assert_eq!(pools.local_disks_paths(), vec!["/d1", "/d2", "/d3"]);
    assert_eq!(pools.n_local_disks_paths_per_pool(), vec![2, 1]);
    assert!(pools.first_local());
    assert!(!pools.https());
    assert_eq!(pools.get_pool_idx("http://node{1,3}:9000/d3"), 1);
    assert_eq!(pools.get_pool_idx("another command line"), -1);
}

#[test]
fn only_a_single_pool_given_without_ellipses_is_legacy() {
    let mut pools = cluster();
    assert!(!pools.legacy());
    pools.0.truncate(1);
    assert!(!pools.legacy());
    pools.0[0].legacy = true;
    assert!(pools.legacy());
    assert!(!EndpointServerPools::default().legacy());
}

#[test]
fn a_pool_is_added_unless_one_of_its_endpoints_exists() {
    let mut pools = EndpointServerPools::default();
    pools.add_entry(pool("a", 1, vec![placed("node1:9000", "/d1", true, (0, 0, 0))])).unwrap();
    pools.add_entry(pool("b", 1, vec![placed("node1:9000", "/d2", true, (1, 0, 0))])).unwrap();
    let duplicate = pool("c", 1, vec![placed("node2:9000", "/d1", false, (2, 0, 0)), placed("node1:9000", "/d2", true, (2, 0, 1))]);
    assert_eq!(pools.add_entry(duplicate).unwrap_err().to_string(), "duplicate endpoints found");
    assert_eq!(pools.len(), 2, "the refused pool is not added");
}

#[test]
fn the_local_host_is_the_first_local_endpoint_or_the_server_address() {
    let pools = cluster();
    let server = EndpointCtx::default();
    assert_eq!(pools.localhost(&server), "http://node1:9000");

    let no_local = EndpointServerPools(vec![pool("p", 1, vec![placed("node2:9000", "/d1", false, (0, 0, 0)), endpoint("/tmp/path-disk")])]);
    let configured = EndpointCtx { srv_host: "10.0.0.5".to_string(), srv_port: "9100".to_string(), is_tls: true, ..EndpointCtx::default() };
    assert_eq!(no_local.localhost(&configured), "https://10.0.0.5:9100");
    let any_interface = no_local.localhost(&server);
    assert!(any_interface.starts_with("http://") && any_interface.ends_with(":9000"), "{any_interface}");
    assert!(!any_interface.contains("node2"), "{any_interface}");
}

#[test]
fn grid_hosts_list_every_node_once_and_name_the_local_one() {
    let (hosts, local) = cluster().grid_hosts();
    assert_eq!(hosts, vec!["http://node1:9000", "http://node2:9000", "http://node3:9000"]);
    assert_eq!(local, "http://node1:9000");
    let (hosts, local) = EndpointServerPools(vec![pool("p", 1, vec![placed("node2:9000", "/d1", false, (0, 0, 0))])]).grid_hosts();
    assert_eq!((hosts, local), (vec!["http://node2:9000".to_string()], String::new()));
}

#[test]
fn the_grid_host_of_a_peer_is_found_among_the_remote_endpoints() {
    let mut pools = cluster();
    pools.0[0].endpoints.0.push(on_unparsable_host("/d9"));
    let peer = parse_host("node2:9000").unwrap();
    assert_eq!(pools.find_grid_hosts_from_peer(Some(&peer)), "http://node2:9000");
    assert_eq!(pools.find_grid_hosts_from_peer(Some(&parse_host("node1:9000").unwrap())), "", "a local node is no peer");
    assert_eq!(pools.find_grid_hosts_from_peer(Some(&parse_host("node9:9000").unwrap())), "");
    assert_eq!(pools.find_grid_hosts_from_peer(None), "");
}

#[test]
fn host_names_are_unique() {
    let mut names = cluster().hostnames();
    names.sort();
    assert_eq!(names, vec!["node1", "node2", "node3"]);
}

#[test]
fn peers_are_the_url_hosts_and_the_local_one_serves_the_server_port() {
    let mut pools = cluster();
    pools.0[1].endpoints.0.push(endpoint("/tmp/path-disk"));
    let (mut peers, local) = pools.peers("9000");
    peers.sort();
    assert_eq!(peers, vec!["node1:9000", "node2:9000", "node3:9000"], "path endpoints are no peers");
    assert_eq!(local, "node1:9000");
    assert_eq!(pools.peers("9001").1, "", "no local endpoint serves port 9001");
}

#[test]
fn hosts_are_sorted_with_a_hole_for_the_local_one() {
    let mut pools = cluster();
    pools.0[1].endpoints.0.push(on_unparsable_host("/d9"));
    let hosts = pools.hosts_sorted("9000");
    let names: Vec<Option<String>> = hosts.iter().map(|host| host.as_ref().map(|host| host.string())).collect();
    assert_eq!(
        names,
        vec![None, None, Some("node2:9000".to_string()), Some("node3:9000".to_string())],
        "peers sort as bad host:9000, node1:9000 (local), node2:9000, node3:9000; a host that does not parse leaves a hole"
    );
}

#[test]
fn endpoints_name_their_drives_by_index() {
    let drives = Endpoints(vec![endpoint("http://node1:9000/d1"), endpoint("http://node1:9000/d2")]);
    assert_eq!(drives.get_string(1), "http://node1:9000/d2");
    assert_eq!(drives.get_string(2), "");
    assert_eq!(drives.get_string(-1), "");
    assert!(!drives.https());
    assert!(Endpoints(vec![endpoint("https://node1:9000/d1")]).https());
}

#[test]
fn the_local_peer_is_the_first_local_url_host_or_the_server_address() {
    assert_eq!(get_local_peer(&cluster(), "ignored", "9000"), "node1:9000");
    let remote_and_paths = EndpointServerPools(vec![pool("p", 1, vec![placed("node2:9000", "/d1", false, (0, 0, 0)), endpoint("/tmp/path-disk")])]);
    assert_eq!(get_local_peer(&remote_and_paths, "10.0.0.5", "9100"), "10.0.0.5:9100");
    assert_eq!(get_local_peer(&remote_and_paths, "", "9100"), "127.0.0.1:9100");
}

#[test]
fn proxy_endpoints_are_one_per_url_host_and_the_local_one_is_indexed() {
    let mut pools = cluster();
    pools.0[1].endpoints.0.push(endpoint("/tmp/path-disk"));
    let proxies = get_proxy_endpoints(&pools, None);
    let hosts: Vec<&str> = proxies.iter().map(|proxy| proxy.url.host.as_str()).collect();
    assert_eq!(hosts, vec!["node1:9000", "node2:9000", "node3:9000"]);
    assert!(proxies.iter().all(|proxy| proxy.transport.is_none()));
    assert_eq!(get_proxy_endpoint_local_index(&proxies), 0);
    assert_eq!(get_proxy_endpoint_local_index(&proxies[1..]), -1);
}
