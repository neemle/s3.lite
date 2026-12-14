//! A step of a removal that fails on a shared volume is reported, never taken for done.
use super::{identity, kept, removed_identity, save, shared_store};
use super::super::fixture::MemoryObjects;
use s3lite_iam_store::{REG_USER, UserIdentity, get_user_identity_path};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;

/// Bytes that are no record and cannot be decrypted.
const UNREADABLE: &[u8] = &[0xff, 0xfe, 0x00, 0x01];

#[tokio::test]
async fn a_failed_step_of_a_removal_or_a_purge_is_reported() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = shared_store(&objects);
    let ctx = Ctx::background();
    let path = get_user_identity_path("doomed", REG_USER);
    let removal = removed_identity();

    objects.fail_next_write(&kept(&path), StorageError::FaultyDisk);
    assert!(store.save_iam_config(&ctx, &removal, &path, Vec::new()).await.is_err());
    save(&store, &removal, &path).await;

    for failing in [path.clone(), kept(&path)] {
        objects.fail_next_delete(&failing, StorageError::FaultyDisk);
        assert!(store.delete_iam_config(&ctx, &path).await.is_err(), "{failing}");
    }
}

#[tokio::test]
async fn a_failed_step_of_a_repeated_removal_is_reported() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = shared_store(&objects);
    let ctx = Ctx::background();
    let path = get_user_identity_path("doomed", REG_USER);
    let tombstone = serde_json::to_vec(&removed_identity()).unwrap();
    objects.insert(&path, tombstone, Timestamp::now());

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    assert!(store.finish_kept_removal(&ctx, &path).await.is_err());
    objects.fail_next_write(&kept(&path), StorageError::FaultyDisk);
    assert!(store.finish_kept_removal(&ctx, &path).await.is_err());
    // the record went, its removal was not noted: the next one starts from a tombstone again
    objects.insert(&path, serde_json::to_vec(&removed_identity()).unwrap(), Timestamp::now());
    objects.fail_next_delete(&path, StorageError::FaultyDisk);
    assert!(store.finish_kept_removal(&ctx, &path).await.is_err());

    let unreadable = get_user_identity_path("garbled", REG_USER);
    objects.insert(&unreadable, UNREADABLE.to_vec(), Timestamp::now());
    assert!(store.finish_kept_removal(&ctx, &unreadable).await.is_err());
}

#[tokio::test]
async fn a_record_that_cannot_be_compared_with_its_removal_is_reported() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = shared_store(&objects);
    let ctx = Ctx::background();
    let path = get_user_identity_path("doomed", REG_USER);
    let record = serde_json::to_vec(&identity("doomed")).unwrap();
    let mut loaded = UserIdentity::default();

    objects.insert(&path, record.clone(), Timestamp::now());
    objects.insert(&kept(&path), record.clone(), Timestamp::now());
    objects.fail_next_read(&path, StorageError::FaultyDisk);
    assert!(store.load_iam_config(&ctx, &mut loaded, &path).await.is_err());

    objects.insert(&path, UNREADABLE.to_vec(), Timestamp::now());
    assert!(store.load_iam_config(&ctx, &mut loaded, &path).await.is_err());

    objects.insert(&path, record, Timestamp::now());
    objects.insert(&kept(&path), UNREADABLE.to_vec(), Timestamp::now());
    assert!(store.load_iam_config(&ctx, &mut loaded, &path).await.is_err());
}
