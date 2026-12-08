use super::health_client::HealthClient;
use super::tests::target_registry_without_probes;
use super::DEFAULT_HEALTH_CHECK_DURATION;
use crate::{RemoteTargetConnectionErr, RemoteTargetHealth, RemoteTargetLocks, admin_types};
use http::{Method, Request, Response, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use std::io::{Error, ErrorKind};
use std::sync::Arc;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

pub(super) struct HealthReplies;

#[async_trait::async_trait]
impl RoundTripper for HealthReplies {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        assert_eq!(request.method(), Method::GET);
        assert_eq!(request.uri().path(), "/s3lite/health/live");
        assert_eq!(request.uri().port_u16(), Some(9000));
        let status = match request.uri().host().unwrap() {
            "online.example" => StatusCode::OK,
            "offline.example" => StatusCode::SERVICE_UNAVAILABLE,
            "unreachable.example" => return Err(Error::from(ErrorKind::ConnectionRefused).into()),
            host => panic!("unexpected probe for {host}"),
        };
        Ok(Response::builder().status(status).body(empty_body())?)
    }
}

struct WaitingProbe(Arc<Notify>);

#[async_trait::async_trait]
impl RoundTripper for WaitingProbe {
    async fn round_trip_streaming(&self, _: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        self.0.notify_one();
        std::future::pending().await
    }
}

fn endpoint(host: &str, scheme: &str) -> admin_types::ServerProperties {
    admin_types::ServerProperties { endpoint: format!("{host}:9000"), scheme: scheme.into(), ..Default::default() }
}

#[tokio::test]
async fn each_probe_reports_its_http_status_or_transport_error() {
    let client = HealthClient { http: Arc::new(HealthReplies) };
    let servers = vec![
        endpoint("online.example", ""),
        endpoint("offline.example", "https"),
        endpoint("unreachable.example", "http"),
    ];
    let mut reports = client.alive(&CancellationToken::new(), servers);
    let mut by_host = std::collections::HashMap::new();
    while let Some(report) = reports.recv().await {
        by_host.insert(report.endpoint.host_str().unwrap().to_owned(), report);
    }

    assert_eq!(by_host.len(), 3);
    let online = &by_host["online.example"];
    assert_eq!(online.endpoint.scheme(), "http");
    assert!(online.online && online.error.is_none());
    let offline = &by_host["offline.example"];
    assert_eq!(offline.endpoint.scheme(), "https");
    assert!(!offline.online && offline.error.is_none());
    let unreachable = &by_host["unreachable.example"];
    assert!(!unreachable.online);
    let error = unreachable.error.as_ref().unwrap().downcast_ref::<Error>().unwrap();
    assert_eq!(error.kind(), ErrorKind::ConnectionRefused);
}

#[tokio::test]
async fn canceling_in_flight_probe_reports_cancellation_and_closes_the_channel() {
    let started = Arc::new(Notify::new());
    let client = HealthClient { http: Arc::new(WaitingProbe(started.clone())) };
    let token = CancellationToken::new();
    let mut reports = client.alive(&token, vec![endpoint("online.example", "http")]);
    started.notified().await;
    token.cancel();

    let report = reports.recv().await.unwrap();
    assert!(!report.online);
    assert!(s3lite_ctx::is_canceled(&report.error.unwrap()));
    assert!(reports.recv().await.is_none());
}

#[tokio::test]
async fn registration_requires_a_live_target_and_retains_connection_error_details() {
    let mut registry = target_registry_without_probes();
    registry.hc_client = HealthClient { http: Arc::new(HealthReplies) };
    let ctx = Ctx::background();
    let mut target = admin_types::BucketTarget { target_bucket: "destination".into(), ..Default::default() };
    target.credentials.access_key = "target-key".into();
    target.secure = true;
    target.endpoint = "online.example:9000".into();
    assert!(registry.check_target_alive(&ctx, &target).await.is_ok());

    target.endpoint = "offline.example:9000".into();
    let error = registry.check_target_alive(&ctx, &target).await.unwrap_err();
    assert!(error.downcast_ref::<RemoteTargetConnectionErr>().is_some());

    target.endpoint = "unreachable.example:9000".into();
    let error = registry.check_target_alive(&ctx, &target).await.unwrap_err();
    let connection = error.downcast_ref::<RemoteTargetConnectionErr>().unwrap();
    assert_eq!(connection.bucket, "destination");
    assert_eq!(connection.access_key, "target-key");
    assert!(!ctx.is_cancelled());
}

#[tokio::test(start_paused = true)]
async fn heartbeat_refreshes_an_offline_endpoint_on_its_next_tick() {
    let mut registry = target_registry_without_probes();
    registry.hc_client = HealthClient { http: Arc::new(HealthReplies) };
    let endpoint = url::Url::parse("http://online.example:9000").unwrap();
    registry.init_hc(&endpoint);
    registry.mark_offline(&endpoint);
    let ctx = Ctx::background();

    tokio::join!(registry.heart_beat(ctx.clone()), async {
        tokio::time::sleep(DEFAULT_HEALTH_CHECK_DURATION + std::time::Duration::from_millis(1)).await;
        ctx.cancel();
    });

    let health = registry.health_stats();
    assert!(health["online.example:9000"].online);
    assert!(!registry.is_offline(&endpoint));
}

#[tokio::test(start_paused = true)]
async fn unresponsive_targets_time_out_without_canceling_the_caller() {
    let mut registry = target_registry_without_probes();
    let started = Arc::new(Notify::new());
    registry.hc_client = HealthClient { http: Arc::new(WaitingProbe(started)) };
    let ctx = Ctx::background();
    registry.check_endpoints(&ctx).await;
    assert!(registry.health_stats().is_empty());
    let endpoint = url::Url::parse("http://online.example:9000").unwrap();
    registry.init_hc(&endpoint);

    let before = tokio::time::Instant::now();
    registry.check_endpoints(&ctx).await;
    assert_eq!(before.elapsed(), std::time::Duration::from_secs(30));
    assert!(registry.is_offline(&endpoint));

    let target = admin_types::BucketTarget { endpoint: "online.example:9000".into(), ..Default::default() };
    let before = tokio::time::Instant::now();
    let error = registry.check_target_alive(&ctx, &target).await.unwrap_err();
    assert_eq!(before.elapsed(), std::time::Duration::from_secs(3));
    assert!(error.downcast_ref::<RemoteTargetConnectionErr>().is_some());
    assert!(!ctx.is_cancelled());
}

#[tokio::test]
async fn querying_an_unknown_endpoint_initializes_it_as_online() {
    let ctx = Ctx::background();
    ctx.cancel();
    let app = Box::leak(Box::new(crate::AppState::new()));
    let registry = super::new_bucket_target_sys(ctx, app);
    let health: &dyn RemoteTargetHealth = registry.as_ref();
    let locks: &dyn RemoteTargetLocks = registry.as_ref();
    drop(locks.r_lock());
    drop(locks.lock_exclusive());
    let endpoint = url::Url::parse("https://online.example:9000").unwrap();
    assert!(!health.is_offline(&endpoint));
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while !health.health_stats().contains_key("online.example:9000") {
            tokio::task::yield_now().await;
        }
    }).await.expect("querying a new endpoint initializes its health record");
    health.mark_offline(&endpoint);
    assert!(health.is_offline(&endpoint));
}

#[test]
fn downtime_updates_only_after_the_first_observation_and_stops_when_online() {
    use super::{BucketTargetSys, TargetHealth};
    use s3lite_time::Timestamp;
    use std::time::Duration;

    let endpoint = url::Url::parse("http://online.example:9000").unwrap();
    let report = |online| TargetHealth { endpoint: endpoint.clone(), online, error: None };
    let known = crate::EpHealth {
        online: true,
        offline_duration: Duration::from_secs(3),
        last_hc_at: Timestamp::now() - Duration::from_secs(30),
        ..Default::default()
    };
    let steady = BucketTargetSys::updated_health(Some(known.clone()), &report(true), Duration::ZERO);
    assert_eq!(steady.offline_duration, Duration::from_secs(3));
    let down = BucketTargetSys::updated_health(Some(known), &report(false), Duration::ZERO);
    assert!(down.offline_duration >= Duration::from_secs(33));

    let still_down = BucketTargetSys::updated_health(Some(down.clone()), &report(false), Duration::ZERO);
    assert!(still_down.offline_duration >= down.offline_duration);
    let recovered = BucketTargetSys::updated_health(Some(down.clone()), &report(true), Duration::ZERO);
    assert!(recovered.online && recovered.offline_duration >= down.offline_duration);
}

#[tokio::test]
async fn an_oversized_target_address_reports_an_http_request_error() {
    let client = HealthClient { http: Arc::new(HealthReplies) };
    let oversized = "a".repeat(usize::from(u16::MAX));
    let mut reports = client.alive(&CancellationToken::new(), vec![endpoint(&oversized, "http")]);

    let report = reports.recv().await.unwrap();

    assert!(!report.online);
    assert!(report.error.unwrap().is::<http::Error>());
    assert!(reports.recv().await.is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn the_health_client_reports_an_unavailable_platform_trust_store() {
    const ISOLATED: &str = "S3LITE_REPLICATION_STATE_CERT_TEST";
    if std::env::var_os(ISOLATED).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "bucket_targets::health_client_tests::the_health_client_reports_an_unavailable_platform_trust_store",
            ])
            .env(ISOLATED, "1")
            .env("SSL_CERT_FILE", "/dev/null")
            .env_remove("SSL_CERT_DIR")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        return;
    }

    let error = HealthClient::new().err().expect("the empty trust store should prevent client initialization");
    assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder());
}
