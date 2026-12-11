//! Process-state context `batch`: Batch job metrics, config and pool.
#![warn(unused_must_use)]
use super::super::*;
use std::sync::LazyLock;
use crate::internal::config::batch;

s3lite_state::state_struct! {
    /// Batch job metrics, config and pool.
    pub struct BatchState {
        /// Was `static globalBatchConfig`.
        pub batch_config: LazyLock<parking_lot::RwLock<batch::Config>> = LazyLock::new(|| parking_lot::RwLock::new(batch::Config::default()));
        /// Was `static globalBatchJobPool`.
        pub batch_job_pool: Svc<dyn HubAny> = Svc::new();
        /// Captures all batch jobs metrics globally
        /// Was `static globalBatchJobsMetrics`.
        pub batch_jobs_metrics: LazyLock<Svc<dyn BatchMetricsView>> = LazyLock::new(|| Svc::with(std::sync::Arc::new(EmptyBatchMetrics)));
        /// Held while the job metrics of this state are created, so that two first uses create them once.
        pub install_lock: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    }
}
