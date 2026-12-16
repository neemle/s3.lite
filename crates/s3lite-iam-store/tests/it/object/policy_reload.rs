use s3lite_types::reloc::iam::{IamRevision, get_policy_doc_path, new_user_identity};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::IamError;
use s3lite_iam_store::pkg::policy;

// The periodic reload reads the records that are on disk, so a record older than
// a deletion the revision index already saw must not bring the item back.

#[tokio::test]
async fn a_policy_the_revision_index_calls_deleted_is_pruned_from_the_reloaded_cache() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    assert_eq!(store.get_policy_doc("audit").unwrap().policy, audit_policy());

    // A newer deletion of the same path, as a peer's tombstone leaves it in the index.
    let tombstone = IamRevision { deleted: true, updated_at: Timestamp::from_secs_nanos(2_000_000_000, 0), ..Default::default() };
    store.revision_index().observe(&get_policy_doc_path("audit"), &serde_json::to_vec(&tombstone).unwrap());

    store.load_iam_cache(&ctx, false).await.unwrap();

    let error = store.get_policy_doc("audit").err().unwrap();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchPolicy));
    assert!(!store.rlock().iam_policy_docs_map.contains_key("audit"));
}

#[tokio::test]
async fn a_deleted_override_of_a_built_in_policy_falls_back_to_its_native_definition() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let built_in = policy::DEFAULT_POLICIES[0].name.clone();
    store.set_policy(&ctx, &built_in, audit_policy()).await.unwrap();
    assert_eq!(store.get_policy_doc(&built_in).unwrap().policy, audit_policy());

    let tombstone = IamRevision { deleted: true, updated_at: Timestamp::from_secs_nanos(2_000_000_000, 0), ..Default::default() };
    store.revision_index().observe(&get_policy_doc_path(&built_in), &serde_json::to_vec(&tombstone).unwrap());

    store.load_iam_cache(&ctx, false).await.unwrap();

    let doc = store.get_policy_doc(&built_in).unwrap();
    assert!(!doc.deleted);
    assert_eq!(doc.policy, policy::DEFAULT_POLICIES[0].definition);
}

#[tokio::test]
async fn a_live_temporary_credential_keeps_its_grant_through_the_periodic_reload() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let key = "AKIASTSKEY0000000002";
    {
        let mut cache = store.lock().await;
        let mut credentials = auth::Credentials::default();
        credentials.access_key = key.to_string();
        credentials.session_token = "token".to_string();
        credentials.expiration = Timestamp::now() + std::time::Duration::from_secs(3600);
        cache.iam_sts_accounts_map.insert(key.to_string(), new_user_identity(credentials));
    }

    store.load_iam_cache(&ctx, false).await.unwrap();

    let (identity, found) = store.get_user(key);
    assert!(found);
    assert_eq!(identity.credentials.access_key, key);
}
