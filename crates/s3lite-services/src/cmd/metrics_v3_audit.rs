//! PORT OF go-src/cmd/metrics-v3-audit.go (57 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::borrow::Cow;
use std::sync::LazyLock;
use tokio_util::sync::CancellationToken;
use crate::internal::logger;

pub(crate) const auditFailedMessages: MetricName = Cow::Borrowed("failed_messages");
pub(crate) const auditTargetQueueLength: MetricName = Cow::Borrowed("target_queue_length");
pub(crate) const auditTotalMessages: MetricName = Cow::Borrowed("total_messages");
pub const targetID: &str = "target_id";

pub(crate) static auditFailedMessagesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(auditFailedMessages,
    "Total number of messages that failed to send since start",
    &[targetID]));
pub(crate) static auditTargetQueueLengthMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(auditTargetQueueLength,
    "Number of unsent messages in queue for target",
    &[targetID]));
pub(crate) static auditTotalMessagesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(auditTotalMessages,
    "Total number of messages sent since start",
    &[targetID]));

// loadAuditMetrics - `MetricsLoaderFn` for audit
// such as failed messages and total messages.
pub(crate) async fn loadAuditMetrics(_ctx: &CancellationToken, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    let audit = logger::CurrentStats();
    for (id, st) in audit.iter() {
        let labels = [targetID, id.as_str()];
        m.Set(auditFailedMessages, st.FailedMessages as f64, &labels);
        m.Set(auditTargetQueueLength, st.QueueLength as f64, &labels);
        m.Set(auditTotalMessages, st.TotalMessages as f64, &labels);
    }

    Ok(())
}
