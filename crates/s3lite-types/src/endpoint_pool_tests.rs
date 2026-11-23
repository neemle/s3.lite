//! The pool endpoints of a server: what the disk layouts become, the setup type, the locality of every endpoint and the
//! validation errors a wrong layout gets.
use crate::cmd::{endpoint, setup_type};
use crate::cmd::endpoint::{
    Endpoint, EndpointCtx, EndpointServerPools, Endpoints, check_cross_device_mounts,
    is_empty_layout, is_single_drive_layout, new_endpoint, new_endpoints, update_domain_i_ps,
};
use crate::cmd::endpoint_ellipses::create_server_endpoints;
use crate::cmd::httprange::HTTPRangeSpecMethods;
use crate::cmd::setup_type::SetupType;
use crate::prelude::Result;
use crate::reloc::layout::PoolDisksLayout;
use s3lite_s3client::pkg::set;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_kernel::domain::kernel::set::StringSet;
use s3lite_s3client::pkg::set::create_string_set;
use std::sync::Mutex;

fn layout(cmdline: &str, sets: &[&[&str]]) -> PoolDisksLayout {
    PoolDisksLayout { cmdline: cmdline.to_string(), layout: sets.iter().map(|set| set.iter().map(ToString::to_string).collect()).collect() }
}

fn create(server_addr: &str, pools: &[PoolDisksLayout]) -> Result<(EndpointServerPools, SetupType), String> {
    create_server_endpoints(server_addr, pools, false, &EndpointCtx::default()).map_err(|error| error.to_string())
}

fn error_of(pools: &[PoolDisksLayout]) -> String {
    create("127.0.0.1:9000", pools).err().expect("the layout is refused")
}

/// (host, path, is_local, pool, set, disk) of every endpoint of every pool.
fn placements(pools: &EndpointServerPools) -> Vec<(String, String, bool, i64, i64, i64)> {
    pools
        .iter()
        .flat_map(|pool| pool.endpoints.iter())
        .map(|endpoint| (endpoint.url.host.clone(), endpoint.url.path.clone(), endpoint.is_local, endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx))
        .collect()
}

#[test]
fn path_endpoints_make_a_local_erasure_pool() {
    let pools = [layout("/mnt/d{1...4}", &[&["/mnt/d1", "/mnt/d2"], &["/mnt/d3", "/mnt/d4"]])];
    let (created, setup_type) = create_server_endpoints("127.0.0.1:9000", &pools, true, &EndpointCtx::default()).unwrap();
    assert_eq!(setup_type, SetupType::ErasureSetupType);
    let pool = &created[0];
    assert_eq!((pool.legacy, pool.set_count, pool.drives_per_set, pool.cmd_line.as_str()), (true, 2, 2, "/mnt/d{1...4}"));
    assert!(pool.platform.starts_with("OS: ") && pool.platform.contains(" | Arch: "), "{}", pool.platform);
    assert_eq!(
        placements(&created),
        vec![
            (String::new(), "/mnt/d1".to_string(), true, 0, 0, 0),
            (String::new(), "/mnt/d2".to_string(), true, 0, 0, 1),
            (String::new(), "/mnt/d3".to_string(), true, 0, 1, 0),
            (String::new(), "/mnt/d4".to_string(), true, 0, 1, 1),
        ]
    );
}

#[test]
fn several_pools_are_numbered_in_order() {
    let pools = [layout("first", &[&["/mnt/a1", "/mnt/a2"]]), layout("second", &[&["/mnt/b1", "/mnt/b2"]])];
    let (created, setup_type) = create("127.0.0.1:9000", &pools).unwrap();
    assert_eq!(setup_type, SetupType::ErasureSetupType);
    assert_eq!(created.get_pool_idx("second"), 1);
    assert_eq!(placements(&created).iter().map(|placement| placement.3).collect::<Vec<_>>(), vec![0, 0, 1, 1]);
}

#[test]
fn a_single_path_is_the_single_drive_setup() {
    let (created, setup_type) = create("127.0.0.1:9000", &[layout("/mnt/d1", &[&["/mnt/d1"]])]).unwrap();
    assert_eq!(setup_type, SetupType::ErasureSDSetupType);
    assert_eq!(placements(&created), vec![(String::new(), "/mnt/d1".to_string(), true, 0, 0, 0)]);
}

#[test]
fn a_single_drive_has_to_be_a_path_without_sub_mounts() {
    let error = error_of(&[layout("remote", &[&["http://127.0.0.1:9000/d1"]])]);
    assert!(error.contains("use path style endpoint for single node setup"), "{error}");
    assert!(error_of(&[layout("unparsable", &[&["ftp://host/d1"]])]).contains("invalid URL endpoint format"));
    let error = error_of(&[layout("dev", &[&["/dev"]])]);
    assert!(error.contains("Cross-device mounts detected on path (/dev)"), "{error}");
    let error = error_of(&[layout("unresolvable", &[&["http://no-such-host.invalid:9000/d1"]])]);
    assert!(!error.is_empty(), "the host of a single endpoint must resolve");
}

#[test]
fn local_url_endpoints_get_the_server_port_and_stay_local() {
    let drives = ["http://127.0.0.1/d1", "http://127.0.0.1/d2", "http://127.0.0.1:9000/d3", "http://127.0.0.1:9000/d4"];
    let (created, setup_type) = create("127.0.0.1:9000", &[layout("cmd", &[&drives])]).unwrap();
    assert_eq!(setup_type, SetupType::ErasureSetupType, "one host is a single node erasure setup");
    let hosts: Vec<String> = placements(&created).into_iter().map(|placement| placement.0).collect();
    assert_eq!(hosts, vec!["127.0.0.1:9000"; 4]);
    assert!(placements(&created).iter().all(|placement| placement.2));
}

#[test]
fn remote_hosts_make_a_distributed_setup_and_the_public_addresses_go_to_the_server() {
    let drives = ["http://127.0.0.1:9000/d1", "http://127.0.0.1:9000/d2", "http://203.0.113.7:9000/d1", "http://203.0.113.7:9000/d2"];
    let domain_ips = Mutex::new(Vec::<String>::new());
    let sink = |ips: StringSet| *domain_ips.lock().unwrap() = ips.to_slice();
    let server = EndpointCtx { set_domain_i_ps: &sink, ..EndpointCtx::default() };
    let (created, setup_type) = create_server_endpoints("127.0.0.1:9000", &[layout("cmd", &[&drives])], false, &server).unwrap();
    assert_eq!(setup_type, SetupType::DistErasureSetupType);
    let locality: Vec<bool> = placements(&created).into_iter().map(|placement| placement.2).collect();
    assert_eq!(locality, vec![true, true, false, false]);
    assert_eq!(*domain_ips.lock().unwrap(), vec!["203.0.113.7:9000".to_string()], "loopback addresses are not domain addresses");
}

#[test]
fn the_configured_local_server_of_an_orchestrator_is_local_on_its_own_port_only() {
    let server = EndpointCtx { orchestrated: true, server_local: "127.0.0.1:9001".to_string(), ..EndpointCtx::default() };
    let interface_ip = crate::reloc::hostnet::must_get_local_ip4().to_slice().into_iter().find(|address| address != "127.0.0.1").expect("an interface besides the loopback");
    let on_interface = format!("http://{interface_ip}:9000/d2");
    let drives = ["http://127.0.0.1:9001/d1", on_interface.as_str()];
    let (created, setup_type) = create_server_endpoints("127.0.0.1:9000", &[layout("cmd", &[&drives])], false, &server).unwrap();
    let locality: Vec<bool> = placements(&created).into_iter().map(|placement| placement.2).collect();
    assert_eq!(locality, vec![false, true], "an endpoint local on another port than the server's is remote");
    assert_eq!(setup_type, SetupType::DistErasureSetupType);
}

#[test]
fn the_same_path_on_two_ports_is_accepted_behind_a_reverse_proxy_in_ci() {
    let drives = ["http://127.0.0.1:9000/d1", "http://127.0.0.1:9001/d1"];
    let behind_proxy = EndpointCtx { reverse_proxy_ci: true, ..EndpointCtx::default() };
    let (created, _) = create_server_endpoints("127.0.0.1:9000", &[layout("cmd", &[&drives])], false, &behind_proxy).unwrap();
    let locality: Vec<bool> = placements(&created).into_iter().map(|placement| placement.2).collect();
    assert_eq!(locality, vec![true, false]);
    let same_local_path = ["http://127.0.0.1:9000/d1", "http://localhost:9000/d1"];
    let error = create_server_endpoints("127.0.0.1:9000", &[layout("cmd", &[&same_local_path])], false, &behind_proxy).err().unwrap().to_string();
    assert!(error.contains("path '/d1' cannot be served by different address on same server"), "{error}");
}

#[test]
fn configured_public_ips_replace_the_discovered_domain_addresses() {
    let calls = std::cell::Cell::new(0);
    let counting_sink = |_: StringSet| calls.set(calls.get() + 1);
    let drives = ["http://127.0.0.1:9000/d1", "http://127.0.0.1:9000/d2", "http://203.0.113.7:9000/d1", "http://203.0.113.7:9000/d2"];
    let discovering = EndpointCtx { set_domain_i_ps: &counting_sink, ..EndpointCtx::default() };
    create_server_endpoints("127.0.0.1:9000", &[layout("cmd", &[&drives])], false, &discovering).unwrap();
    assert_eq!(calls.get(), 1);
    let configured = EndpointCtx { set_domain_i_ps: &counting_sink, public_ips_configured: true, ..EndpointCtx::default() };
    create_server_endpoints("127.0.0.1:9000", &[layout("cmd", &[&drives])], false, &configured).unwrap();
    assert_eq!(calls.get(), 1, "the configured public IPs are not overwritten");
}

#[test]
fn an_endpoint_may_belong_to_one_pool_only() {
    let pools = [layout("a", &[&["/mnt/d1", "/mnt/d2"]]), layout("b", &[&["/mnt/d2", "/mnt/d3"]])];
    assert_eq!(error_of(&pools), "duplicate endpoints found");
}

#[test]
fn a_layout_without_endpoints_is_refused() {
    assert_eq!(error_of(&[]), "Invalid arguments specified");
    for empty in [vec![layout("none", &[])], vec![layout("none", &[&[]])], vec![layout("none", &[&[""]])]] {
        assert!(is_empty_layout(&empty));
        assert!(error_of(&empty).contains("invalid number of endpoints"));
    }
    assert!(is_empty_layout(&[]));
    assert!(!is_empty_layout(&[layout("one", &[&["/mnt/d1"]])]));
    assert!(error_of(&[layout("a", &[&["/mnt/d1", "/mnt/d2"]]), layout("b", &[])]).contains("invalid number of endpoints"), "an empty second pool");
}

#[test]
fn only_one_set_with_one_endpoint_is_a_single_drive_layout() {
    assert!(is_single_drive_layout(&[layout("a", &[&["/mnt/d1"]])]));
    assert!(!is_single_drive_layout(&[layout("a", &[&["/mnt/d1"]]), layout("b", &[&["/mnt/d2"]])]));
    assert!(!is_single_drive_layout(&[layout("a", &[&["/mnt/d1"], &["/mnt/d2"]])]));
    assert!(!is_single_drive_layout(&[layout("a", &[&["/mnt/d1", "/mnt/d2"]])]));
}

#[test]
fn the_server_address_must_be_this_server() {
    let pools = [layout("a", &[&["/mnt/d1", "/mnt/d2"]])];
    assert!(create("bad host:9000", &pools).is_err());
    let foreign = create("203.0.113.7:9000", &pools).err().unwrap();
    assert!(foreign.contains("host in server address should be this server"), "{foreign}");
}

#[test]
fn the_endpoints_of_a_set_must_agree_on_style_and_scheme_and_be_unique() {
    let cases: [(&[&str], &str); 4] = [
        (&["/mnt/d1", "http://127.0.0.1:9000/d2"], "mixed style endpoints are not supported"),
        (&["http://127.0.0.1:9000/d1", "https://127.0.0.1:9000/d2"], "mixed scheme is not supported"),
        (&["/mnt/d1", "/mnt/d1"], "duplicate endpoints found"),
        (&["/mnt/d1", "ftp://host/d2"], "'ftp://host/d2': invalid URL endpoint format"),
    ];
    for (set, expected) in cases {
        let error = error_of(&[layout("cmd", &[set])]);
        assert!(error.contains(expected), "{set:?}: {error}");
    }
    assert!(error_of(&[layout("cmd", &[&["/dev", "/mnt/d2"]])]).contains("Cross-device mounts detected"));
}

#[test]
fn a_path_cannot_be_served_on_two_ports_of_one_address() {
    let drives = ["http://127.0.0.1:9000/d1", "http://127.0.0.1:9001/d1"];
    let error = error_of(&[layout("cmd", &[&drives])]);
    assert!(error.contains("same path '/d1' can not be served by different port on same address"), "{error}");
    let drives = ["http://127.0.0.1:9000/d1", "http://203.0.113.7:9000/d1"];
    assert!(create("127.0.0.1:9000", &[layout("cmd", &[&drives])]).is_ok(), "the same path on another address is another drive");
}

#[test]
fn local_endpoints_may_not_use_several_host_names() {
    let drives = ["http://127.0.0.1:9000/d1", "http://127.0.0.1:9000/d2", "http://localhost:9000/d3", "http://localhost:9000/d4"];
    let error = error_of(&[layout("cmd", &[&drives])]);
    assert!(error.contains("all local endpoints should not have different hostnames/ips"), "{error}");
}

#[test]
fn hosts_that_do_not_resolve_are_refused() {
    let drives = ["http://no-such-host.invalid:9000/d1", "http://no-such-host.invalid:9000/d2"];
    assert!(!error_of(&[layout("cmd", &[&drives])]).is_empty());
}

#[test]
fn a_set_lists_unique_endpoints_in_order() {
    let endpoints = new_endpoints(&["/mnt/d1".to_string(), "/mnt/d2".to_string()]).unwrap();
    assert_eq!(endpoints.iter().map(Endpoint::string).collect::<Vec<_>>(), vec!["/mnt/d1", "/mnt/d2"]);
    assert!(new_endpoints(&[]).unwrap().is_empty());
}

#[test]
fn only_local_paths_are_checked_for_sub_mounts() {
    let local = Endpoints(vec![new_endpoint("/mnt/d1").unwrap()]);
    check_cross_device_mounts(&local).unwrap();
    let mut remote = new_endpoint("http://203.0.113.7:9000/dev").unwrap();
    remote.is_local = false;
    check_cross_device_mounts(&Endpoints(vec![remote.clone()])).unwrap();
    remote.is_local = true;
    assert!(check_cross_device_mounts(&Endpoints(vec![remote])).unwrap_err().to_string().contains("Cross-device mounts detected on path (/dev)"));
}

#[test]
fn domain_addresses_are_the_public_addresses_of_hosts_and_of_the_addresses_they_resolve_to() {
    let domain_ips = Mutex::new(Vec::<String>::new());
    let sink = |ips: StringSet| *domain_ips.lock().unwrap() = ips.to_slice();
    let server = EndpointCtx { srv_port: "9100".to_string(), set_domain_i_ps: &sink, ..EndpointCtx::default() };
    let hosts = ["203.0.113.7", "203.0.113.8:9200", "localhost:9300", "no-such-host.invalid:9400", "too:many:colons"];
    update_domain_i_ps(create_string_set(hosts.iter().map(ToString::to_string).collect::<Vec<String>>()), &server);
    let mut found = domain_ips.lock().unwrap().clone();
    found.sort();
    assert_eq!(found, vec!["203.0.113.7:9100".to_string(), "203.0.113.8:9200".to_string()], "names that resolve to loopback, unresolvable names and bad hosts are left out");
}
