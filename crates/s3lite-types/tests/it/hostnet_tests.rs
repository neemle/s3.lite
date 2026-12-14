//! The host helpers of the endpoint code: host:port splitting, local addresses, DNS lookups and the `--address` check.
use s3lite_logger::internal::logger;
use s3lite_types::reloc::hostnet::{
    LOCAL_IP4, LOCAL_IP6, LOCAL_LOOPBACKS, check_local_server_addr, get_host_ip, is_local_host, must_get_local_ip4,
    must_split_host_port,
};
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
fn hosts_resolve_to_their_addresses() {
    assert_eq!(get_host_ip("10.1.2.3").unwrap().to_slice(), vec!["10.1.2.3"]);
    assert!(get_host_ip("localhost").unwrap().to_slice().iter().any(|address| address == "127.0.0.1" || address == "::1"));
    assert!(get_host_ip("no-such-host.invalid").is_err());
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
