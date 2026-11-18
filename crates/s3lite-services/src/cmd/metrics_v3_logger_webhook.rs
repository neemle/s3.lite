//! PORT OF go-src/cmd/metrics-v3-logger-webhook.go (59 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::logger;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const webhookQueueLength: &str = "queue_length";
pub(crate) const webhookTotalMessages: &str = "total_messages";
pub(crate) const webhookFailedMessages: &str = "failed_messages";
pub(crate) const nameL: &str = "name";
pub(crate) const endpointL: &str = "endpoint";

pub(crate) static allWebhookLabels: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![nameL, endpointL]);
pub(crate) static webhookFailedMessagesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(webhookFailedMessages, "Number of messages that failed to send", &allWebhookLabels)
});
pub(crate) static webhookQueueLengthMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(webhookQueueLength, "Webhook queue length", &allWebhookLabels)
});
pub(crate) static webhookTotalMessagesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(webhookTotalMessages, "Total number of messages sent to this target", &allWebhookLabels)
});

/// loadLoggerWebhookMetrics - `MetricsLoaderFn` for logger webhook
/// such as failed messages and total messages.
pub(crate) fn loadLoggerWebhookMetrics(_ctx: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    let mut tgts = logger::SystemTargets();
    tgts.extend(logger::AuditTargets());
    for t in &tgts {
        let tstr = t.String();
        let tendpoint = t.Endpoint();
        let labels: Vec<&str> = vec![nameL, &tstr, endpointL, &tendpoint];
        m.Set(webhookFailedMessages, t.Stats().FailedMessages as f64, &labels);
        m.Set(webhookQueueLength, t.Stats().QueueLength as f64, &labels);
        m.Set(webhookTotalMessages, t.Stats().TotalMessages as f64, &labels);
    }

    Ok(())
}
