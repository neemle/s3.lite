use s3lite_types::reloc::iam::{
    LDAP_USERS_SYS_TYPE, REG_USER, SVC_USER, get_user_identity_path, new_policy_doc, new_user_identity,
};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::admin_types;
use s3lite_iam_store::internal::auth;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::IamError;
use super::admin_endpoints::service_credentials;

// What a write to an account record refuses, and what it leaves behind when the record it just
// wrote cannot be read back: the kind of an account comes from the stored credential, never from
// the key the caller asked for.

fn add_request(status: admin_types::AccountStatus) -> admin_types::AddOrUpdateUserReq {
    admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status,
        ..Default::default()
    }
}

#[tokio::test]
async fn a_service_account_in_the_cache_cannot_be_replaced_by_a_user_record() {
    let (storage, _) = local_objects();
    let account = service_credentials("svc-reader", "reader", "svc-reader", "", crate::keys::token_secret());
    storage.iam_cache.write().iam_users_map.insert("svc-reader".to_string(), new_user_identity(account));

    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let error = store.add_user(&ctx, "svc-reader", add_request(admin_types::ACCOUNT_ENABLED)).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed), "a service account is not a user record: {error:#}");
    assert!(store.rlock().iam_users_map["svc-reader"].credentials.is_service_account(), "the cached service account is untouched");
}

#[tokio::test]
async fn a_new_account_keeps_the_status_it_was_given() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    store.add_user(&ctx, "off-reader", add_request(admin_types::ACCOUNT_DISABLED)).await.unwrap();
    store.add_user(&ctx, "on-reader", add_request(admin_types::AccountStatus::from_static(auth::ACCOUNT_ON))).await.unwrap();

    let cache = store.rlock();
    assert_eq!(cache.iam_users_map["off-reader"].credentials.status, auth::ACCOUNT_OFF, "a status that is not enabled is stored off");
    assert_eq!(cache.iam_users_map["on-reader"].credentials.status, auth::ACCOUNT_ON, "the directory spelling of enabled enables the account");
}

#[tokio::test]
async fn loading_an_account_that_is_not_in_storage_is_not_an_error() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    store.load_user_by_access_key(&Ctx::background(), "nobody").await.unwrap();
    assert!(!store.rlock().iam_users_map.contains_key("nobody"), "an absent account leaves nothing behind");
}

#[tokio::test]
async fn refresh_user_groups_leaves_an_expired_service_account_alone() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("idle-svc", SVC_USER);
    let mut expired = service_credentials("idle-svc", "reader", "idle-svc", "", crate::keys::service_secret());
    expired.expiration = Timestamp::from_secs_nanos(1_000, 0);
    storage.save_iam_config(&ctx, &new_user_identity(expired.clone()), &path, Vec::new()).await.unwrap();
    let written = objects.record(&path).unwrap();

    let store = object_store_sys(storage);
    let refreshed = store.refresh_user_groups(&ctx, expired, vec!["auditors".to_string()]).await.unwrap();
    assert!(!refreshed, "an expired account is left as it is");
    assert_eq!(objects.record(&path).unwrap(), written, "and nothing was written for it");
}

#[tokio::test]
async fn a_policy_mapped_to_a_directory_account_is_still_in_use() {
    let (mut storage, _) = local_objects();
    storage.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "uid=reader,dc=example", user_type: REG_USER, is_group: false };
    store.policy_db_set(&ctx, key, "audit").await.unwrap();

    let error = store.delete_policy(&ctx, "audit", false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::PolicyInUse),
        "a directory account is not in the local map, and that must not free the policy");
}

#[tokio::test]
async fn deleting_a_policy_that_storage_no_longer_has_is_not_an_error() {
    let (storage, _) = local_objects();
    storage.iam_cache.write().iam_policy_docs_map.insert("audit".to_string(), new_policy_doc(audit_policy()));
    let store = object_store_sys(storage);
    store.delete_policy(&Ctx::background(), "audit", false).await.unwrap();
    assert!(s3lite_errkit::has(&store.get_policy_doc("audit").err().unwrap(), &IamError::NoSuchPolicy),
        "a document already gone from storage is deleted without an error, and its cached copy goes with it");
}