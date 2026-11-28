use super::*;

#[test]
fn storage_host_reads_mode_flags_and_trace_state_from_its_own_node() {
    let app = Box::leak(Box::new(AppState::new()));
    let host = RootXlStorageHost::of(app);
    assert!(!host.is_testing());
    assert!(!host.is_cicd());
    assert!(!host.is_erasure_sd());
    assert_eq!(host.root_disk_threshold(), 0);

    *app.cells.rt.local_node_name.write() = "archive-1:9000".into();
    app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
    app.cells.rt.is_erasure_sd.store(true, Ordering::SeqCst);
    app.cells.rt.root_disk_threshold.store(4096, Ordering::SeqCst);

    assert_eq!(host.local_node_name(), "archive-1:9000");
    assert!(host.is_testing() && host.is_cicd() && host.is_erasure_sd());
    assert_eq!(host.root_disk_threshold(), 4096);
    assert!(Arc::ptr_eq(&host.trace(), &app.tele.trace));
    assert!(std::ptr::eq(host.os_metrics(), app.tele.os_metrics.as_ref()));
}

#[test]
fn scanner_sleep_tracks_the_node_mode_and_drive_buffers_meet_the_requested_capacity() {
    let app = Box::leak(Box::new(AppState::new()));
    let host = RootXlStorageHost::of(app);
    app.scanner.scanner_idle_mode.store(0, Ordering::SeqCst);
    assert!(host.scanner_should_sleep());
    app.scanner.scanner_idle_mode.store(1, Ordering::SeqCst);
    assert!(!host.scanner_should_sleep());
    assert!(host.get_byte_buffer(4096).capacity() >= 4096);
}

#[test]
fn storage_host_exposes_the_metadata_and_io_settings_of_its_node() {
    let app = Box::leak(Box::new(AppState::new()));
    let host = RootXlStorageHost::of(app);
    let ports = app.host_ports();
    let metadata = host.xl_meta_settings();
    assert_eq!(metadata.version_unix, ports.tuning.version_unix());
    assert_eq!(metadata.max_versions, ports.api.snapshot().get_object_max_versions());
    assert_eq!(host.drive_max_timeout(), ports.drive_config.snapshot().get_max_timeout());
    assert_eq!(host.fs_osync(), ports.tuning.fso_sync());
    assert_eq!(host.drive_active_monitoring(), *app.life.drive_monitoring);
    assert_eq!(host.inline_block(), ports.storage_class.snapshot().inline_block());
    assert_eq!(host.odirect_enabled(), ports.api.snapshot().odirect_enabled());
    assert_eq!(host.meta_prefix(), ports.node.meta_prefix());
    assert_eq!(metadata.meta_prefix, host.meta_prefix());
}

#[tokio::test]
async fn the_walk_and_scanner_hosts_preserve_validation_errors_before_accessing_a_drive() {
    use crate::admin_types::HEAL_NORMAL_SCAN;
    use s3lite_types::cmd::{StorageError, new_endpoint};
    use s3lite_types::domain::types::PeerError;
    use tokio::sync::mpsc;

    let app = Box::leak(Box::new(AppState::new()));
    let host = RootXlStorageHost::of(app);
    let endpoint = new_endpoint("/archive-drive").unwrap();
    let disk = unmounted_drive(host, endpoint, String::new());

    let ctx = Ctx::background();
    let invalid_bucket = host.walk_dir(&disk, &ctx, WalkDirOptions::default(), Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_errkit::has(&invalid_bucket, &StorageError::VolumeNotFound));

    let (updates, mut receiver) = mpsc::channel(1);
    let request = NsScanRequest {
        cache: DataUsageCache::default(),
        updates: Some(updates),
        scan_mode: HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| false),
    };
    let not_started = host.ns_scanner(&disk, &ctx, request).await.err().unwrap();
    assert!(s3lite_errkit::has(&not_started, &PeerError::ServerNotInitialized));
    assert!(receiver.recv().await.is_none());
}

pub(crate) fn unmounted_drive(host: RootXlStorageHost, endpoint: s3lite_types::cmd::Endpoint, format_file: String) -> Arc<XlStorage> {
    use crate::internal::cachevalue;
    use s3lite_types::cmd::DiskInfo;
    let (purge_tx, _) = tokio::sync::mpsc::channel(1);
    Arc::new(XlStorage {
        scanning: 0.into(),
        drive_path: endpoint.path.clone(),
        endpoint,
        host: Arc::new(host),
        sys: host.host.node.sys_dirs(),
        global_sync: false,
        o_direct: false,
        format_file,
        disk_info_cache: cachevalue::new::<DiskInfo>(),
        rw_mutex: Default::default(),
        nr_requests: 0,
        major: 0,
        minor: 0,
        fs_type: String::new(),
        immediate_purge: purge_tx,
        immediate_purge_rx: None.into(),
        immediate_purge_cancel: Ctx::background().child(),
        rotational: false,
        walk_mu: None,
        walk_read_mu: None,
    })
}
