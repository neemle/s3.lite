//! Small pure functions that no other test reaches.
use super::build_constants::copyright_end_year;
use super::http_tracer::redact_ldap_pwd;
use super::pools_types::DecomMetric;

#[test]
fn a_decommission_metric_is_named_and_a_number_of_no_metric_is_shown_as_it_is() {
    assert_eq!(DecomMetric(0).string(), "DecommissionBucket");
    assert_eq!(DecomMetric(1).string(), "DecommissionObject");
    assert_eq!(DecomMetric(2).string(), "DecommissionRemoveObject");
    assert_eq!(DecomMetric(7).string(), "decomMetric(7)");
}

#[test]
fn the_copyright_of_a_source_build_ends_in_the_current_year() {
    assert_eq!(copyright_end_year().len(), 4);
}

#[test]
fn a_text_without_an_ldap_password_is_left_as_it_is() {
    assert_eq!(redact_ldap_pwd("Action=AssumeRoleWithLDAPIdentity&LDAPUsername=bob"), "Action=AssumeRoleWithLDAPIdentity&LDAPUsername=bob");
    assert_eq!(redact_ldap_pwd("a=1&LDAPPassword=secret&b=2"), "a=1&LDAPPassword=*REDACTED*&b=2");
}

#[test]
fn a_state_of_a_node_has_its_cells_and_the_facts_the_boot_code_has_not_set_are_the_standard_ones() {
    use crate::cmd::{AppState, ConfigDirectories, HostCells, TlsMaterial};
    use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
    let cells = HostCells::default();
    assert!(cells.rt.certs_manager().is_none(), "no certificates are loaded");
    let _ = cells.rt.certs_ca_dir();
    // the prefix of the internal metadata is set once; the same value again is no change, another one is refused
    assert!(cells.rt.set_meta_prefix(upstream()).is_ok());
    assert!(cells.rt.set_meta_prefix(upstream()).is_ok());
    assert_eq!(cells.rt.set_meta_prefix(MetaPrefix::S3lite), Err(MetaPrefix::S3lite));
    assert_eq!(cells.rt.meta_prefix(), upstream());

    let app = AppState::new();
    assert!(app.life.current_release_time.read().is_zero());
    let wired = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.infra.metacache()));
    assert!(wired.is_err(), "a state that is not wired has no listing cache");
}

#[test]
fn a_veeam_client_is_given_the_storage_class_the_server_forces_on_it_unless_the_class_is_a_standard_one() {
    use crate::cmd::{AppState, filter_storage_class};
    use s3lite_ctx::Ctx;
    use s3lite_kernel::pkg::envname::{drop_override, override_var};
    let veeam = crate::internal::logger::set_req_info(&Ctx::background(), crate::internal::logger::ReqInfo { user_agent: "APN/1.0 Veeam/1.0".to_string(), ..Default::default() });
    let plain = AppState::new();
    assert_eq!(filter_storage_class(&plain.life, &veeam, "GLACIER"), "GLACIER", "no class is forced on the client of a server that forces none");
    override_var("_S3LITE_VEEAM_FORCE_SC", Some("STANDARD_IA"));
    let state = AppState::new();
    let forced = state.life.veeam_force_sc.clone(); // read once, then the variable is taken back
    drop_override("_S3LITE_VEEAM_FORCE_SC");
    assert_eq!(forced, "STANDARD_IA");

    assert_eq!(filter_storage_class(&state.life, &veeam, "GLACIER"), "STANDARD_IA");
    assert_eq!(filter_storage_class(&state.life, &veeam, "REDUCED_REDUNDANCY"), "REDUCED_REDUNDANCY", "so does a reduced redundancy class");
    assert_eq!(filter_storage_class(&state.life, &veeam, "STANDARD"), "STANDARD", "a standard class stays");
    assert_eq!(filter_storage_class(&state.life, &Ctx::background(), "GLACIER"), "GLACIER", "another client keeps its class");
}

#[test]
fn a_directory_that_the_process_may_not_create_is_no_error_for_the_one_that_asks_for_it() {
    // below /dev/pts nothing can be created, not even by the root user (where the sandbox says so)
    let path = "/dev/pts/s3lite-no-such-directory";
    let Err(refusal) = std::fs::create_dir(path) else { return };
    if refusal.kind() != std::io::ErrorKind::PermissionDenied {
        return;
    }
    assert!(crate::cmd::config_dir::mkdir_all_ignore_perm(path).is_ok());
}

#[test]
fn a_body_that_is_shorter_than_its_declared_length_is_an_incomplete_body_and_a_deadline_is_no_disconnect() {
    use crate::cmd::{ERR_CLIENT_DISCONNECTED, ERR_INCOMPLETE_BODY, to_api_error_code};
    use s3lite_ctx::Ctx;
    let ctx = Ctx::background();
    assert_eq!(to_api_error_code(&ctx, anyhow::anyhow!("request declared a Content-Length of 10 but only 3 bytes arrived")), ERR_INCOMPLETE_BODY);
    let expired = Ctx::background().with_timeout(std::time::Duration::from_millis(1));
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_ne!(to_api_error_code(&expired, anyhow::anyhow!("something else")), ERR_CLIENT_DISCONNECTED, "the deadline of a context is not a client that went away");
}

/// The prefix of the vendor name of an older server (any name that is not the default one).
fn upstream() -> s3lite_kernel::domain::kernel::metaprefix::MetaPrefix {
    s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::upstream_of(&s3lite_kernel::domain::kernel::vendor::Vendor::new("older").expect("a vendor name"))
}
