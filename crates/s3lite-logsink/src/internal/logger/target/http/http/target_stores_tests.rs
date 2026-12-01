use super::super::{Config, Payload, new};
use crate::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use crate::pkg::net::parse_httpurl;
use ::http::{Request, Response, StatusCode};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_wrapped_network_error_marks_a_previously_online_webhook_offline() {
    let target = new(Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        transport: Some(Arc::new(DisconnectAfterDelivery::default())),
        queue_size: 8,
        ..Default::default()
    })
    .unwrap();
    let context = CancellationToken::new();
    let payload = Payload {
        bytes: br#"{"level":"INFO"}"#,
        count: 1,
        content_type: "application/json",
    };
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
