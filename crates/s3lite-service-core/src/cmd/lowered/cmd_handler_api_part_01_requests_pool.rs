//! Items lowered out of `cmd/handler_api/part_01_requests_pool` so that the crates form a DAG (services split, phase A).

use crate::cmd::HostPorts;
use crate::cmd::{ReplicationPoolOpts, LARGE_WORKER_COUNT, WORKER_MAX_LIMIT};
use s3lite_ports::hubs::runtime::{ConfigPublisher, ConfigView};
use crate::cmd::AppState;
use std::sync::Arc;
use crate::cmd::BLOCK_SIZE_V1;
use s3lite_types::reloc::misc::BLOCK_SIZE_V2;
use std::time::Duration;
use crate::cmd::total_node_count;
use parking_lot::RwLock as PLRwLock;
use s3lite_config::internal::config::api;
use s3lite_time::SignedDuration;
use s3lite_kernel::internal::ioutil as xioutil;
use crate::internal::logger;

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

#[derive(Debug, Default)]
pub struct ApiConfig {
    pub mu: PLRwLock<ApiConfigFields>,
    /// The snapshots of the configuration for the services that are handed a view instead of the process state.
    pub published: ConfigPublisher<ApiConfigFields>,
}

// How many API requests one node serves at once: the configured maximum shared over the nodes, or what the memory allows.
pub fn requests_max_per_node(app: &AppState, cfg: &api::Config, set_drive_counts: &[isize], legacy: bool) -> i64 {
    if cfg.requests_max > 0 {
        return cfg.requests_max / total_node_count(&app.rt) as i64;
    }

    let max_set_drives = set_drive_counts.iter().copied().max().unwrap_or(0) as i64;

    // Returns 75% of max memory allowed
    let max_mem = app.rt.server_ctxt.read().mem_limit;

    // max requests per node is calculated as total_ram / ram_per_request, where ram_per_request is
    // (1MiB+32KiB) * driveCount + 2 * 1MiB (default erasure block size v2),
    // and for legacy deployments additionally 2 * 10MiB (default erasure block size v1)
    let block_size = (xioutil::LARGE_BLOCK + xioutil::SMALL_BLOCK) as i64;
    let erasure_block_bytes = if legacy { BLOCK_SIZE_V1 * 2 + BLOCK_SIZE_V2 * 2 } else { BLOCK_SIZE_V2 * 2 };
    (max_mem / ((max_set_drives * block_size + erasure_block_bytes) as u64)) as i64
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
        let fields = self;

        if fields.transition_workers <= 0 {
            return (std::thread::available_parallelism().map_or(1, std::num::NonZero::get) / 2) as isize;
        }

        fields.transition_workers as isize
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

    pub fn apply_replication(&mut self, app: &AppState, cfg: &api::Config) {
        if let Some(replication_pool) = app.repl.replication_pool.get_non_blocking()
            && (cfg.replication_priority != self.replication_priority || cfg.replication_max_workers != self.replication_max_workers || cfg.replication_max_l_workers != self.replication_max_l_workers) {
                replication_pool.resize_worker_priority(&cfg.replication_priority, cfg.replication_max_workers as usize, cfg.replication_max_l_workers as usize);
            }
        self.replication_priority = cfg.replication_priority.clone();
        self.replication_max_workers = cfg.replication_max_workers;
        self.replication_max_l_workers = cfg.replication_max_l_workers;
    }

    pub fn apply_stale_uploads_cleanup_interval(&mut self, app: &AppState, interval: SignedDuration) {
        if self.stale_uploads_cleanup_interval != interval {
            self.stale_uploads_cleanup_interval = interval;

            // signal that cleanup interval has changed
            // select { case ch <- struct{}{}: default: }
            let _ = app.infra.stale_uploads_cleanup_interval_changed_ch.0.try_send(()); // in case the channel is blocked...
        }
    }
}

impl ApiConfig {
    pub fn odirect_enabled(&self) -> bool {
        self.mu.read().odirect_enabled()
    }

    pub fn permit_root_access(&self) -> bool {
        self.mu.read().permit_root_access()
    }

    pub fn get_list_quorum(&self) -> String {
        self.mu.read().get_list_quorum()
    }

    pub fn get_cors_allow_origins(&self) -> Vec<String> {
        self.mu.read().get_cors_allow_origins()
    }

    pub fn get_stale_uploads_cleanup_interval(&self) -> Duration {
        self.mu.read().get_stale_uploads_cleanup_interval()
    }

    pub fn get_stale_uploads_expiry(&self) -> Duration {
        self.mu.read().get_stale_uploads_expiry()
    }

    pub fn get_delete_cleanup_interval(&self) -> Duration {
        self.mu.read().get_delete_cleanup_interval()
    }

    pub fn get_cluster_deadline(&self) -> Duration {
        self.mu.read().get_cluster_deadline()
    }

    pub fn get_requests_pool_capacity(&self) -> isize {
        self.mu.read().get_requests_pool_capacity()
    }

    pub fn get_requests_pool(&self) -> Option<Arc<RequestsPool>> {
        self.mu.read().get_requests_pool()
    }

    pub fn get_replication_opts(&self) -> ReplicationPoolOpts {
        self.mu.read().get_replication_opts()
    }

    pub fn get_transition_workers(&self) -> isize {
        self.mu.read().get_transition_workers()
    }

    pub fn is_sync_events_enabled(&self) -> bool {
        self.mu.read().is_sync_events_enabled()
    }

    pub fn get_object_max_versions(&self) -> i64 {
        self.mu.read().get_object_max_versions()
    }

    pub fn init(&self, app: &AppState, cfg: api::Config, set_drive_counts: &[isize], legacy: bool) {
        let host = HostPorts::of(app);
        let mut fields = self.mu.write();

        fields.cluster_deadline = if cfg.cluster_deadline == SignedDuration::ZERO { SignedDuration(10_000_000_000) } else { cfg.cluster_deadline };
        fields.cors_allow_origins = if cfg.cors_allow_origin.is_empty() { vec!["*".to_string()] } else { cfg.cors_allow_origin.clone() };

        let api_requests_max_per_node = requests_max_per_node(app, &cfg, set_drive_counts, legacy);
        if host.node.is_dist_erasure() {
            logger::info(&format!("Configured max API requests per node based on available memory: {api_requests_max_per_node}"), &[]);
        }
        fields.resize_requests_pool(api_requests_max_per_node as usize);

        fields.list_quorum = if cfg.list_quorum.is_empty() { "strict".to_string() } else { cfg.list_quorum.clone() };
        fields.apply_replication(app, &cfg);

        // N B api.transition_workers will be deprecated
        if let Some(transition_state) = app.ilm.transition_state.as_ref() {
            transition_state.set_worker_count(cfg.transition_workers as i32);
        }
        fields.transition_workers = cfg.transition_workers;

        fields.stale_uploads_expiry = cfg.stale_uploads_expiry;
        fields.delete_cleanup_interval = cfg.delete_cleanup_interval;
        fields.enable_o_direct = cfg.enable_o_direct;
        fields.root_access = cfg.root_access;
        fields.sync_events = cfg.sync_events;
        fields.object_max_versions = cfg.object_max_versions;

        fields.apply_stale_uploads_cleanup_interval(app, cfg.stale_uploads_cleanup_interval);
        self.published.publish(fields.clone());
    }

    /// A read handle on the configuration: the latest snapshot, replaced as a whole by every reload.
    pub fn view(&self) -> ConfigView<ApiConfigFields> {
        self.published.view()
    }

    /// The same handle by reference (the state lives for the process, so the reference is `Copy`).
    pub fn view_ref(&self) -> &ConfigView<ApiConfigFields> {
        self.published.view_ref()
    }

}
