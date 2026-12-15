use s3lite_ports::cmd::iam_cache::new_iam_cache;
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_types::cmd::{ObjectNameInvalid, StorageError};
use s3lite_types::reloc::iam::{
    MappedPolicyMap, PolicyDoc, REG_USER, UserIdentity, get_group_info_path, get_mapped_policy_path,
    get_policy_doc_path, get_user_identity_path, new_group_info, new_policy_doc, new_user_identity,
};
use crate::object::{audit_policy, local_objects};
use crate::object::record_reads::store_mapping;
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;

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
