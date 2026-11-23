use crate::cmd::*;
use crate::prelude::*;
use crate::admin_types;

/// What the metrics stream is asked for (the query of `/metrics`).
pub struct MetricsParams {
    pub interval: Duration,
    /// The number of reports to send.
    pub n: i64,
    pub types: admin_types::MetricType,
    pub by_disk: bool,
    pub by_host: bool,
    pub opts: CollectMetricsOpts,
}
