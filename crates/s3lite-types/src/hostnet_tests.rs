//! The host helpers of the endpoint code: host:port splitting, local addresses, DNS lookups and the `--address` check.
use crate::internal::logger;
use crate::reloc::hostnet::{
    LOCAL_IP4, LOCAL_IP6, LOCAL_LOOPBACKS, check_local_server_addr, get_host_ip, is_local_address,
    is_local_host, local_ips_or_fatal, must_get_local_i_ps, must_get_local_ip4,
    must_split_host_port,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_s3client::pkg::set::{StringSet, create_string_set};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

fn addresses(values: &[&str]) -> StringSet {
    create_string_set(values.iter().map(ToString::to_string).collect::<Vec<_>>())
}

/// Runs `body` with the process exit of the logger replaced by a recorder of the exit codes (a fatal error does not end the test).
fn recording_exits(body: impl FnOnce()) -> i32 {
    static LAST_EXIT_CODE: AtomicI32 = AtomicI32::new(0);
    static FATAL_TESTS: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _serial = FATAL_TESTS.lock();
    LAST_EXIT_CODE.store(0, Ordering::SeqCst);
    let previous = logger::EXIT_FUNC.read().clone();
    *logger::EXIT_FUNC.write() = Arc::new(|code| LAST_EXIT_CODE.store(code, Ordering::SeqCst));
    body();
    *logger::EXIT_FUNC.write() = previous;
    LAST_EXIT_CODE.load(Ordering::SeqCst)
}

#[test]
fn a_host_and_port_are_split_and_a_bad_one_is_fatal() {
    assert_eq!(must_split_host_port("127.0.0.1:9000"), ("127.0.0.1".to_string(), "9000".to_string()));
    assert_eq!(must_split_host_port(":9000"), (String::new(), "9000".to_string()));
    let mut result = (String::from("unset"), String::from("unset"));
    let exit_code = recording_exits(|| result = must_split_host_port("bad host:9000"));
    assert_eq!(exit_code, 1, "an address that does not parse stops the server");
    assert_eq!(result, (String::new(), String::new()));
}

#[test]
fn local_interface_addresses_are_listed_by_family() {
    let all = must_get_local_i_ps();
    assert!(all.iter().any(|address| address.is_loopback()), "{all:?}");
    assert!(LOCAL_LOOPBACKS.to_slice().contains(&"127.0.0.1".to_string()));
    assert!(LOCAL_IP4.to_slice().iter().all(|address| address.parse::<std::net::Ipv4Addr>().is_ok()));
    assert!(LOCAL_IP6.to_slice().iter().all(|address| address.parse::<std::net::Ipv6Addr>().is_ok()));
    assert_eq!(must_get_local_ip4().to_slice().len(), LOCAL_IP4.to_slice().len());
}

#[test]
fn a_failed_interface_listing_is_fatal() {
    let ips = vec!["10.0.0.1".parse().unwrap()];
    assert_eq!(local_ips_or_fatal(Ok(ips.clone())), ips);
    let mut listed: Vec<std::net::IpAddr> = vec![std::net::Ipv4Addr::LOCALHOST.into()];
    let exit_code = recording_exits(|| listed = local_ips_or_fatal(Err(std::io::Error::other("no interfaces"))));
    assert_eq!((exit_code, listed.len()), (1, 0));
}

#[test]
fn hosts_resolve_to_their_addresses() {
    assert_eq!(get_host_ip("10.1.2.3").unwrap().to_slice(), vec!["10.1.2.3"]);
    assert!(get_host_ip("localhost").unwrap().to_slice().iter().any(|address| address == "127.0.0.1" || address == "::1"));
    assert!(get_host_ip("no-such-host.invalid").is_err());
}

#[test]
fn an_address_is_local_when_it_is_one_of_the_interface_addresses() {
    let local4 = addresses(&["10.0.0.1", "127.0.0.1"]);
    let local6 = addresses(&["fe80::1"]);
    let local = |host: &[&str], port: &str, local_port: &str| is_local_address(addresses(host), &local4, &local6, port, local_port);
    assert!(local(&["10.0.0.1"], "", ""));
    assert!(local(&["10.0.0.1"], "9000", "9000"));
    assert!(!local(&["10.0.0.1"], "9001", "9000"), "another port is another server");
    assert!(!local(&["10.0.0.2"], "", ""));
    assert!(local(&["fe80::1"], "9000", "9000"));
    assert!(!local(&["fe80::2", "not an address"], "", ""));
    assert!(local(&["127.0.0.2"], "", ""), "any loopback address is the loopback of this machine");
    assert!(!is_local_address(addresses(&["127.0.0.2"]), &addresses(&["10.0.0.1"]), &local6, "", ""), "unless this machine has no 127.0.0.1");
}

#[test]
fn a_host_is_local_when_it_resolves_to_this_machine() {
    assert!(is_local_host("127.0.0.1", "9000", "9000").unwrap());
    assert!(!is_local_host("127.0.0.1", "9001", "9000").unwrap());
    assert!(is_local_host("localhost", "", "").unwrap());
    assert!(!is_local_host("203.0.113.7", "", "").unwrap());
    assert!(is_local_host("no-such-host.invalid", "", "").is_err());
}

#[test]
fn the_server_address_has_to_parse_and_to_be_this_server() {
    for accepted in [":9000", "0.0.0.0:9100", "[::]:9200", "127.0.0.1:9300", "localhost:9400"] {
        let host = check_local_server_addr(accepted).unwrap_or_else(|error| panic!("{accepted}: {error}"));
        assert_eq!(format!(":{}", host.port.string()), accepted[accepted.rfind(':').unwrap()..], "{accepted}");
    }
    assert_eq!(check_local_server_addr("bad host:9000").unwrap_err().to_string(), "invalid hostname");
    let foreign = check_local_server_addr("203.0.113.7:9000").unwrap_err().to_string();
    assert!(foreign.contains("host in server address should be this server"), "{foreign}");
    assert!(check_local_server_addr("no-such-host.invalid:9000").is_err());
}
