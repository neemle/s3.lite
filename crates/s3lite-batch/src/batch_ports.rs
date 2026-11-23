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

static BATCH_INSTALL: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// The concrete batch services of a process state.
pub trait BatchSlots {
    /// The job pool, once the background was started.
    fn batch_pool(&self) -> Option<Arc<BatchJobPool>>;
    fn set_batch_pool(&self, pool: Option<Arc<BatchJobPool>>);
    /// The job metrics (installed with [`install_batch`]).
    fn job_metrics(&self) -> Arc<BatchJobMetrics>;
}

impl BatchSlots for BatchState {
    fn batch_pool(&self) -> Option<Arc<BatchJobPool>> {
        self.batch_job_pool.concrete_now::<BatchJobPool>()
    }
    fn job_metrics(&self) -> Arc<BatchJobMetrics> {
        if self.batch_jobs_metrics.is_none() {
            let _one_at_a_time = BATCH_INSTALL.lock();
            if self.batch_jobs_metrics.is_none() {
                self.batch_jobs_metrics.svc_set(Some(Arc::new(BatchJobMetrics::default())));
            }
        }
        let handle: Arc<dyn BatchMetricsView> = self.batch_jobs_metrics.svc_arc().expect("the batch job metrics are installed");
        handle.hub_into_any_arc().downcast::<BatchJobMetrics>().unwrap_or_else(|_| panic!("the batch metrics slot holds another type"))
    }
    fn set_batch_pool(&self, pool: Option<Arc<BatchJobPool>>) {
        match pool {
            Some(pool) => self.batch_job_pool.install_concrete(pool),
            None => self.batch_job_pool.svc_set(None),
        }
    }
}

/// Installs the batch services of a process state that exist from the start (idempotent).
pub fn install_batch(batch: &BatchState) {
    if batch.batch_jobs_metrics.is_none() {
        batch.batch_jobs_metrics.svc_set(Some(Arc::new(BatchJobMetrics::default())));
    }
}
