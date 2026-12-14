use s3lite_iam_store::AuthPorts;
use s3lite_iam_store::{
    AuthCtx, IAMObjectStore, INHERITED_POLICY_TYPE, PARENT_CLAIM, ROLE_ARN_CLAIM, SUB_CLAIM, admin_types,
    iam_policy_claim_name_sa,
};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::{STS_USER, SVC_USER, UpdateServiceAccountOpts, get_user_identity_path, new_user_identity};
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use s3lite_iam_store::iam_store::ParentUserInfo;

// The admin endpoints of IAMStoreSys over the object backend: what a listing publishes for a
// temporary credential, and what a change refuses before it touches storage.

fn names(values: &[&str]) -> s3lite_iam_store::s3_client::pkg::set::StringSet {
    s3lite_iam_store::s3_client::pkg::set::create_string_set(values.iter().copied())
}

// The object fixture starts with an empty root credential, so a session token would have nothing
// to be signed with: every test that needs a temporary account gives the node a real one first.
fn install_root(auth: AuthCtx<'static>) -> String {
    let secret = crate::keys::signing_key().to_string();
    *auth.active_cred().write() = auth::create_credentials("local-root", &secret).unwrap();
    secret
}

// A temporary (STS) credential: its session token is signed with the signing key of the node, so
// its claims can be read back exactly as the store reads them.
pub(super) fn temporary_credentials(auth: AuthCtx<'static>, key: &str, parent: &str) -> auth::Credentials {
    let expiry = Timestamp::now().0.timestamp() + 900;
    let mut claims = serde_json::Map::from_iter([
        ("exp".to_string(), serde_json::json!(expiry)),
        (PARENT_CLAIM.to_string(), serde_json::json!(parent)),
    ]);
    let signing_key = install_root(auth);
    let mut credentials =
        auth::create_new_credentials_with_metadata(key, crate::keys::token_secret(), &mut claims, &signing_key).unwrap();
    credentials.parent_user = parent.to_owned();
    credentials.claims = claims.clone().into_iter().collect();
    credentials
}

// A service account: its session token is signed with its own secret, which is also the key the
// store uses to read it back.
pub(super) fn service_credentials(
    key: &str,
    parent: &str,
    subject: &str,
    role_arn: &str,
    token_secret: &str,
) -> auth::Credentials {
    let mut claims = serde_json::Map::from_iter([
        (PARENT_CLAIM.to_string(), serde_json::json!(parent)),
        (SUB_CLAIM.to_string(), serde_json::json!(subject)),
        (iam_policy_claim_name_sa(), serde_json::json!(INHERITED_POLICY_TYPE)),
    ]);
    if !role_arn.is_empty() {
        claims.insert(ROLE_ARN_CLAIM.to_string(), serde_json::json!(role_arn));
    }
    let secret = crate::keys::service_secret();
    let mut credentials =
        auth::create_new_credentials_with_metadata(key, secret, &mut claims, token_secret).unwrap();
    credentials.parent_user = parent.to_owned();
    credentials.claims = claims.clone().into_iter().collect();
    credentials
}

#[tokio::test]
async fn listing_access_keys_reads_the_claims_of_a_temporary_account_from_its_own_token() {
    let (storage, _objects) = local_objects();
    let auth = storage.auth;
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let credentials = temporary_credentials(auth, "audit-token", "reader");
    store.set_temp_user(&ctx, "audit-token", credentials, "").await.unwrap();

    // A claim the cache holds but the token does not: only reading the token can remove it.
    let backend = store.iam_storage_api.as_any().downcast_ref::<IAMObjectStore>().unwrap();
    {
        let mut cache = backend.iam_cache.write();
        let mut cached = cache.iam_sts_accounts_map.get("audit-token").cloned().unwrap();
        cached.credentials.claims.insert("cached-only".to_string(), serde_json::json!("stale"));
        cache.iam_sts_accounts_map.insert("audit-token".to_string(), cached);
    }

    let listed = store.list_access_keys(&ctx).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].access_key, "audit-token");
    assert!(listed[0].session_token.is_empty(), "the session token is never published");
    assert!(listed[0].secret_key.is_empty(), "the secret is never published");
    assert!(!listed[0].claims.contains_key("cached-only"), "the claims come from the token, not the cache");
    assert_eq!(listed[0].claims.get(PARENT_CLAIM), Some(&serde_json::json!("reader")));
    assert_eq!(listed[0].claims.get("accessKey"), Some(&serde_json::json!("audit-token")));
}

#[tokio::test]
async fn listing_access_keys_keeps_the_cached_claims_of_an_account_whose_token_no_longer_verifies() {
    let (storage, _objects) = local_objects();
    let auth = storage.auth;
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let credentials = temporary_credentials(auth, "audit-token", "reader");
    store.set_temp_user(&ctx, "audit-token", credentials, "").await.unwrap();

    // A claim only the cache holds: it stays where it is when the token can no longer be read.
    let backend = store.iam_storage_api.as_any().downcast_ref::<IAMObjectStore>().unwrap();
    {
        let mut cache = backend.iam_cache.write();
        let mut cached = cache.iam_sts_accounts_map.get("audit-token").cloned().unwrap();
        cached.credentials.claims.insert("cached-only".to_string(), serde_json::json!("stale"));
        cache.iam_sts_accounts_map.insert("audit-token".to_string(), cached);
    }

    *auth.active_cred().write() = auth::create_credentials("local-root", "rotated-signing-key").unwrap();
    let after = store.list_access_keys(&ctx).await.unwrap();
    assert_eq!(after.len(), 1, "the account is listed even though its token no longer verifies");
    assert_eq!(after[0].access_key, "audit-token");
    assert!(after[0].session_token.is_empty());
    assert_eq!(after[0].claims.get("cached-only"), Some(&serde_json::json!("stale")), "the claims of the cache are kept when the token cannot be read");
}

#[tokio::test]
async fn refreshing_the_groups_of_a_long_term_credential_is_refused() {
    let (storage, _objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(&ctx, "reader", request).await.unwrap();

    let long_term = auth::create_credentials("reader", "unit-test-reader-secret").unwrap();
    let refused = store.refresh_user_groups(&ctx, long_term, vec!["auditors".into()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &RequestError::InvalidArgument), "{refused:#}");
}

#[tokio::test]
async fn refreshing_the_groups_of_an_account_that_changed_parent_writes_nothing() {
    let (storage, _objects) = local_objects();
    let auth = storage.auth;
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let credentials = temporary_credentials(auth, "audit-token", "reader");
    store.set_temp_user(&ctx, "audit-token", credentials.clone(), "").await.unwrap();

    let moved = temporary_credentials(auth, "audit-token", "another-owner");
    let gone = store.refresh_user_groups(&ctx, moved, vec!["auditors".into()]).await.unwrap();
    assert!(!gone, "an account whose parent changed is left alone in storage and reports no write");

    let changed = store.refresh_user_groups(&ctx, credentials.clone(), vec!["auditors".into()]).await.unwrap();
    assert!(changed, "the same account with its own parent gets its groups");
    let again = store.refresh_user_groups(&ctx, credentials, vec!["auditors".into()]).await.unwrap();
    assert!(!again, "the groups it already has are not written twice");
}

#[tokio::test]
async fn forgetting_a_cached_identity_drops_only_the_entry_of_the_kind_named() {
    let (storage, _objects) = local_objects();
    let auth = storage.auth;
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let credentials = temporary_credentials(auth, "shared-key", "reader");
    store.set_temp_user(&ctx, "shared-key", credentials, "").await.unwrap();

    let backend = store.iam_storage_api.as_any().downcast_ref::<IAMObjectStore>().unwrap();
    {
        let mut cache = backend.iam_cache.write();
        let mut same_key_user = auth::create_credentials("shared-key", "unit-test-reader-secret").unwrap();
        same_key_user.parent_user = "reader".into();
        cache.iam_users_map.insert("shared-key".to_string(), new_user_identity(same_key_user));
        assert!(cache.iam_sts_accounts_map.contains_key("shared-key"));

        store.forget_cached_identity(&mut cache, "shared-key", STS_USER);
        assert!(!cache.iam_sts_accounts_map.contains_key("shared-key"), "the temporary entry is gone");
        assert!(cache.iam_users_map.contains_key("shared-key"), "the long-term entry of the same key is kept");
    }
}

#[tokio::test]
async fn updating_a_service_account_for_a_key_of_another_kind_is_reported_as_missing() {
    let (storage, _objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    store.add_user(&ctx, "reader", request).await.unwrap();

    let refused = store.update_service_account(&ctx, "reader", UpdateServiceAccountOpts::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &IamError::NoSuchServiceAccount), "{refused:#}");
    assert!(store.get_user("reader").1, "the regular user is untouched");
}

#[tokio::test]
async fn updating_a_service_account_reports_a_storage_failure_as_it_is() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let account = service_credentials("audit-key", "reader", "reader-subject", "", crate::keys::service_secret());
    store.add_service_account(&ctx, account).await.unwrap();

    objects.fail_next_read(&get_user_identity_path("audit-key", SVC_USER), StorageError::FaultyDisk);
    let failure = store
        .update_service_account(&ctx, "audit-key", UpdateServiceAccountOpts { name: "renamed".into(), ..Default::default() })
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::FaultyDisk), "{failure:#}");
}

#[tokio::test]
async fn the_parent_users_of_derived_credentials_are_collected_once_per_parent() {
    let (storage, _objects) = local_objects();
    let auth = storage.auth;
    install_root(auth);
    let root = auth.active_cred().read().access_key.clone();
    {
        let mut cache = storage.iam_cache.write();
        let mut long_term = auth::create_credentials("reader", "unit-test-reader-secret").unwrap();
        long_term.parent_user = "someone".into();
        cache.iam_users_map.insert("reader".to_string(), new_user_identity(long_term));

        // A service account without a session token: nothing to read a parent from.
        let mut tokenless = service_credentials("tokenless", "reader", "reader-subject", "", &String::new());
        tokenless.session_token = String::new();
        cache.iam_users_map.insert("tokenless".to_string(), new_user_identity(tokenless));

        // A service account whose token cannot be read.
        let mut unreadable = service_credentials("unreadable", "reader", "reader-subject", "", &String::new());
        unreadable.session_token = "not-a-verified-token".into();
        cache.iam_users_map.insert("unreadable".to_string(), new_user_identity(unreadable));

        // A temporary credential with no parent, and one whose parent is the root credential.
        let mut orphan = temporary_credentials(auth, "orphan", "");
        orphan.parent_user = String::new();
        cache.iam_sts_accounts_map.insert("orphan".to_string(), new_user_identity(orphan));
        let under_root = temporary_credentials(auth, "under-root", &root);
        cache.iam_sts_accounts_map.insert("under-root".to_string(), new_user_identity(under_root));

        // Two service accounts of the same parent with two different roles.
        let first = service_credentials("audit-a", "reader", "reader-subject", "arn:aws:iam::1:role/a", crate::keys::service_secret());
        let second = service_credentials("audit-b", "reader", "reader-subject", "arn:aws:iam::1:role/b", crate::keys::service_secret());
        cache.iam_users_map.insert("audit-a".to_string(), new_user_identity(first));
        cache.iam_users_map.insert("audit-b".to_string(), new_user_identity(second));
    }

    let store = object_store_sys(storage);
    let parents: HashMap<String, ParentUserInfo> = store.get_all_parent_users();
    assert_eq!(parents.keys().map(|key| key.as_str()).collect::<Vec<_>>(), vec!["reader"], "one entry per parent, the rest skipped");
    let info = &parents["reader"];
    assert_eq!(info.sub_claim_value, "reader-subject");
    assert!(
        info.role_arns.equals(&names(&["arn:aws:iam::1:role/a", "arn:aws:iam::1:role/b"])),
        "the roles of both accounts are unioned: {:?}",
        info.role_arns
    );
}