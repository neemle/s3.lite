use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_types::reloc::iam::new_user_identity;

// A notification about a deleted parent must reach the credentials derived from
// it, and an unknown access key must stay unknown.

#[tokio::test]
async fn a_parent_deletion_notification_drops_the_service_account_cached_under_it() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    let mut service = auth::Credentials::default();
    service.access_key = "svckey".to_string();
    service.parent_user = "reader".to_string();
    service.claims.insert(auth::IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::Value::Bool(true));
    store.lock().await.iam_users_map.insert("svckey".to_string(), new_user_identity(service));
    assert!(store.get_user("svckey").1);

    store.user_deletion_notification_handler(&ctx, "reader").await.unwrap();

    let (identity, found) = store.get_user("svckey");
    assert!(!found);
    assert!(identity.credentials.access_key.is_empty());
}

#[tokio::test]
async fn looking_up_an_unknown_access_key_reports_nothing_and_caches_nothing() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    store.load_user_by_access_key(&ctx, "AKIAGHOSTKEY000000001").await.unwrap();
    let cache = store.rlock();
    assert!(!cache.iam_users_map.contains_key("AKIAGHOSTKEY000000001"));
    assert!(!cache.iam_sts_accounts_map.contains_key("AKIAGHOSTKEY000000001"));
}