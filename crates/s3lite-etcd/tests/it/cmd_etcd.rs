//! `cmd` etcd stem: the key helpers used by the IAM and config stores, and the four items the stem brought along.
use crate::gateway::Gateway;
use s3lite_etcd::cmd::{self, Options, ConfigError};
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;

fn plain_client(gw: &Gateway) -> EtcdClient {
    gw.client("")
}

#[test]
fn the_relocated_items_keep_their_values() {
    assert_eq!(cmd::DEFAULT_CONTEXT_TIMEOUT.as_secs(), 30);
    assert_eq!(Options::default().ttl, 0);
    assert_eq!(Options { ttl: 7 }.clone().ttl, 7);
    assert_eq!(ConfigError::NotFound.to_string(), "config file not found");
    assert_eq!(
        cmd::EtcdError::Unreachable.to_string(),
        "etcd is unreachable, please check your endpoints"
    );
}

#[tokio::test]
async fn save_then_read_returns_the_bytes() {
    let gw = Gateway::start().await;
    let etcd_client = plain_client(&gw);
    let ctx = Ctx::background();
    cmd::save_key_etcd(&ctx, &etcd_client, "config/iam/user.json", b"{\"a\":1}", &[])
        .await
        .unwrap();
    assert_eq!(gw.get("config/iam/user.json").as_deref(), Some("{\"a\":1}"));
    assert_eq!(
        cmd::read_key_etcd(&ctx, &etcd_client, "config/iam/user.json").await.unwrap(),
        b"{\"a\":1}"
    );
}

#[tokio::test]
async fn save_with_a_ttl_binds_the_key_to_a_fresh_lease() {
    let gw = Gateway::start().await;
    let etcd_client = plain_client(&gw);
    cmd::save_key_etcd(&Ctx::background(), &etcd_client, "tmp/k", b"v", &[Options { ttl: 45 }])
        .await
        .unwrap();
    assert_eq!(gw.calls("/v3/lease/grant")[0].body["TTL"], "45");
    let lease = gw.lease_of("tmp/k").unwrap();
    assert!(lease > 0, "the key carries the granted lease");
    assert!(gw.state.lock().leases.contains_key(&lease));
}

#[tokio::test]
async fn only_the_first_option_counts() {
    let gw = Gateway::start().await;
    let etcd_client = plain_client(&gw);
    cmd::save_key_etcd(
        &Ctx::background(),
        &etcd_client,
        "k",
        b"v",
        &[Options { ttl: 10 }, Options { ttl: 99 }],
    )
    .await
    .unwrap();
    assert_eq!(gw.calls("/v3/lease/grant").len(), 1);
    assert_eq!(gw.calls("/v3/lease/grant")[0].body["TTL"], "10");
}

#[tokio::test]
async fn delete_removes_the_key_and_is_idempotent() {
    let gw = Gateway::start().await;
    let etcd_client = plain_client(&gw);
    let ctx = Ctx::background();
    cmd::save_key_etcd(&ctx, &etcd_client, "k", b"v", &[]).await.unwrap();
    cmd::delete_key_etcd(&ctx, &etcd_client, "k").await.unwrap();
    assert!(gw.keys().is_empty());
    cmd::delete_key_etcd(&ctx, &etcd_client, "k").await.unwrap();
}

#[tokio::test]
async fn reading_a_missing_key_is_the_config_not_found_sentinel() {
    let gw = Gateway::start().await;
    let etcd_client = plain_client(&gw);
    let error = cmd::read_key_etcd(&Ctx::background(), &etcd_client, "nope").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ConfigError::NotFound), "{error}");
    assert_eq!(error.to_string(), "config file not found");
}

#[tokio::test]
async fn etcd_failures_are_reported_with_the_endpoints() {
    let gw = Gateway::start().await;
    let etcd_client = plain_client(&gw);
    gw.state.lock().fail = Some("boom".into());
    let ctx = Ctx::background();
    for error in [
        cmd::save_key_etcd(&ctx, &etcd_client, "k", b"v", &[]).await.unwrap_err(),
        cmd::read_key_etcd(&ctx, &etcd_client, "k").await.unwrap_err(),
        cmd::delete_key_etcd(&ctx, &etcd_client, "k").await.unwrap_err(),
    ] {
        assert!(
            error.to_string()
                .starts_with("unexpected error boom from etcd"),
            "{error}"
        );
        assert!(error.to_string().contains(&gw.endpoint), "{error}");
    }
}

#[tokio::test]
async fn a_failing_grant_fails_the_ttl_save_before_any_put() {
    let gw = Gateway::start().await;
    gw.state.lock().fail_path = Some(("/v3/lease/grant".into(), "no lease".into()));
    let etcd_client = plain_client(&gw);
    let error = cmd::save_key_etcd_with_ttl(&Ctx::background(), &etcd_client, "k", b"v", 5)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("no lease"), "{error}");
    assert!(gw.calls("/v3/kv/put").is_empty());
}

#[test]
fn etcd_err_to_err_maps_success_deadline_and_the_rest() {
    let eps = vec!["http://a:2379".to_string(), "http://b:2379".to_string()];
    assert!(cmd::etcd_err_to_err(None, &eps).is_ok());
    let dl = cmd::etcd_err_to_err(Some(anyhow::anyhow!("context deadline exceeded")), &eps)
        .unwrap_err()
        .to_string();
    assert_eq!(
        dl,
        "etcd is unreachable, please check your endpoints [\"http://a:2379\", \"http://b:2379\"]"
    );
    let other = cmd::etcd_err_to_err(Some(anyhow::anyhow!("denied")), &eps)
        .unwrap_err()
        .to_string();
    assert_eq!(
        other,
        "unexpected error denied from etcd, please check your endpoints [\"http://a:2379\", \"http://b:2379\"]"
    );
}

#[tokio::test]
async fn the_namespaced_client_keeps_its_path_prefix_in_the_helpers() {
    let gw = Gateway::start().await;
    let shared = gw.client("tenant1/");
    let ctx = Ctx::background();
    cmd::save_key_etcd(&ctx, &shared, "config/iam", b"v", &[]).await.unwrap();
    assert_eq!(gw.keys(), ["tenant1/config/iam"]);
    assert_eq!(cmd::read_key_etcd(&ctx, &shared, "config/iam").await.unwrap(), b"v");
    cmd::delete_key_etcd(&ctx, &shared, "config/iam").await.unwrap();
    assert!(gw.keys().is_empty());
}

#[tokio::test]
async fn the_log_helpers_accept_errors_and_none_without_a_sink() {
    let ctx = Ctx::background();
    cmd::etcd_log_if(&ctx, None::<anyhow::Error>, &[]);
    cmd::etcd_log_if(&ctx, Some(anyhow::anyhow!("etcd hiccup")), &[]);
    cmd::etcd_log_once_if(&ctx, Some(anyhow::anyhow!("etcd hiccup")), "etcd-test-id", &[]);
    cmd::etcd_log_once_if(&ctx, None::<anyhow::Error>, "etcd-test-id", &[]);
}

#[tokio::test]
async fn a_call_that_does_not_finish_before_the_deadline_is_reported_as_unreachable() {
    let gw = Gateway::start().await;
    gw.state.lock().stall_puts = true;
    let etcd_client = plain_client(&gw);
    let ctx = Ctx::background().with_timeout(std::time::Duration::from_millis(50));
    let error = cmd::save_key_etcd(&ctx, &etcd_client, "k", b"v", &[]).await.unwrap_err();
    assert!(error.to_string().contains("unreachable"), "{error}");
    assert!(error.to_string().contains(&gw.endpoint), "{error}");
}
