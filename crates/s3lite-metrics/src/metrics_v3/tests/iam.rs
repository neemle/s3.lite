use super::{
    load_plain,
    reported_when::{app, values},
};
use crate::internal::config::identity::plugin as idplugin;
use crate::{AppState, MetricsGroupOpts};
use handle::IamMetricsHandle;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::net::parse_httpurl;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod authorization;
mod handle;

fn unix_nanos(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap().as_nanos().try_into().unwrap()
}

fn install_plugin(app: &AppState) {
    let cancellation = Ctx::background().to_token();
    cancellation.cancel();
    let args = idplugin::Args {
        url: Some(parse_httpurl("https://authn.example.invalid").unwrap()),
        role_policy: "readonly".into(),
        ..Default::default()
    };
    app.iam
        .set_authn_plugin(Some(idplugin::new(cancellation, args).unwrap()));
}

fn iam_after_refresh() -> IamMetricsHandle {
    IamMetricsHandle {
        revocation_records: Some(7),
        last_refresh: unix_nanos(SystemTime::now() - Duration::from_secs(5)),
        last_duration_ms: 18,
        refresh_successes: 4,
        refresh_failures: 2,
        ..Default::default()
    }
}

#[test]
fn v3_iam_has_no_refresh_age_or_revocations_until_the_store_has_loaded() {
    let app = app();
    app.iam.iam_sys.svc_set(Some(Arc::new(IamMetricsHandle::default())));
    let metrics = load_plain(app, "/cluster/iam");
    assert!(values(&metrics, "since_last_sync_millis").is_empty());
    assert!(values(&metrics, "revocation_records").is_empty());
    assert!(values(&metrics, "plugin_authn_service_last_succ_seconds").is_empty());
    assert!(values(&metrics, "revocation_heal_last_success_timestamp_seconds").is_empty());
}

#[tokio::test]
async fn v3_iam_exports_refresh_and_revocation_samples_without_requesting_a_peer() {
    let app = app();
    install_plugin(app);
    let iam = iam_after_refresh();
    let last_refresh = iam.last_refresh;
    app.iam.iam_sys.svc_set(Some(Arc::new(iam)));

    let metrics = load_plain(app, "/cluster/iam");
    for (name, expected) in [
        ("revocation_records", 7.0),
        ("last_sync_duration_millis", 18.0),
        ("sync_successes", 4.0),
        ("sync_failures", 2.0),
    ] {
        assert_eq!(values(&metrics, name), [expected], "{name}");
    }
    let max_age_ms = ((unix_nanos(SystemTime::now()) - last_refresh) / 1_000_000) as f64;
    let age_ms = values(&metrics, "since_last_sync_millis");
    assert_eq!(age_ms.len(), 1);
    assert!((5_000.0..=max_age_ms).contains(&age_ms[0]));
    assert!(values(&metrics, "plugin_authn_service_total_requests_minute").is_empty());
}

#[tokio::test]
async fn v2_iam_waits_for_its_dependencies_then_reports_the_node_refresh_status() {
    let options = MetricsGroupOpts {
        depend_global_auth_n_plugin: true,
        depend_global_iam_sys: true,
        ..Default::default()
    };
    let app = app();
    assert!(crate::get_iam_node_metrics(app, options).get_value().await.is_empty());
    install_plugin(app);
    app.iam.iam_sys.svc_set(Some(Arc::new(IamMetricsHandle::default())));
    let before_refresh = crate::get_iam_node_metrics(app, options).get_value().await;
    assert_eq!(
        before_refresh
            .iter()
            .find(|metric| metric.description.name == "since_last_sync_millis")
            .unwrap()
            .value,
        0.0
    );

    let iam = iam_after_refresh();
    let last_refresh = iam.last_refresh;
    app.iam.iam_sys.svc_set(Some(Arc::new(iam)));
    let metrics = crate::get_iam_node_metrics(app, options).get_value().await;
    let series: HashMap<_, _> = metrics
        .iter()
        .map(|metric| (metric.description.name.as_ref(), metric.value))
        .collect();
    assert_eq!(series.len(), 10);
    assert_eq!(series["last_sync_duration_millis"], 18.0);
    assert_eq!(series["sync_successes"], 4.0);
    assert_eq!(series["sync_failures"], 2.0);
    assert_eq!(series["plugin_authn_service_total_requests_minute"], 0.0);
    assert_eq!(series["plugin_authn_service_failed_requests_minute"], 0.0);
    let max_age_ms = ((unix_nanos(SystemTime::now()) - last_refresh) / 1_000_000) as f64;
    assert!((5_000.0..=max_age_ms).contains(&series["since_last_sync_millis"]));
}
