use s3lite_iam_store::AppState;
use async_trait::async_trait;
use s3lite_etcd::cmd::Options;
use s3lite_iam_store::{
    AuthCtx, IAMObjectStore, IAMStoreSys, IamRevisionError, new_iam_object_store, with_iam_replication_time,
};
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevisionIndex, LDAP_USERS_SYS_TYPE, MappedPolicyMap, PolicyDoc, REG_USER, UserIdentity,
    UsersSysType, get_mapped_policy_path, new_mapped_policy, new_policy_doc,
};
use crate::object::{audit_policy, fixture, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use std::sync::Arc;
use anyhow::Result;

// The policy mapping and policy document writes: what a replicated change refuses before it
// touches storage, what a store that reports the record as absent still leaves behind, and what
// a listing does for a request that went away.

// A store that reports every save as a missing policy, as a backend whose record vanished
// between the read that ordered the write and the write itself.
struct AbsentOnSave {
    inner: IAMObjectStore,
}

#[async_trait::async_trait]
impl IAMStorageAPI for AbsentOnSave {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> { &self.inner.iam_cache }
    fn get_users_sys_type(&self) -> UsersSysType { self.inner.get_users_sys_type() }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { self.inner.load_policy_doc(ctx, policy, map).await }
    async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, retries: i64) -> Result<()> { self.inner.load_policy_doc_with_retry(ctx, policy, map, retries).await }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { self.inner.load_policy_docs(ctx, map).await }
    async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { self.inner.load_user(ctx, user, user_type, map).await }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> { self.inner.load_secret_key(ctx, user, user_type).await }
    async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { self.inner.load_users(ctx, user_type, map).await }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> { self.inner.load_group(ctx, group, map).await }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> { self.inner.load_groups(ctx, map).await }
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> { self.inner.load_mapped_policy(ctx, key, mapping).await }
    async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, retries: i64) -> Result<()> { self.inner.load_mapped_policy_with_retry(ctx, key, mapping, retries).await }
    async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> Result<()> { self.inner.load_mapped_policies(ctx, user_type, is_group, mapping).await }
    async fn save_iam_config(&self, _ctx: &Ctx, _item: &(dyn std::any::Any + Send + Sync), _path: &str, _opts: Vec<Options>) -> Result<()> {
        Err(anyhow::Error::new(IamError::NoSuchPolicy))
    }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn std::any::Any + Send + Sync), path: &str) -> Result<()> { self.inner.load_iam_config(ctx, item, path).await }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> { self.inner.delete_iam_config(ctx, path).await }
    fn revision_index(&self) -> Arc<IamRevisionIndex> { self.inner.index.clone() }
}

fn store_that_loses_every_record_it_writes(storage: IAMObjectStore) -> IAMStoreSys {
    IAMStoreSys {
        auth: storage.auth,
        iam_storage_api: Arc::new(AbsentOnSave { inner: storage }),
        write_mu: Default::default(),
        group: None,
        policy: None,
    }
}

#[tokio::test]
async fn attaching_a_policy_that_was_never_defined_is_refused() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };

    let error = store.policy_db_update(&ctx, key, vec!["audit".to_string()], true).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamError::NoSuchPolicy), "the undefined policy is named: {error:#}");
    let (_, found) = store.get_mapped_policy("reader", false);
    assert!(!found);
}

#[tokio::test]
async fn attaching_a_policy_the_account_already_has_is_refused_as_a_change_without_effect() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    store.policy_db_update(&ctx, key, vec!["audit".to_string()], true).await.unwrap();

    let error = store.policy_db_update(&ctx, key, vec!["audit".to_string()], true).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamError::NoPolicyToAttachOrDetach), "{error:#}");
    let (mapping, found) = store.get_mapped_policy("reader", false);
    assert!(found && mapping.policies == "audit");
}

#[tokio::test]
async fn an_attached_mapping_the_drive_refuses_to_write_is_neither_stored_nor_cached() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    objects.fail_next_write(&get_mapped_policy_path("reader", REG_USER, false), StorageError::FaultyDisk);

    let error = store.policy_db_update(&ctx, key, vec!["audit".to_string()], true).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    let (_, found) = store.get_mapped_policy("reader", false);
    assert!(!found, "the refused mapping is not in the cache either");
}

#[tokio::test]
async fn a_replicated_mapping_older_than_the_stored_one_is_refused() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    store.set_policy(&ctx, "reports", audit_policy()).await.unwrap();
    store.policy_db_set(&ctx, key, "audit").await.unwrap();

    let stale = with_iam_replication_time(&Ctx::background(), Timestamp::from_secs_nanos(1_700_000_000, 0));
    let error = store.policy_db_set(&stale, key, "reports").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "{error:#}");
    let (mapping, _) = store.get_mapped_policy("reader", false);
    assert_eq!(mapping.policies, "audit", "the newer mapping stands");
}

#[tokio::test]
async fn a_replicated_policy_deletion_older_than_the_stored_document_is_refused() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();

    let stale = with_iam_replication_time(&Ctx::background(), Timestamp::from_secs_nanos(1_700_000_000, 0));
    let error = store.delete_policy(&stale, "audit", false).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "{error:#}");
    assert_eq!(store.get_policy_doc("audit").unwrap().policy, audit_policy());
}

#[tokio::test]
async fn listing_policies_for_a_request_that_went_away_reports_the_cancellation() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let request = Ctx::background().child();
    request.cancel();

    let error = store.list_policies(&request, "").await.unwrap_err();
    assert!(error.downcast_ref::<s3lite_ctx::CtxError>().is_some(), "{error:#}");

    let error = store.list_policy_docs(&request, "").await.err().unwrap();
    assert!(error.downcast_ref::<s3lite_ctx::CtxError>().is_some(), "{error:#}");
}

#[tokio::test]
async fn a_deleted_policy_keeps_the_mapping_of_an_account_the_store_does_not_own() {
    let app = Box::leak(Box::new(AppState::new()));
    let objects = Arc::new(fixture::MemoryObjects::default());
    let storage = new_iam_object_store(Some(objects), LDAP_USERS_SYS_TYPE.to_owned(), AuthCtx::of(app));
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.lock().await.iam_user_policy_map.insert("reader".to_string(), new_mapped_policy("audit"));

    store.policy_notification_handler(&ctx, "audit").await.unwrap();

    let (mapping, found) = store.get_mapped_policy("reader", false);
    assert!(found, "an LDAP account keeps its mapping; only the policy name leaves it");
    assert!(mapping.policies.is_empty(), "the policy name leaves the mapping: {0}", mapping.policies);
}

#[tokio::test]
async fn a_mapping_the_store_reports_as_absent_is_still_dropped_from_the_cache() {
    let (storage, _) = local_objects();
    let store = store_that_loses_every_record_it_writes(storage);
    let ctx = Ctx::background();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.lock().await.iam_user_policy_map.insert("reader".to_string(), new_mapped_policy("audit"));

    store.policy_db_set(&ctx, key, "").await.unwrap();

    let (_, found) = store.get_mapped_policy("reader", false);
    assert!(!found, "the absent mapping is gone from the cache");
}

#[tokio::test]
async fn a_policy_document_the_store_reports_as_absent_is_dropped_from_the_cache() {
    let (storage, _) = local_objects();
    let store = store_that_loses_every_record_it_writes(storage);
    let ctx = Ctx::background();
    store.lock().await.iam_policy_docs_map.insert("audit".to_string(), new_policy_doc(audit_policy()));

    store.delete_policy(&ctx, "audit", false).await.unwrap();

    assert!(s3lite_errkit::has(&store.get_policy_doc("audit").err().unwrap(), &IamError::NoSuchPolicy));
}

#[tokio::test]
async fn the_policy_lookup_reports_a_group_mapping_the_store_cannot_read() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_users_to_group(&ctx, "auditors", Vec::new()).await.unwrap();

    objects.fail_next_read(&get_mapped_policy_path("auditors", REG_USER, true), StorageError::FaultyDisk);

    let error = store.policy_db_get("reader", &["auditors".to_string()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "the group mapping read failed: {error:#}");
}

#[tokio::test]
async fn detaching_the_last_policy_of_an_account_the_store_reports_as_absent_clears_the_cache() {
    let (storage, _) = local_objects();
    let store = store_that_loses_every_record_it_writes(storage);
    let ctx = Ctx::background();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.lock().await.iam_user_policy_map.insert("reader".to_string(), new_mapped_policy("audit"));

    store.policy_db_update(&ctx, key, vec!["audit".to_string()], false).await.unwrap();

    let (_, found) = store.get_mapped_policy("reader", false);
    assert!(!found);
}
