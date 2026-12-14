use s3lite_types::reloc::iam::{
    IamRevision, REG_USER, STS_USER, get_mapped_policy_path, get_user_identity_path, new_mapped_policy,
    new_user_identity,
};
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;

// The periodic load drops what the revision index already knows another node
// deleted, even while the cache still holds the account.

#[tokio::test]
async fn a_temporary_credential_the_revision_index_calls_deleted_leaves_the_cache() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let key = "AKIASTSKEY0000000001";
    {
        let mut cache = store.lock().await;
        let mut credentials = auth::Credentials::default();
        credentials.access_key = key.to_string();
        credentials.session_token = "token".to_string();
        credentials.expiration = Timestamp::now() + std::time::Duration::from_secs(3600);
        cache.iam_sts_accounts_map.insert(key.to_string(), new_user_identity(credentials));
    }
    assert!(store.get_user(key).1);

    let tombstone = IamRevision { deleted: true, ..Default::default() };
    store.revision_index().observe(&get_user_identity_path(key, STS_USER), &serde_json::to_vec(&tombstone).unwrap());

    store.load_iam_cache(&ctx, false).await.unwrap();
    let (identity, found) = store.get_user(key);
    assert!(!found);
    assert!(identity.credentials.access_key.is_empty());
}

#[tokio::test]
async fn a_deleted_group_policy_mapping_is_skipped_by_the_cache_load() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let mut mapping = new_mapped_policy("audit");
    mapping.deleted = true;
    objects.insert(&get_mapped_policy_path("auditors", REG_USER, true), serde_json::to_vec(&mapping).unwrap(), Timestamp::now());

    store.load_iam_cache(&ctx, true).await.unwrap();
    let (mapping, found) = store.get_mapped_policy("auditors", true);
    assert!(!found);
    assert!(mapping.policies.is_empty());
    assert!(store.rlock().iam_group_policy_map.is_empty());
}