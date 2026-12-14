use s3lite_iam_store::AppState;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam_store::{AuthCtx, IAMObjectStore, IAMStoreSys, admin_types, new_iam_object_store};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use s3lite_types::reloc::iam::{
    MappedPolicy, REG_USER, SRV_USERS_SYS_TYPE, STS_USER, UserIdentity, get_mapped_policy_path, get_policy_doc_path,
    get_user_identity_path, new_user_identity,
};
use s3lite_iam_store::internal::auth;
use s3lite_iam_store::pkg::policy::Policy;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::{collections::HashMap, sync::Arc};

mod fixture;
mod record_reads;
mod identity_reads;
mod cache_reload;
mod policy_updates;
mod revision_writes;
mod revision_ordering;
mod storage_reads;
mod admin_endpoints;
mod policy_mappings;
mod group_reloads;
mod policy_reads;
mod account_deletions;
mod stored_record_kinds;
mod account_writes;
mod load_failures;
mod cache_pruning;
mod identity_gaps;
mod notification_gaps;
mod policy_reload;
mod expiration_cleanup;
mod write_gaps;
mod policy_db_gaps;
mod parent_notification_gaps;
mod token_revocation_gaps;
mod group_reload_gaps;
mod user_deletion_gaps;
mod service_account_update_gaps;
mod kms_refusal;
mod replicated_revision_check;
mod revision_order_gaps;
mod access_key_lookup_gaps;
mod sts_listing_gaps;
mod site_replicator_signing_key;
mod shared_removals;
mod auth_ports;
mod cache_contention;
mod record_forms;
mod deletion_items;
mod deletion_writes;

pub(crate) fn local_objects() -> (IAMObjectStore, Arc<fixture::MemoryObjects>) {
    let app = Box::leak(Box::new(AppState::new()));
    objects_in_app(app)
}

fn objects_in_app(app: &'static AppState) -> (IAMObjectStore, Arc<fixture::MemoryObjects>) {
    let objects = Arc::new(fixture::MemoryObjects::default());
    let store = new_iam_object_store(Some(objects.clone()), SRV_USERS_SYS_TYPE.to_owned(), AuthCtx::of(app));
    (store, objects)
}

pub(crate) fn object_store_sys(storage: IAMObjectStore) -> IAMStoreSys {
    IAMStoreSys {
        auth: storage.auth,
        iam_storage_api: Arc::new(storage),
        write_mu: Default::default(),
        group: None,
        policy: None,
    }
}

pub(crate) fn audit_policy() -> Policy {
    Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::audit"
    }]}"#).unwrap()
}

#[tokio::test(start_paused = true)]
async fn object_policy_reload_retries_a_drive_error_and_preserves_legacy_dates() {
    let (store, objects) = local_objects();
    let ctx = Ctx::background();
    let definition = audit_policy();
    let modified = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let path = get_policy_doc_path("audit");
    objects.insert(&path, serde_json::to_vec(&definition).unwrap(), modified.clone());
    objects.fail_next_read(&path, StorageError::FaultyDisk);

    let mut docs = HashMap::new();
    store.load_policy_doc_with_retry(&ctx, "audit", &mut docs, 2).await.unwrap();
    assert_eq!(docs["audit"].policy, definition);
    assert_eq!(docs["audit"].create_date, modified);
    assert_eq!(docs["audit"].update_date, modified);

    let error = store.load_policy_doc_with_retry(&ctx, "missing", &mut docs, 2).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchPolicy));
    objects.fail_next_read(&path, StorageError::FaultyDisk);
    let failure = store.load_policy_doc_with_retry(&ctx, "audit", &mut docs, 1).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk));
    assert_eq!(docs.len(), 1);
}

#[tokio::test]
async fn object_cache_rebuild_recovers_persisted_users_groups_and_mapped_policies() {
    let (storage, records) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: crate::keys::record_secret().into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(&ctx, "reader", request).await.unwrap();
    store.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true };
    store.policy_db_set(&ctx, key, "audit").await.unwrap();

    let reopened = new_iam_object_store(Some(records), SRV_USERS_SYS_TYPE.to_owned(), store.auth);
    let loaded = object_store_sys(reopened);
    loaded.load_iam_cache(&ctx, true).await.unwrap();

    assert_eq!(loaded.get_user_info("reader").await.unwrap().member_of, ["readers"]);
    let group = loaded.get_group_description("readers").await.unwrap();
    assert_eq!(group.members, ["reader"]);
    assert_eq!(group.policy, "audit");
    assert_eq!(loaded.get_policy_doc("audit").unwrap().policy, audit_policy());
}

#[tokio::test]
async fn object_store_reloads_the_persisted_status_of_a_disabled_user() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: crate::keys::record_secret().into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(&ctx, "reader", request).await.unwrap();
    store.set_user_status(&ctx, "reader", admin_types::ACCOUNT_DISABLED).await.unwrap();

    let path = get_user_identity_path("reader", REG_USER);
    let mut stored = UserIdentity::default();
    store.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert_eq!(stored.credentials.status, auth::ACCOUNT_OFF);
    assert_eq!(store.get_user_info("reader").await.unwrap().status, admin_types::ACCOUNT_DISABLED);
}

#[tokio::test]
async fn an_expired_object_backed_sts_token_loses_only_its_own_mapping() {
    let (store, _) = local_objects();
    let ctx = Ctx::background();
    let mut claims = serde_json::Map::from_iter([("exp".into(), serde_json::json!(1_700_000_000))]);
    let mut credentials = auth::create_new_credentials_with_metadata(
        "expired-token", crate::keys::record_secret(), &mut claims, crate::keys::signing_key(),
    ).unwrap();
    credentials.parent_user = "directory-reader".into();
    let mut token = new_user_identity(credentials);
    let path = get_user_identity_path("expired-token", STS_USER);
    store.save_iam_config(&ctx, &token, &path, Vec::new()).await.unwrap();
    let mapping = MappedPolicy { policies: "audit".into(), ..Default::default() };
    let token_policy = get_mapped_policy_path("expired-token", STS_USER, false);
    let parent_policy = get_mapped_policy_path("directory-reader", STS_USER, false);
    store.save_iam_config(&ctx, &mapping, &token_policy, Vec::new()).await.unwrap();
    store.save_iam_config(&ctx, &mapping, &parent_policy, Vec::new()).await.unwrap();

    let mut loaded = HashMap::new();
    let error = store.load_user(&ctx, "expired-token", STS_USER, &mut loaded).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    assert!(loaded.is_empty());
    let expired = store.load_iam_config(&ctx, &mut token, &path).await.unwrap_err();
    assert!(s3lite_errkit::has(&expired, &ConfigError::NotFound));
    let mut mapping = MappedPolicy::default();
    let missing = store.load_iam_config(&ctx, &mut mapping, &token_policy).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &ConfigError::NotFound));
    store.load_iam_config(&ctx, &mut mapping, &parent_policy).await.unwrap();
    assert_eq!(mapping.policies, "audit");
}
