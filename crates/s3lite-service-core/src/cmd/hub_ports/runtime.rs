//! The runtime ports of `s3lite-ports::hubs::runtime` over the process: the thread-local random generator, and the narrow
//! API configuration ports read from a `ConfigView` snapshot (a service that is handed a view never reads the process state).
#![warn(unused_must_use)]
use super::super::*;
use s3lite_ports::hubs::runtime::{ConfigView, Rng};
use std::sync::Arc;
use std::time::Duration;

/// Random numbers from the generator of the calling thread.
#[derive(Debug, Default, Clone, Copy)]
pub struct ThreadRng;

impl Rng for ThreadRng {
    fn next_u64(&self) -> u64 {
        rand::random::<u64>()
    }
}

impl ApiRequestLimits for ConfigView<ApiConfigFields> {
    fn get_requests_pool(&self) -> Option<Arc<RequestsPool>> {
        self.snapshot().get_requests_pool()
    }
    fn get_requests_pool_capacity(&self) -> isize {
        self.snapshot().get_requests_pool_capacity()
    }
    fn get_cluster_deadline(&self) -> Duration {
        self.snapshot().get_cluster_deadline()
    }
    fn permit_root_access(&self) -> bool {
        self.snapshot().permit_root_access()
    }
    fn get_cors_allow_origins(&self) -> Vec<String> {
        self.snapshot().get_cors_allow_origins()
    }
}

impl ApiBackgroundSettings for ConfigView<ApiConfigFields> {
    fn get_stale_uploads_cleanup_interval(&self) -> Duration {
        self.snapshot().get_stale_uploads_cleanup_interval()
    }
    fn get_stale_uploads_expiry(&self) -> Duration {
        self.snapshot().get_stale_uploads_expiry()
    }
    fn get_delete_cleanup_interval(&self) -> Duration {
        self.snapshot().get_delete_cleanup_interval()
    }
    fn get_transition_workers(&self) -> isize {
        self.snapshot().get_transition_workers()
    }
    fn get_replication_opts(&self) -> ReplicationPoolOpts {
        self.snapshot().get_replication_opts()
    }
}

impl ApiStorageSettings for ConfigView<ApiConfigFields> {
    fn odirect_enabled(&self) -> bool {
        self.snapshot().odirect_enabled()
    }
    fn get_list_quorum(&self) -> String {
        self.snapshot().get_list_quorum()
    }
    fn is_sync_events_enabled(&self) -> bool {
        self.snapshot().is_sync_events_enabled()
    }
    fn get_object_max_versions(&self) -> i64 {
        self.snapshot().get_object_max_versions()
    }
}
