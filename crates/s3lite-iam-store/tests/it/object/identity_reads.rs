use s3lite_iam_store::{best_effort_iam_expiration, expire_iamsts_config, marshal_iam_any, with_iam_expiration_cleanup};
use s3lite_types::reloc::iam::{
    REG_USER, STS_USER, SVC_USER, UserIdentity, get_mapped_policy_path, get_user_identity_path, new_user_identity,
};
use crate::object::local_objects;
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::time::Duration;

// Records a peer or an older site left in the bucket: the loaders refuse what they cannot verify
// instead of handing out a half-read identity.

#[tokio::test]
async fn a_stored_identity_whose_token_cannot_be_verified_is_not_handed_out() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let mut credentials = auth::create_credentials("audit-token", crate::keys::token_secret()).unwrap();
    credentials.session_token = "not-a-verified-token".into();
    let path = get_user_identity_path("audit-token", STS_USER);
    objects.insert(&path, marshal_iam_any(&new_user_identity(credentials)).unwrap(), Timestamp::now());

    let (loaded, error) = store.load_user_identity(&ctx, "audit-token", STS_USER).await;
    assert!(s3lite_errkit::has(&error.unwrap_err(), &IamError::NoSuchUser), "the claims of the token cannot be read");
    assert!(loaded.credentials.access_key.is_empty(), "nothing half-read is handed to the caller");
    let mut again = UserIdentity::default();
    store.load_iam_config(&ctx, &mut again, &path).await.unwrap();
    assert!(!again.deleted, "the credential is refused for the moment, not deleted with it");
}

#[tokio::test]
async fn an_identity_of_a_parent_that_was_deleted_is_not_handed_out() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let parent = get_user_identity_path("reader", REG_USER);
    objects.insert(&parent, marshal_iam_any(&UserIdentity { version: 1, deleted: true, ..Default::default() }).unwrap(), Timestamp::now());

    let mut credentials = auth::create_credentials("audit-key", crate::keys::service_secret()).unwrap();
    credentials.parent_user = "reader".into();
    let child = get_user_identity_path("audit-key", SVC_USER);
    objects.insert(&child, marshal_iam_any(&new_user_identity(credentials)).unwrap(), Timestamp::now());

    let (loaded, error) = store.load_user_identity(&ctx, "audit-key", SVC_USER).await;
    assert!(s3lite_errkit::has(&error.unwrap_err(), &IamError::NoSuchUser), "the account it belongs to is gone");
    assert!(loaded.credentials.access_key.is_empty());
}

#[tokio::test]
async fn an_identity_issued_before_the_revocation_of_its_parent_is_not_handed_out() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let parent = get_user_identity_path("reader", REG_USER);
    objects.insert(&parent, marshal_iam_any(&UserIdentity { version: 1, revoked_before: Timestamp::from_secs_nanos(1_800_000_000, 0), ..Default::default() }).unwrap(), Timestamp::now());

    let mut credentials = auth::create_credentials("audit-key", crate::keys::service_secret()).unwrap();
    credentials.parent_user = "reader".into();
    let child = get_user_identity_path("audit-key", SVC_USER);
    objects.insert(&child, marshal_iam_any(&new_user_identity(credentials)).unwrap(), Timestamp::now());

    let (_, error) = store.load_user_identity(&ctx, "audit-key", SVC_USER).await;
    assert!(s3lite_errkit::has(&error.unwrap_err(), &IamError::NoSuchUser), "the key proves nothing about the revocation of its parent");
}

#[tokio::test]
async fn a_deleted_sts_record_that_has_not_expired_yet_is_only_reported_absent() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("audit-token", STS_USER);
    let record = UserIdentity { version: 1, deleted: true, expires_at: Timestamp::now() + Duration::from_secs(600), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&record).unwrap(), Timestamp::now());

    let (loaded, error) = store.load_user_identity(&ctx, "audit-token", STS_USER).await;
    assert!(s3lite_errkit::has(&error.unwrap_err(), &IamError::NoSuchUser));
    assert!(loaded.credentials.access_key.is_empty());
    let mut again = UserIdentity::default();
    store.load_iam_config(&ctx, &mut again, &path).await.unwrap();
    assert!(again.deleted, "a tombstone that still tracks a live expiry is kept for the peer that asks for it");
}

#[tokio::test]
async fn a_failed_reclamation_stops_the_optional_cleanup_of_the_same_load() {
    let (store, objects) = local_objects();
    let ctx = with_iam_expiration_cleanup(&Ctx::background());
    let path = get_user_identity_path("audit-token", STS_USER);
    let expired = UserIdentity { version: 1, deleted: true, expires_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() };
    objects.insert(&path, marshal_iam_any(&expired).unwrap(), Timestamp::now());

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    best_effort_iam_expiration(&store.auth, &ctx, &store, &path).await;

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    best_effort_iam_expiration(&store.auth, &ctx, &store, &path).await;
    let mut again = UserIdentity::default();
    let failure = store.load_iam_config(&Ctx::background(), &mut again, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk), "the armed read is still armed: the second cleanup never ran");
    store.load_iam_config(&Ctx::background(), &mut again, &path).await.unwrap();
    assert!(again.deleted, "the expired record was left intact by the failed cleanup");
}

#[tokio::test]
async fn a_canceled_load_does_not_reclaim_anything() {
    let (store, objects) = local_objects();
    let canceled = Ctx::background();
    canceled.cancel();
    let path = get_user_identity_path("audit-token", STS_USER);
    objects.insert(&path, marshal_iam_any(&UserIdentity { version: 1, deleted: true, ..Default::default() }).unwrap(), Timestamp::now());

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    best_effort_iam_expiration(&store.auth, &canceled, &store, &path).await;
    let mut again = UserIdentity::default();
    let failure = store.load_iam_config(&Ctx::background(), &mut again, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk), "the cleanup of a canceled load never reached storage");
}

#[tokio::test]
async fn an_sts_expiry_that_cannot_remove_the_token_mapping_reports_the_failure() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("audit-token", STS_USER);
    objects.insert(&path, marshal_iam_any(&UserIdentity { version: 7, ..Default::default() }).unwrap(), Timestamp::now());
    objects.fail_next_delete(&get_mapped_policy_path("audit-token", STS_USER, false), StorageError::FaultyDisk);

    let error = expire_iamsts_config(&ctx, &store, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "the mapping is removed first: without it the token must stay");
    let mut again = UserIdentity::default();
    store.load_iam_config(&ctx, &mut again, &path).await.unwrap();
    assert_eq!(again.version, 7, "the identity itself was not removed by the failed expiry");
}
