//! A removal that is saved again while a copy of its record is still there.
use super::{identity, kept, removed_identity, save, shared_store};
use crate::object::fixture::MemoryObjects;
use s3lite_iam_store::{IAMObjectStore, IamRevisionTarget, UserIdentity, save_iam_revision};
use s3lite_types::reloc::iam::{REG_USER, get_user_identity_path};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

async fn remove_again(store: &IAMObjectStore, path: &str) {
    let mut removal = removed_identity();
    let target = IamRevisionTarget { path, opts: Vec::new() };
    save_iam_revision(&store.auth, &Ctx::background(), store, target, &mut removal).await.unwrap();
}

fn older_copy() -> UserIdentity {
    UserIdentity { updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0), ..identity("doomed") }
}

#[tokio::test]
async fn a_removal_saved_again_deletes_the_older_copy_that_returned() {
    let objects = Arc::new(MemoryObjects::default());
    let store = shared_store(&objects);
    let path = get_user_identity_path("doomed", REG_USER);
    save(&store, &removed_identity(), &path).await;
    save(&store, &older_copy(), &path).await;

    remove_again(&store, &path).await;
    assert!(objects.record(&path).is_none() && objects.record(&kept(&path)).is_some());
}

#[tokio::test]
async fn a_tombstone_left_at_its_own_place_is_moved_aside_by_the_next_removal() {
    let objects = Arc::new(MemoryObjects::default());
    let store = shared_store(&objects);
    let path = get_user_identity_path("doomed", REG_USER);
    objects.insert(&path, serde_json::to_vec(&removed_identity()).unwrap(), Timestamp::now());

    remove_again(&store, &path).await;
    assert!(objects.record(&path).is_none() && objects.record(&kept(&path)).is_some());
    remove_again(&store, &path).await;
    assert!(objects.record(&path).is_none());
}
