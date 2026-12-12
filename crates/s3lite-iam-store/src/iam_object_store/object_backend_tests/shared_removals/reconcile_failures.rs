//! A step that fails while a load finishes the removals leaves its record for the next load and stops nothing else; a
//! group that a removed user cannot be taken out of is reported.
use super::super::fixture::MemoryObjects;
use super::super::object_store_sys;
use super::{identity, kept, removed_identity, save, shared_app, shared_store};
use crate::internal::auth;
use crate::{
    AuthCtx, GroupInfo, IAM_PARENT_REVOCATION_CLAIM, IAMStoreSys, LDAP_USERS_SYS_TYPE, REG_USER, STS_USER, SVC_USER,
    UserIdentity, get_group_info_path, get_user_identity_path, new_iam_object_store, new_user_identity,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;

/// Bytes that are no record and cannot be decrypted.
const UNREADABLE: &[u8] = &[0xff, 0xfe, 0x00, 0x01];

fn long_ago() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

fn system(objects: &Arc<MemoryObjects>) -> IAMStoreSys {
    object_store_sys(shared_store(objects))
}

// A removal that was recorded, with the record it is about still there.
async fn left_behind(objects: &Arc<MemoryObjects>, name: &str) -> String {
    let path = get_user_identity_path(name, REG_USER);
    save(&shared_store(objects), &removed_identity(), &path).await;
    let record = UserIdentity { updated_at: long_ago(), ..identity(name) };
    objects.insert(&path, serde_json::to_vec(&record).unwrap(), long_ago());
    path
}

fn account(access_key: &str, parent: &str, updated_at: Timestamp) -> UserIdentity {
    let mut account = identity(access_key);
    account.credentials.parent_user = parent.into();
    account.updated_at = updated_at;
    account
}

fn group(members: &[&str]) -> GroupInfo {
    let members = members.iter().map(|member| member.to_string()).collect();
    GroupInfo { version: 1, members, updated_at: long_ago(), ..Default::default() }
}

fn members(objects: &MemoryObjects, path: &str) -> Vec<String> {
    serde_json::from_slice::<GroupInfo>(&objects.record(path).unwrap()).unwrap().members
}

// A load may fail on the same damaged record that the removals met; what they did is asserted on the records.
async fn load(objects: &Arc<MemoryObjects>) {
    let _ = system(objects).load_iam_cache(&Ctx::background(), true).await;
}

#[tokio::test]
async fn a_removal_that_cannot_be_read_or_finished_waits_for_the_next_load() {
    let objects = Arc::new(MemoryObjects::shared());
    let path = left_behind(&objects, "doomed").await;

    objects.fail_next_walk(StorageError::FaultyDisk);
    load(&objects).await;
    assert!(objects.record(&path).is_some(), "the removals could not be listed");
    for unread in [kept(&path), path.clone()] {
        objects.fail_next_read(&unread, StorageError::FaultyDisk);
        load(&objects).await;
        assert!(objects.record(&path).is_some(), "{unread} could not be read");
    }
    objects.fail_next_delete(&path, StorageError::FaultyDisk);
    load(&objects).await;
    assert!(objects.record(&path).is_some(), "the deletion failed");

    let garbled = get_user_identity_path("garbled", REG_USER);
    objects.insert(&kept(&garbled), UNREADABLE.to_vec(), Timestamp::now());
    load(&objects).await;
    assert_eq!(objects.record(&path), None, "one unreadable removal does not stop the others");
}

#[tokio::test]
async fn a_user_or_child_that_cannot_be_read_waits_for_the_next_load() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let user = get_user_identity_path("doomed", REG_USER);
    let child = get_user_identity_path("SVCOLD000001", SVC_USER);
    let garbled = get_user_identity_path("SVCGARBLED1", SVC_USER);
    save(&writer, &removed_identity(), &user).await;
    save(&writer, &account("SVCOLD000001", "doomed", long_ago()), &child).await;

    objects.fail_read_after(&kept(&user), StorageError::FaultyDisk, 1);
    load(&objects).await;
    assert!(objects.record(&child).is_some(), "whether the user is still removed is unknown");

    objects.insert(&garbled, UNREADABLE.to_vec(), Timestamp::now());
    objects.fail_next_delete(&child, StorageError::FaultyDisk);
    load(&objects).await;
    assert!(objects.record(&child).is_some(), "the deletion failed");
    load(&objects).await;
    assert_eq!(objects.record(&child), None, "the unreadable record beside it stops nothing");
}

#[tokio::test]
async fn only_what_is_older_than_the_removal_of_its_user_goes() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let others = get_user_identity_path("SVCOTHER001", SVC_USER);
    let later = get_user_identity_path("later-token", STS_USER);
    let (_, secret) = auth::generate_credentials();
    let mut claims = serde_json::Map::from_iter([
        ("exp".into(), serde_json::json!(4_900_000_000_u64)),
        (IAM_PARENT_REVOCATION_CLAIM.into(), serde_json::json!("2126-01-01T00:00:00Z")),
    ]);
    let mut credentials =
        auth::create_new_credentials_with_metadata("later-token", &secret, &mut claims, &secret).unwrap();
    credentials.parent_user = "doomed".into();
    let token = UserIdentity { updated_at: long_ago(), ..new_user_identity(credentials) };
    save(&writer, &token, &later).await;
    save(&writer, &account("SVCOTHER001", "kept", long_ago()), &others).await;
    let back = get_user_identity_path("back", REG_USER);
    save(&writer, &removed_identity(), &back).await;
    save(&writer, &identity("back"), &back).await;
    save(&writer, &removed_identity(), &get_user_identity_path("doomed", REG_USER)).await;
    let readers = get_group_info_path("readers");
    let mut granted = group(&["doomed", "back", "kept"]);
    granted.member_grants.insert("doomed".into(), Timestamp::from_secs_nanos(4_900_000_000, 0));
    save(&writer, &granted, &readers).await;
    let broken = get_group_info_path("broken");
    objects.insert(&broken, UNREADABLE.to_vec(), Timestamp::now());

    load(&objects).await;

    assert!(objects.record(&later).is_some(), "issued after the removal");
    assert!(objects.record(&others).is_some(), "of another user");
    assert_eq!(members(&objects, &readers), ["doomed", "back", "kept"], "granted since, created again, not removed");
}

#[tokio::test]
async fn groups_of_a_directory_are_not_rewritten_at_load() {
    let objects = Arc::new(MemoryObjects::shared());
    let writer = shared_store(&objects);
    let readers = get_group_info_path("readers");
    save(&writer, &group(&["doomed"]), &readers).await;
    save(&writer, &removed_identity(), &get_user_identity_path("doomed", REG_USER)).await;
    let store = new_iam_object_store(Some(objects.clone()), LDAP_USERS_SYS_TYPE.to_owned(), AuthCtx::of(shared_app()));

    object_store_sys(store).load_iam_cache(&Ctx::background(), true).await.unwrap();

    assert_eq!(members(&objects, &readers), ["doomed"]);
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
    let mut changed = serde_json::to_value(group(&["doomed"])).unwrap();
    changed["UpdateDate"] = serde_json::json!("2126-01-01T00:00:00Z");
    objects.insert(&readers, serde_json::to_vec(&changed).unwrap(), Timestamp::now());

    let error = system(&objects).delete_user(&ctx, "doomed", REG_USER).await.unwrap_err();
    assert!(format!("{error:#}").contains("repeat the deletion"), "{error:#}");

    objects.insert(&readers, UNREADABLE.to_vec(), Timestamp::now());
    assert!(system(&objects).delete_user(&ctx, "doomed", REG_USER).await.is_err(), "the group cannot be read");

    save(&writer, &group(&["doomed"]), &readers).await;
    let others = get_group_info_path("others");
    save(&writer, &group(&["kept"]), &others).await;
    objects.fail_next_write(&readers, StorageError::FaultyDisk);
    assert!(system(&objects).delete_user(&ctx, "doomed", REG_USER).await.is_err(), "the group cannot be written");

    system(&objects).delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    assert!(members(&objects, &readers).is_empty());
    assert_eq!(members(&objects, &others), ["kept"], "a group without the user is left alone");
}
