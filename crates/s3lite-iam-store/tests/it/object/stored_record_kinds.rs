use s3lite_types::reloc::iam::{REG_USER, SVC_USER, UpdateServiceAccountOpts, get_user_identity_path, new_user_identity};
use crate::object::{local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::admin_types;
use s3lite_iam_store::internal::auth;
use s3lite_types::domain::types::IamError;
use super::admin_endpoints::{service_credentials, temporary_credentials};

// The store keeps the kind of an account in the record itself: a key is only what its stored
// credential says it is, and a credential whose own token cannot be read never reaches the cache.

#[tokio::test]
async fn a_key_that_is_not_a_service_account_cannot_be_updated_as_one() {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let long_term = auth::create_credentials("reader", "unit-test-reader-secret").unwrap();
    let path = get_user_identity_path("reader", SVC_USER);
    storage.save_iam_config(&ctx, &new_user_identity(long_term), &path, Vec::new()).await.unwrap();
    let stored = objects.record(&path).expect("the long-term key is stored at the service account path");

    let store = object_store_sys(storage);
    let error = store.update_service_account(&ctx, "reader", UpdateServiceAccountOpts::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchServiceAccount), "the store refuses to edit a long-term key as a service account: {error:#}");
    assert_eq!(objects.record(&path).unwrap(), stored, "the stored record is left exactly as it was");
    assert!(!store.rlock().iam_users_map.contains_key("reader"), "and the refused key never enters the cache");
}

#[tokio::test]
async fn a_status_change_refuses_an_account_that_is_not_a_long_term_one() {
    let (storage, _) = local_objects();
    let auth = storage.auth;
    {
        let mut cache = storage.iam_cache.write();
        cache.iam_users_map.insert("cached-token".to_string(), new_user_identity(temporary_credentials(auth, "cached-token", "reader")));
    }
    let session = temporary_credentials(auth, "stored-token", "reader");
    storage.save_iam_config(&&Ctx::background(), &new_user_identity(session), &get_user_identity_path("stored-token", REG_USER), Vec::new()).await.unwrap();

    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    for account in ["cached-token", "stored-token"] {
        let refused = store.set_user_status(&ctx, account, admin_types::ACCOUNT_DISABLED).await.unwrap_err();
        assert!(s3lite_errkit::has(&refused, &IamError::IAMActionNotAllowed), "{account}: {refused:#}");
    }
    let cache = store.rlock();
    assert!(cache.iam_users_map.contains_key("cached-token"), "the refused account stays as it was");
    assert!(!cache.iam_users_map.contains_key("stored-token"), "and the records that were only read are not cached");
}

#[tokio::test]
async fn a_service_account_whose_token_cannot_be_read_is_not_left_in_the_cache() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let mut account = service_credentials("audit-svc", "reader", "audit-svc", "", "unit-test-token-secret");
    account.session_token = "not-a-token-of-this-site".to_string();

    let error = store.add_service_account(&ctx, account).await.unwrap_err();
    assert!(format!("{error:#}").contains("Authentication failed, check your access credentials"), "the claims of the token are what identifies the account: {error:#}");
    assert!(!store.rlock().iam_users_map.contains_key("audit-svc"),
        "the record was written, so the cache must not keep a credential whose claims it cannot read");
}