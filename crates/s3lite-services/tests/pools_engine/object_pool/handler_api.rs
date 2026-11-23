//! The API configuration: defaults, the request pool, memory based limits and what a changed configuration does.
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{
    ApiConfig, AppState, BucketMetadataRefresh, available_memory, available_memory_of,
    cgroup_limit_of, cgroup_mem_limit,
};
use s3lite_service_core::cmd::hub_ports::{
    ApiBackgroundSettings, ApiRequestLimits, ApiStorageSettings, LARGE_WORKER_COUNT, RequestsPool,
    ServerOptions, WORKER_MAX_LIMIT,
};
use s3lite_types::reloc::misc::BLOCK_SIZE_V2;
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::config::api;
use s3lite_time::SignedDuration;

fn own_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn seconds(count: i64) -> SignedDuration {
    SignedDuration(count * 1_000_000_000)
}

#[test]
fn an_unconfigured_api_reports_its_defaults() {
    let config = ApiConfig::default();
    assert_eq!(config.get_replication_opts().priority, "auto");
    assert_eq!(config.get_replication_opts().max_workers, WORKER_MAX_LIMIT as i32);
    assert_eq!(config.get_replication_opts().max_l_workers, LARGE_WORKER_COUNT as i32);
    assert!(config.get_transition_workers() >= 0);
    assert!(!config.is_sync_events_enabled());
    assert_eq!(config.get_object_max_versions(), i64::MAX);
    assert_eq!(config.get_list_quorum(), "strict");
    assert_eq!(config.get_cors_allow_origins(), vec!["*".to_string()]);
    assert_eq!(config.get_stale_uploads_cleanup_interval(), Duration::from_secs(6 * 3600));
    assert_eq!(config.get_stale_uploads_expiry(), Duration::from_secs(24 * 3600));
    assert_eq!(config.get_delete_cleanup_interval(), Duration::from_secs(300));
    assert_eq!(config.get_cluster_deadline(), Duration::from_secs(10));
    assert_eq!(config.get_requests_pool_capacity(), 0);
    assert!(config.get_requests_pool().is_none());
    assert!(!config.odirect_enabled());
    assert!(!config.permit_root_access());
}

#[test]
fn a_configured_api_reports_what_was_set() {
    let config = ApiConfig::default();
    {
        let mut fields = config.mu.write();
        fields.replication_priority = "fast".to_string();
        fields.replication_max_workers = 7;
        fields.replication_max_l_workers = 3;
        fields.transition_workers = 5;
        fields.sync_events = true;
        fields.object_max_versions = 100;
        fields.list_quorum = "optimal".to_string();
        fields.cors_allow_origins = vec!["https://example.com".to_string()];
        fields.stale_uploads_cleanup_interval = seconds(60);
        fields.stale_uploads_expiry = seconds(120);
        fields.delete_cleanup_interval = seconds(30);
        fields.cluster_deadline = seconds(4);
        fields.enable_o_direct = true;
        fields.root_access = true;
    }
    let replication = config.get_replication_opts();
    assert_eq!((replication.priority.as_str(), replication.max_workers, replication.max_l_workers), ("fast", 7, 3));
    assert_eq!(config.get_transition_workers(), 5);
    assert!(config.is_sync_events_enabled());
    assert_eq!(config.get_object_max_versions(), 100);
    assert_eq!(config.get_list_quorum(), "optimal");
    assert_eq!(config.get_cors_allow_origins(), vec!["https://example.com".to_string()]);
    assert_eq!(config.get_stale_uploads_cleanup_interval(), Duration::from_secs(60));
    assert_eq!(config.get_stale_uploads_expiry(), Duration::from_secs(120));
    assert_eq!(config.get_delete_cleanup_interval(), Duration::from_secs(30));
    assert_eq!(config.get_cluster_deadline(), Duration::from_secs(4));
    assert!(config.odirect_enabled());
    assert!(config.permit_root_access());

    config.mu.write().cluster_deadline = seconds(-4);
    assert_eq!(config.get_cluster_deadline(), Duration::from_nanos(1), "a negative deadline is already over");
}

#[test]
fn the_request_pool_hands_out_as_many_permits_as_it_has_capacity() {
    let pool = RequestsPool::new(3);
    assert_eq!((pool.cap(), pool.len()), (3, 0));
    let first = pool.sem.clone().try_acquire_owned().unwrap();
    let second = pool.sem.clone().try_acquire_owned().unwrap();
    assert_eq!(pool.len(), 2);
    drop(first);
    assert_eq!(pool.len(), 1);
    drop(second);
}

#[test]
fn a_cgroup_limit_is_read_from_the_first_file_that_can_be_read() {
    let directory = std::env::temp_dir().join(format!("s3lite-cgroup-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let write = |name: &str, content: &str| {
        let path = directory.join(name);
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_string()
    };
    let missing = directory.join("missing").to_str().unwrap().to_string();
    let limit = write("limit", "1073741824\n");
    let unlimited = write("unlimited", "max\n");
    let enormous = write("enormous", &format!("{}\n", u64::MAX / 2));
    let second_limit = write("second", "2048\n");

    assert_eq!(cgroup_limit_of(&[&missing, &limit]), 1_073_741_824, "the second file is read when the first is missing");
    assert_eq!(cgroup_limit_of(&[&limit, &second_limit]), 1_073_741_824, "the first readable file decides");
    assert_eq!(cgroup_limit_of(&[&unlimited, &limit]), 0, "'max' is no limit and the next file is not asked");
    assert_eq!(cgroup_limit_of(&[&enormous]), 0, "an unreasonably high limit is ignored");
    assert_eq!(cgroup_limit_of(&[&missing]), 0);
    assert_eq!(cgroup_limit_of(&[]), 0);
    let _ = cgroup_mem_limit();
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn the_available_memory_is_ninety_percent_of_the_cgroup_limit_or_the_host_memory() {
    assert_eq!(available_memory_of(1000, Some(5000)), 900);
    assert_eq!(available_memory_of(0, Some(5000)), 4500);
    assert_eq!(available_memory_of(0, None), 2048 * BLOCK_SIZE_V2 as u64 * 2);
    assert!(available_memory() > 0);
}

fn config(requests_max: i64) -> api::Config {
    api::Config { requests_max, ..Default::default() }
}

#[tokio::test]
async fn the_request_pool_follows_the_configured_maximum_or_the_memory() {
    let app = own_state();
    let api_config = &app.cells.cfg.api_config;
    api_config.init(app, config(100), &[4], false);
    assert_eq!(api_config.get_requests_pool_capacity(), 100, "one node takes all requests");
    let pool = api_config.get_requests_pool().unwrap();
    api_config.init(app, config(100), &[4], false);
    assert!(Arc::ptr_eq(&pool, &api_config.get_requests_pool().unwrap()), "an unchanged capacity keeps the pool");

    // the maximum is shared over the nodes of the cluster
    app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    api_config.init(app, config(80), &[4], false);
    assert_eq!(api_config.get_requests_pool_capacity(), 80, "a single endpoint is a single node");
    assert!(!Arc::ptr_eq(&pool, &api_config.get_requests_pool().unwrap()), "a changed capacity replaces the pool");

    // without a maximum the memory decides, and the legacy block size needs more of it
    app.cells.rt.server_ctxt.write().mem_limit = 8 << 30;
    api_config.init(app, config(0), &[16, 4], false);
    let current = api_config.get_requests_pool_capacity();
    api_config.init(app, config(0), &[16, 4], true);
    let legacy = api_config.get_requests_pool_capacity();
    assert!(current > 0 && legacy > 0 && legacy < current, "{legacy} < {current}");
    api_config.init(app, config(0), &[], false);
    assert!(api_config.get_requests_pool_capacity() > current, "no drives need no shard buffers");
}

#[tokio::test]
async fn the_defaults_of_an_empty_configuration_are_filled_in() {
    let app = own_state();
    app.cells.cfg.api_config.init(app, config(10), &[4], false);
    let fields = app.cells.cfg.api_config.mu.read();
    assert_eq!(fields.cluster_deadline, seconds(10));
    assert_eq!(fields.cors_allow_origins, vec!["*".to_string()]);
    assert_eq!(fields.list_quorum, "strict");
}

#[tokio::test]
async fn a_configuration_is_applied_and_a_changed_cleanup_interval_is_signaled_once() {
    let app = own_state();
    let mut changed = api::Config {
        requests_max: 10,
        cluster_deadline: seconds(3),
        cors_allow_origin: vec!["https://a".to_string()],
        list_quorum: "optimal".to_string(),
        replication_priority: "slow".to_string(),
        replication_max_workers: 4,
        replication_max_l_workers: 2,
        transition_workers: 6,
        stale_uploads_cleanup_interval: seconds(90),
        stale_uploads_expiry: seconds(900),
        delete_cleanup_interval: seconds(45),
        enable_o_direct: true,
        root_access: true,
        sync_events: true,
        object_max_versions: 12,
        ..Default::default()
    };
    app.cells.cfg.api_config.init(app, changed.clone(), &[4], false);
    let api_config = &app.cells.cfg.api_config;
    assert_eq!(api_config.get_cluster_deadline(), Duration::from_secs(3));
    assert_eq!(api_config.get_cors_allow_origins(), vec!["https://a".to_string()]);
    assert_eq!(api_config.get_list_quorum(), "optimal");
    assert_eq!(api_config.get_replication_opts().priority, "slow");
    assert_eq!(api_config.get_transition_workers(), 6);
    assert_eq!(api_config.get_stale_uploads_cleanup_interval(), Duration::from_secs(90));
    assert_eq!(api_config.get_stale_uploads_expiry(), Duration::from_secs(900));
    assert_eq!(api_config.get_delete_cleanup_interval(), Duration::from_secs(45));
    assert!(api_config.odirect_enabled() && api_config.permit_root_access() && api_config.is_sync_events_enabled());
    assert_eq!(api_config.get_object_max_versions(), 12);

    let receiver = app.infra.stale_uploads_cleanup_interval_changed_ch.1.clone();
    assert!(receiver.lock().await.try_recv().is_ok(), "the change of the interval was signaled");
    changed.object_max_versions = 13;
    app.cells.cfg.api_config.init(app, changed, &[4], false);
    assert!(receiver.lock().await.try_recv().is_err(), "an unchanged interval is not signaled again");
}
