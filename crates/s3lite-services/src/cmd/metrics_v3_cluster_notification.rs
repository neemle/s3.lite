//! PORT OF go-src/cmd/metrics-v3-cluster-notification.go (51 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const notificationCurrentSendInProgress: &str = "current_send_in_progress";
pub(crate) const notificationEventsErrorsTotal: &str = "events_errors_total";
pub(crate) const notificationEventsSentTotal: &str = "events_sent_total";
pub(crate) const notificationEventsSkippedTotal: &str = "events_skipped_total";

pub(crate) static notificationCurrentSendInProgressMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(notificationCurrentSendInProgress, "Number of concurrent async Send calls active to all targets", &[]));
pub(crate) static notificationEventsErrorsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(notificationEventsErrorsTotal, "Events that were failed to be sent to the targets", &[]));
pub(crate) static notificationEventsSentTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(notificationEventsSentTotal, "Total number of events sent to the targets", &[]));
pub(crate) static notificationEventsSkippedTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(notificationEventsSkippedTotal, "Events that were skipped to be sent to the targets due to the in-memory queue being full", &[]));

/// loadClusterNotificationMetrics - `MetricsLoaderFn` for cluster notification metrics.
pub(crate) fn loadClusterNotificationMetrics(app: &AppState, _: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    let Some(notifier) = app.notify.event_notifier.read().clone() else { return Ok(()) };

    let nstats = notifier.targetList.Stats();
    m.Set(notificationCurrentSendInProgress, nstats.CurrentSendCalls as f64, &[]);
    m.Set(notificationEventsErrorsTotal, nstats.EventsErrorsTotal as f64, &[]);
    m.Set(notificationEventsSentTotal, nstats.TotalEvents as f64, &[]);
    m.Set(notificationEventsSkippedTotal, nstats.EventsSkipped as f64, &[]);

    Ok(())
}
