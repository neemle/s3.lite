//! Narrow ports of the lifecycle services (what the metrics, the config applier and the response headers ask of them); the ILM
//! crate implements them over its expiry and transition workers and its lifecycle system.
#![warn(unused_must_use)]
use anyhow::anyhow;
use async_trait::async_trait;
use s3lite_host_ports::hub_any::HubAny;
use s3lite_types::cmd::ObjectInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::bucket::lifecycle;
use std::collections::HashMap;
use std::sync::Arc;

/// The figures of the expiry workers.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpiryFigures {
    pub pending_tasks: usize,
    pub missed_tasks: i64,
    pub missed_free_versions: i64,
    pub missed_tier_journal_tasks: i64,
    pub workers: i32,
}

/// The expiry workers as the core reads and tunes them.
pub trait ExpiryStateHandle: HubAny + Send + Sync {
    fn figures(&self) -> ExpiryFigures;
    fn set_worker_count(self: Arc<Self>, worker_count: i32);
}

/// The transition workers as the core reads and tunes them.
pub trait TransitionStateHandle: HubAny + Send + Sync {
    fn pending_tasks(&self) -> usize;
    fn active_tasks(&self) -> i64;
    fn missed_immediate_tasks(&self) -> i64;
    fn set_worker_count(self: Arc<Self>, worker_count: i32);
}

/// The audit trace of a lifecycle action: (action, tags, error).
pub type LifecycleTrace = Box<dyn Fn(&str, Option<HashMap<String, String>>, Option<&anyhow::Error>) + Send + Sync>;

/// The lifecycle system over the bucket metadata.
#[async_trait::async_trait]
pub trait LifecycleSysHandle: HubAny + Send + Sync {
    async fn get_value(&self, bucket_name: &str) -> anyhow::Result<lifecycle::Lifecycle>;
    fn trace(&self, object: ObjectInfo) -> LifecycleTrace;
}
