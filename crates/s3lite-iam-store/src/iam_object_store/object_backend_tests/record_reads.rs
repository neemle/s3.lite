use super::*;
use crate::internal::kms;

async fn store_mapping(store: &IAMObjectStore, ctx: &Ctx, name: &str, deleted: bool) {
    let mapping = MappedPolicy {
        version: 1,
        policies: if deleted { String::new() } else { "audit".to_owned() },
        deleted,
        updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0),
    };
    let path = get_mapped_policy_path(name, REG_USER, false);
    store.save_iam_config(ctx, &mapping, &path, Vec::new()).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn mappings_reload_after_transient_reads_and_tombstones_stay_absent() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    store_mapping(&store, &ctx, "reader", false).await;
    store_mapping(&store, &ctx, "former-reader", true).await;
    let path = get_mapped_policy_path("reader", REG_USER, false);
    objects.fail_next_read(&path, StorageError::FaultyDisk);

    let mapping = MappedPolicyMap::new();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.load_mapped_policy_with_retry(&ctx, key, &mapping, 2).await.unwrap();
    assert_eq!(mapping.get("reader").unwrap().policies, "audit");
    let retired = MappedPolicyKey { name: "former-reader", ..key };
    let absent = store.load_mapped_policy_with_retry(&ctx, retired, &mapping, 2).await.unwrap_err();
    assert!(s3lite_errkit::has(&absent, &IamError::NoSuchPolicy));

    let listed = MappedPolicyMap::new();
    store.load_mapped_policies(&ctx, REG_USER, false, &listed).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed.get("reader").unwrap().policies, "audit");
}

#[tokio::test]
async fn concurrent_mapping_reads_report_corruption_without_losing_the_valid_rows() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    store_mapping(&store, &ctx, "reader", false).await;
    let path = get_mapped_policy_path("damaged", REG_USER, false);
    objects.insert(&path, b"{".to_vec(), Timestamp::now());
    let names = ["reader.json".to_owned(), "missing.json".to_owned(), "damaged.json".to_owned()];
    let (rows, error) = store.load_mapped_policy_concurrent(&ctx, REG_USER, false, &names).await;
    assert_eq!(rows[0].policies, "audit");
    assert!(rows[1].policies.is_empty());
    assert!(rows[2].policies.is_empty());
    assert!(error.unwrap_err().to_string().contains("damaged"));
}

#[tokio::test]
async fn concurrent_policy_reads_keep_valid_results_and_report_corrupt_rows() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let document = new_policy_doc(audit_policy());
    store.save_iam_config(&ctx, &document, &get_policy_doc_path("audit"), Vec::new()).await.unwrap();
    objects.insert(&get_policy_doc_path("corrupt"), b"{".to_vec(), Timestamp::now());
    let files = ["audit/policy.json".into(), "missing/policy.json".into(), "corrupt/policy.json".into()];

    let (rows, error) = store.load_policy_doc_concurrent(&ctx, &files).await;
    assert_eq!(rows[0].policy, audit_policy());
    assert!(rows[1].policy.is_blank());
    assert!(rows[2].policy.is_blank());
    assert!(error.unwrap_err().to_string().contains("corrupt"));
}

#[tokio::test]
async fn concurrent_user_reads_preserve_other_rows_when_a_user_record_is_unreadable() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let mut identity = new_user_identity(auth::create_credentials("reader", "unit-test-reader-secret").unwrap());
    identity.credentials.access_key.clear();
    identity.credentials.comment = "legacy description".into();
    let path = get_user_identity_path("reader", REG_USER);
    store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();
    objects.insert(&get_user_identity_path("damaged", REG_USER), b"{".to_vec(), Timestamp::now());
    let files = ["reader/identity.json".into(), "missing/identity.json".into(), "damaged/identity.json".into()];
    let (rows, error) = store.load_user_concurrent(&ctx, REG_USER, &files).await;
    assert_eq!(rows[0].credentials.access_key, "reader");
    assert_eq!(rows[0].credentials.description, "legacy description");
    assert!(rows[1].credentials.access_key.is_empty() && rows[2].credentials.access_key.is_empty());
    assert!(error.unwrap_err().to_string().contains("damaged"));
    assert_eq!(store.load_secret_key(&ctx, "reader", REG_USER).await.unwrap(), "unit-test-reader-secret");
}

#[tokio::test]
async fn a_read_error_in_the_object_listing_is_distinct_from_an_empty_iam_namespace() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    assert!(store.list_all_iam_config_items(&ctx).await.unwrap().is_empty());
    objects.fail_next_walk_item(StorageError::FaultyDisk);
    let failure = store.list_all_iam_config_items(&ctx).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk));
}

#[tokio::test]
async fn an_unstorable_identity_name_is_refused_for_writes_and_absent_on_read() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path(&"a".repeat(256), REG_USER);
    let mut identity = UserIdentity::default();
    let error = store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap_err();
    assert!(error.downcast_ref::<ObjectNameInvalid>().is_some());
    let error = store.load_iam_config(&ctx, &mut identity, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ConfigError::NotFound));
}

#[tokio::test]
async fn bulk_object_reload_recovers_live_rows_and_reports_a_failed_walk() {
    let (store, objects) = local_objects();
    let api: &dyn IAMStorageAPI = &store;
    let ctx = Ctx::background();
    let document = new_policy_doc(audit_policy());
    store.save_iam_config(&ctx, &document, &get_policy_doc_path("audit"), Vec::new()).await.unwrap();
    let group = new_group_info(vec!["reader".into()]);
    store.save_iam_config(&ctx, &group, &get_group_info_path("readers"), Vec::new()).await.unwrap();
    let identity = new_user_identity(auth::create_credentials("reader", "local-test-object-key").unwrap());
    store.save_iam_config(&ctx, &identity, &get_user_identity_path("reader", REG_USER), Vec::new()).await.unwrap();

    let mut policies = HashMap::new();
    let mut users = HashMap::new();
    let mut groups = HashMap::new();
    api.load_policy_docs(&ctx, &mut policies).await.unwrap();
    api.load_users(&ctx, REG_USER, &mut users).await.unwrap();
    api.load_groups(&ctx, &mut groups).await.unwrap();
    assert_eq!(policies["audit"].policy, audit_policy());
    assert_eq!(users["reader"].credentials.access_key, "reader");
    assert_eq!(groups["readers"].members, ["reader"]);

    objects.fail_next_walk(StorageError::FaultyDisk);
    let error = store.load_all_from_obj_store(&ctx, &mut new_iam_cache(), false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    assert!(error.to_string().contains("unable to list IAM data"));
}

#[tokio::test]
async fn policy_listing_skips_tombstones_but_propagates_a_failed_read_or_directory_walk() {
    let (store, objects) = local_objects();
    let api: &dyn IAMStorageAPI = &store;
    let ctx = Ctx::background();
    let path = get_policy_doc_path("audit");
    let doc = new_policy_doc(audit_policy());
    api.save_iam_config(&ctx, &doc, &path, Vec::new()).await.unwrap();
    let tombstone = PolicyDoc { deleted: true, version: 1, ..Default::default() };
    let removed_path = get_policy_doc_path("retired");
    api.save_iam_config(&ctx, &tombstone, &removed_path, Vec::new()).await.unwrap();
    let mut loaded = HashMap::new();
    api.load_policy_docs(&ctx, &mut loaded).await.unwrap();
    assert_eq!(loaded.len(), 1);
    api.load_policy_doc(&ctx, "audit", &mut loaded).await.unwrap();
    assert_eq!(loaded["audit"].policy, audit_policy());
    let absent = api.load_policy_doc_with_retry(&ctx, "retired", &mut loaded, 3).await.unwrap_err();
    assert!(s3lite_errkit::has(&absent, &IamError::NoSuchPolicy));

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let failure = api.load_policy_docs(&ctx, &mut loaded).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk));
    objects.fail_next_walk_item(StorageError::FaultyDisk);
    let failure = api.load_policy_docs(&ctx, &mut loaded).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk));
}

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
    use crate::s3_client::pkg::set::{create_string_set, new_string_set};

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
