//! PORT OF go-src/cmd/metrics-v3-cluster-notification.go (51 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::NotifyState;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::new_counter_md;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const NOTIFICATION_CURRENT_SEND_IN_PROGRESS: &str = "current_send_in_progress";
pub(crate) const NOTIFICATION_EVENTS_ERRORS_TOTAL: &str = "events_errors_total";
pub(crate) const NOTIFICATION_EVENTS_SENT_TOTAL: &str = "events_sent_total";
pub(crate) const NOTIFICATION_EVENTS_SKIPPED_TOTAL: &str = "events_skipped_total";

pub(crate) static NOTIFICATION_CURRENT_SEND_IN_PROGRESS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(NOTIFICATION_CURRENT_SEND_IN_PROGRESS, "Number of concurrent async Send calls active to all targets", &[]));
pub(crate) static NOTIFICATION_EVENTS_ERRORS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(NOTIFICATION_EVENTS_ERRORS_TOTAL, "Events that were failed to be sent to the targets", &[]));
pub(crate) static NOTIFICATION_EVENTS_SENT_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(NOTIFICATION_EVENTS_SENT_TOTAL, "Total number of events sent to the targets", &[]));
pub(crate) static NOTIFICATION_EVENTS_SKIPPED_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(NOTIFICATION_EVENTS_SKIPPED_TOTAL, "Events that were skipped to be sent to the targets due to the in-memory queue being full", &[]));

/// loadClusterNotificationMetrics - `MetricsLoaderFn` for cluster notification metrics.
pub(crate) fn load_cluster_notification_metrics(notify: &NotifyState, _: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    let Some(notifier) = notify.event_notifier.read().clone() else { return Ok(()) };

    let nstats = notifier.target_list.stats();
    metrics.set(NOTIFICATION_CURRENT_SEND_IN_PROGRESS, nstats.current_send_calls as f64, &[]);
    metrics.set(NOTIFICATION_EVENTS_ERRORS_TOTAL, nstats.events_errors_total as f64, &[]);
    metrics.set(NOTIFICATION_EVENTS_SENT_TOTAL, nstats.total_events as f64, &[]);
    metrics.set(NOTIFICATION_EVENTS_SKIPPED_TOTAL, nstats.events_skipped as f64, &[]);

    Ok(())
}
