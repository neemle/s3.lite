use super::super::new_webhook_target;
use super::{WebhookArgs, WebhookTarget};
use crate::internal::{event, store};
use crate::pkg::net::parse_httpurl;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn target(auth_token: &str) -> Arc<WebhookTarget> {
    let args = WebhookArgs {
        enable: true,
        endpoint: parse_httpurl("https://events.example/notification").unwrap(),
        auth_token: auth_token.into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    new_webhook_target(CancellationToken::new(), "archive", args, Arc::new(|_, _, _, _| {}), None).unwrap()
}

fn created_event() -> event::Event {
    let mut entry = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = "daily%20report.csv".into();
    entry
}

#[test]
fn sending_to_an_uninitialized_webhook_reports_offline() {
    let error = target("fixture-token").send(created_event()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}
