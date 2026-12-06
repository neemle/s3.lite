use super::super::{Config, Payload, Target, new};
use crate::domain::kernel::roundtrip::{DEFAULT_TRANSPORT, ReqBody, RoundTripper, empty_body};
use crate::internal::logger::target::queue_directory::QueueDirectory;
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response, StatusCode};
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use serde_json::json;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_wrapped_network_error_marks_a_previously_online_webhook_offline() {
    let target = webhook(Arc::new(DisconnectAfterDelivery::default()));
    let context = CancellationToken::new();
    let payload = audit_payload();
    let timeout = Duration::from_secs(1);
    target.send(context.clone(), &payload, timeout).await.unwrap();
    assert!(target.is_online(context.clone()));

    let error = target.send(context.clone(), &payload, timeout).await.unwrap_err();

    assert!(!target.is_online(context));
    assert_eq!(target.stats().failed_messages, 1);
    assert!(error.to_string().contains("webhook transport failed"));
    assert!(error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::ConnectionRefused)
    }));
}

#[test]
fn webhook_requests_keep_the_payload_and_configured_headers() {
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        auth_token: "Bearer audit-fixture".into(),
        user_agent: "archive-client".into(),
        ..Default::default()
    })
    .unwrap();
    let payload = audit_payload();

    let request = target.build_request(&payload).unwrap();

    assert_eq!(request.method(), ::http::Method::POST);
    assert_eq!(request.uri().path(), "/archive");
    assert_eq!(request.headers()["user-agent"], "archive-client");
    assert_eq!(request.headers()["authorization"], "Bearer audit-fixture");
    assert_eq!(request.headers()["content-type"], "application/json");
    assert_eq!(request.headers()["x-s3lite-webhook-payload-count"], "1");
    assert_eq!(request.body().as_ref(), payload.bytes);
}

#[test]
fn webhook_status_errors_distinguish_authorization_from_an_upstream_failure() {
    let target = webhook(Arc::new(DisconnectAfterDelivery::default()));
    assert!(target.check_status(StatusCode::ACCEPTED).is_ok());
    let unauthorized = target.check_status(StatusCode::FORBIDDEN).unwrap_err();
    let gateway = target.check_status(StatusCode::BAD_GATEWAY).unwrap_err();

    assert!(unauthorized.to_string().contains("403 Forbidden"));
    assert!(
        unauthorized
            .to_string()
            .contains("please check if your auth token is correctly set")
    );
    assert!(gateway.to_string().contains("502 Bad Gateway"));
    assert!(gateway.to_string().contains("please check your endpoint configuration"));
}

#[tokio::test]
async fn webhook_send_rejects_an_invalid_authorization_header() {
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        auth_token: "Bearer fixture\n".into(),
        ..Default::default()
    })
    .unwrap();

    let error = target.send(CancellationToken::new(), &audit_payload(), Duration::from_secs(5)).await.unwrap_err();

    assert!(
        error
            .to_string()
            .contains("invalid configuration for 'https://logs.example/archive'")
    );
    assert_eq!(target.stats().failed_messages, 1);
}

#[test]
fn webhook_transport_uses_the_default_when_no_override_is_configured() {
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        ..Default::default()
    }).unwrap();

    assert!(std::ptr::eq(target.transport(), DEFAULT_TRANSPORT.as_ref()));
}

#[tokio::test]
async fn a_cancelled_webhook_context_reports_cancellation_without_a_reply() {
    let target = webhook(Arc::new(PausedReply::default()));
    let context = CancellationToken::new();
    context.cancel();

    let error = target
        .send(context.clone(), &audit_payload(), Duration::from_secs(5))
        .await
        .unwrap_err();

    assert!(error.to_string().contains("context canceled"));
    assert!(!target.is_online(context));
    assert_eq!(target.stats().failed_messages, 1);
}

#[tokio::test(start_paused = true)]
async fn a_webhook_deadline_counts_the_failed_payload() {
    let target = webhook(Arc::new(PausedReply::default()));
    let context = CancellationToken::new();

    let error = target
        .send(context.clone(), &audit_payload(), Duration::from_secs(3))
        .await
        .unwrap_err();

    assert!(error.to_string().contains("context deadline exceeded"));
    assert!(!target.is_online(context));
    assert_eq!(target.stats().failed_messages, 1);
}

#[tokio::test]
async fn a_reply_that_arrives_after_cancellation_leaves_the_webhook_closed() {
    let transport = Arc::new(PausedReply::default());
    let target = webhook(transport.clone());
    let sending = target.clone();
    let sent = tokio::spawn(async move {
        sending
            .send(CancellationToken::new(), &audit_payload(), Duration::from_secs(5))
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), transport.entered.notified())
        .await
        .unwrap();
    target.cancel();
    transport.resume.notify_one();

    sent.await.unwrap().unwrap();

    assert!(!target.is_online(CancellationToken::new()));
    assert_eq!(target.stats().failed_messages, 0);
}

#[tokio::test]
async fn disk_webhook_persists_an_entry_before_shutdown_returns() {
    let queue = QueueDirectory::new();
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_dir: queue.config_path(),
        queue_size: 8,
        transport: Some(Arc::new(UnavailableEndpoint)),
        ..Default::default()
    }).unwrap();
    let context = Ctx::background().child();
    let _cancel_on_exit = context.to_token().drop_guard();
    let logger: &dyn crate::internal::logger::Target = target.as_ref();
    logger.initialize(&context).await.unwrap();
    logger.initialize(&context).await.unwrap();
    let entry = json!({"event": "PutObject"});
    logger.deliver_entry(&context, &entry).unwrap();

    logger.cancel();

    let store = target.store.read().clone().unwrap();
    let keys = store.list_all();
    assert_eq!(keys.len(), 1);
    assert_eq!(store.get_value(&keys[0]).unwrap(), entry);
    assert!(!logger.is_online(&context));
    assert_eq!(logger.stats().total_messages, 1);
}

#[test]
fn webhook_replay_logger_passes_store_errors_to_the_configured_callback() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let recorded = events.clone();
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        log_once_if: Some(Arc::new(move |context, error, id| {
            recorded.lock().push((context.is_cancelled(), error.to_string(), id.to_owned()));
        })),
        ..Default::default()
    }).unwrap();
    let context = Ctx::background().child();
    context.cancel();
    let log = target.store_log_once();
    log(&context, None, "audit-archive", &[]);
    log(&context, Some(&anyhow::anyhow!("queue unreadable")), "audit-archive", &[]);

    assert_eq!(*events.lock(), [(true, "queue unreadable".into(), "audit-archive".into())]);
}

struct UnavailableEndpoint;

#[async_trait::async_trait]
impl RoundTripper for UnavailableEndpoint {
    async fn round_trip_streaming(&self, _: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        Ok(Response::builder().status(StatusCode::SERVICE_UNAVAILABLE).body(empty_body())?)
    }
}

fn audit_payload() -> Payload<'static> {
    Payload {
        bytes: br#"{"level":"INFO"}"#,
        count: 1,
        content_type: "application/json",
    }
}

fn webhook(transport: Arc<dyn RoundTripper>) -> Arc<Target> {
    new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        transport: Some(transport),
        queue_size: 8,
        ..Default::default()
    })
    .unwrap()
}

#[derive(Default)]
struct PausedReply {
    entered: Notify,
    resume: Notify,
}

#[async_trait::async_trait]
impl RoundTripper for PausedReply {
    async fn round_trip_streaming(&self, _request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        self.entered.notify_one();
        self.resume.notified().await;
        Ok(Response::builder().status(StatusCode::NO_CONTENT).body(empty_body())?)
    }
}

#[derive(Default)]
struct DisconnectAfterDelivery(AtomicBool);

#[async_trait::async_trait]
impl RoundTripper for DisconnectAfterDelivery {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        assert_eq!(request.uri().path(), "/archive");
        if self.0.swap(true, Ordering::Relaxed) {
            return Err(anyhow::Error::new(io::Error::from(io::ErrorKind::ConnectionRefused))
                .context("webhook transport failed"));
        }
        Ok(Response::builder().status(StatusCode::NO_CONTENT).body(empty_body())?)
    }
}
