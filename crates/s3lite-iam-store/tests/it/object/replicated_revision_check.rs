use s3lite_iam_store::{IamRevisionError, marshal_iam_any, with_iam_replication_time};
use crate::object::{fixture, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::iam::{REG_USER, UserIdentity, get_user_identity_path};

// check_iam_revision is the read-only half of the revision protocol. A peer event that the
// stored record already carries is acknowledged; a write that is not itself a deletion is
// refused when it would undo a stored tombstone of the same event.

fn tombstone(objects: &fixture::MemoryObjects, path: &str, at: Timestamp) {
    let removed = UserIdentity { version: 1, deleted: true, updated_at: at.clone(), ..Default::default() };
    objects.insert(path, marshal_iam_any(&removed).unwrap(), at);
}

#[tokio::test]
async fn a_replicated_deletion_is_acknowledged_by_the_tombstone_it_matches() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    let removed_at = Timestamp::from_secs_nanos(1_700_000_020, 0);
    tombstone(&objects, &path, removed_at.clone());

    let mut cache = store.lock().await;
    let replicated = with_iam_replication_time(&ctx, removed_at.clone());
    store.check_iam_revision(&replicated, &mut cache, &path, true).await.unwrap();
}

#[tokio::test]
async fn a_replicated_write_that_is_not_a_deletion_must_not_undo_a_stored_tombstone() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    let removed_at = Timestamp::from_secs_nanos(1_700_000_020, 0);
    tombstone(&objects, &path, removed_at.clone());

    let mut cache = store.lock().await;
    let replicated = with_iam_replication_time(&ctx, removed_at.clone());
    let error = store.check_iam_revision(&replicated, &mut cache, &path, false).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "{error:#}");
}

#[tokio::test]
async fn the_replicated_revision_check_reports_a_failure_of_its_read() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    objects.fail_next_read(&path, StorageError::FaultyDisk);

    let mut cache = store.lock().await;
    let replicated = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_020, 0));
    let error = store.check_iam_revision(&replicated, &mut cache, &path, true).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}
