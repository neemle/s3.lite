use super::*;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;

// What the optional reclamation of an expired session does when storage refuses it.

async fn expired_session_store() -> (IAMObjectStore, Arc<fixture::MemoryObjects>, String) {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("expired-session", STS_USER);
    let mut credentials = crate::internal::auth::create_credentials("expired-session", "unit-test-session-secret").unwrap();
    credentials.expiration = Timestamp::now() - std::time::Duration::from_secs(60);
    storage.save_iam_config(&ctx, &new_user_identity(credentials), &path, Vec::new()).await.unwrap();
    storage.save_iam_config(&ctx, &new_mapped_policy("audit"), &get_mapped_policy_path("expired-session", STS_USER, false), Vec::new()).await.unwrap();
    (storage, objects, path)
}

#[tokio::test]
async fn an_absent_sts_mapping_is_tolerated_and_the_expired_record_is_still_removed() {
    let (storage, _, path) = expired_session_store().await;
    let ctx = Ctx::background();
    storage.delete_iam_config(&ctx, &get_mapped_policy_path("expired-session", STS_USER, false)).await.unwrap();

    expire_iamsts_config(&ctx, &storage, &path).await.unwrap();

    let (_, loaded) = storage.load_user_identity(&ctx, "expired-session", STS_USER).await;
    assert!(s3lite_errkit::has(&loaded.unwrap_err(), &IamError::NoSuchUser), "the record is gone");
}

#[tokio::test]
async fn a_sts_mapping_delete_that_fails_for_another_reason_is_reported() {
    let (storage, objects, path) = expired_session_store().await;
    let ctx = Ctx::background();
    objects.fail_next_delete(&get_mapped_policy_path("expired-session", STS_USER, false), StorageError::FaultyDisk);

    let error = expire_iamsts_config(&ctx, &storage, &path).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}

#[tokio::test]
async fn a_failed_expiration_stops_the_reclamation_of_the_rest_of_the_scan() {
    let (storage, objects, path) = expired_session_store().await;
    let ctx = with_iam_expiration_cleanup(&Ctx::background());
    objects.fail_next_delete(&get_mapped_policy_path("expired-session", STS_USER, false), StorageError::FaultyDisk);

    best_effort_iam_expiration(&storage.auth, &ctx, &storage, &path).await;

    let state = ctx.value::<Arc<IamExpirationCleanupState>>().expect("the scan carries its cleanup state");
    assert!(state.failed.load(Ordering::SeqCst), "a failed expiration stops reclaiming the rest of the scan");
}

#[tokio::test]
async fn a_failed_expiration_outside_a_scan_leaves_the_record_for_the_next_one() {
    let (storage, objects, path) = expired_session_store().await;
    let ctx = Ctx::background();
    objects.fail_next_delete(&get_mapped_policy_path("expired-session", STS_USER, false), StorageError::FaultyDisk);

    best_effort_iam_expiration(&storage.auth, &ctx, &storage, &path).await;

    let mut stored = UserIdentity::default();
    storage.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert!(!stored.deleted, "a load without a scan state keeps the expired record instead of failing anything");
}

// A tombstone written by a revocation carries no expiry date: nothing here may
// reclaim it, so the record a peer still asks for stays where it is.
#[tokio::test]
async fn a_deleted_sts_tombstone_without_an_expiry_date_is_left_where_it_is() {
    let (store, objects) = local_objects();
    let ctx = with_iam_expiration_cleanup(&Ctx::background());
    let path = get_user_identity_path("revoked-token", STS_USER);
    objects.insert(&path, marshal_iam_any(&UserIdentity { version: 1, deleted: true, ..Default::default() }).unwrap(), Timestamp::now());

    let (loaded, error) = store.load_user_identity(&ctx, "revoked-token", STS_USER).await;
    assert!(s3lite_errkit::has(&error.unwrap_err(), &IamError::NoSuchUser));
    assert!(loaded.credentials.access_key.is_empty());

    let mut again = UserIdentity::default();
    store.load_iam_config(&Ctx::background(), &mut again, &path).await.unwrap();
    assert!(again.deleted, "a revoked token has no expiry to reclaim: its tombstone is kept");
}
