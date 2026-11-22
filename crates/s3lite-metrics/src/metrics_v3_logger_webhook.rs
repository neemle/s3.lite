//! PORT OF go-src/cmd/metrics-v3-logger-webhook.go (59 lines)
#![warn(unused_must_use)]

use s3lite_metrics_types::MetricDescriptor;
use s3lite_metrics_types::MetricValues;
use s3lite_metrics_types::MetricsCache;
use s3lite_service_core::cmd::Result;
use s3lite_metrics_types::new_counter_md;
use s3lite_metrics_types::new_gauge_md;
use crate::internal::logger;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub const WEBHOOK_QUEUE_LENGTH: &str = "queue_length";
pub const WEBHOOK_TOTAL_MESSAGES: &str = "total_messages";
pub const WEBHOOK_FAILED_MESSAGES: &str = "failed_messages";
pub const NAME_L: &str = "name";
pub const ENDPOINT_L: &str = "endpoint";

pub static ALL_WEBHOOK_LABELS: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![NAME_L, ENDPOINT_L]);
pub static WEBHOOK_FAILED_MESSAGES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(WEBHOOK_FAILED_MESSAGES, "Number of messages that failed to send", &ALL_WEBHOOK_LABELS)
});
pub static WEBHOOK_QUEUE_LENGTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(WEBHOOK_QUEUE_LENGTH, "Webhook queue length", &ALL_WEBHOOK_LABELS)
});
pub static WEBHOOK_TOTAL_MESSAGES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(WEBHOOK_TOTAL_MESSAGES, "Total number of messages sent to this target", &ALL_WEBHOOK_LABELS)
});

/// loadLoggerWebhookMetrics - `MetricsLoaderFn` for logger webhook
/// such as failed messages and total messages.
pub fn load_logger_webhook_metrics(_ctx: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    let mut tgts = logger::system_targets();
    tgts.extend(logger::audit_targets());
    for target in &tgts {
        let tstr = target.string();
        let tendpoint = target.endpoint();
        let labels: Vec<&str> = vec![NAME_L, &tstr, ENDPOINT_L, &tendpoint];
        metrics.set(WEBHOOK_FAILED_MESSAGES, target.stats().failed_messages as f64, &labels);
        metrics.set(WEBHOOK_QUEUE_LENGTH, target.stats().queue_length as f64, &labels);
        metrics.set(WEBHOOK_TOTAL_MESSAGES, target.stats().total_messages as f64, &labels);
    }

    Ok(())
}
