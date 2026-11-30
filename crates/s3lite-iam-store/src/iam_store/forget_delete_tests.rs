use super::*;
use crate::iam_object_store::object_backend_tests::{local_objects, object_store_sys};
use crate::iam_store::stored_identity_key::StoredIdentityKey;
use s3lite_types::reloc::iam::{LDAP_USERS_SYS_TYPE, UNKNOWN_IAM_USER_TYPE};

// What a storage notification does to the cache when an account is gone, and how it resolves the
// mapping of a service account whose parent is not one of the local accounts.

fn directory_objects() -> IAMObjectStore {
    let (mut storage, _) = local_objects();
    storage.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    storage
}

#[tokio::test]
async fn a_deleted_account_of_a_directory_site_loses_its_mapping_without_the_group_tables() {
    let storage = directory_objects();
    {
        let mut cache = storage.iam_cache.write();
        cache.iam_users_map.insert("reader".to_string(), new_user_identity(auth::create_credentials("reader", "unit-test-reader-secret").unwrap()));
        cache.iam_sts_accounts_map.insert("report-token".to_string(), new_user_identity(auth::create_credentials("report-token", "unit-test-token-secret").unwrap()));
        cache.iam_users_map.insert("keeper".to_string(), new_user_identity(auth::create_credentials("keeper", "unit-test-keeper-secret").unwrap()));
        cache.iam_user_policy_map.insert("reader".to_string(), new_mapped_policy("audit"));
    }
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    store.user_notification_handler(&ctx, "reader", REG_USER).await.unwrap();
    store.user_notification_handler(&ctx, "report-token", STS_USER).await.unwrap();

    let cache = store.rlock();
    assert!(!cache.iam_users_map.contains_key("reader"), "the account the site no longer has is gone from the cache");
    assert!(!cache.iam_sts_accounts_map.contains_key("report-token"), "and so is the session");
    assert!(!cache.iam_user_policy_map.contains_key("reader"), "with the mapping that named it");
    assert!(cache.iam_users_map.contains_key("keeper"), "the other accounts of the site are kept");
}

#[tokio::test]
async fn the_service_account_of_a_virtual_parent_loads_the_mapping_of_that_parent() {
    let storage = directory_objects();
    let ctx = Ctx::background();
    let mut credentials = auth::create_credentials("audit-svc", "unit-test-svc-secret").unwrap();
    credentials.parent_user = "external-subject".to_string();
    storage.save_iam_config(&ctx, &new_user_identity(credentials), &get_user_identity_path("audit-svc", SVC_USER), Vec::new()).await.unwrap();
    storage.save_iam_config(&ctx, &new_mapped_policy("audit"), &get_mapped_policy_path("external-subject", STS_USER, false), Vec::new()).await.unwrap();

    let store = object_store_sys(storage);
    store.user_notification_handler(&ctx, "audit-svc", SVC_USER).await.unwrap();

    let cache = store.rlock();
    assert_eq!(cache.iam_users_map["audit-svc"].credentials.parent_user, "external-subject");
    assert_eq!(cache.iam_sts_policy_map.get("external-subject").unwrap().policies, "audit",
        "the parent is not a local account, so its mapping is the one of the session it issued");
}

// The store refuses to guess what an account kind it does not know means; the same defect is
// asserted end to end in s3lite-services (store_forged::a_user_type_the_store_does_not_know_is_a_defect_of_the_caller).
#[tokio::test]
#[should_panic(expected = "unknown user type")]
async fn an_account_kind_the_store_does_not_know_is_reported_as_a_defect_of_the_caller() {
    let store = object_store_sys(local_objects().0);
    let cache = store.rlock();
    let credentials = auth::create_credentials("reader", "unit-test-reader-secret").unwrap();
    let _ = store.load_policy_mapping_of_user(&Ctx::background(), &cache, StoredIdentityKey::new("reader", UNKNOWN_IAM_USER_TYPE), &credentials).await;
}

#[tokio::test]
async fn a_session_credential_is_refused_before_it_reaches_storage() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    let mut session = auth::create_credentials("report-token", "unit-test-token-secret").unwrap();
    session.session_token = "unit-test-session-token".to_string();
    session.expiration = Timestamp::now() + std::time::Duration::from_secs(900);
    session.parent_user = "reader".to_string();

    let error = store.set_temp_user(&ctx, "", session.clone(), "").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a credential needs a key to be stored under");
    let plain = auth::create_credentials("plain", "unit-test-plain-secret").unwrap();
    let error = store.set_temp_user(&ctx, "plain", plain, "").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a long-term key is not a session");
    let mut expired = session.clone();
    expired.expiration = Timestamp::from_secs_nanos(1_000, 0);
    let error = store.set_temp_user(&ctx, "report-token", expired, "").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a session that is already over is not stored");
    let mut orphan = session.clone();
    orphan.parent_user = String::new();
    let error = store.set_temp_user(&ctx, "report-token", orphan, "").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "and neither is one whose parent is unknown");

}