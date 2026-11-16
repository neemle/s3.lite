//! `cmd` etcd stem: the key helpers used by the IAM and config stores, and the four items the stem brought along.
use crate::common::cfg_for;
use crate::gateway::Gateway;
use s3lite_etcd::cmd::{self, options, ConfigError};
use s3lite_etcd::internal::config::etcd::{self as config_etcd, Config};
use s3lite_ctx::Ctx;
use s3lite_gostd::vendor::errors;
use s3lite_gostd::vendor::etcd as vendor;

async fn plain_client(gw: &Gateway) -> vendor::Client {
    let cfg = vendor::Config {
        Endpoints: vec![gw.endpoint.clone()],
        DialTimeout: std::time::Duration::from_secs(2),
        ..Default::default()
    };
    vendor::New(cfg).await.unwrap()
}

#[test]
fn the_relocated_items_keep_their_values() {
    assert_eq!(cmd::defaultContextTimeout.as_secs(), 30);
    assert_eq!(options::default().ttl, 0);
    assert_eq!(options { ttl: 7 }.clone().ttl, 7);
    assert_eq!(ConfigError::NotFound.to_string(), "config file not found");
    assert_eq!(
        cmd::EtcdError::Unreachable.to_string(),
        "etcd is unreachable, please check your endpoints"
    );
}

#[tokio::test]
async fn save_then_read_returns_the_bytes() {
    let gw = Gateway::start().await;
    let c = plain_client(&gw).await;
    let ctx = Ctx::background();
    cmd::saveKeyEtcd(&ctx, &c, "config/iam/user.json", b"{\"a\":1}", &[])
        .await
        .unwrap();
    assert_eq!(gw.get("config/iam/user.json").as_deref(), Some("{\"a\":1}"));
    assert_eq!(
        cmd::readKeyEtcd(&ctx, &c, "config/iam/user.json").await.unwrap(),
        b"{\"a\":1}"
    );
}

#[tokio::test]
async fn save_with_a_ttl_binds_the_key_to_a_fresh_lease() {
    let gw = Gateway::start().await;
    let c = plain_client(&gw).await;
    cmd::saveKeyEtcd(&Ctx::background(), &c, "tmp/k", b"v", &[options { ttl: 45 }])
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
    let c = plain_client(&gw).await;
    cmd::saveKeyEtcd(
        &Ctx::background(),
        &c,
        "k",
        b"v",
        &[options { ttl: 10 }, options { ttl: 99 }],
    )
    .await
    .unwrap();
    assert_eq!(gw.calls("/v3/lease/grant").len(), 1);
    assert_eq!(gw.calls("/v3/lease/grant")[0].body["TTL"], "10");
}

#[tokio::test]
async fn delete_removes_the_key_and_is_idempotent() {
    let gw = Gateway::start().await;
    let c = plain_client(&gw).await;
    let ctx = Ctx::background();
    cmd::saveKeyEtcd(&ctx, &c, "k", b"v", &[]).await.unwrap();
    cmd::deleteKeyEtcd(&ctx, &c, "k").await.unwrap();
    assert!(gw.keys().is_empty());
    cmd::deleteKeyEtcd(&ctx, &c, "k").await.unwrap();
}

#[tokio::test]
async fn reading_a_missing_key_is_the_config_not_found_sentinel() {
    let gw = Gateway::start().await;
    let c = plain_client(&gw).await;
    let err = cmd::readKeyEtcd(&Ctx::background(), &c, "nope").await.unwrap_err();
    assert!(s3lite_errkit::has(&err, &ConfigError::NotFound), "{err}");
    assert_eq!(err.to_string(), "config file not found");
}

#[tokio::test]
async fn an_answer_for_another_key_counts_as_not_found() {
    let gw = Gateway::start().await;
    let c = plain_client(&gw).await;
    gw.put("k", "v");
    gw.state.lock().wrong_key = true;
    let err = cmd::readKeyEtcd(&Ctx::background(), &c, "k").await.unwrap_err();
    assert!(s3lite_errkit::has(&err, &ConfigError::NotFound), "{err}");
}

#[tokio::test]
async fn gateway_failures_are_reported_with_the_endpoints() {
    let gw = Gateway::start().await;
    let c = plain_client(&gw).await;
    gw.state.lock().fail = Some((500, "boom".into()));
    let ctx = Ctx::background();
    for err in [
        cmd::saveKeyEtcd(&ctx, &c, "k", b"v", &[]).await.unwrap_err(),
        cmd::readKeyEtcd(&ctx, &c, "k").await.unwrap_err(),
        cmd::deleteKeyEtcd(&ctx, &c, "k").await.unwrap_err(),
    ] {
        assert!(
            err.to_string()
                .starts_with("unexpected error etcdserver: boom from etcd"),
            "{err}"
        );
        assert!(err.to_string().contains(&gw.endpoint), "{err}");
    }
}

#[tokio::test]
async fn a_failing_grant_fails_the_ttl_save_before_any_put() {
    let gw = Gateway::start().await;
    gw.state.lock().fail_path = Some(("/v3/lease/grant".into(), 500, "no lease".into()));
    let c = plain_client(&gw).await;
    let err = cmd::saveKeyEtcdWithTTL(&Ctx::background(), &c, "k", b"v", 5)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no lease"), "{err}");
    assert!(gw.calls("/v3/kv/put").is_empty());
}

#[test]
fn etcd_err_to_err_maps_success_deadline_and_the_rest() {
    let eps = vec!["http://a:2379".to_string(), "http://b:2379".to_string()];
    assert!(cmd::etcdErrToErr(None, &eps).is_ok());
    let dl = cmd::etcdErrToErr(Some(anyhow::anyhow!("context deadline exceeded")), &eps)
        .unwrap_err()
        .to_string();
    assert_eq!(
        dl,
        "etcd is unreachable, please check your endpoints [\"http://a:2379\", \"http://b:2379\"]"
    );
    let other = cmd::etcdErrToErr(Some(anyhow::anyhow!("denied")), &eps)
        .unwrap_err()
        .to_string();
    assert_eq!(
        other,
        "unexpected error denied from etcd, please check your endpoints [\"http://a:2379\", \"http://b:2379\"]"
    );
}

#[tokio::test]
async fn the_namespaced_client_of_the_config_keeps_its_path_prefix_in_the_helpers() {
    // the process stores `client.into_vendor()`; the path prefix of the etcd sub-system must survive that conversion
    let gw = Gateway::start().await;
    let cfg = Config {
        Enabled: true,
        PathPrefix: "tenant1/".into(),
        Config: cfg_for(&gw.endpoint),
        ..Default::default()
    };
    let shared = config_etcd::New(cfg).await.unwrap().unwrap().into_vendor();
    let ctx = Ctx::background();
    cmd::saveKeyEtcd(&ctx, &shared, "config/iam", b"v", &[]).await.unwrap();
    assert_eq!(gw.keys(), ["tenant1/config/iam"]);
    assert_eq!(cmd::readKeyEtcd(&ctx, &shared, "config/iam").await.unwrap(), b"v");
    cmd::deleteKeyEtcd(&ctx, &shared, "config/iam").await.unwrap();
    assert!(gw.keys().is_empty());
}

#[tokio::test]
async fn the_log_helpers_accept_errors_and_none_without_a_sink() {
    let ctx = Ctx::background();
    cmd::etcdLogIf(&ctx, None::<anyhow::Error>, &[]);
    cmd::etcdLogIf(&ctx, Some(anyhow::anyhow!("etcd hiccup")), &[]);
    cmd::etcdLogOnceIf(&ctx, Some(anyhow::anyhow!("etcd hiccup")), "etcd-test-id", &[]);
    cmd::etcdLogOnceIf(&ctx, None::<anyhow::Error>, "etcd-test-id", &[]);
}
