//! An expiry that has passed by the time a service account request is authorized: the request validation refuses a past
//! expiry first, so this is the expiry that passes between the validation and the authorization.
use super::*;
use crate::cmd::rest_kit::RestReq;
use axum::body::Body;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::time::Duration;

fn passed() -> Option<Timestamp> {
    Some(Timestamp::now() - Duration::from_secs(60))
}

fn call(app: &'static AppState) -> AdminCall {
    let request = http::Request::builder().method("PUT").uri("/api/v1/service-accounts").body(Body::empty()).unwrap();
    AdminCall::new(app, "Test", RestReq::new(request), (Ctx::background(), HashMap::new()))
}

async fn refusal(refused: crate::cmd::rest_kit::AdminErr) -> String {
    let body = axum::body::to_bytes(refused.0.into_body(), 1 << 20).await.unwrap();
    String::from_utf8_lossy(&body).into_owned()
}

#[tokio::test]
async fn a_key_whose_expiry_has_passed_is_neither_created_nor_updated() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let handlers = AdminAPIHandlers::of(app);
    let caller = auth::Credentials { access_key: "alice".into(), ..Default::default() };
    let call = call(app);

    let create = admin_types::AddServiceAccountReq { expiration: passed(), ..Default::default() };
    let refused = handlers.authorize_create(&call, (&caller, true), (&create, "alice"), false).await.err().expect("no key is created");
    assert!(refusal(refused).await.contains("unsupported expiration time"));

    let update = admin_types::UpdateServiceAccountReq { new_expiration: passed(), ..Default::default() };
    let refused = handlers.authorize_update(&call, (&caller, true), &caller, &update).await.err().expect("no key is updated");
    assert!(refusal(refused).await.contains("unsupported expiration time"));
}
