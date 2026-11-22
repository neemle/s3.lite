//! PORT OF go-src/cmd/metrics-v3-audit.go (57 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricName;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::new_counter_md;
use s3lite_service_core::cmd::new_gauge_md;
use std::borrow::Cow;
use std::sync::LazyLock;
use tokio_util::sync::CancellationToken;
use s3lite_service_core::internal::logger;

pub(crate) const AUDIT_FAILED_MESSAGES: MetricName = Cow::Borrowed("failed_messages");
pub(crate) const AUDIT_TARGET_QUEUE_LENGTH: MetricName = Cow::Borrowed("target_queue_length");
pub(crate) const AUDIT_TOTAL_MESSAGES: MetricName = Cow::Borrowed("total_messages");
pub(crate) const TARGET_ID: &str = "target_id";

pub(crate) static AUDIT_FAILED_MESSAGES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(AUDIT_FAILED_MESSAGES,
    "Total number of messages that failed to send since start",
    &[TARGET_ID]));
pub(crate) static AUDIT_TARGET_QUEUE_LENGTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(AUDIT_TARGET_QUEUE_LENGTH,
    "Number of unsent messages in queue for target",
    &[TARGET_ID]));
pub(crate) static AUDIT_TOTAL_MESSAGES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(AUDIT_TOTAL_MESSAGES,
    "Total number of messages sent since start",
    &[TARGET_ID]));

// loadAuditMetrics - `MetricsLoaderFn` for audit
// such as failed messages and total messages.
pub(crate) async fn load_audit_metrics(_ctx: &CancellationToken, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    let audit = logger::current_stats();
    for (id, state) in audit.iter() {
        let labels = [TARGET_ID, id.as_str()];
        metrics.set(AUDIT_FAILED_MESSAGES, state.failed_messages as f64, &labels);
        metrics.set(AUDIT_TARGET_QUEUE_LENGTH, state.queue_length as f64, &labels);
        metrics.set(AUDIT_TOTAL_MESSAGES, state.total_messages as f64, &labels);
    }

    Ok(())
}
