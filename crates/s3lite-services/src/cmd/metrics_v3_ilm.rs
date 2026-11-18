//! PORT OF go-src/cmd/metrics-v3-ilm.go (58 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const expiryPendingTasks: &str = "expiry_pending_tasks";
pub(crate) const transitionActiveTasks: &str = "transition_active_tasks";
pub(crate) const transitionPendingTasks: &str = "transition_pending_tasks";
pub(crate) const transitionMissedImmediateTasks: &str = "transition_missed_immediate_tasks";
pub(crate) const versionsScanned: &str = "versions_scanned";
pub(crate) const expiryIncompleteTotal: &str = "expiry_incomplete_total";

pub(crate) static ilmExpiryPendingTasksMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(expiryPendingTasks, "Number of pending ILM expiry tasks in the queue", &[]));
pub(crate) static ilmTransitionActiveTasksMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(transitionActiveTasks, "Number of active ILM transition tasks", &[]));
pub(crate) static ilmTransitionPendingTasksMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(transitionPendingTasks, "Number of pending ILM transition tasks in the queue", &[]));
pub(crate) static ilmTransitionMissedImmediateTasksMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(transitionMissedImmediateTasks, "Number of missed immediate ILM transition tasks", &[]));
pub(crate) static ilmVersionsScannedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(versionsScanned, "Total number of object versions checked for ILM actions since server start", &[]));
pub(crate) static ilmExpiryIncompleteTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(expiryIncompleteTotal, "Total number of ILM expiry attempts since server start that ended without removing what they addressed, by reason; tier_unsupported_skipped counts the scanner's per-drive observations of an expiry of all versions it did not queue", &["reason"]));

/// loadILMMetrics - `MetricsLoaderFn` for ILM metrics.
pub(crate) fn loadILMMetrics(app: &AppState, _: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    if let Some(expState) = app.ilm.expiry_state.read().as_ref() {
        m.Set(expiryPendingTasks, expState.PendingTasks() as f64, &[]);
    }
    if let Some(trState) = app.ilm.transition_state.read().as_ref() {
        m.Set(transitionActiveTasks, trState.ActiveTasks() as f64, &[]);
        m.Set(transitionPendingTasks, trState.PendingTasks() as f64, &[]);
        m.Set(transitionMissedImmediateTasks, trState.MissedImmediateTasks() as f64, &[]);
    }
    m.Set(versionsScanned, app.scanner.scanner_metrics.lifetime(scannerMetricILM) as f64, &[]);
    for (reason, n) in app.ilm.ilm_incomplete.snapshot() {
        m.Set(expiryIncompleteTotal, n as f64, &["reason", &reason]);
    }

    Ok(())
}
