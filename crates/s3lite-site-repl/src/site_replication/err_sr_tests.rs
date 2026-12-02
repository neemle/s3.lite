//! The errors a site replication failure turns into, and the small conversions of a replicated bucket document.
use super::*;
use crate::admin_types;
use crate::{
    ERR_SITE_REPLICATION_BUCKET_CONFIG_ERROR, ERR_SITE_REPLICATION_BUCKET_META_ERROR,
    ERR_SITE_REPLICATION_IAM_CONFIG_MISMATCH, ERR_SITE_REPLICATION_IAM_ERROR,
    ERR_SITE_REPLICATION_SERVICE_ACCOUNT_ERROR,
};
use anyhow::anyhow;
use base64::Engine;
use s3lite_time::Timestamp;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

fn code_of(error: &anyhow::Error) -> crate::APIErrorCode {
    error.downcast_ref::<crate::SRError>().expect("a site replication error").code
}

#[test]
fn a_wrapped_site_replication_failure_keeps_its_cause_and_names_its_own_code() {
    let account = err_sr_service_account(anyhow!("the service account is gone"));
    assert_eq!(code_of(&account), ERR_SITE_REPLICATION_SERVICE_ACCOUNT_ERROR);
    assert_eq!(account.to_string(), "the service account is gone");

    let config = err_sr_bucket_config_error(anyhow!("the CORS document is broken"));
    assert_eq!(code_of(&config), ERR_SITE_REPLICATION_BUCKET_CONFIG_ERROR);
    assert_eq!(config.to_string(), "the CORS document is broken");

    let meta = err_sr_bucket_meta_error(anyhow!("no such bucket"));
    assert_eq!(code_of(&meta), ERR_SITE_REPLICATION_BUCKET_META_ERROR);
    assert_eq!(meta.to_string(), "no such bucket");

    let iam = err_sriam_error(anyhow!("the IAM store is down"));
    assert_eq!(code_of(&iam), ERR_SITE_REPLICATION_IAM_ERROR);
    assert_eq!(iam.to_string(), "the IAM store is down");
}

#[test]
fn two_peers_with_different_identity_settings_are_refused_by_naming_both_of_them() {
    let ldap = |enabled: bool, base: &str| admin_types::LDAPSettings { is_ldap_enabled: enabled, ldap_user_dn_search_base: base.to_string(), ..Default::default() };
    let one = admin_types::IDPSettings { ldap: ldap(true, "ou=people"), ..Default::default() };
    let other = admin_types::IDPSettings { ldap: ldap(false, ""), ..Default::default() };
    let error = err_sriam_config_mismatch("west", "east", one, other);
    assert_eq!(code_of(&error), ERR_SITE_REPLICATION_IAM_CONFIG_MISMATCH);
    let text = error.to_string();
    assert!(text.contains("west") && text.contains("east"), "both peers are named: {text}");
    assert!(text.contains("ou=people"), "the settings that differ are printed: {text}");
}

#[test]
fn an_iam_update_that_arrived_too_late_is_no_failure_for_the_replicating_peer() {
    assert!(iam_replication_result(anyhow::Error::new(s3lite_iam::IamRevisionError::StaleUpdate)).is_ok(), "a stale update is already applied");
    let failure = iam_replication_result(anyhow!("the IAM store is unreachable")).unwrap_err();
    assert_eq!(failure.to_string(), "the IAM store is unreachable", "any other failure reaches the peer as it was");
}

#[test]
fn a_peer_that_sent_no_document_decodes_to_no_bytes() {
    assert!(decode_peer_payload(None).unwrap().is_empty(), "no document at all is not an error");
    let encoded = base64::engine::general_purpose::STANDARD.encode("<Tagging/>");
    assert_eq!(decode_peer_payload(Some(&encoded)).unwrap(), b"<Tagging/>");
}

#[test]
fn the_object_lock_document_of_a_bucket_travels_on_its_own() {
    let document = "<ObjectLockConfiguration><Enabled/></ObjectLockConfiguration>";
    let item = new_sr_bucket_object_lock_meta("photos", Some(document.to_string()), at(20));
    assert_eq!(item.type_, admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG);
    assert_eq!((item.bucket.as_str(), item.updated_at), ("photos", at(20)));
    assert_eq!(sr_object_lock_payload(&item).as_deref(), Some(document));

    let without = new_sr_bucket_object_lock_meta("photos", None, at(20));
    assert_eq!(sr_object_lock_payload(&without), None, "neither a lock document nor tags");

    let tags = admin_types::SRBucketMeta { tags: Some("dGFncw==".to_string()), ..Default::default() };
    assert_eq!(sr_object_lock_payload(&tags).as_deref(), Some("dGFncw=="), "the tags stand in when no lock document came");
}