use s3lite_types::reloc::iam::{
    REG_USER, SVC_USER, get_group_info_path, get_mapped_policy_path, get_user_identity_path, new_user_identity,
};
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::admin_types;
use s3lite_types::cmd::StorageError;
use super::admin_endpoints::{service_credentials, temporary_credentials};

// The parent-deletion notification drives four reloads. Each of them reports the
// reason it could not bring the cache up to date instead of pretending the
// parent is gone: a node that misses this keeps authorizing a deleted account.

#[tokio::test]
async fn deleting_a_parent_drops_only_the_cached_tokens_issued_for_it() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    {
        let mut cache = store.lock().await;
        cache.iam_sts_accounts_map.insert("boss-token".to_string(), new_user_identity(temporary_credentials(store.auth, "boss-token", "boss")));
        cache.iam_sts_accounts_map.insert("other-token".to_string(), new_user_identity(temporary_credentials(store.auth, "other-token", "someone-else")));
    }

    store.user_deletion_notification_handler(&ctx, "boss").await.unwrap();

    let cache = store.rlock();
    assert!(cache.iam_sts_accounts_map.contains_key("other-token"), "a token of another parent is not affected by this deletion");
    assert!(!cache.iam_sts_accounts_map.contains_key("boss-token"), "the cached token of the deleted parent must be revalidated against storage");
}

#[tokio::test]
async fn a_parent_deletion_that_cannot_read_the_parent_record_reports_the_failure() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    objects.fail_next_read(&get_user_identity_path("boss", REG_USER), StorageError::FaultyDisk);

    let error = store.user_deletion_notification_handler(&ctx, "boss").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "a failed read is not proof that the parent is gone: {error:#}");
}

#[tokio::test]
async fn a_parent_deletion_that_cannot_read_the_policy_mapping_reports_the_failure() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    objects.fail_next_read(&get_mapped_policy_path("boss", REG_USER, false), StorageError::FaultyDisk);

    let error = store.user_deletion_notification_handler(&ctx, "boss").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}

#[tokio::test]
async fn a_parent_deletion_that_cannot_reload_its_service_account_reports_the_failure() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_service_account(&ctx, service_credentials("svc-child", "boss", "boss-subject", "", crate::keys::service_secret())).await.unwrap();
    objects.fail_next_read(&get_user_identity_path("svc-child", SVC_USER), StorageError::FaultyDisk);

    let error = store.user_deletion_notification_handler(&ctx, "boss").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}

#[tokio::test]
async fn a_parent_deletion_that_cannot_reload_a_group_of_the_parent_reports_the_failure() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "unit-test-boss-secret".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default() };
    store.add_user(&ctx, "boss", request).await.unwrap();
    store.add_users_to_group(&ctx, "readers", vec!["boss".to_string()]).await.unwrap();
    objects.fail_next_read(&get_group_info_path("readers"), StorageError::FaultyDisk);

    let error = store.user_deletion_notification_handler(&ctx, "boss").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}
