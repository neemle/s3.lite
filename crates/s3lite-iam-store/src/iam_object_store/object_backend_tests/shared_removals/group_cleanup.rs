//! What the clean-up of a removed user may and may not change in the groups.
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use super::{identity, save, shared_store};
use crate::{GroupInfo, REG_USER, get_group_info_path, get_user_identity_path, with_iam_replication_time};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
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
