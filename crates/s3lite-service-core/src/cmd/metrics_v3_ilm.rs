//! PORT OF go-src/cmd/metrics-v3-ilm.go (58 lines)
#![warn(unused_must_use)]

use crate::cmd::IlmState;
use crate::cmd::ScannerState;
use crate::cmd::AppState;
use crate::cmd::MetricDescriptor;
use crate::cmd::MetricValues;
use crate::cmd::MetricsCache;
use anyhow::Result;
use crate::cmd::ScannerMetric::ScannerMetricILM;
use crate::cmd::new_counter_md;
use crate::cmd::new_gauge_md;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub const EXPIRY_PENDING_TASKS: &str = "expiry_pending_tasks";
pub const TRANSITION_ACTIVE_TASKS: &str = "transition_active_tasks";
pub const TRANSITION_PENDING_TASKS: &str = "transition_pending_tasks";
pub const TRANSITION_MISSED_IMMEDIATE_TASKS: &str = "transition_missed_immediate_tasks";
pub const VERSIONS_SCANNED: &str = "versions_scanned";
pub const EXPIRY_INCOMPLETE_TOTAL: &str = "expiry_incomplete_total";

pub static ILM_EXPIRY_PENDING_TASKS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(EXPIRY_PENDING_TASKS, "Number of pending ILM expiry tasks in the queue", &[]));
pub static ILM_TRANSITION_ACTIVE_TASKS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(TRANSITION_ACTIVE_TASKS, "Number of active ILM transition tasks", &[]));
pub static ILM_TRANSITION_PENDING_TASKS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(TRANSITION_PENDING_TASKS, "Number of pending ILM transition tasks in the queue", &[]));
pub static ILM_TRANSITION_MISSED_IMMEDIATE_TASKS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(TRANSITION_MISSED_IMMEDIATE_TASKS, "Number of missed immediate ILM transition tasks", &[]));
pub static ILM_VERSIONS_SCANNED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(VERSIONS_SCANNED, "Total number of object versions checked for ILM actions since server start", &[]));
pub static ILM_EXPIRY_INCOMPLETE_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(EXPIRY_INCOMPLETE_TOTAL, "Total number of ILM expiry attempts since server start that ended without removing what they addressed, by reason; tier_unsupported_skipped counts the scanner's per-drive observations of an expiry of all versions it did not queue", &["reason"]));

/// loadILMMetrics - `MetricsLoaderFn` for ILM metrics.
pub fn load_ilm_metrics(ilm: &IlmState, scanner: &ScannerState, _: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    if let Some(exp_state) = ilm.expiry_state.as_ref() {
        metrics.set(EXPIRY_PENDING_TASKS, exp_state.figures().pending_tasks as f64, &[]);
    }
    if let Some(tr_state) = ilm.transition_state.as_ref() {
        metrics.set(TRANSITION_ACTIVE_TASKS, tr_state.active_tasks() as f64, &[]);
        metrics.set(TRANSITION_PENDING_TASKS, tr_state.pending_tasks() as f64, &[]);
        metrics.set(TRANSITION_MISSED_IMMEDIATE_TASKS, tr_state.missed_immediate_tasks() as f64, &[]);
    }
    metrics.set(VERSIONS_SCANNED, scanner.scanner_metrics.lifetime(ScannerMetricILM) as f64, &[]);
    for (reason, n) in ilm.ilm_incomplete.snapshot() {
        metrics.set(EXPIRY_INCOMPLETE_TOTAL, n as f64, &["reason", &reason]);
    }

    Ok(())
}
