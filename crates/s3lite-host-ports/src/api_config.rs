//! The API configuration values and the narrow ports that read them (DOS-106): what the request path, the background loops and
//! the drive layer read from the configuration. The owner of the values (the config applier of the server) writes them.
#![warn(unused_must_use)]
use crate::replication_pool_opts::{ReplicationPoolOpts, LARGE_WORKER_COUNT, WORKER_MAX_LIMIT};
use s3lite_ports::hubs::runtime::ConfigView;
use s3lite_time::SignedDuration;
use std::io;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn transition_workers_with(configured: i64, available_parallelism: fn() -> io::Result<NonZeroUsize>) -> isize {
    if configured <= 0 {
        return (available_parallelism().map_or(1, NonZeroUsize::get) / 2) as isize;
    }

    configured as isize
}

// NOTE(port): Go `chan struct{}` with capacity used as a counting semaphore.
// cap(pool) == cap, len(pool) == cap - available permits.
#[derive(Debug)]
pub struct RequestsPool {
    pub sem: Arc<tokio::sync::Semaphore>,
    pub cap: usize,
}

impl RequestsPool {
    pub fn new(cap: usize) -> RequestsPool {
        RequestsPool { sem: Arc::new(tokio::sync::Semaphore::new(cap)), cap }
    }
    pub fn cap(&self) -> usize { self.cap }
    pub fn len(&self) -> usize { self.cap - self.sem.available_permits() }
}

// NOTE(port): fields guarded by `mu` live in apiConfigFields (Rust cannot guard sibling fields with a lock).
#[derive(Debug, Default, Clone)]
pub struct ApiConfigFields {
    pub requests_pool: Option<Arc<RequestsPool>>,
    pub cluster_deadline: SignedDuration,
    pub list_quorum: String,
    pub cors_allow_origins: Vec<String>,
    pub replication_priority: String,
    pub replication_max_workers: i64,
    pub replication_max_l_workers: i64,
    pub transition_workers: i64,

    pub stale_uploads_expiry: SignedDuration,
    pub stale_uploads_cleanup_interval: SignedDuration,
    pub delete_cleanup_interval: SignedDuration,
    pub enable_o_direct: bool,
    pub root_access: bool,
    pub sync_events: bool,
    pub object_max_versions: i64,
}

impl ApiConfigFields {
    pub fn odirect_enabled(&self) -> bool {
        self.enable_o_direct
    }

    pub fn permit_root_access(&self) -> bool {
        self.root_access
    }

    pub fn get_list_quorum(&self) -> String {
        let fields = self;

        if fields.list_quorum.is_empty() {
            return "strict".to_string();
        }

        fields.list_quorum.clone()
    }

    pub fn get_cors_allow_origins(&self) -> Vec<String> {
        let fields = self;

        if fields.cors_allow_origins.is_empty() {
            return vec!["*".to_string()];
        }

        fields.cors_allow_origins.clone()
    }

    pub fn get_stale_uploads_cleanup_interval(&self) -> Duration {
        let fields = self;

        if fields.stale_uploads_cleanup_interval == SignedDuration::ZERO {
            return Duration::from_secs(6 * 3600); // default 6 hours
        }

        // a negative interval is a timer that fires at once, like the zero std duration
        fields.stale_uploads_cleanup_interval.to_std()
    }

    pub fn get_stale_uploads_expiry(&self) -> Duration {
        let fields = self;

        if fields.stale_uploads_expiry == SignedDuration::ZERO {
            return Duration::from_secs(24 * 3600); // default 24 hours
        }

        // every age is above a negative expiry, as it is above the zero std duration
        fields.stale_uploads_expiry.to_std()
    }

    pub fn get_delete_cleanup_interval(&self) -> Duration {
        let fields = self;

        if fields.delete_cleanup_interval == SignedDuration::ZERO {
            return Duration::from_secs(5 * 60); // every 5 minutes
        }

        fields.delete_cleanup_interval.to_std()
    }

    pub fn get_cluster_deadline(&self) -> Duration {
        let fields = self;

        if fields.cluster_deadline == SignedDuration::ZERO {
            return Duration::from_secs(10);
        }

        // a negative deadline is already over
        fields.cluster_deadline.to_std_deadline()
    }

    pub fn get_requests_pool_capacity(&self) -> isize {
        self.requests_pool.as_ref().map_or(0, |pool| pool.cap()) as isize
    }

    pub fn get_requests_pool(&self) -> Option<Arc<RequestsPool>> {
        self.requests_pool.clone()
    }

    pub fn get_replication_opts(&self) -> ReplicationPoolOpts {
        let fields = self;

        if fields.replication_priority.is_empty() {
            return ReplicationPoolOpts {
                priority: "auto".to_string(),
                max_workers: WORKER_MAX_LIMIT as i32,
                max_l_workers: LARGE_WORKER_COUNT as i32,
            };
        }

        ReplicationPoolOpts {
            priority: fields.replication_priority.clone(),
            max_workers: fields.replication_max_workers as i32,
            max_l_workers: fields.replication_max_l_workers as i32,
        }
    }

    pub fn get_transition_workers(&self) -> isize {
        transition_workers_with(self.transition_workers, std::thread::available_parallelism)
    }

    pub fn is_sync_events_enabled(&self) -> bool {
        let fields = self;

        fields.sync_events
    }

    pub fn get_object_max_versions(&self) -> i64 {
        let fields = self;

        if fields.object_max_versions <= 0 {
            // defaults to 'IntMax' when unset.
            return i64::MAX;
        }

        fields.object_max_versions
    }

    pub fn resize_requests_pool(&mut self, capacity: usize) {
        if self.requests_pool.as_ref().map_or(0, |pool| pool.cap()) != capacity {
            // Only replace if needed.
            // Existing requests will use the previous limit,
            // but new requests will use the new limit.
            // There will be a short overlap window,
            // but this shouldn't last long.
            self.requests_pool = Some(Arc::new(RequestsPool::new(capacity)));
        }
    }
}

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
