//! PORT OF go-src/cmd/metrics-v3-cluster-iam.go (83 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use std::time::SystemTime;
use s3lite_service_core::cmd::new_counter_md;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use std::sync::LazyLock;

pub(crate) const LAST_SYNC_DURATION_MILLIS: &str = "last_sync_duration_millis";
pub(crate) const PLUGIN_AUTHN_SERVICE_FAILED_REQUESTS_MINUTE: &str = "plugin_authn_service_failed_requests_minute";
pub(crate) const PLUGIN_AUTHN_SERVICE_LAST_FAIL_SECONDS: &str = "plugin_authn_service_last_fail_seconds";
pub(crate) const PLUGIN_AUTHN_SERVICE_LAST_SUCC_SECONDS: &str = "plugin_authn_service_last_succ_seconds";
pub(crate) const PLUGIN_AUTHN_SERVICE_SUCC_AVG_RTT_MS_MINUTE: &str = "plugin_authn_service_succ_avg_rtt_ms_minute";
pub(crate) const PLUGIN_AUTHN_SERVICE_SUCC_MAX_RTT_MS_MINUTE: &str = "plugin_authn_service_succ_max_rtt_ms_minute";
pub(crate) const PLUGIN_AUTHN_SERVICE_TOTAL_REQUESTS_MINUTE: &str = "plugin_authn_service_total_requests_minute";
pub(crate) const SINCE_LAST_SYNC_MILLIS: &str = "since_last_sync_millis";
pub(crate) const SYNC_FAILURES: &str = "sync_failures";
pub(crate) const SYNC_SUCCESSES: &str = "sync_successes";
pub(crate) const REVOCATION_RECORDS: &str = "revocation_records";
pub(crate) const REVOCATION_HEAL_FAILURES: &str = "revocation_heal_failures";
pub(crate) const REVOCATION_HEAL_DURATION_MILLIS: &str = "revocation_heal_duration_millis";
pub(crate) const REVOCATION_HEAL_LAST_SUCCESS: &str = "revocation_heal_last_success_timestamp_seconds";

pub(crate) static LAST_SYNC_DURATION_MILLIS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(LAST_SYNC_DURATION_MILLIS, "Last successful IAM data sync duration in milliseconds", &[]));
pub(crate) static PLUGIN_AUTHN_SERVICE_FAILED_REQUESTS_MINUTE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PLUGIN_AUTHN_SERVICE_FAILED_REQUESTS_MINUTE, "When plugin authentication is configured, returns failed requests count in the last full minute", &[]));
pub(crate) static PLUGIN_AUTHN_SERVICE_LAST_FAIL_SECONDS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PLUGIN_AUTHN_SERVICE_LAST_FAIL_SECONDS, "When plugin authentication is configured, returns time (in seconds) since the last failed request to the service", &[]));
pub(crate) static PLUGIN_AUTHN_SERVICE_LAST_SUCC_SECONDS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PLUGIN_AUTHN_SERVICE_LAST_SUCC_SECONDS, "When plugin authentication is configured, returns time (in seconds) since the last successful request to the service", &[]));
pub(crate) static PLUGIN_AUTHN_SERVICE_SUCC_AVG_RTT_MS_MINUTE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PLUGIN_AUTHN_SERVICE_SUCC_AVG_RTT_MS_MINUTE, "When plugin authentication is configured, returns average round-trip-time of successful requests in the last full minute", &[]));
pub(crate) static PLUGIN_AUTHN_SERVICE_SUCC_MAX_RTT_MS_MINUTE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PLUGIN_AUTHN_SERVICE_SUCC_MAX_RTT_MS_MINUTE, "When plugin authentication is configured, returns maximum round-trip-time of successful requests in the last full minute", &[]));
pub(crate) static PLUGIN_AUTHN_SERVICE_TOTAL_REQUESTS_MINUTE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(PLUGIN_AUTHN_SERVICE_TOTAL_REQUESTS_MINUTE, "When plugin authentication is configured, returns total requests count in the last full minute", &[]));
pub(crate) static SINCE_LAST_SYNC_MILLIS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(SINCE_LAST_SYNC_MILLIS, "Time (in milliseconds) since last successful IAM data sync.", &[]));
pub(crate) static SYNC_FAILURES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(SYNC_FAILURES, "Number of failed IAM data syncs since server start.", &[]));
pub(crate) static SYNC_SUCCESSES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(SYNC_SUCCESSES, "Number of successful IAM data syncs since server start.", &[]));
pub(crate) static REVOCATION_RECORDS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(REVOCATION_RECORDS, "Retained IAM deletion records and revocation boundaries in this node's index.", &[]));
pub(crate) static REVOCATION_HEAL_FAILURES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(REVOCATION_HEAL_FAILURES, "Failed IAM revocation convergence passes since server start.", &[]));
pub(crate) static REVOCATION_HEAL_DURATION_MILLIS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(REVOCATION_HEAL_DURATION_MILLIS, "Duration of the last IAM revocation convergence pass in milliseconds.", &[]));
pub(crate) static REVOCATION_HEAL_LAST_SUCCESS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(REVOCATION_HEAL_LAST_SUCCESS, "Unix timestamp of the last successful IAM revocation convergence pass.", &[]));

/// loadClusterIAMMetrics - `MetricsLoaderFn` for cluster IAM metrics.
pub(crate) fn load_cluster_iam_metrics(app: &AppState, _: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    // The store exists once the IAM is initialized.
    for store in app.iam.iam_sys.store.read().clone().iter() {
        metrics.set(REVOCATION_RECORDS, store.revision_index().count() as f64, &[]);
    }
    metrics.set(REVOCATION_HEAL_FAILURES, app.repl.site_replication_sys.iam_revision_metrics.heal_failures.load(Ordering::SeqCst) as f64, &[]);
    metrics.set(REVOCATION_HEAL_DURATION_MILLIS, app.repl.site_replication_sys.iam_revision_metrics.heal_duration_millis.load(Ordering::SeqCst) as f64, &[]);
    metrics.set(REVOCATION_HEAL_LAST_SUCCESS, app.repl.site_replication_sys.iam_revision_metrics.heal_last_success.load(Ordering::SeqCst) as f64, &[]);
    metrics.set(LAST_SYNC_DURATION_MILLIS, app.iam.iam_sys.last_refresh_duration_milliseconds.load(Ordering::SeqCst) as f64, &[]);
    // Go: (*AuthNPlugin)(nil).Metrics() returns empty metrics when no plugin is configured
    let plugin_auth_n_metrics = app.iam.auth_n_plugin.as_ref().map_or_default(|plugin| plugin.metrics());
    metrics.set(PLUGIN_AUTHN_SERVICE_FAILED_REQUESTS_MINUTE, plugin_auth_n_metrics.failed_requests as f64, &[]);
    metrics.set(PLUGIN_AUTHN_SERVICE_LAST_FAIL_SECONDS, plugin_auth_n_metrics.last_unreachable_secs, &[]);
    metrics.set(PLUGIN_AUTHN_SERVICE_LAST_SUCC_SECONDS, plugin_auth_n_metrics.last_reachable_secs, &[]);
    metrics.set(PLUGIN_AUTHN_SERVICE_SUCC_AVG_RTT_MS_MINUTE, plugin_auth_n_metrics.avg_succ_rtt_ms, &[]);
    metrics.set(PLUGIN_AUTHN_SERVICE_SUCC_MAX_RTT_MS_MINUTE, plugin_auth_n_metrics.max_succ_rtt_ms, &[]);
    metrics.set(PLUGIN_AUTHN_SERVICE_TOTAL_REQUESTS_MINUTE, plugin_auth_n_metrics.total_requests as f64, &[]);
    let last_sync_time = app.iam.iam_sys.last_refresh_time_unix_nano.load(Ordering::SeqCst);
    if last_sync_time != 0 {
        let now_nano = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
        metrics.set(SINCE_LAST_SYNC_MILLIS, (now_nano.wrapping_sub(last_sync_time) / 1_000_000) as f64, &[]);
    }
    metrics.set(SYNC_FAILURES, app.iam.iam_sys.total_refresh_failures.load(Ordering::SeqCst) as f64, &[]);
    metrics.set(SYNC_SUCCESSES, app.iam.iam_sys.total_refresh_successes.load(Ordering::SeqCst) as f64, &[]);
    Ok(())
}
