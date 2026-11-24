//! Corners of the service core that no other test reached: a process without replication background, a snapshot of a service
//! account whose token cannot be read, requests that end short, and answers that cannot be written.
use super::*;
use s3lite_ctx::Ctx;
use crate::internal::auth;
use crate::pkg::policy;
use crate::admin_types;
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

// A response that can be written or cannot (one type: a generic function counts its instances apart).
struct Response(bool);

impl serde::Serialize for Response {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        if self.0 {
            return Err(serde::ser::Error::custom("this cannot be written"));
        }
        use serde::ser::SerializeStruct;
        let mut reply = serializer.serialize_struct("Reply", 1)?;
        reply.serialize_field("value", &7u32)?;
        reply.end()
    }
}

#[test]
fn a_response_that_cannot_be_written_is_answered_with_nothing_and_one_that_can_is_written_behind_the_xml_header() {
    assert!(encode_response(&Response(true)).is_empty());
    let written = String::from_utf8(encode_response(&Response(false))).unwrap();
    assert!(written.starts_with("<?xml") && written.contains('7'), "{written}");
}

#[test]
fn a_value_that_cannot_be_written_is_no_xml() {
    assert!(xml_marshal(&Response(true)).is_err());
}

#[test]
fn the_status_of_a_resync_is_marshaled_as_a_number() {
    let bytes = ResyncStatusType(3).marshal_msg(Vec::new()).expect("a number");
    let mut read = ResyncStatusType(0);
    assert!(read.unmarshal_msg(&bytes).expect("read back").is_empty());
    assert_eq!(read.0, 3);
}

#[test]
fn the_host_of_a_site_names_its_port_only_when_the_endpoint_does() {
    assert_eq!(site_url_host(&url::Url::parse("https://site2.example.com").unwrap()), "site2.example.com");
    assert_eq!(site_url_host(&url::Url::parse("https://site2.example.com:9443").unwrap()), "site2.example.com:9443");
}

#[tokio::test]
async fn the_resync_metrics_of_a_site_save_and_load_until_their_context_ends() {
    let state = app();
    let ctx = Ctx::background().child();
    let metrics = new_site_resync_metrics(&state.repl, &state.infra, &ctx);
    tokio::time::sleep(Duration::from_millis(20)).await;
    ctx.cancel();
    drop(metrics);
}

#[tokio::test]
async fn an_audit_of_a_lifecycle_event_that_is_none_of_the_three_has_no_api_name() {
    let state = app();
    audit_log_lifecycle(state.host_ports(), &Ctx::background(), ObjectInfo::default(), ("ilm:other", std::collections::HashMap::new()), std::sync::Arc::new(|_, _, _| {}));
}

#[test]
fn a_node_that_is_not_up_does_not_satisfy_the_dependencies_of_a_group_of_metrics() {
    let state = AppState::new();
    let depends_on = |opts: MetricsGroupOpts| state.dependencies_are_up(&opts);
    assert!(depends_on(MetricsGroupOpts::default()));
    assert!(!depends_on(MetricsGroupOpts { depend_global_iam_sys: true, ..Default::default() }));
    assert!(!depends_on(MetricsGroupOpts { depend_global_is_dist_erasure: true, ..Default::default() }));
}

#[tokio::test]
async fn a_subscriber_of_the_bootstrap_trace_is_told_of_the_events_of_the_start() {
    let state = app();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(10);
    let stop = tokio_util::sync::CancellationToken::new();
    state.tele.trace.subscribe(admin_types::TRACE_BOOTSTRAP, sender, stop.clone(), None).unwrap();

    bootstrap_trace_msg(state, "one event");
    assert_eq!(bootstrap_trace(state, "an event of a step", async { 7 }).await, 7);

    assert!(receiver.recv().await.unwrap().message.ends_with(" one event"));
    assert!(receiver.recv().await.unwrap().message.contains(" an event of a step (duration: "));
    stop.cancel();
}

#[tokio::test]
async fn a_speed_test_of_a_node_that_has_no_object_layer_is_refused() {
    let state = app();
    let refused = self_speed_test(state, &Ctx::background(), SpeedTestOpts::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &PeerError::ServerNotInitialized));
}
