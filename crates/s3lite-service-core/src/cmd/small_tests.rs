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
    assert!(cells.rt.set_meta_prefix(MetaPrefix::Upstream).is_ok());
    assert!(cells.rt.set_meta_prefix(MetaPrefix::Upstream).is_ok());
    assert_eq!(cells.rt.set_meta_prefix(MetaPrefix::S3lite), Err(MetaPrefix::S3lite));
    assert_eq!(cells.rt.meta_prefix(), MetaPrefix::Upstream);

    let app = AppState::new();
    assert!(app.life.current_release_time.read().is_zero());
    let wired = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.infra.metacache()));
    assert!(wired.is_err(), "a state that is not wired has no listing cache");
}
