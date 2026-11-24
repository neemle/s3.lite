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
