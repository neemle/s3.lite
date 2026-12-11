//! Typed access to the batch job pool behind the slot of the process state (`app.batch`).
#![warn(unused_must_use)]
use super::*;
use std::sync::Arc;

s3lite_service_core::impl_hub_any!(BatchJobPool, BatchJobMetrics);

impl BatchMetricsView for BatchJobMetrics {
    fn report(&self, job_id: &str) -> BatchJobMetricsReport {
        BatchJobMetrics::report(self, job_id)
    }
}

/// The concrete batch services of a process state.
pub trait BatchSlots {
    /// The job pool, once the background was started.
    fn batch_pool(&self) -> Option<Arc<BatchJobPool>>;
    fn set_batch_pool(&self, pool: Option<Arc<BatchJobPool>>);
    /// The job metrics (created on first use when nobody installed them).
    fn job_metrics(&self) -> Arc<BatchJobMetrics>;
}

impl BatchSlots for BatchState {
    fn batch_pool(&self) -> Option<Arc<BatchJobPool>> {
        self.batch_job_pool.concrete_now::<BatchJobPool>()
    }
    fn job_metrics(&self) -> Arc<BatchJobMetrics> {
        let current = |slot: &BatchState| slot.batch_jobs_metrics.as_ref().and_then(|handle| handle.hub_into_any_arc().downcast::<BatchJobMetrics>().ok());
        if let Some(metrics) = current(self) {
            return metrics;
        }
        let _one_at_a_time = self.install_lock.lock();
        current(self).unwrap_or_else(|| {
            let fresh = Arc::new(BatchJobMetrics::default());
            self.batch_jobs_metrics.svc_set(Some(fresh.clone()));
            fresh
        })
    }
    fn set_batch_pool(&self, pool: Option<Arc<BatchJobPool>>) {
        match pool {
            Some(pool) => self.batch_job_pool.install_concrete(pool),
            None => self.batch_job_pool.svc_set(None),
        }
    }
}

/// Creates the batch services of a process state that exist from the start (idempotent).
pub fn install_batch(batch: &BatchState) {
    let _ = batch.job_metrics();
}

#[cfg(test)]
#[path = "batch_ports_tests.rs"]
mod batch_ports_tests;

#[cfg(test)]
#[path = "batch_install_tests.rs"]
mod batch_install_tests;
