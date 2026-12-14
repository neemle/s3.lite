use s3lite_iam_store::{IAMStoreSys, admin_types, with_iam_replication_time};
use s3lite_types::reloc::iam::UpdateServiceAccountOpts;
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_iam_store::pkg::policy::Policy;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::IamError;
use super::admin_endpoints::service_credentials;
use s3lite_iam_store::iam_store::SvcAcctError;

// The edits an admin can ask for on a stored service account: what a refused
// edit reports, and which access keys a replicated snapshot may take over.

async fn store_with_service_account() -> IAMStoreSys {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "unit-test-boss-secret".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default() };
    store.add_user(&ctx, "boss", request).await.unwrap();
    store.add_service_account(&ctx, service_credentials("svc-key", "boss", "boss-subject", "", crate::keys::service_secret())).await.unwrap();
    store
}

#[tokio::test]
async fn updating_a_service_account_with_an_impossible_secret_key_reports_it_and_stores_nothing() {
    let store = store_with_service_account().await;
    let ctx = Ctx::background();

    let error = store.update_service_account(&ctx, "svc-key", UpdateServiceAccountOpts { secret_key: "short".into(), ..Default::default() }).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &auth::CredentialError::InvalidSecretKeyLength), "{error:#}");
    let (stored, found) = store.get_user("svc-key");
    assert!(found, "the refused edit must not remove the account");
    assert_eq!(stored.credentials.secret_key, crate::keys::service_secret(), "the account keeps the secret the edit wanted to replace");
}

#[tokio::test]
async fn updating_a_service_account_with_an_expiration_that_is_too_soon_reports_it() {
    let store = store_with_service_account().await;
    let ctx = Ctx::background();
    let issued = store.get_user("svc-key").0.credentials.expiration.clone();
    assert!(!issued.is_zero(), "the account was issued with an expiration");

    let error = store.update_service_account(&ctx, "svc-key", UpdateServiceAccountOpts { expiration: Some(Timestamp::now()), ..Default::default() }).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &SvcAcctError::InvalidExpiration), "{error:#}");
    let (stored, found) = store.get_user("svc-key");
    assert!(found, "the refused edit must not remove the account");
    assert_eq!(stored.credentials.expiration, issued, "and it keeps the expiration it had");
}

#[tokio::test]
async fn updating_a_service_account_with_a_session_policy_of_an_unknown_version_reports_it() {
    let store = store_with_service_account().await;
    let ctx = Ctx::background();
    let policy = Policy::unmarshal_json(br#"{"Version":"2008-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::audit"
    }]}"#).unwrap();

    let error = store.update_service_account(&ctx, "svc-key", UpdateServiceAccountOpts { session_policy: Some(policy), ..Default::default() }).await.unwrap_err();

    assert_eq!(error.to_string(), "invalid version '2008-10-17'", "the policy is refused before the account is rewritten");
    let (stored, found) = store.get_user("svc-key");
    assert!(found, "the refused edit must not remove the account");
    assert_eq!(stored.credentials.access_key, "svc-key");
}

#[tokio::test]
async fn a_replicated_snapshot_replaces_the_service_account_it_carries() {
    let store = store_with_service_account().await;
    let ctx = with_iam_replication_time(&Ctx::background(), Timestamp::from_secs_nanos(4_000_000_000, 0));
    let mut replacement = service_credentials("svc-key", "boss", "boss-subject", "", crate::keys::service_secret());
    replacement.name = "peer snapshot".into();

    store.add_service_account(&ctx, replacement).await.unwrap();

    let (stored, found) = store.get_user("svc-key");
    assert!(found, "the key is still there");
    assert_eq!(stored.credentials.name, "peer snapshot", "the snapshot replaced the account rather than being refused for the taken key");
}

#[tokio::test]
async fn a_replicated_snapshot_never_takes_the_key_of_a_plain_account() {
    let store = store_with_service_account().await;
    let ctx = with_iam_replication_time(&Ctx::background(), Timestamp::from_secs_nanos(4_000_000_000, 0));
    let snapshot = service_credentials("boss", "boss", "boss-subject", "", crate::keys::service_secret());

    let error = store.add_service_account(&ctx, snapshot).await.unwrap_err();

    assert_eq!(error.to_string(), "Specified service account action is not allowed: the service account access key is taken by another user", "a plain account is not a service account the peer may overwrite");
    let (stored, found) = store.get_user("boss");
    assert!(found, "the plain account is untouched");
    assert!(!stored.credentials.is_service_account(), "and it is still a plain account");
}

#[tokio::test]
async fn a_local_create_refuses_an_access_key_that_is_already_a_service_account() {
    let store = store_with_service_account().await;
    let ctx = Ctx::background();
    let taken = service_credentials("svc-key", "boss", "boss-subject", "", crate::keys::service_secret());

    let error = store.add_service_account(&ctx, taken).await.unwrap_err();

    assert!(error.to_string().contains("already taken"), "a local create never replaces a key: {error:#}");
}

#[tokio::test]
async fn a_service_account_cannot_be_created_for_another_service_account() {
    let store = store_with_service_account().await;
    let ctx = Ctx::background();
    let nested = service_credentials("nested-key", "svc-key", "svc-key", "", crate::keys::nested_secret());

    let error = store.add_service_account(&ctx, nested).await.unwrap_err();

    assert_eq!(error.to_string(), "Specified service account action is not allowed: unable to create a service account for another service account", "the parent must be a real account");
    assert!(!store.rlock().iam_users_map.contains_key("nested-key"), "and nothing was stored for it");
}

#[tokio::test]
async fn a_status_change_for_an_empty_access_key_is_refused_as_an_unknown_account() {
    let store = store_with_service_account().await;
    let ctx = Ctx::background();

    let error = store.set_user_status(&ctx, "", admin_types::ACCOUNT_ENABLED).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser), "the empty key names no account: {error:#}");
}
