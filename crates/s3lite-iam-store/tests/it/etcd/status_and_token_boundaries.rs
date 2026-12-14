use s3lite_iam_store::AuthPorts;
use s3lite_iam_store::admin_types;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::UpdateServiceAccountOpts;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::IamError;
use super::credential_workflows::{add_reader, local_iam_sys, session_credentials};

use s3lite_iam_store::internal::auth;
#[tokio::test]
async fn setting_the_status_of_an_account_rejects_an_unknown_status_and_a_temporary_credential() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;

    let unknown = store.set_user_status(&ctx, "reader", admin_types::AccountStatus::from_static("suspended")).await.unwrap_err();
    assert!(s3lite_errkit::has(&unknown, &RequestError::InvalidArgument), "{unknown:#}");
    assert_eq!(store.get_user("reader").0.credentials.status, auth::ACCOUNT_ON.to_string());

    let token = session_credentials(&store, "report-token", "reader", "report-job");
    store.set_temp_user(&ctx, "report-token", token, "").await.unwrap();
    let refused = store.set_user_status(&ctx, "report-token", admin_types::ACCOUNT_DISABLED).await.unwrap_err();
    assert!(!store.get_user("report-token").0.credentials.status.to_lowercase().contains("off"), "the token keeps its own state: {refused:#}");
}

#[tokio::test]
async fn updating_a_service_account_for_a_key_that_holds_a_regular_user_is_reported_as_missing() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;

    let error = store.update_service_account(&ctx, "reader", UpdateServiceAccountOpts::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchServiceAccount), "{error:#}");
    assert!(store.get_user("reader").1, "the regular user is untouched");
}

#[tokio::test]
async fn listing_access_keys_never_publishes_the_session_token_of_a_temporary_account() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let token = session_credentials(&store, "report-token", "reader", "report-job");
    store.set_temp_user(&ctx, "report-token", token, "").await.unwrap();

    let listed = store.list_access_keys(&ctx).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].access_key, "report-token");
    assert_eq!(listed[0].claims, store.get_user("report-token").0.credentials.claims, "a verifying token still gives its own claims");
    assert!(listed[0].session_token.is_empty(), "the session token is never published");
    assert!(!listed[0].claims.is_empty());

    let cached_claims = listed[0].claims.clone();
    *store.auth.active_cred().write() = auth::create_credentials("local-root", "rotated-signing-key").unwrap();

    let keys = store.list_access_keys(&ctx).await.unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].access_key, "report-token");
    assert!(keys[0].session_token.is_empty(), "an account whose token no longer verifies is listed without its token");
    assert_eq!(keys[0].claims, cached_claims, "a token that no longer verifies keeps the claims the cache already held");
    assert!(keys[0].secret_key.is_empty(), "the secret of a listed account is always cleared");
}

#[tokio::test]
async fn listing_access_keys_reads_the_claims_of_a_temporary_account_from_its_own_token() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let token = session_credentials(&store, "report-token", "reader", "report-job");
    store.set_temp_user(&ctx, "report-token", token, "").await.unwrap();

    // A claim the cache holds but the token does not: only reading the token can remove it.
    {
        let mut cache = store.lock().await;
        let mut cached = cache.iam_sts_accounts_map.get("report-token").cloned().unwrap();
        cached.credentials.claims.insert("cached-only".to_string(), serde_json::json!("stale"));
        cache.iam_sts_accounts_map.insert("report-token".to_string(), cached);
    }

    let listed = store.list_access_keys(&ctx).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].access_key, "report-token");
    assert!(!listed[0].claims.contains_key("cached-only"), "the claims of a temporary account come from its own token, not from the cache: {:?}", listed[0].claims);
    assert!(listed[0].session_token.is_empty(), "and the token itself is never published");
}
