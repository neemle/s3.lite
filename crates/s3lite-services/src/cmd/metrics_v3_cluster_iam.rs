//! PORT OF go-src/cmd/metrics-v3-cluster-iam.go (83 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use std::sync::LazyLock;

pub(crate) const lastSyncDurationMillis: &str = "last_sync_duration_millis";
pub(crate) const pluginAuthnServiceFailedRequestsMinute: &str = "plugin_authn_service_failed_requests_minute";
pub(crate) const pluginAuthnServiceLastFailSeconds: &str = "plugin_authn_service_last_fail_seconds";
pub(crate) const pluginAuthnServiceLastSuccSeconds: &str = "plugin_authn_service_last_succ_seconds";
pub(crate) const pluginAuthnServiceSuccAvgRttMsMinute: &str = "plugin_authn_service_succ_avg_rtt_ms_minute";
pub(crate) const pluginAuthnServiceSuccMaxRttMsMinute: &str = "plugin_authn_service_succ_max_rtt_ms_minute";
pub(crate) const pluginAuthnServiceTotalRequestsMinute: &str = "plugin_authn_service_total_requests_minute";
pub(crate) const sinceLastSyncMillis: &str = "since_last_sync_millis";
pub(crate) const syncFailures: &str = "sync_failures";
pub(crate) const syncSuccesses: &str = "sync_successes";
pub(crate) const revocationRecords: &str = "revocation_records";
pub(crate) const revocationHealFailures: &str = "revocation_heal_failures";
pub(crate) const revocationHealDurationMillis: &str = "revocation_heal_duration_millis";
pub(crate) const revocationHealLastSuccess: &str = "revocation_heal_last_success_timestamp_seconds";

pub(crate) static lastSyncDurationMillisMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(lastSyncDurationMillis, "Last successful IAM data sync duration in milliseconds", &[]));
pub(crate) static pluginAuthnServiceFailedRequestsMinuteMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(pluginAuthnServiceFailedRequestsMinute, "When plugin authentication is configured, returns failed requests count in the last full minute", &[]));
pub(crate) static pluginAuthnServiceLastFailSecondsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(pluginAuthnServiceLastFailSeconds, "When plugin authentication is configured, returns time (in seconds) since the last failed request to the service", &[]));
pub(crate) static pluginAuthnServiceLastSuccSecondsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(pluginAuthnServiceLastSuccSeconds, "When plugin authentication is configured, returns time (in seconds) since the last successful request to the service", &[]));
pub(crate) static pluginAuthnServiceSuccAvgRttMsMinuteMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(pluginAuthnServiceSuccAvgRttMsMinute, "When plugin authentication is configured, returns average round-trip-time of successful requests in the last full minute", &[]));
pub(crate) static pluginAuthnServiceSuccMaxRttMsMinuteMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(pluginAuthnServiceSuccMaxRttMsMinute, "When plugin authentication is configured, returns maximum round-trip-time of successful requests in the last full minute", &[]));
pub(crate) static pluginAuthnServiceTotalRequestsMinuteMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(pluginAuthnServiceTotalRequestsMinute, "When plugin authentication is configured, returns total requests count in the last full minute", &[]));
pub(crate) static sinceLastSyncMillisMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(sinceLastSyncMillis, "Time (in milliseconds) since last successful IAM data sync.", &[]));
pub(crate) static syncFailuresMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(syncFailures, "Number of failed IAM data syncs since server start.", &[]));
pub(crate) static syncSuccessesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(syncSuccesses, "Number of successful IAM data syncs since server start.", &[]));
pub(crate) static revocationRecordsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(revocationRecords, "Retained IAM deletion records and revocation boundaries in this node's index.", &[]));
pub(crate) static revocationHealFailuresMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(revocationHealFailures, "Failed IAM revocation convergence passes since server start.", &[]));
pub(crate) static revocationHealDurationMillisMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(revocationHealDurationMillis, "Duration of the last IAM revocation convergence pass in milliseconds.", &[]));
pub(crate) static revocationHealLastSuccessMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(revocationHealLastSuccess, "Unix timestamp of the last successful IAM revocation convergence pass.", &[]));

/// loadClusterIAMMetrics - `MetricsLoaderFn` for cluster IAM metrics.
pub(crate) fn loadClusterIAMMetrics(app: &AppState, _: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    if app.iam.iam_sys.Initialized() {
        let store = app.iam.iam_sys.store.read().clone();
        if let Some(store) = store {
            m.Set(revocationRecords, store.revisionIndex().count() as f64, &[]);
        }
    }
    m.Set(revocationHealFailures, app.repl.site_replication_sys.iamRevisionMetrics.healFailures.load(Ordering::SeqCst) as f64, &[]);
    m.Set(revocationHealDurationMillis, app.repl.site_replication_sys.iamRevisionMetrics.healDurationMillis.load(Ordering::SeqCst) as f64, &[]);
    m.Set(revocationHealLastSuccess, app.repl.site_replication_sys.iamRevisionMetrics.healLastSuccess.load(Ordering::SeqCst) as f64, &[]);
    m.Set(lastSyncDurationMillis, app.iam.iam_sys.LastRefreshDurationMilliseconds.load(Ordering::SeqCst) as f64, &[]);
    // Go: (*AuthNPlugin)(nil).Metrics() returns empty metrics when no plugin is configured
    let pluginAuthNMetrics = app.iam.auth_n_plugin.as_ref().map_or_default(|p| p.Metrics());
    m.Set(pluginAuthnServiceFailedRequestsMinute, pluginAuthNMetrics.FailedRequests as f64, &[]);
    m.Set(pluginAuthnServiceLastFailSeconds, pluginAuthNMetrics.LastUnreachableSecs, &[]);
    m.Set(pluginAuthnServiceLastSuccSeconds, pluginAuthNMetrics.LastReachableSecs, &[]);
    m.Set(pluginAuthnServiceSuccAvgRttMsMinute, pluginAuthNMetrics.AvgSuccRTTMs, &[]);
    m.Set(pluginAuthnServiceSuccMaxRttMsMinute, pluginAuthNMetrics.MaxSuccRTTMs, &[]);
    m.Set(pluginAuthnServiceTotalRequestsMinute, pluginAuthNMetrics.TotalRequests as f64, &[]);
    let lastSyncTime = app.iam.iam_sys.LastRefreshTimeUnixNano.load(Ordering::SeqCst);
    if lastSyncTime != 0 {
        let nowNano = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
        m.Set(sinceLastSyncMillis, (nowNano.wrapping_sub(lastSyncTime) / 1_000_000) as f64, &[]);
    }
    m.Set(syncFailures, app.iam.iam_sys.TotalRefreshFailures.load(Ordering::SeqCst) as f64, &[]);
    m.Set(syncSuccesses, app.iam.iam_sys.TotalRefreshSuccesses.load(Ordering::SeqCst) as f64, &[]);
    Ok(())
}
