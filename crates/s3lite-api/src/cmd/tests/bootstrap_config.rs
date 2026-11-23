//! The configuration a node reports to its peers at start-up and the comparison of two reports.
use crate::cmd::bootstrap_peer_server::{
    BOOTSTRAP_GO_CHECKSUM_ENV, BootstrapRESTServer, SKIP_ENVS, ServerSystemConfig,
    declared_binary_checksum, get_binary_checksum, get_server_system_cfg,
};
use crate::cmd::peer_rest_server::reply;
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{AppState, runtime};
use s3lite_types::cmd::endpoint::EndpointServerPools;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::sysdirs::{LEGACY_SYS_DIR, SysDirs};
use s3lite_kernel::pkg::envname;
use std::collections::HashMap;

fn report() -> ServerSystemConfig {
    ServerSystemConfig {
        n_endpoints: 2,
        cmd_lines: vec!["http://a/d1".to_string(), "http://a/d2".to_string()],
        srv_env: HashMap::from([("S3LITE_REGION".to_string(), "h1".to_string())]),
        checksum: "abc".to_string(),
    }
}

fn mismatch_with(change: impl FnOnce(&mut ServerSystemConfig)) -> String {
    let mut other = report();
    change(&mut other);
    report().diff(&other).expect_err("the reports differ").to_string()
}

#[test]
fn equal_reports_do_not_differ() {
    report().diff(&report()).unwrap();
}

#[test]
fn the_first_difference_is_named() {
    assert_eq!(mismatch_with(|other| other.checksum = "xyz".to_string()), "Expected s3.lite binary checksum: abc, seen: xyz");
    assert_eq!(mismatch_with(|other| other.n_endpoints = 4), "Expected number of endpoints 2, seen 4");
    assert_eq!(mismatch_with(|other| other.cmd_lines[1] = "http://b/d2".to_string()), "Expected command line argument http://a/d2, seen http://b/d2");
}

#[test]
fn a_peer_with_fewer_command_lines_than_endpoints_is_a_mismatch_not_a_panic() {
    assert_eq!(mismatch_with(|other| other.cmd_lines.truncate(1)), "Expected command line argument http://a/d2, seen ");
}

#[test]
fn environment_differences_are_listed_by_kind() {
    let message = mismatch_with(|other| {
        other.srv_env.insert("S3LITE_REGION".to_string(), "h2".to_string());
        other.srv_env.insert("S3LITE_EXTRA".to_string(), "h3".to_string());
    });
    assert_eq!(message, "Expected environment names and values across all servers to be same: Mismatching environment values: [S3LITE_REGION]. Extra environment values: [S3LITE_EXTRA].");
    let message = mismatch_with(|other| other.srv_env.clear());
    assert_eq!(message, "Expected environment names and values across all servers to be same: Missing environment values: [S3LITE_REGION].");
}

#[test]
fn the_report_of_a_node_carries_its_endpoints_and_its_environment() {
    // SAFETY: the name is private to this test; nothing else in the process reads it.
    unsafe { std::env::set_var("S3LITE_KE_BOOT_PROBE", "probe") };
    let report = get_server_system_cfg(&EndpointServerPools::default(), &SysDirs::new(LEGACY_SYS_DIR).unwrap(), MetaPrefix::Upstream);
    assert_eq!(report.n_endpoints, 0);
    assert!(report.cmd_lines.is_empty());
    assert!(report.srv_env.contains_key(&envname::wire_name("S3LITE_KE_BOOT_PROBE")), "{:?}", report.srv_env.keys());
    assert!(!report.srv_env.values().any(|value| value == "probe"), "values travel hashed");
    assert!(!report.srv_env.contains_key("S3LITE_SYS_DIR") && !report.srv_env.contains_key("S3LITE_INTERNAL_META_PREFIX"), "the upstream settings are not reported");
}

#[test]
fn settings_that_differ_from_upstream_travel_with_the_report() {
    let report = get_server_system_cfg(&EndpointServerPools::default(), &SysDirs::standard(), MetaPrefix::S3lite);
    assert!(report.srv_env.contains_key("S3LITE_SYS_DIR"));
    assert!(report.srv_env.contains_key("S3LITE_INTERNAL_META_PREFIX"));
}

#[test]
fn the_variables_that_may_differ_between_nodes_are_not_compared() {
    for name in ["S3LITE_ROOT_USER", "S3LITE_ROOT_PASSWORD", "S3LITE_OPTS", BOOTSTRAP_GO_CHECKSUM_ENV] {
        assert!(SKIP_ENVS.contains(name), "{name}");
    }
}

#[test]
fn a_declared_checksum_is_reported_in_lower_case_and_a_bad_one_is_ignored() {
    // SAFETY: the process runs these checks in one test: nothing else reads the variable.
    unsafe { std::env::remove_var(BOOTSTRAP_GO_CHECKSUM_ENV) };
    assert_eq!(declared_binary_checksum(), None);
    unsafe { std::env::set_var(BOOTSTRAP_GO_CHECKSUM_ENV, "  ") };
    assert_eq!(declared_binary_checksum(), None);
    unsafe { std::env::set_var(BOOTSTRAP_GO_CHECKSUM_ENV, "not-a-checksum") };
    assert_eq!(declared_binary_checksum(), None);
    unsafe { std::env::set_var(BOOTSTRAP_GO_CHECKSUM_ENV, "0123456789ABCDEF0123456789abcdef") };
    assert_eq!(declared_binary_checksum().as_deref(), Some("0123456789abcdef0123456789abcdef"));
    unsafe { std::env::remove_var(BOOTSTRAP_GO_CHECKSUM_ENV) };
}

#[test]
fn the_checksum_of_the_running_binary_is_32_hex_digits() {
    let checksum = get_binary_checksum();
    assert_eq!(checksum.len(), 32);
    assert!(checksum.bytes().all(|digit| digit.is_ascii_hexdigit()));
    assert_ne!(checksum, "0".repeat(32), "the executable can be read");
}

#[tokio::test]
async fn the_verify_handler_answers_the_report_of_its_node() {
    let runtime = Box::leak(Box::new(AppState::new())).host_ports();
    let (reply, error) = (BootstrapRESTServer { rt: runtime }).verify_handler(&mut crate::internal::grid::new_mss());
    assert!(error.is_none());
    assert_eq!(reply.n_endpoints, 0);
}

#[test]
fn the_report_of_a_node_travels_as_a_msgp_map_in_the_field_order_of_the_original() {
    use crate::cmd::ServerSystemConfig;
    let report = ServerSystemConfig { n_endpoints: 4, cmd_lines: vec!["http://n{1...4}/d".to_string(), "second".to_string()], srv_env: std::collections::HashMap::from([("S3LITE_X".to_string(), "1".to_string())]), checksum: "abc".to_string() };
    let bytes = report.marshal_msg(Vec::new()).unwrap();
    assert_eq!(bytes[0], 0x84, "a map of four fields");
    assert_eq!(&bytes[1..12], b"\xaaNEndpoints", "the first field is the count of endpoints");
    let mut back = ServerSystemConfig::default();
    let rest = back.unmarshal_msg(&bytes).unwrap();
    assert!(rest.is_empty());
    assert_eq!((back.n_endpoints, back.cmd_lines, back.srv_env, back.checksum), (4, report.cmd_lines, report.srv_env, report.checksum));
}

#[test]
fn a_report_with_an_unknown_field_is_read_and_a_cut_report_is_refused() {
    use crate::cmd::ServerSystemConfig;
    let mut bytes = vec![0x82];
    bytes.extend_from_slice(b"\xa7Unknown\x01");
    bytes.extend_from_slice(b"\xa8Checksum\xa3abc");
    let mut report = ServerSystemConfig::default();
    assert!(report.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(report.checksum, "abc");
    for cut in [&b""[..], &b"\x81\xaaNEndpoints"[..], &b"\x81\xa8CmdLines\x91"[..], &b"\x81\xa8MinioEnv\x81\xa1a"[..], &b"\x81\xa8Checksum"[..]] {
        assert!(ServerSystemConfig::default().unmarshal_msg(cut).is_err(), "{cut:?}");
    }
}
