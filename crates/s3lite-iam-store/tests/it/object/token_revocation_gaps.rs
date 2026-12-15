use s3lite_iam_store::{admin_types, with_iam_replication_time};
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::iam::{STS_USER, UserIdentity, get_user_identity_path, new_user_identity};
use super::admin_endpoints::temporary_credentials;

// Token revocation over the object backend: what a revocation does when the
// durable list cannot be read or a tombstone cannot be written, which cached
// tokens it must leave alone, and which revocation it may swallow.

#[tokio::test]
async fn revoking_the_tokens_of_a_parent_reports_a_listing_that_failed() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    objects.fail_next_walk(StorageError::FaultyDisk);

    let (_, error) = store.revoke_tokens(&ctx, "boss", "").await;
    let error = error.expect("a listing that failed is a failed revocation");

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "a listing that failed is not an empty one: {error:#}");
}

#[tokio::test]
async fn revoking_tokens_leaves_a_cached_token_that_is_newer_or_already_lapsed() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let newer = UserIdentity { updated_at: Timestamp::from_secs_nanos(4_000_000_000, 0), ..new_user_identity(temporary_credentials(store.auth, "newer-token", "boss")) };
    let mut lapsed = temporary_credentials(store.auth, "lapsed-token", "boss");
    lapsed.expiration = Timestamp::from_secs_nanos(1_700_000_000, 0);
    {
        let mut cache = store.lock().await;
        cache.iam_sts_accounts_map.insert("newer-token".to_string(), newer);
        cache.iam_sts_accounts_map.insert("lapsed-token".to_string(), new_user_identity(lapsed));
    }

    let (revoked, error) = store.revoke_tokens(&ctx, "boss", "").await;
    assert!(error.is_none(), "{error:?}");
    assert!(revoked.is_empty(), "a token issued after the revocation began and one that already lapsed are not revoked again");

    let cache = store.rlock();
    assert!(cache.iam_sts_accounts_map.contains_key("newer-token"));
    assert!(cache.iam_sts_accounts_map.contains_key("lapsed-token"));
}

#[tokio::test]
async fn revoking_a_replicated_token_whose_tombstone_cannot_be_written_reports_the_failure() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    objects.fail_next_write(&get_user_identity_path("gone-token", STS_USER), StorageError::FaultyDisk);

    let error = store.revoke_temp_user(&ctx, "gone-token", Timestamp::from_secs_nanos(1_800_000_000, 0)).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(!store.rlock().iam_sts_accounts_map.contains_key("gone-token"), "the cache was not the point of the revocation");
}

#[tokio::test]
async fn deleting_users_tolerates_a_revocation_the_revision_order_retained() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "unit-test-reader-secret".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default() };
    store.add_user(&ctx, "reader", request).await.unwrap();

    let older = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_000, 0));
    store.delete_users(&older, vec!["reader".to_string()]).await.unwrap();

    let cache = store.rlock();
    let kept = &cache.iam_users_map["reader"];
    assert!(!kept.deleted, "a revocation older than the local record is retained, not applied");
    assert_eq!(kept.revoked_before, Timestamp::from_secs_nanos(1_700_000_000, 0), "the retained boundary is still recorded, so the older credential stays denied");
}
// A revocation is a batch of durable tombstones: when the drive refuses one of them, the ones
// already written are still committed and must be reported, or the peers holding the cached token
// keep accepting a credential this node has already revoked.
#[tokio::test]
async fn a_revocation_that_cannot_write_one_tombstone_still_reports_the_tokens_it_committed() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let lost = UserIdentity { updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..new_user_identity(temporary_credentials(store.auth, "lost-token", "boss")) };
    let kept = UserIdentity { updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..new_user_identity(temporary_credentials(store.auth, "kept-token", "boss")) };
    {
        let mut cache = store.lock().await;
        cache.iam_sts_accounts_map.insert("lost-token".to_string(), lost);
        cache.iam_sts_accounts_map.insert("kept-token".to_string(), kept);
    }
    objects.fail_next_write(&get_user_identity_path("lost-token", STS_USER), StorageError::FaultyDisk);

    let (committed, error) = store.revoke_tokens(&ctx, "boss", "").await;

    let error = error.expect("a tombstone the drive refused is a failure of the revocation");
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert_eq!(committed, ["kept-token"], "the tombstone that was written must still reach the peers that cache the token");
    let cache = store.rlock();
    assert!(!cache.iam_sts_accounts_map.contains_key("kept-token"), "the token whose tombstone was written left the cache");
    assert!(cache.iam_sts_accounts_map.contains_key("lost-token"), "the token whose tombstone was refused stays to be revoked again");
}
