//! Typed access to the batch job pool behind the slot of the process state (`app.batch`).
#![warn(unused_must_use)]
use crate::batch_handlers::BatchJobPool;
use crate::batch_job_info::BatchJobMetrics;
use s3lite_service_core::cmd::batch;
use s3lite_service_core::cmd::batch_types::{BatchJobMetricsReport, BatchMetricsView};
use s3lite_service_core::cmd::hub_ports::{HubAny, HubSlot};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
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
        let _one_at_a_time = BATCH_INSTALL.lock();
        if let Some(metrics) = current(self) {
            return metrics;
        }
        let fresh = Arc::new(BatchJobMetrics::default());
        self.batch_jobs_metrics.svc_set(Some(fresh.clone()));
        fresh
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
