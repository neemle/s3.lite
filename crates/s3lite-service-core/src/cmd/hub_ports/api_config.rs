//! Narrow ports of the API configuration (DOS-106): what the request path, the background loops and the drive layer read from it.
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::time::Duration;
use std::sync::Arc;

/// Request throttling, deadlines and cross-origin settings of the S3 API.
pub trait ApiRequestLimits: Send + Sync {
    fn get_requests_pool(&self) -> Option<Arc<RequestsPool>>;
    fn get_requests_pool_capacity(&self) -> isize;
    fn get_cluster_deadline(&self) -> Duration;
    fn permit_root_access(&self) -> bool;
    fn get_cors_allow_origins(&self) -> Vec<String>;
}

/// Intervals and worker counts of the background loops (stale uploads, deletes, transitions, replication).
pub trait ApiBackgroundSettings: Send + Sync {
    fn get_stale_uploads_cleanup_interval(&self) -> Duration;
    fn get_stale_uploads_expiry(&self) -> Duration;
    fn get_delete_cleanup_interval(&self) -> Duration;
    fn get_transition_workers(&self) -> isize;
    fn get_replication_opts(&self) -> ReplicationPoolOpts;
}

/// Drive and listing behaviour (direct I/O, list quorum, sync events, object versions limit).
pub trait ApiStorageSettings: Send + Sync {
    fn odirect_enabled(&self) -> bool;
    fn get_list_quorum(&self) -> String;
    fn is_sync_events_enabled(&self) -> bool;
    fn get_object_max_versions(&self) -> i64;
}

/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait ApiConfigHandle: ApiRequestLimits + ApiBackgroundSettings + ApiStorageSettings + Send + Sync {}

impl<T: ApiRequestLimits + ApiBackgroundSettings + ApiStorageSettings + Send + Sync> ApiConfigHandle for T {}
