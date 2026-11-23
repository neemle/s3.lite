//! Items lowered out of `cmd/handler_api/part_01_requests_pool` so that the crates form a DAG (services split, phase A).

use crate::cmd::{ApiConfigFields, HostPorts, ReplicationPoolOpts, RequestsPool};
use s3lite_ports::hubs::runtime::{ConfigView, SettingCell};
use crate::cmd::AppState;
use std::sync::Arc;
use s3lite_types::reloc::misc::BLOCK_SIZE_V1;
use s3lite_types::reloc::misc::BLOCK_SIZE_V2;
use std::time::Duration;
use crate::cmd::total_node_count;
use s3lite_config::internal::config::api;
use s3lite_time::SignedDuration;
use s3lite_kernel::internal::ioutil as xioutil;
use crate::internal::logger;

#[derive(Debug, Default)]
pub struct ApiConfig {
    /// The fields of the configuration: a setting that publishes a snapshot on every write, so the views of the services that
    /// are handed one (and the tests that write the fields directly) always see the latest values.
    pub mu: SettingCell<ApiConfigFields>,
}

// How many API requests one node serves at once: the configured maximum shared over the nodes, or what the memory allows.
pub fn requests_max_per_node(host: HostPorts<'_>, cfg: &api::Config, set_drive_counts: &[isize], legacy: bool) -> i64 {
    if cfg.requests_max > 0 {
        return cfg.requests_max / total_node_count(host) as i64;
    }

    let max_set_drives = set_drive_counts.iter().copied().max().unwrap_or(0) as i64;

    // Returns 75% of max memory allowed
    let max_mem = host.options.server_ctxt().mem_limit;

    // max requests per node is calculated as total_ram / ram_per_request, where ram_per_request is
    // (1MiB+32KiB) * driveCount + 2 * 1MiB (default erasure block size v2),
    // and for legacy deployments additionally 2 * 10MiB (default erasure block size v1)
    let block_size = (xioutil::LARGE_BLOCK + xioutil::SMALL_BLOCK) as i64;
    let erasure_block_bytes = if legacy { BLOCK_SIZE_V1 * 2 + BLOCK_SIZE_V2 * 2 } else { BLOCK_SIZE_V2 * 2 };
    (max_mem / ((max_set_drives * block_size + erasure_block_bytes) as u64)) as i64
}

/// What the config applier does to the API configuration fields besides storing values: it resizes the replication pool of the
/// process and signals the cleanup loop (both read the process state, so they stay here while the fields live in `s3lite-host-ports`).
pub trait ApiConfigFieldsApply {
    fn apply_replication(&mut self, app: &AppState, cfg: &api::Config);
    fn apply_stale_uploads_cleanup_interval(&mut self, app: &AppState, interval: SignedDuration);
}

impl ApiConfigFieldsApply for ApiConfigFields {
    fn apply_replication(&mut self, app: &AppState, cfg: &api::Config) {
        if let Some(replication_pool) = app.repl.replication_pool.get_non_blocking()
            && (cfg.replication_priority != self.replication_priority || cfg.replication_max_workers != self.replication_max_workers || cfg.replication_max_l_workers != self.replication_max_l_workers) {
                replication_pool.resize_worker_priority(&cfg.replication_priority, cfg.replication_max_workers as usize, cfg.replication_max_l_workers as usize);
            }
        self.replication_priority = cfg.replication_priority.clone();
        self.replication_max_workers = cfg.replication_max_workers;
        self.replication_max_l_workers = cfg.replication_max_l_workers;
    }

    fn apply_stale_uploads_cleanup_interval(&mut self, app: &AppState, interval: SignedDuration) {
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
        let host = app.host_ports();
        let mut fields = self.mu.write();

        fields.cluster_deadline = if cfg.cluster_deadline == SignedDuration::ZERO { SignedDuration(10_000_000_000) } else { cfg.cluster_deadline };
        fields.cors_allow_origins = if cfg.cors_allow_origin.is_empty() { vec!["*".to_string()] } else { cfg.cors_allow_origin.clone() };

        let api_requests_max_per_node = requests_max_per_node(app.host_ports(), &cfg, set_drive_counts, legacy);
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
    }

    /// A read handle on the configuration: the latest snapshot, replaced as a whole by every reload.
    pub fn view(&self) -> ConfigView<ApiConfigFields> {
        self.mu.view()
    }

    /// The same handle by reference (the state lives for the process, so the reference is `Copy`).
    pub fn view_ref(&self) -> &ConfigView<ApiConfigFields> {
        self.mu.view_ref()
    }

}
