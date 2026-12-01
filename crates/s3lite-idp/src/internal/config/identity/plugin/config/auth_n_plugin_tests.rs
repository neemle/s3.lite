use super::*;
use crate::internal::config::endpoint::tests::{reply as response, with_http};

fn plugin(hook: Option<crate::internal::config::endpoint::ResponseHook>) -> AuthNPlugin {
    AuthNPlugin {
        url: xnet::parse_httpurl("https://identity.example.org/authenticate").unwrap(),
        auth_token: String::new(),
        close_resp_fn: hook,
        role_policy: "read-backups".into(),
        role_arn: arn::new_iam_role_arn("idmp-backup", "eu-west-1").unwrap(),
        client: reqwest::Client::new(),
        shutdown_ctx: CancellationToken::new(),
        service_metrics: Arc::new(PluginMetrics::new()),
    }
}

#[tokio::test]
async fn wrong_authentication_role_is_refused_before_sending_and_metrics_report_the_completed_minute() {
    let plugin = plugin(None);
    let expected = plugin.role_arn.clone();
    assert_eq!(plugin.get_role_info()[&expected], "read-backups");
    let wrong = arn::new_iam_role_arn("idmp-frontend", "eu-west-1").unwrap();
    let result = plugin.authenticate(wrong, "fixture-token").await;
    assert!(result.err().unwrap().to_string().starts_with("Invalid role ARN value:"));
    let empty = plugin.metrics();
    assert_eq!(empty.total_requests, 0);
    assert_eq!(empty.avg_succ_rtt_ms, 0.0);

    let at = |offset| Timestamp::from_unix(1_700_000_040_i64 + offset, 0).unwrap();
    plugin.service_metrics.accum_request_rtt(at(10), 12.0, true);
    plugin.service_metrics.accum_request_rtt(at(20), 28.0, true);
    plugin.service_metrics.accum_request_rtt(at(30), 130.0, false);
    plugin.service_metrics.accum_request_rtt(at(65), 100.0, true);
    let completed = plugin.metrics();
    assert_eq!(completed.total_requests, 3);
    assert_eq!(completed.failed_requests, 1);
    assert_eq!(completed.avg_succ_rtt_ms, 20.0);
    assert_eq!(completed.max_succ_rtt_ms, 28.0);
    assert!(completed.last_reachable_secs < completed.last_unreachable_secs);
}

#[tokio::test]
async fn authentication_replies_distinguish_a_session_from_a_denial() {
    let plugin = plugin(None);
    let accepted = plugin
        .decode_response(response(
            200,
            r#"{"user":"backup-job","maxValiditySeconds":900,"claims":{"team":"storage"}}"#,
        ))
        .await
        .unwrap();
    let session = accepted.success.unwrap();
    assert!(accepted.failure.is_none());
    assert_eq!(session.user, "backup-job");
    assert_eq!(session.max_validity_seconds, 900);
    assert_eq!(session.claims["team"], "storage");

    let denied = plugin
        .decode_response(response(403, r#"{"reason":"account disabled"}"#))
        .await
        .unwrap();
    assert!(denied.success.is_none());
    assert_eq!(denied.failure.unwrap().reason, "account disabled");

    for status in [200, 403] {
        let error = plugin
            .decode_response(response(status, "{"))
            .await
            .err()
            .unwrap();
        assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_decode());
    }
}

#[tokio::test]
async fn invalid_session_durations_and_unexpected_http_statuses_are_errors() {
    let statuses = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let recorded = statuses.clone();
    let with_hook = plugin(Some(Arc::new(move |response| {
        recorded.lock().push(response.status().as_u16());
    })));
    for seconds in [899, 31_536_001] {
        let body = format!(r#"{{"user":"backup-job","maxValiditySeconds":{seconds},"claims":{{}}}}"#);
        let error = with_hook
            .decode_response(response(200, body))
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains("invalid validity duration"));
        assert!(error.to_string().contains(&seconds.to_string()));
    }
    for plugin in [with_hook, plugin(None)] {
        let error = plugin.decode_response(response(503, "")).await.err().unwrap();
        assert_eq!(error.to_string(), "Invalid status code 503 from auth plugin");
    }
    assert_eq!(*statuses.lock(), [503]);
}

#[tokio::test]
async fn authentication_replaces_the_token_query_and_preserves_the_plugin_parameters() {
    let mut plugin = plugin(None);
    plugin.url = xnet::parse_httpurl("https://identity.example.org/authenticate?tenant=archive&token=retired").unwrap();
    for token in ["plugin-authorization", ""] {
        plugin.auth_token = token.into();
        let auth = with_http(move |request| async move {
            assert_eq!(*request.method(), reqwest::Method::POST);
            assert_eq!(request.url().host_str(), Some("identity.example.org"));
            let parameters = request.url().query_pairs().collect::<std::collections::HashMap<_, _>>();
            assert_eq!(parameters.len(), 2);
            assert_eq!(parameters["tenant"], "archive");
            assert_eq!(parameters["token"], "current session+1");
            assert_eq!(request.timeout(), Some(&Duration::from_secs(5)));
            let authorization = request.headers().get("authorization").map(|value| value.to_str().unwrap());
            assert_eq!(authorization, (!token.is_empty()).then_some(token));
            Ok(response(200, r#"{"user":"backup-job","maxValiditySeconds":900,"claims":{}}"#))
        }, plugin.authenticate(plugin.role_arn.clone(), "current session+1")).await.unwrap();
        assert_eq!(auth.success.unwrap().user, "backup-job");
    }

    let error = with_http(|_| async { Err(anyhow!("authentication webhook unavailable")) }, plugin.authenticate(
        plugin.role_arn.clone(), "current session+1",
    )).await.err().unwrap();
    assert_eq!(error.to_string(), "authentication webhook unavailable");
}

#[tokio::test]
async fn health_checks_close_any_reply_and_can_be_cancelled_while_waiting() {
    let statuses = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let recorded = statuses.clone();
    let mut authenticated = plugin(Some(Arc::new(move |response| recorded.lock().push(response.status().as_u16()))));
    authenticated.auth_token = "plugin-authorization".into();
    let unauthenticated = plugin(None);
    for (plugin, token) in [(&authenticated, Some("plugin-authorization")), (&unauthenticated, None)] {
        let ctx = CancellationToken::new();
        assert!(with_http(move |request| async move {
            assert_eq!(*request.method(), reqwest::Method::HEAD);
            assert_eq!(request.timeout(), Some(&HEALTH_CHECK_TIMEOUT));
            assert_eq!(request.headers().get("authorization").map(|value| value.to_str().unwrap()), token);
            Ok(response(503, ""))
        }, plugin.check_connectivity(&ctx)).await);

        assert!(!with_http(|_| async { Err(anyhow!("health endpoint unreachable")) }, plugin.check_connectivity(&ctx)).await);
        ctx.cancel();
        assert!(!with_http(|_| std::future::pending(), plugin.check_connectivity(&ctx)).await);
    }
    assert_eq!(*statuses.lock(), [503]);
}

#[tokio::test(start_paused = true)]
async fn periodic_checks_record_reachability_and_stop_on_shutdown() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let plugin = plugin(None);
    let completed = Arc::new(tokio::sync::Notify::new());
    let observed = completed.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let probe = with_http(move |request| {
        assert_eq!(*request.method(), reqwest::Method::HEAD);
        let count = counted.fetch_add(1, Ordering::Relaxed);
        completed.notify_one();
        std::future::ready(match count {
            0 => Ok(response(204, "")),
            1 => Err(anyhow!("health endpoint unreachable")),
            other => panic!("unexpected health check {other}"),
        })
    }, plugin.do_periodic_health_check());
    let stop = async {
        observed.notified().await;
        observed.notified().await;
        plugin.shutdown_ctx.cancel();
    };
    tokio::join!(probe, stop);

    assert_eq!(calls.load(Ordering::Relaxed), 2);
    let health = plugin.metrics();
    assert!(health.last_reachable_secs < 5.0);
    assert!(health.last_unreachable_secs < 5.0);
}
