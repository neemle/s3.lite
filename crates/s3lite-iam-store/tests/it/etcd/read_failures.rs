use s3lite_iam_store::AuthPorts;
use s3lite_iam_store::IAMEtcdStore;
use s3lite_etcd::cmd::ConfigError;
use s3lite_types::reloc::iam::{
    MappedPolicyMap, REG_USER, STS_USER, UserIdentity, get_group_info_path, get_mapped_policy_path,
    get_policy_doc_path, get_user_identity_path, new_policy_doc, new_user_identity,
};
use crate::etcd::local_etcd;
use s3lite_ctx::{Ctx, CtxError};
use std::collections::HashMap;
use super::policy_workflows::reports_policy;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;

#[tokio::test]
async fn a_canceled_policy_reload_is_reported_for_empty_and_populated_storage() {
    let (store, _) = local_etcd();
    let ctx = Ctx::background();
    let canceled = ctx.child();
    canceled.cancel();
    let mut docs = HashMap::new();
    let error = store.load_policy_docs(&canceled, &mut docs).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &CtxError::Canceled));

    let document = new_policy_doc(reports_policy());
    store.save_iam_config(&ctx, &document, &get_policy_doc_path("reports"), Vec::new()).await.unwrap();
    let error = store.load_policy_docs(&canceled, &mut docs).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &CtxError::Canceled));
    assert!(docs.is_empty());
}

#[tokio::test]
async fn malformed_etcd_documents_are_errors_instead_of_missing_access_rules() {
    let (store, _) = local_etcd();
    let ctx = Ctx::background();
    let broken_group = get_group_info_path("damaged");
    let broken_policy = get_policy_doc_path("damaged");
    let broken_mapping = get_mapped_policy_path("reader", REG_USER, false);
    for key in [&broken_group, &broken_policy, &broken_mapping] {
        store.client.put(key, b"{", None).await.unwrap();
    }
    let group_error = store.load_groups(&ctx, &mut HashMap::new()).await.unwrap_err();
    assert!(group_error.downcast_ref::<serde_json::Error>().is_some());
    let policy_error = store.load_policy_docs(&ctx, &mut HashMap::new()).await.unwrap_err();
    assert!(policy_error.downcast_ref::<serde_json::Error>().is_some());
    let map = MappedPolicyMap::new();
    let mapping_error = store.load_mapped_policies(&ctx, REG_USER, false, &map).await.unwrap_err();
    assert!(mapping_error.downcast_ref::<serde_json::Error>().is_some());
    assert!(map.is_empty());
}

#[tokio::test]
async fn an_undecodable_policy_value_fails_an_etcd_reload_until_the_record_is_restored() {
    let (storage, _) = local_etcd();
    let ctx = Ctx::background();
    let name = "reports";
    let path = get_policy_doc_path(name);
    let definition = reports_policy();
    storage.save_iam_config(&ctx, &new_policy_doc(definition.clone()), &path, Vec::new()).await.unwrap();
    let store = super::store_workflows::initialized_store(storage);
    store.load_iam_cache(&ctx, true).await.unwrap();
    let storage = store.iam_storage_api.as_any().downcast_ref::<IAMEtcdStore>().unwrap();
    storage.client.put(&path, &[0xff], None).await.unwrap();

    let mut docs = HashMap::new();
    storage.load_policy_docs(&ctx, &mut docs).await.unwrap_err();
    assert!(docs.is_empty());
    assert_eq!(store.get_policy_doc(name).unwrap().policy, definition);

    storage.save_iam_config(&ctx, &new_policy_doc(definition.clone()), &path, Vec::new()).await.unwrap();
    storage.load_policy_docs(&ctx, &mut docs).await.unwrap();
    assert_eq!(docs[name].policy, definition);
}

fn signed_sts_credentials(key: &str, expires_at: i64, signing_key: &str) -> auth::Credentials {
    let mut claims = serde_json::Map::from_iter([("exp".into(), serde_json::json!(expires_at))]);
    let mut credentials =
        auth::create_new_credentials_with_metadata(key, crate::keys::token_secret(), &mut claims, signing_key).unwrap();
    credentials.parent_user = "reader".into();
    credentials
}

#[tokio::test]
async fn etcd_reload_cleans_expired_tokens_and_elapsed_tombstones() {
    let (store, _) = local_etcd();
    let ctx = Ctx::background();
    let expired = 1_700_000_000;
    let mut identity = new_user_identity(signed_sts_credentials("expired-key", expired, crate::keys::signing_key()));
    let path = get_user_identity_path("expired-key", STS_USER);
    store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();
    let tombstone = UserIdentity {
        version: 1,
        deleted: true,
        expires_at: Timestamp::from_secs_nanos(expired, 0),
        ..Default::default()
    };
    let retired = get_user_identity_path("revoked-key", STS_USER);
    store.save_iam_config(&ctx, &tombstone, &retired, Vec::new()).await.unwrap();

    let mut loaded = HashMap::new();
    store.load_users(&ctx, STS_USER, &mut loaded).await.unwrap();
    assert!(loaded.is_empty());
    for gone in [&path, &retired] {
        let error = store.load_iam_config(&ctx, &mut identity, gone).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &ConfigError::NotFound));
    }
}

#[tokio::test]
async fn a_token_from_before_signing_key_rotation_is_skipped_and_kept_in_storage() {
    let (store, _) = local_etcd();
    let ctx = Ctx::background();
    let root = auth::create_credentials("local-root", "unit-test-current-signing-key").unwrap();
    *store.auth.active_cred().write() = root;
    let expiry = Timestamp::now().timestamp() + 900;
    let token = signed_sts_credentials("earlier-key", expiry, crate::keys::previous_signing_key());
    let mut identity = new_user_identity(token.clone());
    let path = get_user_identity_path("earlier-key", STS_USER);
    store.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();

    let mut loaded = HashMap::new();
    store.load_users(&ctx, STS_USER, &mut loaded).await.unwrap();
    assert!(loaded.is_empty());
    store.load_iam_config(&ctx, &mut identity, &path).await.unwrap();
    assert_eq!(identity.credentials.expiration, token.expiration);
    assert!(!identity.deleted);
}
