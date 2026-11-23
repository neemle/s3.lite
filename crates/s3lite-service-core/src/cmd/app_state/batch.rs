//! Process-state context `batch`: Batch job metrics, config and pool.
#![warn(unused_must_use)]
use crate::cmd::batch_types::{BatchMetricsView, EmptyBatchMetrics};
use s3lite_host_ports::hub_any::HubAny;
use s3lite_state::Svc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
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
    }
}
