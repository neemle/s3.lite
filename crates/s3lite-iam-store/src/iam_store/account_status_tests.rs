use super::*;
use crate::iam_object_store::object_backend_tests::{local_objects, object_store_sys};
use s3lite_time::Timestamp;

// Which accounts the administration may change the status of, and what a plain add does to an
// account the cache already holds.

fn session(access_key: &str, parent_user: &str) -> auth::Credentials {
    let mut credentials = auth::Credentials::default();
    credentials.access_key = access_key.to_string();
    credentials.parent_user = parent_user.to_string();
    credentials.session_token = "unit-test-session-token".to_string();
    credentials.expiration = Timestamp::now() + std::time::Duration::from_secs(3600);
    credentials
}

fn service(access_key: &str, parent_user: &str) -> auth::Credentials {
    let mut credentials = auth::Credentials::default();
    credentials.access_key = access_key.to_string();
    credentials.parent_user = parent_user.to_string();
    credentials.claims.insert(auth::IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::Value::Bool(true));
    credentials
}

#[tokio::test]
async fn add_user_replaces_a_plain_account_the_cache_already_holds() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    {
        let mut cache = store.lock().await;
        cache.iam_users_map.insert("reader".to_string(), new_user_identity(auth::create_credentials("reader", "unit-test-old-secret").unwrap()));
    }

    store.add_user(&ctx, "reader", admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-new-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }).await.unwrap();

    let cache = store.rlock();
    assert_eq!(cache.iam_users_map["reader"].credentials.secret_key, "unit-test-new-secret", "the stored record was replaced");
    assert_eq!(cache.iam_users_map["reader"].credentials.status, auth::ACCOUNT_ON);
}

#[tokio::test]
async fn a_status_that_is_neither_enabled_nor_disabled_is_refused() {
    let store = object_store_sys(local_objects().0);
    let ctx = Ctx::background();

    let error = store.set_user_status(&ctx, "reader", admin_types::AccountStatus::from_static("paused")).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
}

#[tokio::test]
async fn the_status_of_a_cached_session_is_not_the_status_of_an_account() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    {
        let mut cache = store.lock().await;
        cache.iam_users_map.insert("report-token".to_string(), new_user_identity(session("report-token", "reader")));
    }

    let error = store.set_user_status(&ctx, "report-token", admin_types::ACCOUNT_DISABLED).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed), "{error:#}");
    assert!(store.rlock().iam_users_map.contains_key("report-token"), "the session is left alone");
}

#[tokio::test]
async fn a_service_account_record_is_not_reached_through_a_plain_user_key() {
    let (storage, _) = local_objects();
    let ctx = Ctx::background();
    storage.save_iam_config(&ctx, &new_user_identity(service("svc-reader", "reader")), &get_user_identity_path("svc-reader", REG_USER), Vec::new()).await.unwrap();

    let store = object_store_sys(storage);
    let error = store.set_user_status(&ctx, "svc-reader", admin_types::ACCOUNT_DISABLED).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed), "{error:#}");
}
