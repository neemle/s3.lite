use s3lite_iam_store::{admin_types, with_iam_expiration_cleanup};
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_types::reloc::iam::{
    REG_USER, STS_USER, SVC_USER, UserIdentity, get_group_info_path, get_mapped_policy_path, get_policy_doc_path,
    get_user_identity_path, new_group_info, new_mapped_policy, new_policy_doc, new_user_identity,
};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;

#[tokio::test]
async fn an_unreadable_group_record_stops_the_cache_load() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_group_info_path("auditors");
    store.save_iam_config(&ctx, &new_group_info(vec!["reader".into()]), &path, Vec::new()).await.unwrap();
    let sys = object_store_sys(store);

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let error = sys.load_iam_cache(&ctx, true).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    assert!(error.to_string().contains("unable to load the group"), "{error:#}");
    assert!(sys.rlock().iam_groups_map.is_empty());
}

#[tokio::test]
async fn a_tombstoned_group_in_the_listing_is_skipped_by_the_cache_load() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let mut group = new_group_info(vec!["reader".into()]);
    group.deleted = true;
    store.save_iam_config(&ctx, &group, &get_group_info_path("auditors"), Vec::new()).await.unwrap();
    let sys = object_store_sys(store);

    sys.load_iam_cache(&ctx, true).await.unwrap();
    assert!(sys.rlock().iam_groups_map.is_empty());
}

#[tokio::test]
async fn an_unreadable_group_policy_mapping_stops_the_cache_load() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_mapped_policy_path("auditors", REG_USER, true);
    store.save_iam_config(&ctx, &new_mapped_policy("audit"), &path, Vec::new()).await.unwrap();
    let sys = object_store_sys(store);

    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let error = sys.load_iam_cache(&ctx, true).await.unwrap_err();
    assert!(error.to_string().contains("unable to load the policy mapping for the group"), "{error:#}");
    assert!(sys.rlock().iam_group_policy_map.is_empty());
}

#[tokio::test]
async fn a_tombstoned_service_account_in_the_listing_is_skipped_by_the_cache_load() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let mut identity = new_user_identity(auth::create_credentials("ghost", "unit-test-ghost-secret").unwrap());
    identity.deleted = true;
    store.save_iam_config(&ctx, &identity, &get_user_identity_path("ghost", SVC_USER), Vec::new()).await.unwrap();
    let sys = object_store_sys(store);

    sys.load_iam_cache(&ctx, true).await.unwrap();
    assert!(!sys.get_user("ghost").1);
    assert!(sys.rlock().iam_users_map.is_empty());
}

#[tokio::test]
async fn a_record_that_cannot_be_decrypted_is_reported_instead_of_read_as_plain() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("reader", REG_USER);
    objects.insert(&path, vec![0xff, 0xfe, 0x00, 0x01, 0xff, 0xfd], Timestamp::from_secs_nanos(1_700_000_000, 0));

    let (data, metadata, error) = store.load_iam_config_bytes_with_metadata(&ctx, &path).await;
    assert!(data.is_empty());
    assert_eq!(metadata.name, path);
    let unreadable = error.unwrap_err();
    assert!(!s3lite_errkit::has(&unreadable, &ConfigError::NotFound));

    let mut identity = UserIdentity::default();
    let error = store.load_iam_config(&ctx, &mut identity, &path).await.unwrap_err();
    assert_eq!(error.to_string(), unreadable.to_string());
    assert!(identity.credentials.access_key.is_empty());
}

#[tokio::test]
async fn the_storage_port_loads_every_policy_document_of_the_object_store() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    store.save_iam_config(&ctx, &new_policy_doc(audit_policy()), &get_policy_doc_path("audit"), Vec::new()).await.unwrap();
    store.save_iam_config(&ctx, &new_policy_doc(audit_policy()), &get_policy_doc_path("archive"), Vec::new()).await.unwrap();

    let api: &dyn IAMStorageAPI = &store;
    let mut docs = HashMap::new();
    api.load_policy_docs(&ctx, &mut docs).await.unwrap();
    assert_eq!(docs.len(), 2);
    assert_eq!(docs["audit"].policy, audit_policy());
    assert_eq!(docs["archive"].policy, audit_policy());
}

#[tokio::test]
async fn a_deleted_sts_record_past_its_expiry_is_reclaimed_when_it_is_read() {
    let (store, objects) = local_objects();
    let ctx = with_iam_expiration_cleanup(&Ctx::background());
    let mut claims = serde_json::Map::from_iter([("exp".into(), serde_json::json!(1_700_000_000))]);
    let credentials = auth::create_new_credentials_with_metadata(
        "expired-token", crate::keys::record_secret(), &mut claims, crate::keys::signing_key(),
    ).unwrap();
    let mut token = new_user_identity(credentials);
    token.deleted = true;
    token.expires_at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let path = get_user_identity_path("expired-token", STS_USER);
    store.save_iam_config(&ctx, &token, &path, Vec::new()).await.unwrap();

    let (identity, loaded) = store.load_user_identity(&ctx, "expired-token", STS_USER).await;
    let error = loaded.unwrap_err();
    assert!(identity.credentials.access_key.is_empty());
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    assert!(objects.record(&path).is_none());
}

#[tokio::test]
async fn a_deleted_record_of_a_long_term_account_is_not_reclaimed_as_an_expired_token() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let mut identity = new_user_identity(auth::create_credentials("retired", "unit-test-retired-secret").unwrap());
    identity.deleted = true;
    identity.expires_at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let path = get_user_identity_path("retired", REG_USER);
    store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();

    let (loaded, result) = store.load_user_identity(&ctx, "retired", REG_USER).await;
    let error = result.unwrap_err();
    assert!(loaded.credentials.access_key.is_empty());
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    assert!(objects.record(&path).is_some());
}

#[tokio::test]
async fn a_storage_failure_while_an_access_key_is_loaded_aborts_the_load() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_user(&ctx, "reader", admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }).await.unwrap();

    objects.fail_next_read(&get_user_identity_path("reader", SVC_USER), StorageError::FaultyDisk);
    let error = store.load_user_by_access_key(&ctx, "reader").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "a broken disk is not an absent account: {error:#}");
    assert!(store.rlock().iam_users_map.contains_key("reader"),
        "the load aborts before its fresh cache is merged, so what the live cache held is untouched");
}
