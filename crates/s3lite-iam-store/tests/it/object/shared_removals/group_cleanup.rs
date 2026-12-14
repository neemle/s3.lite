//! What the clean-up of a removed user may and may not change in the groups.
use s3lite_types::reloc::iam::REG_USER;
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use super::{identity, kept, save, shared_store};
use s3lite_iam_store::{GroupInfo, IAMStoreSys, get_group_info_path, get_user_identity_path, with_iam_replication_time};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;

fn group(members: &[&str]) -> GroupInfo {
    let members = members.iter().map(|member| member.to_string()).collect();
    GroupInfo { version: 1, members, updated_at: Timestamp::now(), ..Default::default() }
}

#[tokio::test]
async fn a_late_deletion_leaves_the_groups_of_a_user_that_was_created_again() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let readers = get_group_info_path("readers");
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    // granted again by the original server, which records no time of the grant
    save(&writer, &group(&["doomed"]), &readers).await;
    let late = with_iam_replication_time(&Ctx::background(), Timestamp::from_secs_nanos(1_700_000_000, 0));

    let outcome = object_store_sys(shared_store(&objects)).delete_user(&late, "doomed", REG_USER).await;

    assert!(outcome.is_err(), "the revocation is retained: the user stays");
    let stored: GroupInfo = serde_json::from_slice(&objects.record(&readers).unwrap()).unwrap();
    assert_eq!(stored.members, ["doomed"]);
}

#[tokio::test]
async fn a_group_read_by_the_clean_up_leaves_the_membership_index_in_step() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    let store = object_store_sys(shared_store(&objects));
    {
        let mut cache = store.lock().await;
        let cached = group(&["doomed", "other"]);
        cache.update_group_memberships_map("readers", Some(&cached));
        cache.iam_groups_map.insert("readers".into(), cached);
    }
    // another node took "other" out meanwhile
    save(&writer, &group(&["doomed"]), &get_group_info_path("readers")).await;

    store.delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    let groups_of_other = store.rlock().iam_user_group_memberships.get("other").cloned().unwrap_or_default();
    assert!(groups_of_other.to_slice().is_empty(), "{:?}", groups_of_other.to_slice());
}

fn long_ago() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

fn group_of(members: &[&str], updated_at: Timestamp) -> GroupInfo {
    GroupInfo { updated_at, ..group(members) }
}

fn members(objects: &MemoryObjects, path: &str) -> Vec<String> {
    serde_json::from_slice::<GroupInfo>(&objects.record(path).unwrap()).unwrap().members
}

fn system(objects: &Arc<MemoryObjects>) -> IAMStoreSys {
    object_store_sys(shared_store(objects))
}

#[tokio::test]
async fn a_removed_user_leaves_the_groups_as_they_are_stored() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let unseen = get_group_info_path("unseen");
    let edited = get_group_info_path("edited");
    save(&writer, &identity("doomed"), &get_user_identity_path("doomed", REG_USER)).await;
    save(&writer, &group_of(&["doomed", "kept"], long_ago()), &unseen).await;
    let store = system(&objects);
    // this node cached one group before another node changed it, and never loaded the other
    store.lock().await.iam_groups_map.insert("edited".into(), group_of(&["doomed"], long_ago()));
    save(&writer, &group_of(&["doomed", "kept"], Timestamp::now()), &edited).await;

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
    store.lock().await.iam_groups_map.insert("readers".into(), group_of(&["doomed", "kept"], long_ago()));
    let dissolved = GroupInfo { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() };
    save(&writer, &dissolved, &readers).await;

    store.delete_user(&Ctx::background(), "doomed", REG_USER).await.unwrap();

    assert_eq!(objects.record(&readers), None, "a removed group has no record");
    assert!(objects.record(&kept(&readers)).is_some());
}

#[tokio::test]
async fn a_group_that_the_user_cannot_be_taken_out_of_is_reported() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let ctx = Ctx::background();
    let readers = get_group_info_path("readers");
    let user = get_user_identity_path("doomed", REG_USER);
    save(&writer, &identity("doomed"), &user).await;
    // a record that says it changed after anything this removal can know
    let mut changed = serde_json::to_value(group_of(&["doomed"], long_ago())).unwrap();
    changed["UpdateDate"] = serde_json::json!("2126-01-01T00:00:00Z");
    objects.insert(&readers, serde_json::to_vec(&changed).unwrap(), Timestamp::now());

    let error = system(&objects).delete_user(&ctx, "doomed", REG_USER).await.unwrap_err();
    assert!(format!("{error:#}").contains("repeat the deletion"), "{error:#}");

    objects.insert(&readers, vec![0xff, 0xfe, 0x00, 0x01], Timestamp::now());
    assert!(system(&objects).delete_user(&ctx, "doomed", REG_USER).await.is_err(), "the group cannot be read");

    save(&writer, &group_of(&["doomed"], long_ago()), &readers).await;
    let others = get_group_info_path("others");
    save(&writer, &group_of(&["kept"], long_ago()), &others).await;
    objects.fail_next_write(&readers, StorageError::FaultyDisk);
    assert!(system(&objects).delete_user(&ctx, "doomed", REG_USER).await.is_err(), "the group cannot be written");

    system(&objects).delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    assert!(members(&objects, &readers).is_empty());
    assert_eq!(members(&objects, &others), ["kept"], "a group without the user is left alone");
}
