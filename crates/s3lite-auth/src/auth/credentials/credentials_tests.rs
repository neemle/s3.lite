use super::*;
use crate::auth::credentials::constants::ACCOUNT_ON;
use std::collections::HashMap;

// A credential of the shape the identity store keeps, with the parts a test does not care about left empty.
fn credential(access_key: &str, secret_key: &str, expiration: Timestamp) -> Credentials {
    Credentials { access_key: access_key.to_string(), secret_key: secret_key.to_string(), expiration, ..Default::default() }
}

#[test]
fn a_permanent_credential_is_written_as_the_pair_alone() {
    let cred = credential("minioadmin", "minioadmin", zero_time());
    assert_eq!(cred.string(), "minioadmin:minioadmin", "the zero expiry is not a session, so nothing else is written");
    let sentinel = credential("minioadmin", "minioadmin", time_sentinel());
    assert_eq!(sentinel.string(), "minioadmin:minioadmin", "the epoch sentinel is the other way of saying there is no expiry");
}

#[test]
fn a_session_token_and_a_real_expiry_each_get_their_own_line() {
    let mut cred = credential("minioadmin", "minioadmin", zero_time());
    cred.session_token = "header.payload.signal".to_string();
    assert_eq!(cred.string(), "minioadmin:minioadmin\nheader.payload.signal", "the token is the third field of the wire form");

    let expiry = Timestamp::now();
    let mut cred = credential("minioadmin", "minioadmin", expiry);
    cred.session_token = "header.payload.signal".to_string();
    assert_eq!(cred.string(), format!("minioadmin:minioadmin\nheader.payload.signal\n{expiry}"));
    assert_eq!(cred.to_string(), cred.string(), "Display is the same wire form");
}

#[test]
fn a_credential_without_a_real_expiry_never_expires() {
    assert!(!credential("minioadmin", "minioadmin", zero_time()).is_expired(), "a permanent credential has no expiry to pass");
    assert!(!credential("minioadmin", "minioadmin", time_sentinel()).is_expired(), "the sentinel means the same thing");
    let yesterday = Timestamp(chrono::Utc::now() - chrono::TimeDelta::days(1));
    assert!(credential("minioadmin", "minioadmin", yesterday).is_expired(), "an expiry behind us is expired");
    assert!(!credential("minioadmin", "minioadmin", Timestamp(chrono::Utc::now() + chrono::TimeDelta::seconds(3_600))).is_expired(), "an hour ahead is still valid");
}

#[test]
fn a_credential_is_temporary_only_when_a_signed_token_comes_with_an_expiry() {
    assert!(!credential("minioadmin", "minioadmin", Timestamp::now()).is_temp(), "an expiry without a token is not a session");
    let mut with_token = credential("minioadmin", "minioadmin", zero_time());
    with_token.session_token = "a.b.c".to_string();
    assert!(!with_token.is_temp(), "a token without an expiry is a permanent service account, not a session");
    let mut session = credential("minioadmin", "minioadmin", time_sentinel());
    session.session_token = "a.b.c".to_string();
    assert!(!session.is_temp(), "the sentinel is read as no expiry, so this is not a session either");
    let mut real = credential("minioadmin", "minioadmin", Timestamp::now());
    real.session_token = "a.b.c".to_string();
    assert!(real.is_temp());
}

#[test]
fn a_service_account_is_a_credential_under_a_parent_that_carries_its_own_policy_claim() {
    let mut sa = credential("svc", "secretkey", zero_time());
    sa.parent_user = "root".to_string();
    sa.claims.insert(IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::Value::from(""));
    assert!(sa.is_service_account(), "the parent plus the policy claim is what makes it a service account");

    let mut parent_only = credential("svc", "secretkey", zero_time());
    parent_only.parent_user = "root".to_string();
    assert!(!parent_only.is_service_account(), "a user under a parent is not yet a service account");

    let mut claim_only = credential("svc", "secretkey", zero_time());
    claim_only.claims.insert(IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::Value::from(""));
    assert!(!claim_only.is_service_account(), "a policy claim without a parent is not a service account");
}

#[test]
fn an_implied_policy_is_the_one_marker_a_service_account_policy_can_carry() {
    let mut sa = credential("svc", "secretkey", zero_time());
    sa.parent_user = "root".to_string();
    sa.claims.insert(IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::Value::from("inherited-policy"));
    assert!(sa.is_implied_policy(), "the inherited marker means the policy of the parent is what applies");

    sa.claims.insert(IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::Value::from(r#"{"Version":"2012-10-17"}"#));
    assert!(!sa.is_implied_policy(), "an inline policy is not implied by the parent");

    let plain = credential("minioadmin", "minioadmin", zero_time());
    assert!(!plain.is_implied_policy(), "an account of its own has no parent to inherit from");
}

#[test]
fn a_credential_is_valid_when_it_is_enabled_enough_and_not_expired() {
    assert!(credential("minioadmin", "minioadmin", zero_time()).is_valid(), "only an explicit off status disables an account, so a record with no status is still usable");
    let mut off = credential("minioadmin", "minioadmin", zero_time());
    off.status = ACCOUNT_OFF.to_string();
    assert!(!off.is_valid(), "a disabled account is refused whatever its keys are");

    let mut enabled = credential("minioadmin", "minioadmin", zero_time());
    enabled.status = ACCOUNT_ON.to_string();
    assert!(enabled.is_valid());

    let mut short = credential("ab", "minioadmin", zero_time());
    short.status = ACCOUNT_ON.to_string();
    assert!(!short.is_valid(), "an access key below the minimum length cannot be valid");

    let mut expired = credential("minioadmin", "minioadmin", Timestamp(chrono::Utc::now() - chrono::TimeDelta::days(1)));
    expired.status = ACCOUNT_ON.to_string();
    assert!(!expired.is_valid(), "an expired session is refused even with the right keys and status");
}

#[test]
fn two_credentials_are_equal_only_when_the_other_one_is_usable() {
    let mut a = credential("minioadmin", "minioadmin", zero_time());
    a.status = ACCOUNT_ON.to_string();
    let mut b = a.clone();
    assert!(a.equal(&b), "the same account read twice is the same credential");

    b.secret_key = "othersecret".to_string();
    assert!(!a.equal(&b), "a different secret is a different credential");

    b = a.clone();
    b.session_token = "a.b.c".to_string();
    assert!(!a.equal(&b), "a session token that appeared changed the credential");

    let mut invalid = a.clone();
    invalid.status = ACCOUNT_OFF.to_string();
    assert!(!a.equal(&invalid), "a credential that is not valid is never equal to anything, so it cannot be cached as one");
}

#[test]
fn the_json_of_a_credential_leaves_out_everything_it_does_not_have() {
    let empty = Credentials::default();
    assert_eq!(serde_json::to_string(&empty).unwrap(), r#"{"sessionToken":"","expiration":"0001-01-01T00:00:00Z"}"#, "only the session token and the expiry are always written; a record with no keys writes nothing else");

    let mut full = credential("minioadmin", "minioadmin", zero_time());
    full.session_token = "a.b.c".to_string();
    full.status = ACCOUNT_ON.to_string();
    full.parent_user = "root".to_string();
    full.groups = vec!["admins".to_string()];
    full.claims.insert(IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::Value::from("inherited-policy"));
    full.name = "svc".to_string();
    full.description = "a service account".to_string();
    full.comment = "old note".to_string();
    let written = serde_json::to_string(&full).unwrap();
    for key in ["accessKey", "secretKey", "sessionToken", "expiration", "status", "parentUser", "groups", "claims", "name", "description", "comment"] {
        assert!(written.contains(&format!("\"{key}\"")), "{key} is written once it holds something: {written}");
    }

    let read: Credentials = serde_json::from_str(r#"{"accessKey":"minioadmin","secretKey":"minioadmin","comment":"old note"}"#).unwrap();
    assert_eq!(read.access_key, "minioadmin");
    assert_eq!(read.expiration, zero_time(), "a stored credential without an expiry reads as the Go zero time");
    assert_eq!(read.comment, "old note");
    assert_eq!(read.groups, Vec::<String>::new());
    assert_eq!(read.claims, HashMap::new());
}

#[test]
fn the_two_keys_of_a_credential_are_checked_in_order() {
    let with_a_short_secret = credential("minioadmin", "abc", zero_time());
    assert!(!with_a_short_secret.is_valid(), "an access key that is fine does not excuse a secret key that is too short");

    let a = credential("minioadmin", "minioadmin", zero_time());
    let other_account = credential("otheraccount", "minioadmin", zero_time());
    assert!(!a.equal(&other_account), "a different account is a different credential, whatever its keys are");
    assert!(!other_account.equal(&a), "and the same the other way round");
}
