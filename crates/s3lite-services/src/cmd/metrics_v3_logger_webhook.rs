//! PORT OF go-src/cmd/metrics-v3-logger-webhook.go (59 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::logger;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const WEBHOOK_QUEUE_LENGTH: &str = "queue_length";
pub(crate) const WEBHOOK_TOTAL_MESSAGES: &str = "total_messages";
pub(crate) const WEBHOOK_FAILED_MESSAGES: &str = "failed_messages";
pub(crate) const NAME_L: &str = "name";
pub(crate) const ENDPOINT_L: &str = "endpoint";

pub(crate) static ALL_WEBHOOK_LABELS: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![NAME_L, ENDPOINT_L]);
pub(crate) static WEBHOOK_FAILED_MESSAGES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(WEBHOOK_FAILED_MESSAGES, "Number of messages that failed to send", &ALL_WEBHOOK_LABELS)
});
pub(crate) static WEBHOOK_QUEUE_LENGTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(WEBHOOK_QUEUE_LENGTH, "Webhook queue length", &ALL_WEBHOOK_LABELS)
});
pub(crate) static WEBHOOK_TOTAL_MESSAGES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(WEBHOOK_TOTAL_MESSAGES, "Total number of messages sent to this target", &ALL_WEBHOOK_LABELS)
});

/// loadLoggerWebhookMetrics - `MetricsLoaderFn` for logger webhook
/// such as failed messages and total messages.
pub(crate) fn load_logger_webhook_metrics(_ctx: &Ctx, m: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    let mut tgts = logger::system_targets();
    tgts.extend(logger::audit_targets());
    for t in &tgts {
        let tstr = t.string();
        let tendpoint = t.endpoint();
        let labels: Vec<&str> = vec![NAME_L, &tstr, ENDPOINT_L, &tendpoint];
        m.set(WEBHOOK_FAILED_MESSAGES, t.stats().failed_messages as f64, &labels);
        m.set(WEBHOOK_QUEUE_LENGTH, t.stats().queue_length as f64, &labels);
        m.set(WEBHOOK_TOTAL_MESSAGES, t.stats().total_messages as f64, &labels);
    }

    Ok(())
}
