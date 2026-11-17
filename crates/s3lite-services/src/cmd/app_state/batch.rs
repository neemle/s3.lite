//! AppState context `batch`: Batch job metrics, config and pool.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::internal::config::batch;
use crate::internal::config;

s3lite_state::state_struct! {
    /// Batch job metrics, config and pool.
    pub struct BatchState {
        /// Was `static globalBatchConfig`.
        pub batch_config: LazyLock<parking_lot::RwLock<batch::Config>> = LazyLock::new(|| parking_lot::RwLock::new(batch::Config::default()));
        /// Was `static globalBatchJobPool`.
        pub batch_job_pool: LazyLock<arc_swap::ArcSwapOption<BatchJobPool>> = LazyLock::new(|| arc_swap::ArcSwapOption::empty());
        /// Captures all batch jobs metrics globally
        /// Was `static globalBatchJobsMetrics`.
        pub batch_jobs_metrics: LazyLock<batchJobMetrics> = LazyLock::new(|| Default::default());
    }
}
