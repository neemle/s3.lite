//! PORT OF go-src/cmd/metrics-v3-system-network.go (61 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::rest;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub const internodeErrorsTotal: &str = "errors_total";
pub const internodeDialErrorsTotal: &str = "dial_errors_total";
pub const internodeDialAvgTimeNanos: &str = "dial_avg_time_nanos";
pub const internodeSentBytesTotal: &str = "sent_bytes_total";
pub const internodeRecvBytesTotal: &str = "recv_bytes_total";

pub static internodeErrorsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(internodeErrorsTotal, "Total number of failed internode calls", &[])
});
pub static internodeDialedErrorsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(internodeDialErrorsTotal, "Total number of internode TCP dial timeouts and errors", &[])
});
pub static internodeDialAvgTimeNanosMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(internodeDialAvgTimeNanos, "Average dial time of internode TCP calls in nanoseconds", &[])
});
pub static internodeSentBytesTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(internodeSentBytesTotal, "Total number of bytes sent to other peer nodes", &[])
});
pub static internodeRecvBytesTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(internodeRecvBytesTotal, "Total number of bytes received from other peer nodes", &[])
});

/// loadNetworkInternodeMetrics - reads internode network metrics.
///
/// This is a `MetricsLoaderFn`.
pub fn loadNetworkInternodeMetrics(tele: &'static TeleState, ctx: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    let connStats = tele.conn_stats.toServerConnStats();
    let rpcStats = rest::GetRPCStats();
    if app().rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
        m.Set(internodeErrorsTotal, rpcStats.Errs as f64, &[]);
        m.Set(internodeDialErrorsTotal, rpcStats.DialErrs as f64, &[]);
        m.Set(internodeDialAvgTimeNanos, rpcStats.DialAvgDuration as f64, &[]);
        m.Set(internodeSentBytesTotal, connStats.internodeOutputBytes as f64, &[]);
        m.Set(internodeRecvBytesTotal, connStats.internodeInputBytes as f64, &[]);
    }
    Ok(())
}
