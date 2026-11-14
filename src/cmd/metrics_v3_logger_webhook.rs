//! PORT OF go-src/cmd/metrics-v3-logger-webhook.go (59 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::logger;
use crate::vendor::context::Context;
use std::sync::LazyLock;

pub const webhookQueueLength: &str = "queue_length";
pub const webhookTotalMessages: &str = "total_messages";
pub const webhookFailedMessages: &str = "failed_messages";
pub const nameL: &str = "name";
pub const endpointL: &str = "endpoint";

pub static allWebhookLabels: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![nameL, endpointL]);
pub static webhookFailedMessagesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(webhookFailedMessages, "Number of messages that failed to send", &allWebhookLabels)
});
pub static webhookQueueLengthMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(webhookQueueLength, "Webhook queue length", &allWebhookLabels)
});
pub static webhookTotalMessagesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(webhookTotalMessages, "Total number of messages sent to this target", &allWebhookLabels)
});

/// loadLoggerWebhookMetrics - `MetricsLoaderFn` for logger webhook
/// such as failed messages and total messages.
pub fn loadLoggerWebhookMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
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
