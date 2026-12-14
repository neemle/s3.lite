use s3lite_iam_store::IAMStoreSys;
use s3lite_iam_store::{
    IAM_FORMAT_VERSION1, INHERITED_POLICY_TYPE, IamFormat, PARENT_CLAIM, POLICIES_LIST_KEY, admin_types,
    get_iam_format_file_path, iam_policy_claim_name_sa, new_iam_object_store, save_iam_format,
};
use s3lite_ports::cmd::iam_cache::new_iam_cache;
use s3lite_types::domain::types::{IamError, PeerError};
use s3lite_types::reloc::iam::{
    MappedPolicyMap, REG_USER, SVC_USER, get_mapped_policy_path, get_policy_doc_path, get_user_identity_path,
    new_group_info, new_mapped_policy, new_policy_doc, new_user_identity,
};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::cmd::StorageError;
use std::collections::HashMap;
use std::sync::Arc;

#[tokio::test]
async fn a_batch_snapshot_propagates_user_and_group_mapping_read_errors() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let group = "auditors";
    let key = get_mapped_policy_path(group, REG_USER, true);
    storage.save_iam_config(&ctx, &new_mapped_policy("audit"), &key, Vec::new()).await.unwrap();
    // The store must know the group: in the internal IDP mode a group it does not know grants no policy,
    // so its mapping is never read (policy_db_get_groups).
    storage.iam_cache.write().iam_groups_map.insert(group.to_owned(), new_group_info(Vec::new()));
    let store = Arc::new(object_store_sys(storage));
    let snapshot = store.batch_snapshot(&ctx).await;

    let user = "reader";
    objects.fail_next_read(&get_mapped_policy_path(user, REG_USER, false), StorageError::FaultyDisk);
    let error = snapshot.mapped_policies(user, &[]).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));

    let groups = [group.to_owned()];
    objects.fail_next_read(&key, StorageError::FaultyDisk);
    let error = snapshot.mapped_policies(user, &groups).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    assert_eq!(snapshot.mapped_policies(user, &groups).await.unwrap(), ["audit"]);
}

#[tokio::test]
async fn bulk_loaders_return_walk_errors_without_accepting_an_empty_listing() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let mut users = HashMap::new();
    let mut groups = HashMap::new();
    let mappings = MappedPolicyMap::new();

    objects.fail_next_walk_item(StorageError::FaultyDisk);
    let error = store.load_users(&ctx, REG_USER, &mut users).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    objects.fail_next_walk_item(StorageError::FaultyDisk);
    let error = store.load_groups(&ctx, &mut groups).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    objects.fail_next_walk_item(StorageError::FaultyDisk);
    let error = store.load_mapped_policies(&ctx, REG_USER, false, &mappings).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));

    store.load_users(&ctx, REG_USER, &mut users).await.unwrap();
    store.load_groups(&ctx, &mut groups).await.unwrap();
    store.load_mapped_policies(&ctx, REG_USER, false, &mappings).await.unwrap();
    assert!(users.is_empty() && groups.is_empty() && mappings.is_empty());
}

#[tokio::test]
async fn failed_record_reads_in_a_listing_keep_the_error_and_allow_a_retry() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let user = "reader";
    let path = get_user_identity_path(user, REG_USER);
    let mut credentials = auth::create_credentials(user, "unit-test-reader-secret").unwrap();
    credentials.description = "Audit reader".into();
    let identity = new_user_identity(credentials);
    store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();
    let mapped_path = get_mapped_policy_path(user, REG_USER, false);
    store.save_iam_config(&ctx, &new_mapped_policy("audit"), &mapped_path, Vec::new()).await.unwrap();

    let mut users = HashMap::new();
    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let error = store.load_users(&ctx, REG_USER, &mut users).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    assert!(users.is_empty());
    store.load_users(&ctx, REG_USER, &mut users).await.unwrap();
    assert_eq!(users[user].credentials.description, "Audit reader");

    let mappings = MappedPolicyMap::new();
    objects.fail_next_read(&mapped_path, StorageError::FaultyDisk);
    let error = store.load_mapped_policies(&ctx, REG_USER, false, &mappings).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    assert!(mappings.is_empty());
    store.load_mapped_policies(&ctx, REG_USER, false, &mappings).await.unwrap();
    assert_eq!(mappings.get(user).unwrap().policies, "audit");

    let error = store.load_secret_key(&ctx, "absent-reader", REG_USER).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
}

#[tokio::test]
async fn the_object_store_preserves_its_initialization_format_alongside_the_iam_records() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_iam_format_file_path();
    save_iam_format(&store.auth, &ctx, &store).await.unwrap();
    let mut format = IamFormat::default();
    store.load_iam_config(&ctx, &mut format, &path).await.unwrap();
    assert_eq!(format.version, IAM_FORMAT_VERSION1);

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let error = save_iam_format(&store.auth, &ctx, &store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    save_iam_format(&store.auth, &ctx, &store).await.unwrap();
    let name = get_policy_doc_path("audit");
    store.save_iam_config(&ctx, &new_policy_doc(audit_policy()), &name, Vec::new()).await.unwrap();

    let listing = store.list_all_iam_config_items(&ctx).await.unwrap();
    assert_eq!(listing.len(), 1);
    assert_eq!(listing[POLICIES_LIST_KEY], ["audit/policy.json"]);
}


/// A user with a mapped policy and a service account under it.
async fn add_reader_with_service_account(store: &IAMStoreSys, ctx: &Ctx, user: &str, service_user: &str) {
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(ctx, user, request).await.unwrap();
    store.set_policy(ctx, "audit", audit_policy()).await.unwrap();
    let key = MappedPolicyKey { name: user, user_type: REG_USER, is_group: false };
    store.policy_db_set(ctx, key, "audit").await.unwrap();
    let secret = crate::keys::stored_service_secret();
    let mut claims = serde_json::Map::from_iter([
        (PARENT_CLAIM.into(), serde_json::json!(user)),
        (iam_policy_claim_name_sa(), serde_json::json!(INHERITED_POLICY_TYPE)),
    ]);
    let mut service = auth::create_new_credentials_with_metadata(service_user, secret, &mut claims, secret).unwrap();
    service.parent_user = user.into();
    store.add_service_account(ctx, service).await.unwrap();
}

#[tokio::test]
async fn an_iam_reload_keeps_the_committed_cache_when_required_records_are_unreadable() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let (user, service_user) = ("reader", "reader-service");
    add_reader_with_service_account(&store, &ctx, user, service_user).await;

    for (path, detail) in [
        (get_policy_doc_path("audit"), "policy doc"),
        (get_user_identity_path(user, REG_USER), "load the user"),
        (get_mapped_policy_path(user, REG_USER, false), "user policy map"),
        (get_user_identity_path(service_user, SVC_USER), "service account"),
    ] {
        objects.fail_next_read(&path, StorageError::FaultyDisk);
        let error = store.load_iam_cache(&ctx, false).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
        assert!(error.to_string().contains(detail), "{error:#}");
        assert_eq!(store.get_policy_doc("audit").unwrap().policy, audit_policy());
        assert!(store.get_user(user).1 && store.get_user(service_user).1);
        assert_eq!(store.get_mapped_policy(user, false).0.policies, "audit");
    }

    store.load_iam_cache(&ctx, true).await.unwrap();
    assert!(store.get_user(service_user).1);
}

#[tokio::test]
async fn initializing_an_object_store_without_an_object_layer_rejects_cache_loads() {
    let (initialized, _) = local_objects();
    let store = new_iam_object_store(None, initialized.users_sys_type, initialized.auth);
    let mut snapshot = new_iam_cache();

    let error = store.load_all_from_obj_store(&Ctx::background(), &mut snapshot, true).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
    assert!(snapshot.iam_policy_docs_map.is_empty());
}
