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

#[test]
fn webhook_post_uses_the_configured_authorization_and_encoded_event() {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for (auth, expected) in [
        ("", None),
        ("fixture-token", Some("Bearer fixture-token")),
        ("Basic Zml4dHVyZQ==", Some("Basic Zml4dHVyZQ==")),
    ] {
        let target = target(auth);
        *target.http_client.write() = Some(client.clone());
        let request = target.build_request(created_event()).unwrap().build().unwrap();

        assert_eq!(target.addr, "events.example:443");
        assert_eq!(request.method(), reqwest::Method::POST);
        assert_eq!(request.url().as_str(), "https://events.example/notification");
        let authorization = request.headers().get(reqwest::header::AUTHORIZATION)
            .map(|value| value.to_str().unwrap());
        assert_eq!(authorization, expected);
        assert_eq!(request.headers()[reqwest::header::CONTENT_TYPE], "application/json");
        let data = request.body().and_then(reqwest::Body::as_bytes).unwrap();
        let payload: serde_json::Value = serde_json::from_slice(data).unwrap();
        assert_eq!(payload["Key"], "archive/daily report.csv");
        assert_eq!(payload["Records"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn webhook_reports_authentication_refusals_and_other_endpoint_errors() {
    let target = target("fixture-token");
    target.check_status(reqwest::StatusCode::ACCEPTED).unwrap();
    let forbidden = target.check_status(reqwest::StatusCode::FORBIDDEN).unwrap_err().to_string();
    assert!(forbidden.contains("403 Forbidden") && forbidden.contains("auth token"));
    let unavailable = target.check_status(reqwest::StatusCode::SERVICE_UNAVAILABLE).unwrap_err().to_string();
    assert!(unavailable.contains("503 Service Unavailable") && unavailable.contains("endpoint configuration"));
}

#[test]
fn a_closed_webhook_target_refuses_to_build_new_deliveries() {
    let target = target("fixture-token");
    *target.http_client.write() = Some(reqwest::Client::builder().no_proxy().build().unwrap());
    target.build_request(created_event()).unwrap().build().unwrap();

    target.close().unwrap();

    let error = target.build_request(created_event()).err().expect("a closed target cannot deliver");
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.http_client.read().is_none());
}

#[test]
fn webhook_construction_rejects_an_unsupported_scheme_even_with_an_explicit_port() {
    let args = WebhookArgs {
        enable: true,
        endpoint: crate::pkg::net::parse_url("ftp://events.example:21/notification").unwrap(),
        ..Default::default()
    };
    let error = new_webhook_target(
        CancellationToken::new(),
        "archive",
        args,
        Arc::new(|_, _, _, _| {}),
        None,
    ).err().expect("a webhook endpoint must use HTTP or HTTPS");
    assert_eq!(error.to_string(), "unsupported scheme");
}

// A closed target does not probe its endpoint: the open check comes first, so closing a webhook never leaves a
// connection attempt behind.
#[test]
fn a_closed_webhook_target_refuses_the_activity_check() {
    let target = target("fixture-token");
    target.close().unwrap();

    let error = target.check_active().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn a_webhook_refuses_an_event_whose_object_key_is_not_escaped() {
    let target = target("fixture-token");
    let mut broken = created_event();
    broken.s3.object.key = "daily%escape.csv".into();

    let error = target.build_request(broken).unwrap_err();

    assert_eq!(error.to_string(), r#"invalid URL escape "%es""#);
}

#[test]
fn a_closed_webhook_target_stops_half_way_through_its_setup() {
    let target = target("fixture-token");
    target.cancel_ch.cancel();

    let error = target.init_webhook().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.http_client.read().is_none(), "the client of a closed target is never stored");
}
