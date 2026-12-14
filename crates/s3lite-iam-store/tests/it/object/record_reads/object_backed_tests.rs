use s3lite_iam_store::AppState;
use s3lite_iam_store::{CleanEntitiesQuery, IamRevisionTarget, read_config, save_iam_revision};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_types::reloc::iam::{
    GroupInfo, MappedPolicy, REG_USER, STS_USER, UserIdentity, get_group_info_path, get_mapped_policy_path,
    get_policy_doc_path, get_user_identity_path, new_group_info, new_policy_doc, new_user_identity,
};
use crate::object::{audit_policy, local_objects, object_store_sys, objects_in_app};
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam_store::internal::{auth, kms};
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use std::sync::Arc;

#[tokio::test]
async fn group_and_user_listings_distinguish_tombstones_from_unreadable_objects() {
    let (store, objects) = local_objects();
    let api: &dyn IAMStorageAPI = &store;
    let ctx = Ctx::background();
    let path = get_group_info_path("readers");
    let group = new_group_info(vec!["reader".to_owned()]);
    api.save_iam_config(&ctx, &group, &path, Vec::new()).await.unwrap();
    let tombstone = GroupInfo { deleted: true, version: 1, ..Default::default() };
    api.save_iam_config(&ctx, &tombstone, &get_group_info_path("former-readers"), Vec::new()).await.unwrap();
    let deleted = UserIdentity { deleted: true, version: 1, ..Default::default() };
    api.save_iam_config(&ctx, &deleted, &get_user_identity_path("former-reader", REG_USER), Vec::new())
        .await.unwrap();
    let mut groups = HashMap::new();
    api.load_groups(&ctx, &mut groups).await.unwrap();
    assert_eq!(groups.len(), 1);
    api.load_group(&ctx, "readers", &mut groups).await.unwrap();
    assert_eq!(groups["readers"].members, ["reader"]);
    let absent = api.load_secret_key(&ctx, "former-reader", REG_USER).await.unwrap_err();
    assert!(s3lite_errkit::has(&absent, &IamError::NoSuchUser));
    let mut users = HashMap::new();
    api.load_users(&ctx, REG_USER, &mut users).await.unwrap();
    assert!(users.is_empty());

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let failure = api.load_groups(&ctx, &mut groups).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk));
}

#[tokio::test]
async fn the_object_store_removes_a_temporary_tombstone_only_after_its_retention() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let now = Timestamp::now();
    let hour = std::time::Duration::from_secs(3600);
    for (key, expires_at) in [("expired-tombstone", now - hour), ("retained-tombstone", now + hour)] {
        let record = UserIdentity { deleted: true, version: 1, expires_at, ..Default::default() };
        let path = get_user_identity_path(key, STS_USER);
        store.save_iam_config(&ctx, &record, &path, Vec::new()).await.unwrap();
        let mut loaded = HashMap::new();
        let error = store.load_user(&ctx, key, STS_USER, &mut loaded).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
        assert!(loaded.is_empty());
    }

    let mut record = UserIdentity::default();
    let expired = get_user_identity_path("expired-tombstone", STS_USER);
    let error = store.load_iam_config(&ctx, &mut record, &expired).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ConfigError::NotFound));
    let retained = get_user_identity_path("retained-tombstone", STS_USER);
    store.load_iam_config(&ctx, &mut record, &retained).await.unwrap();
    assert!(record.deleted);
    assert_eq!(record.expires_at, now + hour);
}

#[tokio::test]
async fn canceling_an_object_revision_wait_does_not_write_the_identity() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    let lock_name = format!("{path}.revision-lock");
    let api = store.api();
    let lock = api.new_ns_lock(api.sys_dirs().meta(), &[&lock_name]);
    let held = lock.get_lock(&ctx, &store.auth.infra.operation_timeout).await.unwrap();
    let _unlock = scopeguard::guard(held, |held| lock.unlock_exclusive(held));
    let caller = ctx.child();
    caller.cancel();
    let credential = auth::create_credentials("reader", "local-object-test-secret").unwrap();
    let mut identity = new_user_identity(credential);
    let target = IamRevisionTarget { path: &path, opts: Vec::new() };

    let error = save_iam_revision(&store.auth, &caller, &store, target, &mut identity).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_ctx::CtxError::Canceled));
    let absent = store.load_iam_config(&ctx, &mut identity, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&absent, &ConfigError::NotFound));
}

#[tokio::test]
async fn an_object_backed_policy_listing_includes_persisted_external_parent_assignments() {
    use s3lite_iam_store::s3_client::pkg::set::{create_string_set, new_string_set};

    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let parent = "uid=reader,dc=example";
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let key = MappedPolicyKey { name: parent, user_type: STS_USER, is_group: false };
    store.policy_db_set(&ctx, key, "audit").await.unwrap();
    let listed = store.get_all_sts_user_mappings(None).await.unwrap();
    assert_eq!(listed.get(parent).map(String::as_str), Some("audit"));

    let query = CleanEntitiesQuery {
        users: HashMap::new(), groups: new_string_set(), policies: create_string_set(["audit"]),
    };
    let result = store.list_policy_mappings(query, None, None, None).await;
    assert_eq!(result.policy_mappings.len(), 1);
    assert_eq!(result.policy_mappings[0].policy, "audit");
    assert_eq!(result.policy_mappings[0].users, [parent]);
    let listed = store.list_policy_docs(&ctx, "audit").await.unwrap();
    assert_eq!(listed["audit"].policy, audit_policy());
}

#[tokio::test]
async fn object_backed_config_reads_use_the_kms_key_for_the_stored_path() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("iam-test-key", &[47; 32]).unwrap()));
    let (store, _) = objects_in_app(app);
    let ctx = Ctx::background();
    let path = get_policy_doc_path("audit");
    let document = new_policy_doc(audit_policy());
    store.save_iam_config(&ctx, &document, &path, Vec::new()).await.unwrap();

    let plain = serde_json::to_vec(&document).unwrap();
    let (stored, _, result) = store.load_iam_config_bytes_with_metadata(&ctx, &path).await;
    result.unwrap();
    assert_eq!(stored, plain);
    assert_ne!(read_config(&ctx, &store.api(), &path).await.unwrap(), plain);
}

#[tokio::test]
async fn an_object_backed_group_listing_reloads_and_drops_both_kinds_of_tombstone() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    store.add_users_to_group(&ctx, "auditors", Vec::new()).await.unwrap();
    let key = MappedPolicyKey { name: "auditors", user_type: REG_USER, is_group: true };
    store.policy_db_set(&ctx, key, "audit").await.unwrap();
    assert_eq!(store.list_groups(&ctx).await.unwrap(), ["auditors"]);

    let group = GroupInfo { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() };
    store.save_iam_config(&ctx, &group, &get_group_info_path(key.name), Vec::new()).await.unwrap();
    let mapping = MappedPolicy { version: 1, deleted: true, updated_at: Timestamp::now(), ..Default::default() };
    let mapped_path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
    store.save_iam_config(&ctx, &mapping, &mapped_path, Vec::new()).await.unwrap();
    assert!(store.list_groups(&ctx).await.unwrap().is_empty());
    assert!(!store.rlock().iam_groups_map.contains_key(key.name));
    assert!(!store.get_mapped_policy(key.name, true).1);
}
