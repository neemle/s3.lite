//! Corners of the service core that no other test reached: a process without replication background, a snapshot of a service
//! account whose token cannot be read, requests that end short, and answers that cannot be written.
use super::*;
use s3lite_ctx::Ctx;
use crate::internal::auth;
use crate::pkg::policy;
use std::time::Duration;

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test]
async fn a_process_without_replication_background_heals_nothing_and_answers_the_empty_info() {
    let info = enqueue_replication_heal(app(), &Ctx::background(), ObjectInfo::default(), ReplicationConfig::default(), 0).await;
    assert!(info.name.is_empty() && info.bucket.is_empty());
}

#[test]
fn the_snapshot_of_a_service_account_needs_a_token_that_can_be_read() {
    let state = app();
    let credentials = auth::Credentials { access_key: "svc".into(), secret_key: "svc-secret-key".into(), session_token: "not a token".into(), ..Default::default() };
    let identity = UserIdentity { version: 1, credentials, ..Default::default() };
    assert!(service_account_snapshot(&AuthCtx::of(state), identity).is_err());
}

#[test]
fn a_session_policy_that_has_only_an_id_is_a_session_policy_of_a_service_account() {
    let args = policy::Args { claims: std::collections::HashMap::from([(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(r#"{"ID":"narrow"}"#))]), ..Default::default() };
    assert!(is_allowed_by_session_policy_for_service_account(&args).0);
}

#[tokio::test]
async fn a_context_that_ended_by_its_time_is_no_disconnected_client_and_a_short_body_is_an_incomplete_one() {
    let late = Ctx::background().with_timeout(Duration::from_millis(1));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(late.is_cancelled());
    assert_eq!(to_api_error_code(&Ctx::background(), anyhow::anyhow!("http: request declared a Content-Length of 10 but wrote only 3")), ERR_INCOMPLETE_BODY);
    assert_ne!(to_api_error_code(&late, anyhow::anyhow!("something else")), ERR_CLIENT_DISCONNECTED);
}

struct Unwritable;

impl serde::Serialize for Unwritable {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> std::result::Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("this cannot be written"))
    }
}

#[test]
fn a_response_that_cannot_be_written_is_answered_with_nothing() {
    assert!(encode_response(&Unwritable).is_empty());
}
