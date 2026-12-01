use super::*;
use crate::cmd::{
    ApiBackgroundSettings, ApiRequestLimits, ApiStorageSettings, ObjectLayer, ReplicationBacklog,
    ReplicationResync, ReplicationWorkers, ResyncOpts, TransitionStateHandle,
};
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicI32, Ordering};

#[derive(Default)]
struct WorkerSettings {
    replication: Mutex<Vec<(String, usize, usize)>>,
    transitions: AtomicI32,
}

crate::impl_hub_any!(WorkerSettings);

impl ReplicationWorkers for WorkerSettings {
    fn resize_worker_priority(&self, priority: &str, max_workers: usize, max_l_workers: usize) {
        self.replication.lock().push((priority.into(), max_workers, max_l_workers));
    }

    fn active_workers(&self) -> usize {
        0
    }
}

#[async_trait::async_trait]
impl ReplicationResync for WorkerSettings {
    async fn start_resync(&self, _: &Ctx, _: Arc<dyn ObjectLayer>, _: ResyncOpts) -> anyhow::Result<()> {
        unreachable!("configuration reload does not start a resync")
    }

    async fn cancel_resync_id(&self, _: &str) {
        unreachable!("configuration reload does not cancel a resync")
    }

    fn init_resync(&self, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> anyhow::Result<()> {
        unreachable!("configuration reload does not resume a resync")
    }

    async fn delete_resync_metadata(&self, _: &Ctx, _: &str) {
        unreachable!("configuration reload does not remove resync data")
    }
}

#[async_trait::async_trait]
impl ReplicationBacklog for WorkerSettings {
    async fn get_mrf(&self, _: &Ctx, _: &str) -> tokio::sync::mpsc::Receiver<crate::admin_types::ReplicationMRF> {
        unreachable!("configuration reload does not read the replication backlog")
    }
}

impl TransitionStateHandle for WorkerSettings {
    fn pending_tasks(&self) -> usize { 0 }
    fn active_tasks(&self) -> i64 { 0 }
    fn missed_immediate_tasks(&self) -> i64 { 0 }

    fn set_worker_count(self: Arc<Self>, workers: i32) {
        self.transitions.store(workers, Ordering::SeqCst);
    }
}

#[test]
fn api_reload_updates_the_running_pools_and_only_resizes_replication_when_its_limits_changed() {
    let app = AppState::new();
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    app.cells.rt.server_ctxt.write().mem_limit = 128 * 1024 * 1024;
    let workers = Arc::new(WorkerSettings::default());
    app.repl.replication_pool.set(Some(workers.clone()));
    app.ilm.transition_state.svc_set(Some(workers.clone()));

    let config = &app.cells.cfg.api_config;
    let mut settings = api::Config {
        replication_priority: "fast".into(),
        replication_max_workers: 24,
        replication_max_l_workers: 6,
        transition_workers: 3,
        ..Default::default()
    };
    config.init(&app, settings.clone(), &[4], false);
    assert_eq!(workers.transitions.load(Ordering::SeqCst), 3);
    settings.transition_workers = 4;
    config.init(&app, settings.clone(), &[4], false);
    assert_eq!(workers.transitions.load(Ordering::SeqCst), 4);
    assert_eq!(workers.replication.lock().len(), 1);

    settings.replication_max_workers = 32;
    config.init(&app, settings.clone(), &[4], false);
    settings.replication_max_l_workers = 8;
    config.init(&app, settings, &[4], false);
    assert_eq!(*workers.replication.lock(), [
        (String::from("fast"), 24, 6), (String::from("fast"), 32, 6), (String::from("fast"), 32, 8),
    ]);
}

#[tokio::test]
async fn api_reload_publishes_request_storage_and_background_settings_together() {
    let app = AppState::new();
    let config = &*app.cells.cfg.api_config;
    let optional = api::Config { requests_max: 12, ..Default::default() };
    config.init(&app, optional, &[], false);
    let limited: &dyn ApiRequestLimits = config;
    let storage: &dyn ApiStorageSettings = config;
    let jobs: &dyn ApiBackgroundSettings = config;
    assert_eq!(limited.get_requests_pool_capacity(), 12);
    assert_eq!(limited.get_cluster_deadline(), Duration::from_secs(10));
    assert_eq!(limited.get_cors_allow_origins(), ["*"]);
    assert_eq!(storage.get_list_quorum(), "strict");
    let old_pool = limited.get_requests_pool().unwrap();
    let _request = old_pool.sem.clone().try_acquire_owned().unwrap();

    let configured = api::Config {
        requests_max: 6,
        cluster_deadline: SignedDuration(3_000_000_000),
        cors_allow_origin: vec!["https://console.example.test".into()],
        list_quorum: "optimal".into(),
        replication_priority: "fast".into(),
        replication_max_workers: 12,
        replication_max_l_workers: 2,
        transition_workers: 3,
        stale_uploads_cleanup_interval: SignedDuration(60_000_000_000),
        stale_uploads_expiry: SignedDuration(3_600_000_000_000),
        delete_cleanup_interval: SignedDuration(120_000_000_000),
        enable_o_direct: true,
        root_access: true,
        sync_events: true,
        object_max_versions: 10,
        ..Default::default()
    };
    config.init(&app, configured.clone(), &[], false);
    let new_pool = limited.get_requests_pool().unwrap();

    assert_eq!(old_pool.sem.available_permits(), 11);
    assert_eq!(new_pool.sem.available_permits(), 6);
    assert_eq!(limited.get_requests_pool_capacity(), 6);
    assert_eq!(limited.get_cluster_deadline(), Duration::from_secs(3));
    assert_eq!(limited.get_cors_allow_origins(), ["https://console.example.test"]);
    assert!(limited.permit_root_access());
    assert!(storage.odirect_enabled());
    assert_eq!(storage.get_list_quorum(), "optimal");
    assert!(storage.is_sync_events_enabled());
    assert_eq!(storage.get_object_max_versions(), 10);
    assert_eq!(jobs.get_stale_uploads_cleanup_interval(), Duration::from_secs(60));
    assert_eq!(jobs.get_stale_uploads_expiry(), Duration::from_secs(3_600));
    assert_eq!(jobs.get_delete_cleanup_interval(), Duration::from_secs(120));
    assert_eq!(jobs.get_transition_workers(), 3);
    let replication = jobs.get_replication_opts();
    assert_eq!(replication.priority, "fast");
    assert_eq!((replication.max_workers, replication.max_l_workers), (12, 2));

    let mut cleanup = app.infra.stale_uploads_cleanup_interval_changed_ch.1.lock().await;
    cleanup.try_recv().expect("the running cleanup loop needs to pick up the changed interval");
    config.init(&app, configured, &[], false);
    assert!(Arc::ptr_eq(&new_pool, &limited.get_requests_pool().unwrap()));
    assert!(matches!(cleanup.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)));
}

#[test]
fn automatic_request_capacity_reflects_memory_and_the_legacy_erasure_block_size() {
    let app = AppState::new();
    app.cells.rt.server_ctxt.write().mem_limit = 128 * 1024 * 1024;
    let host = app.host_ports();
    let settings = api::Config::default();

    assert_eq!(requests_max_per_node(host, &settings, &[4, 8], false), 12);
    assert_eq!(requests_max_per_node(host, &settings, &[4, 8], true), 4);
}
