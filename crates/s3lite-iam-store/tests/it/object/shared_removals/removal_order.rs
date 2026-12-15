//! The order of a removal on a volume that the original server reads too: what derives from a user goes before the user, so
//! a failed removal leaves a user that can be removed again, and a record goes before its removal is noted.
use s3lite_types::reloc::iam::REG_USER;
use s3lite_types::reloc::iam::STS_USER;
use s3lite_types::reloc::iam::SVC_USER;
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use super::{identity, kept, removed_identity, save, shared_store};
use s3lite_iam_store::{GroupInfo, IAMStoreSys, MappedPolicy, UserIdentity, get_group_info_path, get_mapped_policy_path, get_user_identity_path};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;

#[tokio::test]
async fn a_record_that_cannot_be_deleted_has_no_removal_noted() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = shared_store(&objects);
    let ctx = Ctx::background();
    let path = get_user_identity_path("SVCDOOMED001", SVC_USER);
    save(&store, &identity("SVCDOOMED001"), &path).await;

    objects.fail_next_delete(&path, StorageError::FaultyDisk);
    assert!(store.save_iam_config(&ctx, &removed_identity(), &path, Vec::new()).await.is_err());

    assert_eq!(objects.record(&kept(&path)), None);
    let mut loaded = UserIdentity::default();
    shared_store(&objects).load_iam_config(&ctx, &mut loaded, &path).await.unwrap();
    assert!(!loaded.deleted, "what the original can use is not hidden here");
}

// A user with a service account, a group and a policy mapping, as this node has it cached.
async fn user_with_dependents(objects: &Arc<MemoryObjects>) -> (IAMStoreSys, [String; 4]) {
    let user = get_user_identity_path("doomed", REG_USER);
    let account = get_user_identity_path("SVCCHILD001", SVC_USER);
    let readers = get_group_info_path("readers");
    let mapping = get_mapped_policy_path("doomed", REG_USER, false);
    let writer = shared_store(objects);
    let mut child = identity("SVCCHILD001");
    child.credentials.parent_user = "doomed".into();
    save(&writer, &identity("doomed"), &user).await;
    save(&writer, &child, &account).await;
    save(&writer, &GroupInfo { version: 1, members: vec!["doomed".into()], ..Default::default() }, &readers).await;
    save(&writer, &MappedPolicy { version: 1, policies: "audit".into(), ..Default::default() }, &mapping).await;
    let store = object_store_sys(shared_store(objects));
    store.lock().await.iam_users_map.insert("doomed".into(), identity("doomed"));
    (store, [user, account, readers, mapping])
}

fn assert_user_stays(objects: &MemoryObjects, store: &IAMStoreSys, user: &str) {
    assert!(objects.record(user).is_some() && objects.record(&kept(user)).is_none());
    assert!(store.rlock().iam_users_map.contains_key("doomed"), "the removal can be asked for again");
}

#[tokio::test]
async fn a_user_stays_until_what_derives_from_it_is_gone() {
    for failing in ["service account", "group", "mapping"] {
        let objects = Arc::new(MemoryObjects::shared());
        let ctx = Ctx::background();
        let (store, [user, account, readers, mapping]) = user_with_dependents(&objects).await;
        match failing {
            "service account" => objects.fail_next_delete(&account, StorageError::FaultyDisk),
            "group" => objects.fail_next_write(&readers, StorageError::FaultyDisk),
            _ => objects.fail_next_delete(&mapping, StorageError::FaultyDisk),
        }

        assert!(store.delete_user(&ctx, "doomed", REG_USER).await.is_err(), "{failing}");
        assert_user_stays(&objects, &store, &user);

        store.delete_user(&ctx, "doomed", REG_USER).await.unwrap();
        for gone in [&user, &account, &mapping] {
            assert!(objects.record(gone).is_none(), "{failing}: a record is left");
        }
    }
}

#[tokio::test]
async fn an_unreadable_token_record_blocks_the_removal_of_a_user() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let (store, [user, ..]) = user_with_dependents(&objects).await;
    let garbled = get_user_identity_path("garbled-token", STS_USER);
    objects.insert(&garbled, vec![0xff, 0xfe, 0x00, 0x01], s3lite_time::Timestamp::now());

    assert!(store.delete_user(&ctx, "doomed", REG_USER).await.is_err(), "it may be a token of this user");
    assert_user_stays(&objects, &store, &user);

    shared_store(&objects).delete_iam_config(&ctx, &garbled).await.unwrap();
    store.delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    assert_eq!(objects.record(&user), None);
}

#[tokio::test]
async fn a_sweep_that_fails_once_the_user_is_gone_does_not_fail_the_removal() {
    let objects = Arc::new(MemoryObjects::shared());
    let (store, [user, ..]) = user_with_dependents(&objects).await;
    let other = get_user_identity_path("SVCOTHER001", SVC_USER);
    save(&shared_store(&objects), &identity("SVCOTHER001"), &other).await;
    // the sweep reads it before the user goes, and once more afterwards, which fails
    objects.fail_read_after(&other, StorageError::FaultyDisk, 1);

    store.delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    assert_eq!(objects.record(&user), None);
}

#[tokio::test]
async fn a_tombstone_that_cannot_be_moved_aside_is_reported_and_moved_by_the_repeat() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let path = get_user_identity_path("SVCDOOMED001", SVC_USER);
    let tombstone = serde_json::to_vec(&removed_identity()).unwrap();
    objects.insert(&path, tombstone, s3lite_time::Timestamp::now());

    objects.fail_next_delete(&path, StorageError::FaultyDisk);
    let store = object_store_sys(shared_store(&objects));
    assert!(store.delete_user(&ctx, "SVCDOOMED001", SVC_USER).await.is_err());

    store.delete_user(&ctx, "SVCDOOMED001", SVC_USER).await.unwrap();
    assert!(objects.record(&path).is_none() && objects.record(&kept(&path)).is_some());
}
