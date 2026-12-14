//! Removals on a volume that the original server reads too: the record is deleted, its removal is kept aside.
use super::{audit_policy, object_store_sys};
use super::fixture::MemoryObjects;
use s3lite_iam_store::{
    AppState, AuthCtx, GroupInfo, IAMObjectStore, IAMUserType, LDAP_USERS_SYS_TYPE, MappedPolicy, PolicyDoc, REG_USER, SRV_USERS_SYS_TYPE, STS_USER, SVC_USER, UserIdentity,
    with_iam_replication_time,
    get_group_info_path, get_mapped_policy_path, get_policy_doc_path, get_user_identity_path, new_iam_object_store,
};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::{collections::HashMap, sync::Arc};

mod children;
mod failures;
mod group_cleanup;
mod record_form;
mod removal_order;
mod unreadable_children;

fn removed_identity() -> UserIdentity {
    UserIdentity { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() }
}
use s3lite_kernel::domain::kernel::{sysdirs::SysDirs, vendor::Vendor};

fn shared_app() -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    app.cells.rt.set_sys_dirs(SysDirs::for_vendor(&Vendor::new("acme").unwrap())).unwrap();
    app
}

fn shared_store(objects: &Arc<MemoryObjects>) -> IAMObjectStore {
    new_iam_object_store(Some(objects.clone()), SRV_USERS_SYS_TYPE.to_owned(), AuthCtx::of(shared_app()))
}

fn kept(path: &str) -> String {
    path.replacen("config/iam/", "config/iam-removed/", 1)
}

fn identity(access_key: &str) -> UserIdentity {
    let mut identity = UserIdentity { version: 1, updated_at: Timestamp::now(), ..Default::default() };
    identity.credentials.access_key = access_key.into();
    identity.credentials.secret_key = "shared-volume-test-secret".into();
    identity
}

fn enabled_user() -> s3lite_iam_store::admin_types::AddOrUpdateUserReq {
    s3lite_iam_store::admin_types::AddOrUpdateUserReq {
        secret_key: "shared-volume-test-secret".into(),
        status: s3lite_iam_store::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }
}

async fn save(store: &IAMObjectStore, item: &(dyn std::any::Any + Send + Sync), path: &str) {
    store.save_iam_config(&Ctx::background(), item, path, Vec::new()).await.unwrap();
}

async fn users(store: &IAMObjectStore, user_type: IAMUserType) -> HashMap<String, UserIdentity> {
    let mut loaded = HashMap::new();
    store.load_users(&Ctx::background(), user_type, &mut loaded).await.unwrap();
    loaded
}

#[tokio::test]
async fn removed_users_and_service_accounts_leave_no_record_behind() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = object_store_sys(shared_store(&objects));
    let ctx = Ctx::background();
    for (name, user_type) in [("doomed", REG_USER), ("SVCDOOMED001", SVC_USER)] {
        let path = get_user_identity_path(name, user_type);
        save(&shared_store(&objects), &identity(name), &path).await;
        store.delete_user(&ctx, name, user_type).await.unwrap();

        assert_eq!(objects.record(&path), None, "the original must not find {name}");
        let removal: UserIdentity = serde_json::from_slice(&objects.record(&kept(&path)).unwrap()).unwrap();
        assert!(removal.deleted);

        let restarted = shared_store(&objects);
        assert!(users(&restarted, user_type).await.is_empty());
        assert!(restarted.revision_index().get(&path).deleted, "peers can still be told about the removal");
    }
}

#[tokio::test]
async fn removed_groups_policies_and_mappings_leave_no_record_behind() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = shared_store(&objects);
    let group = get_group_info_path("readers");
    let policy = get_policy_doc_path("audit");
    let mapping = get_mapped_policy_path("reader", REG_USER, false);
    save(&store, &GroupInfo { version: 1, ..Default::default() }, &group).await;
    save(&store, &PolicyDoc { version: 1, policy: audit_policy(), ..Default::default() }, &policy).await;
    save(&store, &MappedPolicy { version: 1, policies: "audit".into(), ..Default::default() }, &mapping).await;

    save(&store, &GroupInfo { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() }, &group).await;
    save(&store, &PolicyDoc { version: 1, deleted: true, update_date: Timestamp::now(), ..Default::default() }, &policy).await;
    save(&store, &MappedPolicy { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() }, &mapping).await;

    for path in [&group, &policy, &mapping] {
        assert_eq!(objects.record(path), None, "{path}");
        assert!(objects.record(&kept(path)).is_some(), "{path}");
    }
    let ctx = Ctx::background();
    let (mut groups, mut docs) = (HashMap::new(), HashMap::new());
    store.load_groups(&ctx, &mut groups).await.unwrap();
    store.load_policy_docs(&ctx, &mut docs).await.unwrap();
    assert!(groups.is_empty() && docs.is_empty());

    store.delete_iam_config(&ctx, &policy).await.unwrap();
    assert_eq!(objects.record(&kept(&policy)), None, "a purged record keeps no removal");
}

#[tokio::test]
async fn an_older_copy_that_returns_stays_removed_and_a_newer_record_is_live() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = shared_store(&objects);
    let path = get_user_identity_path("doomed", REG_USER);
    let old = identity("doomed");
    let removal = UserIdentity { version: 1, deleted: true, updated_at: Timestamp::now(), revoked_before: Timestamp::now(), ..Default::default() };
    save(&store, &removal, &path).await;

    // what a drive or a set that missed the deletion brings back
    objects.insert(&path, serde_json::to_vec(&old).unwrap(), old.updated_at.clone());
    let restarted = shared_store(&objects);
    assert!(users(&restarted, REG_USER).await.is_empty(), "listed once and removed");

    // a record without a revision of its own is as old as its file
    let unrevised = UserIdentity { updated_at: Timestamp::default(), ..old.clone() };
    objects.insert(&path, serde_json::to_vec(&unrevised).unwrap(), old.updated_at.clone());
    assert!(users(&shared_store(&objects), REG_USER).await.is_empty());

    // the original creates the user again
    let again = identity("doomed");
    objects.insert(&path, serde_json::to_vec(&again).unwrap(), Timestamp::now());
    let restarted = shared_store(&objects);
    assert_eq!(users(&restarted, REG_USER).await.len(), 1);
    let revision = restarted.revision_index().get(&path);
    assert!(!revision.deleted && revision.revoked_before.is_zero(), "the original server's new user starts afresh");
}

async fn members(objects: &MemoryObjects) -> Vec<String> {
    let record = objects.record(&get_group_info_path("readers")).unwrap();
    serde_json::from_slice::<GroupInfo>(&record).unwrap().members
}

#[tokio::test]
async fn a_removed_user_leaves_its_groups_and_takes_its_tokens_along() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = object_store_sys(shared_store(&objects));
    let ctx = Ctx::background();
    for name in ["doomed", "kept"] {
        store.add_user(&ctx, name, enabled_user()).await.unwrap();
    }
    store.add_users_to_group(&ctx, "readers", vec!["doomed".into(), "kept".into()]).await.unwrap();
    let mut token = identity("doomed-token");
    token.credentials.parent_user = "doomed".into();
    token.credentials.session_token = "session".into();
    token.credentials.expiration = Timestamp::now() + std::time::Duration::from_secs(3600);
    let token_path = get_user_identity_path("doomed-token", STS_USER);
    save(&shared_store(&objects), &token, &token_path).await;
    store.lock().await.iam_sts_accounts_map.insert("doomed-token".into(), token);

    store.delete_user(&ctx, "doomed", REG_USER).await.unwrap();

    assert_eq!(members(&objects).await, ["kept"]);
    assert_eq!(objects.record(&token_path), None);
}

#[tokio::test]
async fn a_replicated_removal_keeps_only_a_membership_granted_after_it() {
    for granted_later in [false, true] {
        let objects = Arc::new(MemoryObjects::shared());
        let store = object_store_sys(shared_store(&objects));
        let ctx = Ctx::background();
        for name in ["doomed", "kept"] {
            store.add_user(&ctx, name, enabled_user()).await.unwrap();
        }
        store.add_users_to_group(&ctx, "readers", vec!["kept".into()]).await.unwrap();
        if !granted_later {
            store.add_users_to_group(&ctx, "readers", vec!["doomed".into()]).await.unwrap();
        }
        let removed_at = Timestamp::now();
        let later = if granted_later { "doomed" } else { "kept" };
        store.add_users_to_group(&ctx, "readers", vec![later.into()]).await.unwrap();

        store.delete_user(&with_iam_replication_time(&ctx, removed_at), "doomed", REG_USER).await.unwrap();

        assert_eq!(members(&objects).await.contains(&"doomed".to_string()), granted_later);
    }
}

#[tokio::test]
async fn a_repeated_removal_deletes_the_record_that_a_failed_one_left() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = object_store_sys(shared_store(&objects));
    let ctx = Ctx::background();
    let path = get_user_identity_path("SVCDOOMED001", SVC_USER);
    save(&shared_store(&objects), &identity("SVCDOOMED001"), &path).await;
    objects.fail_next_delete(&path, StorageError::FaultyDisk);
    assert!(store.delete_user(&ctx, "SVCDOOMED001", SVC_USER).await.is_err());
    assert!(objects.record(&path).is_some());
    objects.fail_next_delete(&path, StorageError::FaultyDisk);
    assert!(store.delete_user(&ctx, "SVCDOOMED001", SVC_USER).await.is_err());

    store.delete_user(&ctx, "SVCDOOMED001", SVC_USER).await.unwrap();
    assert_eq!(objects.record(&path), None);
    assert!(objects.record(&kept(&path)).is_some());
}

#[tokio::test]
async fn a_tombstone_left_at_the_record_is_moved_aside_by_the_next_removal() {
    let objects = Arc::new(MemoryObjects::shared());
    let path = get_user_identity_path("SVCDOOMED001", SVC_USER);
    let tombstone = UserIdentity { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() };
    objects.insert(&path, serde_json::to_vec(&tombstone).unwrap(), Timestamp::now());

    object_store_sys(shared_store(&objects)).delete_user(&Ctx::background(), "SVCDOOMED001", SVC_USER).await.unwrap();
    assert_eq!(objects.record(&path), None);
    assert!(objects.record(&kept(&path)).is_some());
}

#[tokio::test]
async fn an_unreadable_removal_is_not_taken_for_an_absent_one() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = shared_store(&objects);
    let path = get_user_identity_path("doomed", REG_USER);
    objects.insert(&path, serde_json::to_vec(&identity("doomed")).unwrap(), Timestamp::now());
    objects.fail_next_read(&kept(&path), StorageError::FaultyDisk);
    let mut loaded = UserIdentity::default();
    let error = store.load_iam_config(&Ctx::background(), &mut loaded, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
}

#[tokio::test]
async fn a_finished_removal_leaves_a_newer_record_alone() {
    let objects = Arc::new(MemoryObjects::shared());
    let store = shared_store(&objects);
    let path = get_user_identity_path("doomed", REG_USER);
    save(&store, &removed_identity(), &path).await;
    objects.insert(&path, serde_json::to_vec(&identity("doomed")).unwrap(), Timestamp::now());

    store.finish_kept_removal(&Ctx::background(), &path).await.unwrap();
    assert!(objects.record(&path).is_some());
}

#[tokio::test]
async fn a_revoked_token_stays_revoked_however_new_a_copy_of_it_is() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let writer = shared_store(&objects);
    let token = get_user_identity_path("revoked-token", STS_USER);
    save(&writer, &identity("revoked-token"), &token).await;
    object_store_sys(shared_store(&objects)).delete_user(&ctx, "revoked-token", STS_USER).await.unwrap();
    // a copy edited after the revocation
    save(&writer, &identity("revoked-token"), &token).await;

    let mut loaded = UserIdentity::default();
    shared_store(&objects).load_iam_config(&ctx, &mut loaded, &token).await.unwrap();
    assert!(loaded.deleted, "a token's key is never used again");

}

#[tokio::test]
async fn a_directory_user_and_a_plain_child_are_left_as_they_are() {
    let objects = Arc::new(MemoryObjects::shared());
    let ctx = Ctx::background();
    let directory = new_iam_object_store(Some(objects.clone()), LDAP_USERS_SYS_TYPE.to_owned(), AuthCtx::of(shared_app()));
    let store = object_store_sys(directory);
    let mut child = identity("plain-child");
    child.credentials.parent_user = "doomed".into();
    store.lock().await.iam_users_map.insert("plain-child".into(), child);
    let group = get_group_info_path("readers");
    let members = GroupInfo { version: 1, members: vec!["doomed".into()], ..Default::default() };
    save(&shared_store(&objects), &members, &group).await;

    store.delete_user(&ctx, "doomed", REG_USER).await.unwrap();
    assert!(objects.record(&group).is_some(), "the directory owns the memberships");
}
