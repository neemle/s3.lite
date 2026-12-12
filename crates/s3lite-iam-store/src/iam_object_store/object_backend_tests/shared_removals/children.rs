//! The derived credentials of a removed user go with it, also those that only the store holds.
use super::{identity, kept, save, shared_store};
use super::super::object_store_sys;
use super::super::fixture::MemoryObjects;
use crate::{REG_USER, STS_USER, SVC_USER, UserIdentity, get_user_identity_path};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;

fn service_account(access_key: &str, parent: &str) -> UserIdentity {
    let mut child = identity(access_key);
    child.credentials.parent_user = parent.into();
    child
}

fn token(access_key: &str, parent: &str) -> UserIdentity {
    let mut child = service_account(access_key, parent);
    child.credentials.session_token = "session".into();
    child.credentials.expiration = Timestamp::now() + std::time::Duration::from_secs(3600);
    child
}

#[tokio::test]
async fn children_that_no_cache_holds_are_removed_with_their_parent() {
    let objects = Arc::new(MemoryObjects::shared());
    let parent = get_user_identity_path("doomed", REG_USER);
    let account = get_user_identity_path("SVCCHILD001", SVC_USER);
    let session = get_user_identity_path("child-token", STS_USER);
    let other = get_user_identity_path("SVCOTHER001", SVC_USER);
    let writer = shared_store(&objects);
    save(&writer, &identity("doomed"), &parent).await;
    save(&writer, &service_account("SVCCHILD001", "doomed"), &account).await;
    save(&writer, &token("child-token", "doomed"), &session).await;
    save(&writer, &service_account("SVCOTHER001", "kept"), &other).await;

    object_store_sys(shared_store(&objects)).delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    for child in [&account, &session] {
        assert_eq!(objects.record(child), None, "{child}");
        assert!(objects.record(&kept(child)).is_some(), "{child}");
    }
    assert!(objects.record(&other).is_some(), "a child of another user stays");
}

#[tokio::test]
async fn a_child_that_could_not_be_removed_is_reported_and_removed_by_the_repeat() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let account = get_user_identity_path("SVCCHILD001", SVC_USER);
    let garbled = get_user_identity_path("SVCGARBLED1", SVC_USER);
    let writer = shared_store(&objects);
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    save(&writer, &service_account("SVCCHILD001", "doomed"), &account).await;
    let store = object_store_sys(shared_store(&objects));

    objects.fail_next_walk(StorageError::FaultyDisk);
    assert!(store.delete_user(&ctx, "doomed", REG_USER).await.is_err(), "the listing failed");

    objects.insert(&garbled, vec![0xff, 0xfe, 0x00, 0x01], Timestamp::now());
    objects.fail_next_delete(&account, StorageError::FaultyDisk);
    assert!(store.delete_user(&ctx, "doomed", REG_USER).await.is_err(), "a deletion and a read failed");
    assert!(objects.record(&account).is_some());

    writer.delete_iam_config(&ctx, &garbled).await.unwrap();
    store.delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    assert_eq!(objects.record(&account), None);
}
