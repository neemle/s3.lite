//! PORT OF go-src/cmd/metrics-v3-system-network.go (61 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::RuntimeState;
use s3lite_service_core::cmd::TeleState;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::new_counter_md;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_http::internal::rest;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const INTERNODE_ERRORS_TOTAL: &str = "errors_total";
pub(crate) const INTERNODE_DIAL_ERRORS_TOTAL: &str = "dial_errors_total";
pub(crate) const INTERNODE_DIAL_AVG_TIME_NANOS: &str = "dial_avg_time_nanos";
pub(crate) const INTERNODE_SENT_BYTES_TOTAL: &str = "sent_bytes_total";
pub(crate) const INTERNODE_RECV_BYTES_TOTAL: &str = "recv_bytes_total";

pub(crate) static INTERNODE_ERRORS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(INTERNODE_ERRORS_TOTAL, "Total number of failed internode calls", &[])
});
pub(crate) static INTERNODE_DIALED_ERRORS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(INTERNODE_DIAL_ERRORS_TOTAL, "Total number of internode TCP dial timeouts and errors", &[])
});
pub(crate) static INTERNODE_DIAL_AVG_TIME_NANOS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(INTERNODE_DIAL_AVG_TIME_NANOS, "Average dial time of internode TCP calls in nanoseconds", &[])
});
pub(crate) static INTERNODE_SENT_BYTES_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(INTERNODE_SENT_BYTES_TOTAL, "Total number of bytes sent to other peer nodes", &[])
});
pub(crate) static INTERNODE_RECV_BYTES_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(INTERNODE_RECV_BYTES_TOTAL, "Total number of bytes received from other peer nodes", &[])
});

/// loadNetworkInternodeMetrics - reads internode network metrics.
///
/// This is a `MetricsLoaderFn`.
pub(crate) fn load_network_internode_metrics(rt: &RuntimeState, tele: &TeleState, _ctx: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    let conn_stats = tele.conn_stats.to_server_conn_stats();
    let rpc_stats = rest::get_rpc_stats();
    if rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
        metrics.set(INTERNODE_ERRORS_TOTAL, rpc_stats.errs as f64, &[]);
        metrics.set(INTERNODE_DIAL_ERRORS_TOTAL, rpc_stats.dial_errs as f64, &[]);
        metrics.set(INTERNODE_DIAL_AVG_TIME_NANOS, rpc_stats.dial_avg_duration as f64, &[]);
        metrics.set(INTERNODE_SENT_BYTES_TOTAL, conn_stats.internode_output_bytes as f64, &[]);
        metrics.set(INTERNODE_RECV_BYTES_TOTAL, conn_stats.internode_input_bytes as f64, &[]);
    }
    Ok(())
}
