//! What a removal that was interrupted or failed leaves on a shared volume is finished at the next load, and the group
//! records are changed as they are stored, not as this node cached them.
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use super::{identity, kept, removed_identity, save, shared_store};
use crate::{
    GroupInfo, IAMStoreSys, REG_USER, STS_USER, SVC_USER, UserIdentity, get_group_info_path, get_user_identity_path,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;

fn long_ago() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

fn account(access_key: &str, parent: &str, updated_at: Timestamp) -> UserIdentity {
    let mut account = identity(access_key);
    account.credentials.parent_user = parent.into();
    account.updated_at = updated_at;
    account
}

fn group(members: &[&str], updated_at: Timestamp) -> GroupInfo {
    let members = members.iter().map(|member| member.to_string()).collect();
    GroupInfo { version: 1, members, updated_at, ..Default::default() }
}

fn members(objects: &MemoryObjects, path: &str) -> Vec<String> {
    serde_json::from_slice::<GroupInfo>(&objects.record(path).unwrap()).unwrap().members
}

fn system(objects: &Arc<MemoryObjects>) -> IAMStoreSys {
    object_store_sys(shared_store(objects))
}

#[tokio::test]
async fn a_record_that_a_failed_deletion_left_behind_goes_at_the_next_load() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    for (name, user_type) in [("doomed", REG_USER), ("SVCFAILED001", SVC_USER)] {
        let path = get_user_identity_path(name, user_type);
        save(&shared_store(&objects), &identity(name), &path).await;
        objects.fail_next_delete(&path, StorageError::FaultyDisk);
        assert!(system(&objects).delete_user(&ctx, name, user_type).await.is_err());
        assert!(objects.record(&path).is_some(), "the original still reads {name}");

        system(&objects).load_iam_cache(&ctx, true).await.unwrap();
        assert_eq!(objects.record(&path), None, "{name}");
    }
}

#[tokio::test]
async fn what_an_interrupted_removal_left_is_removed_at_the_next_load() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let child = get_user_identity_path("SVCOLD000001", SVC_USER);
    let readers = get_group_info_path("readers");
    save(&writer, &identity("kept"), &get_user_identity_path("kept", REG_USER)).await;
    save(&writer, &account("SVCOLD000001", "doomed", long_ago()), &child).await;
    save(&writer, &group(&["doomed", "kept"], long_ago()), &readers).await;
    // the removal of the user was recorded, and nothing after it happened
    save(&writer, &removed_identity(), &get_user_identity_path("doomed", REG_USER)).await;

    system(&objects).load_iam_cache(&Ctx::background(), true).await.unwrap();

    assert_eq!(objects.record(&child), None);
    assert_eq!(members(&objects, &readers), ["kept"]);
}

#[tokio::test]
async fn an_old_child_does_not_come_back_with_a_user_that_is_created_again() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let writer = shared_store(&objects);
    let user = get_user_identity_path("doomed", REG_USER);
    let old = get_user_identity_path("SVCOLD000001", SVC_USER);
    let new = get_user_identity_path("SVCNEW000001", SVC_USER);
    save(&writer, &identity("doomed"), &user).await;
    system(&objects).delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    // a copy of an old child comes back, then the original creates the user again and a new account for it
    save(&writer, &account("SVCOLD000001", "doomed", long_ago()), &old).await;
    save(&writer, &identity("doomed"), &user).await;
    save(&writer, &account("SVCNEW000001", "doomed", Timestamp::now()), &new).await;

    system(&objects).load_iam_cache(&ctx, true).await.unwrap();

    assert_eq!(objects.record(&old), None);
    assert!(objects.record(&new).is_some(), "what was created after the removal stays");
    assert!(objects.record(&user).is_some());
}

#[tokio::test]
async fn a_revoked_token_stays_revoked_however_new_a_copy_of_it_is() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let writer = shared_store(&objects);
    let token = get_user_identity_path("revoked-token", STS_USER);
    save(&writer, &identity("revoked-token"), &token).await;
    system(&objects).delete_user(&ctx, "revoked-token", STS_USER).await.unwrap();
    // a copy edited after the revocation
    save(&writer, &identity("revoked-token"), &token).await;

    let mut loaded = UserIdentity::default();
    shared_store(&objects).load_iam_config(&ctx, &mut loaded, &token).await.unwrap();
    assert!(loaded.deleted, "a token's key is never used again");

    system(&objects).load_iam_cache(&ctx, true).await.unwrap();
    assert_eq!(objects.record(&token), None);
    assert!(objects.record(&kept(&token)).is_some());
}

#[tokio::test]
async fn a_removed_user_leaves_the_groups_as_they_are_stored() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let unseen = get_group_info_path("unseen");
    let edited = get_group_info_path("edited");
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    save(&writer, &group(&["doomed", "kept"], long_ago()), &unseen).await;
    let store = system(&objects);
    // this node cached one group before another node changed it, and never loaded the other
    store.lock().await.iam_groups_map.insert("edited".into(), group(&["doomed"], long_ago()));
    save(&writer, &group(&["doomed", "kept"], Timestamp::now()), &edited).await;

    store.delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    assert_eq!(members(&objects, &unseen), ["kept"]);
    assert_eq!(members(&objects, &edited), ["kept"]);
}

#[tokio::test]
async fn a_group_removed_on_another_node_is_not_created_again_from_the_cache() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let readers = get_group_info_path("readers");
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    let store = system(&objects);
    store.lock().await.iam_groups_map.insert("readers".into(), group(&["doomed", "kept"], long_ago()));
    let dissolved = GroupInfo { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() };
    save(&writer, &dissolved, &readers).await;

    store.delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    assert_eq!(objects.record(&readers), None, "a removed group has no record");
    assert!(objects.record(&kept(&readers)).is_some());
}
