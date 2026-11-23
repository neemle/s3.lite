//! The report of a node to its peers at start-up: what it leaves out, the checksum of its binary and what it says while it waits.
use anyhow::anyhow;
use crate::cmd::bootstrap_peer_server::{
    ServerSystemConfig, VerificationFindings, binary_checksum_of, declared_checksum_of,
    get_server_system_cfg, waiting_messages,
};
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
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

#[test]
fn a_variable_that_may_differ_between_the_nodes_is_left_out_of_the_report() {
    let _environment = crate::pkg::env::lock_set_env();
    // SAFETY: the names are only read by the reports of the tests of this module and of bootstrap_config, which set the same value.
    unsafe { std::env::set_var("S3LITE_OPTS", "private") };
    unsafe { std::env::set_var("S3LITE_KE_BOOT_PROBE", "probe") };
    let report = get_server_system_cfg(&EndpointServerPools::default(), &SysDirs::standard(), MetaPrefix::Upstream);
    assert!(!report.srv_env.keys().any(|name| name.ends_with("_OPTS")), "{:?}", report.srv_env.keys());
    assert!(report.srv_env.keys().any(|name| name.ends_with("KE_BOOT_PROBE")), "a variable that is compared is reported");
}

#[test]
fn the_checksum_of_a_file_is_its_md5_and_a_file_that_cannot_be_read_has_32_zeros() {
    let directory = std::env::temp_dir().join(format!("s3lite-checksum-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("binary");
    std::fs::write(&file, b"abc").unwrap();
    assert_eq!(binary_checksum_of(&file), "900150983cd24fb0d6963f7d28e17f72");
    let zeros = "0".repeat(32);
    assert_eq!(binary_checksum_of(&directory.join("missing")), zeros, "a file that is not there");
    assert_eq!(binary_checksum_of(&directory), zeros, "a directory is opened but cannot be read");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_declared_checksum_is_32_hex_digits_in_lower_case() {
    assert_eq!(declared_checksum_of(" 0123456789ABCDEF0123456789abcdef ").as_deref(), Some("0123456789abcdef0123456789abcdef"));
    for unusable in ["", "  ", "short", "0123456789abcdef0123456789abcde", "0123456789abcdef0123456789abcdeg", "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"] {
        assert_eq!(declared_checksum_of(unusable), None, "{unusable:?}");
    }
}

#[test]
fn a_node_that_waits_says_how_many_peers_it_needs_and_what_it_found() {
    let mut findings = VerificationFindings { online_servers: 0, offline_endpoints: Vec::new(), incorrect_configs: Vec::new() };
    assert_eq!(waiting_messages(2, &findings), ["Waiting for at least 2 remote servers with valid configuration to be online"]);
    findings.offline_endpoints.push(anyhow::anyhow!("a:9000 is unreachable"));
    findings.incorrect_configs.push(anyhow::anyhow!("b:9000 has incorrect configuration"));
    let messages = waiting_messages(2, &findings);
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1], "Following servers are currently offline or unreachable [a:9000 is unreachable]");
    assert_eq!(messages[2], "Following servers have mismatching configuration [b:9000 has incorrect configuration]");
    findings.offline_endpoints.clear();
    assert_eq!(waiting_messages(2, &findings).len(), 2, "only the mismatch is added");
}

#[test]
fn a_report_that_is_cut_short_is_refused_wherever_it_is_cut() {
    for (cut, what) in [
        (&b"\x81"[..], "a field without its name"),
        (&b"\x81\xa8Cmd"[..], "a field name that is cut"),
        (&b"\x81\xa7Unknown"[..], "an unknown field without its value"),
        (&b"\x81\xa8CmdLines\x91\x01"[..], "a command line that is no string"),
        (&b"\x81\xa8MinioEnv\x01"[..], "an environment that is no map"),
        (&b"\x81\xa8MinioEnv\x81"[..], "an environment name that is missing"),
        (&b"\x81\xa8MinioEnv\x81\xa3ab"[..], "an environment name that is cut"),
    ] {
        assert!(ServerSystemConfig::default().unmarshal_msg(cut).is_err(), "{what}");
    }
}

#[test]
fn the_environment_names_two_reports_share_are_compared_by_value() {
    let report = |entries: &[(&str, &str)]| ServerSystemConfig { srv_env: entries.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect(), checksum: "abc".to_string(), ..Default::default() };
    let refused = report(&[("S3LITE_A", "h1"), ("S3LITE_B", "h2")]).diff(&report(&[("S3LITE_A", "h1"), ("S3LITE_B", "other")])).expect_err("a value differs");
    assert_eq!(refused.to_string(), "Expected environment names and values across all servers to be same: Mismatching environment values: [S3LITE_B].");
}
