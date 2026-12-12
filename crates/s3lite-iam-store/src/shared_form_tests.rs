//! A live record on a volume that the original server reads too, and what is left as it is.
use super::shared_form;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{GroupInfo, MappedPolicy, UserIdentity};
use serde_json::{Value, json};
use std::any::Any;

fn stored<T: serde::Serialize + Any + Send + Sync>(record: &T) -> Value {
    let data = serde_json::to_vec(record).unwrap();
    serde_json::from_slice(&shared_form(record, data).unwrap()).unwrap()
}

fn keys(value: &Value) -> Vec<&str> {
    value.as_object().unwrap().keys().map(String::as_str).collect()
}

#[test]
fn a_user_without_a_token_has_the_keys_of_the_original() {
    let mut user = UserIdentity { version: 1, ..Default::default() };
    user.credentials.secret_key = "secret".to_string();

    let record = stored(&user);
    assert_eq!(keys(&record), ["version", "credentials", "updatedAt"]);
    assert!(record["credentials"].get("sessionToken").is_none());
    assert_eq!(record["credentials"]["secretKey"], "secret");
}

#[test]
fn the_claims_of_a_token_are_not_stored_beside_it() {
    let mut account = UserIdentity { version: 1, ..Default::default() };
    account.credentials.session_token = "token".to_string();
    account.credentials.claims = [("parent".to_string(), json!("alice"))].into_iter().collect();

    let record = stored(&account);
    assert_eq!(record["credentials"]["sessionToken"], "token");
    assert!(record["credentials"].get("claims").is_none());
}

#[test]
fn a_boundary_and_an_expiry_that_were_set_stay() {
    let user = UserIdentity { revoked_before: Timestamp::from_secs_nanos(10, 0), expires_at: Timestamp::from_secs_nanos(20, 0), ..Default::default() };

    let record = stored(&user);
    assert!(record.get("revokedBefore").is_some());
    assert!(record.get("expiresAt").is_some());
}

#[test]
fn a_group_loses_only_a_boundary_that_was_never_set() {
    let mut group = GroupInfo { version: 1, ..Default::default() };
    assert!(stored(&group).get("revokedBefore").is_none());

    group.revoked_before = Timestamp::from_secs_nanos(10, 0);
    assert!(stored(&group).get("revokedBefore").is_some());
}

#[test]
fn a_removal_and_a_record_of_another_kind_are_not_changed() {
    let removal = UserIdentity { deleted: true, ..Default::default() };
    let data = serde_json::to_vec(&removal).unwrap();
    assert_eq!(shared_form(&removal, data.clone()).unwrap(), data);

    let mapping = MappedPolicy::default();
    let data = serde_json::to_vec(&mapping).unwrap();
    assert_eq!(shared_form(&mapping, data.clone()).unwrap(), data);
}
