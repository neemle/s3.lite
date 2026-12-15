//! Service account requests that are refused, secrets that a tier copy must not carry and members of a stored tier
//! configuration that are none of its sections.
use chrono::TimeZone;
use s3lite_admin_types::{AZURE, AddServiceAccountReq, TierAzure, TierConfig, UpdateServiceAccountReq};
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

fn past() -> Timestamp {
    Timestamp(chrono::Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).unwrap())
}

#[test]
fn a_service_account_name_starts_with_a_letter() {
    for name in ["1service", "-service", "_service"] {
        let request = AddServiceAccountReq { name: name.into(), ..Default::default() };
        let error = request.ensure_valid().unwrap_err().to_string();
        assert_eq!(error, "name must start with an ASCII letter", "{name}");
    }
}

#[test]
fn a_service_account_cannot_expire_in_the_past() {
    let added = AddServiceAccountReq { expiration: Some(past()), ..Default::default() };
    assert_eq!(added.ensure_valid().unwrap_err().to_string(), "the expiration time should be in the future");
    let updated = UpdateServiceAccountReq { new_expiration: Some(past()), ..Default::default() };
    assert_eq!(updated.ensure_valid().unwrap_err().to_string(), "the expiration time should be in the future");
}

#[test]
fn an_unset_expiration_time_is_no_past_one() {
    for unset in [Timestamp::default(), Timestamp::epoch()] {
        let request = AddServiceAccountReq { expiration: Some(unset), ..Default::default() };
        request.ensure_valid().expect("no expiry");
    }
}

#[test]
fn a_tier_copy_hides_the_secret_of_the_service_principal() {
    let mut azure = TierAzure::default();
    azure.sp_auth.client_secret = "synthetic-secret".into();
    let config = TierConfig { type_: AZURE, azure: Some(azure), ..Default::default() };
    let copy = config.duplicate().azure.expect("the section of the type");
    assert_eq!(copy.sp_auth.client_secret, "REDACTED");
}

#[test]
fn an_unknown_member_of_a_stored_tier_that_is_no_section_is_skipped() {
    let mut stored = msgp::append_map_header(Vec::new(), 2);
    stored = msgp::append_string(stored, "Zz");
    stored = msgp::append_int(stored, 1);
    stored = msgp::append_string(stored, "Name");
    stored = msgp::append_string(stored, "cold");
    let mut config = TierConfig::default();
    let rest = config.unmarshal_msg(&stored).expect("a later member");
    assert!(rest.is_empty());
    assert_eq!(config.name, "cold");
    assert!(config.srv.is_none());
}
