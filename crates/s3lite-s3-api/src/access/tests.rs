use super::*;
use http::{HeaderMap, Method, Uri};
use s3lite_services::cmd::new_iam_handle;

#[tokio::test]
async fn a_ready_iam_store_returns_the_active_users_secret_and_refuses_a_disabled_user() {
    use crate::doubles_tests::ScriptedObjects;
    use s3lite_services::cmd::iam_system;
    use s3lite_types::reloc::iam::new_user_identity;
    use std::sync::Arc;

    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    state.iam.iam_sys.svc_set(Some(new_iam_handle(AuthCtx::of(state))));
    let iam = iam_system(&state.iam);
    iam.init_store(Arc::new(ScriptedObjects::default()), None);
    let active = auth::create_credentials("active-user", "active-secret").unwrap();
    let mut disabled = auth::create_credentials("disabled-user", "disabled-secret").unwrap();
    disabled.status = auth::ACCOUNT_OFF.into();
    let mut expired = auth::create_credentials("expired-session", "expired-secret").unwrap();
    expired.session_token = "expired-session-token".into();
    expired.expiration = s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap();
    {
        let store = iam.store();
        let mut cache = store.lock().await;
        for credentials in [active.clone(), disabled.clone()] {
            cache.iam_users_map.insert(credentials.access_key.clone(), new_user_identity(credentials));
        }
        cache.iam_sts_accounts_map.insert(expired.access_key.clone(), new_user_identity(expired.clone()));
    }
    iam.config_loaded.cancel();
    let auth = IamAuth { state };

    let secret = auth.get_secret_key(&active.access_key).await.unwrap();
    let refusal = auth.get_secret_key(&disabled.access_key).await.unwrap_err();
    let expired = auth.get_secret_key(&expired.access_key).await.unwrap_err();

    assert_eq!(secret.expose(), active.secret_key);
    assert_eq!(refusal.code(), from_code(ERR_ACCESS_KEY_DISABLED).code());
    assert_eq!(expired.code(), from_code(ERR_INVALID_ACCESS_KEY_ID).code());
}

#[tokio::test]
async fn the_root_secret_is_available_and_other_keys_wait_for_iam_startup() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    *state.iam.active_cred.write() = auth::create_credentials("test-root", "test-root-secret").unwrap();
    let auth = IamAuth { state };

    let secret = auth.get_secret_key("test-root").await.unwrap();
    assert_eq!(secret.expose(), "test-root-secret");
    let starting = auth.get_secret_key("test-user").await.unwrap_err();
    assert_eq!(starting.code(), from_code(ERR_SERVER_NOT_INITIALIZED).code());

    state.iam.iam_sys.svc_set(Some(new_iam_handle(AuthCtx::of(state))));
    let initializing = auth.get_secret_key("test-user").await.unwrap_err();
    assert_eq!(initializing.code(), from_code(ERR_IAM_NOT_INITIALIZED).code());
}

#[test]
fn presigned_object_requests_check_the_region_and_discovery_requests_accept_other_regions() {
    let state = AppState::new();
    state.cells.cfg.site.write().region = "eu-west-1".into();
    let host = state.host_ports();
    let url =
        Uri::from_static("/records/archive?X-Amz-Credential=test-user%2F20261130%2Fus-east-1%2Fs3%2Faws4_request");
    let head = ReqHead::new(&Method::GET, &url, &HeaderMap::new(), "", true);

    let failure = check_region(host, &head, "GetObject").unwrap_err();

    assert_eq!(failure.code(), from_code(ERR_AUTHORIZATION_HEADER_MALFORMED).code());
    assert!(failure.message().unwrap().contains("eu-west-1"));
    assert!(check_region(host, &head, "ListBuckets").is_ok());
    assert!(check_region(host, &head, "GetBucketLocation").is_ok());
}

#[test]
fn browser_form_uploads_check_the_region_in_the_credential_scope() {
    let state = AppState::new();
    state.cells.cfg.site.write().region = "eu-west-1".into();
    let host = state.host_ports();

    let different = check_form_region(host, "test-user/20261130/us-east-1/s3/aws4_request");
    let same = check_form_region(host, "test-user/20261130/eu-west-1/s3/aws4_request");

    assert_eq!(
        different.unwrap_err().code(),
        from_code(ERR_AUTHORIZATION_HEADER_MALFORMED).code()
    );
    assert!(same.is_ok());
}

#[tokio::test]
async fn a_policy_that_only_allows_object_downloads_cannot_read_bucket_versioning() {
    use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
    use s3lite_services::pkg::policy;
    use s3lite_types::cmd::BucketInfo;
    use tower::ServiceExt as _;

    let (template, objects, metadata) = request_with_metadata(
        "GetBucketVersioning",
        ("records", ""),
        Method::GET,
        "/records?versioning",
        HeaderMap::new(),
        (),
        ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() },
        ScriptPolicy { only: Some(vec![policy::GET_OBJECT_ACTION]), ..Default::default() },
        ScriptMetadata::default(),
    );
    let state = Prepared::of(&template.extensions).state;
    let request = http::Request::get("/records?versioning")
        .header("host", "s3.example")
        .body(axum::body::Body::empty())
        .unwrap();

    let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

    assert_eq!(response.status(), http::StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>AccessDenied</Code>"));
    assert!(objects.asked().is_empty());
    assert!(!metadata.calls.lock().iter().any(|call| call == "get_versioning_value"));
}
