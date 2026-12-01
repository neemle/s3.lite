use super::*;
use crate::internal::config::endpoint::tests::{interrupted_reply, reply, with_http};
use crate::internal::config::settings_tests::{configured, lock_defaults};

#[test]
fn boolean_and_nested_webhook_decisions_honor_denial() {
    for (json, allowed) in [
        (r#"{"result":true}"#, true),
        (r#"{"result":false}"#, false),
        (r#"{"result":{"allow":true}}"#, true),
        (r#"{"result":{"allow":false,"reason":"no grant"}}"#, false),
    ] {
        assert_eq!(decode_decision(json.as_bytes()).unwrap(), allowed);
    }
}

#[test]
fn the_webhook_cannot_authorize_without_a_complete_boolean_decision() {
    for json in [
        r#"{}"#,
        r#"{"result":null}"#,
        r#"{"result":"true"}"#,
        r#"{"result":{"allow":null}}"#,
        r#"{"result":{"reason":"allow"}}"#,
        r#"{"result":true} {"result":false}"#,
    ] {
        assert!(decode_decision(json.as_bytes()).is_err(), "accepted {json}");
    }
    assert!(new(Args::default()).is_none());
    let empty_settings = Args { url: Some(xnet::URL::default()), ..Default::default() };
    assert!(new(empty_settings).is_none());
}

#[tokio::test]
async fn configuring_an_authorization_webhook_validates_its_settings_and_probes_it() {
    let _settings = lock_defaults();
    let settings = |values: &[(&str, &str)]| configured(config::POLICY_PLUGIN_SUB_SYS, &[(config::DEFAULT, values)]);
    let empty = lookup_config(&settings(&[]), None).await.unwrap();
    assert!(empty.url.is_none());
    assert!(!enabled(&DEFAULT_KVS));

    for (values, expected) in [
        (&[("unknown", "value")][..], "unknown"),
        (&[(URL, "not-http")][..], "unexpected scheme"),
        (&[(URL, "https://policy.example/check"), (ENABLE_HTTP2, "sometimes")][..], "sometimes"),
    ] {
        let error = lookup_config(&settings(values), None).await.err().unwrap();
        assert!(error.to_string().contains(expected), "{error:#}");
    }

    for enable_http2 in ["on", "off", ""] {
        let saved = settings(&[(URL, "https://policy.example/check"), (AUTH_TOKEN, "policy-token"), (ENABLE_HTTP2, enable_http2)]);
        let args = with_http(|request| async move {
            assert_eq!(request.url().path(), "/check");
            assert_eq!(request.headers()["authorization"], "policy-token");
            Ok(reply(204, ""))
        }, lookup_config(&saved, None)).await.unwrap();
        assert!(enabled(&saved[config::POLICY_PLUGIN_SUB_SYS][config::DEFAULT]));
        assert!(args.transport.is_some());
        assert_eq!(args.auth_token, "policy-token");
    }

    let saved = settings(&[(URL, "https://policy.example/check")]);
    let error = with_http(|_| async { Err(anyhow!("policy probe disconnected")) }, lookup_config(&saved, None)).await.err().unwrap();
    assert_eq!(error.to_string(), "policy probe disconnected");
}

fn webhook(token: &str) -> AuthZPlugin {
    new(Args {
        url: Some(xnet::parse_httpurl("https://policy.example/check").unwrap()),
        auth_token: token.into(),
        ..Default::default()
    }).unwrap()
}

#[tokio::test]
async fn authorization_uses_the_request_details_and_denies_a_failed_webhook() {
    let request = policy::Args { bucket_name: "backups".into(), object_name: "monthly".into(), ..Default::default() };
    for token in ["policy-token", ""] {
        let webhook = webhook(token);
        let allowed = with_http(move |request| async move {
            assert_eq!(*request.method(), reqwest::Method::POST);
            assert_eq!(request.url().path(), "/check");
            assert_eq!(request.headers()["content-type"], "application/json");
            assert_eq!(request.headers().get("authorization").map(|value| value.to_str().unwrap()), (!token.is_empty()).then_some(token));
            let json: serde_json::Value = serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap();
            assert_eq!(json["input"]["bucket"], "backups");
            assert_eq!(json["input"]["object"], "monthly");
            Ok(reply(200, r#"{"result":{"allow":false}}"#))
        }, webhook.is_allowed(request.clone())).await.unwrap();
        assert!(!allowed);
    }

    let webhook = webhook("");
    let error = with_http(|_| async { Ok(reply(503, r#"{"result":true}"#)) }, webhook.is_allowed(request.clone())).await.unwrap_err();
    assert_eq!(error.to_string(), "authorization plugin returned HTTP 503");
    let error = with_http(|_| async { Err(anyhow!("webhook unreachable")) }, webhook.is_allowed(request)).await.unwrap_err();
    assert_eq!(error.to_string(), "webhook unreachable");
}

#[tokio::test(start_paused = true)]
async fn authorization_rejects_oversized_interrupted_or_stalled_responses() {
    let webhook = webhook("");
    for excess in [1, 2] {
        let error = with_http(move |_| async move { Ok(reply(200, vec![b' '; (1 << 20) + excess])) },
            webhook.is_allowed(policy::Args::default()),
        ).await.unwrap_err();
        assert_eq!(error.to_string(), "authorization plugin response is too large");
    }
    let error = with_http(|_| async { Ok(interrupted_reply()) }, webhook.is_allowed(policy::Args::default())).await.unwrap_err();
    assert!(error.downcast_ref::<reqwest::Error>().is_some());

    let error = with_http(|_| std::future::pending(), webhook.is_allowed(policy::Args::default())).await.unwrap_err();
    assert_eq!(error.to_string(), "context deadline exceeded");
}
