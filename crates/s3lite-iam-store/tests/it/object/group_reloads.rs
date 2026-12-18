use s3lite_iam_store::AppState;
use s3lite_ports::cmd::iam_cache::new_iam_cache;
use s3lite_types::cmd::{ObjectInfo, StorageError};
use s3lite_types::reloc::iam::{
    LDAP_USERS_SYS_TYPE, REG_USER, get_group_info_path, get_mapped_policy_path, new_group_info, new_mapped_policy,
};
use crate::object::{fixture, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::{AuthCtx, new_iam_object_store};
use std::sync::Arc;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;

// update_groups() is the reload behind ListGroups and the peer watch: it lists the group records
// and the group policy mappings, and it must know which kind of account store it is on, because a
// directory site keeps no group records of its own.

#[tokio::test]
async fn a_directory_site_reloads_the_groups_of_its_policy_mappings_only() {
    let app = Box::leak(Box::new(AppState::new()));
    let objects = Arc::new(fixture::MemoryObjects::default());
    let storage = new_iam_object_store(Some(objects), LDAP_USERS_SYS_TYPE.to_owned(), AuthCtx::of(app));
    let ctx = Ctx::background();

    let group_path = get_group_info_path("auditors");
    storage.save_iam_config(&ctx, &new_group_info(vec!["reader".to_owned()]), &group_path, Vec::new()).await.unwrap();
    let mapping_path = get_mapped_policy_path("auditors", REG_USER, true);
    storage.save_iam_config(&ctx, &new_mapped_policy("audit"), &mapping_path, Vec::new()).await.unwrap();

    let store = object_store_sys(storage);
    let mut cache = new_iam_cache();
    let groups = store.update_groups(&ctx, &mut cache).await.unwrap();

    assert_eq!(groups, ["auditors"], "the mapping alone names the group for the listing");
    assert!(cache.iam_groups_map.is_empty(), "a directory site does not read its own group records");
    assert_eq!(cache.iam_group_policy_map.get("auditors").unwrap().policies, "audit");
}

fn listed(path: String) -> ItemOrErr<ObjectInfo> {
    ItemOrErr { item: ObjectInfo { name: path, ..Default::default() }, err: None }
}

#[tokio::test]
async fn a_group_deleted_after_the_listing_is_dropped_from_the_cache() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    objects.queue_walk_item(listed(get_group_info_path("auditors")));

    let store = object_store_sys(storage);
    let mut cache = new_iam_cache();
    cache.iam_groups_map.insert("auditors".to_string(), new_group_info(vec!["reader".to_owned()]));
    let groups = store.update_groups(&ctx, &mut cache).await.unwrap();

    assert!(groups.is_empty(), "a group that vanished is not listed");
    assert!(!cache.iam_groups_map.contains_key("auditors"), "and its stale cache entry is dropped");
}

#[tokio::test]
async fn a_group_mapping_deleted_after_the_listing_is_dropped_from_the_cache() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    objects.queue_walk_item(listed(get_mapped_policy_path("auditors", REG_USER, true)));

    let store = object_store_sys(storage);
    let mut cache = new_iam_cache();
    cache.iam_group_policy_map.insert("auditors".to_string(), new_mapped_policy("audit"));
    let groups = store.update_groups(&ctx, &mut cache).await.unwrap();

    assert!(groups.is_empty(), "a mapping that vanished names no group");
    assert!(!cache.iam_group_policy_map.contains_key("auditors"), "and its stale cache entry is dropped");
}

#[tokio::test]
async fn an_unreadable_group_record_stops_the_reload_with_its_phase() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let group_path = get_group_info_path("auditors");
    storage.save_iam_config(&ctx, &new_group_info(vec!["reader".to_owned()]), &group_path, Vec::new()).await.unwrap();
    objects.fail_next_read(&group_path, StorageError::FaultyDisk);

    let store = object_store_sys(storage);
    let error = store.update_groups(&ctx, &mut new_iam_cache()).await.unwrap_err();
    assert_eq!(error.to_string(), "unable to load the group: drive is faulty", "the reload names the record it could not read and keeps the drive reason");
}

#[tokio::test]
async fn an_unreadable_group_mapping_stops_the_reload_with_its_phase() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let mapping_path = get_mapped_policy_path("auditors", REG_USER, true);
    storage.save_iam_config(&ctx, &new_mapped_policy("audit"), &mapping_path, Vec::new()).await.unwrap();
    objects.fail_next_read(&mapping_path, StorageError::FaultyDisk);

    let store = object_store_sys(storage);
    let error = store.update_groups(&ctx, &mut new_iam_cache()).await.unwrap_err();
    assert_eq!(error.to_string(), "unable to load the policy mapping for the group: drive is faulty", "the reload names the mapping it could not read and keeps the drive reason");
}