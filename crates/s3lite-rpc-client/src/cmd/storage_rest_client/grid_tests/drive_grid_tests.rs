use super::*;

#[tokio::test]
async fn disk_info_caches_metrics_and_passes_live_probes_through_the_grid() {
    let pair = GridPair::connected().await;
    let calls = Arc::new(AtomicUsize::new(0));
    let recorded = calls.clone();
    STORAGE_DISK_INFO_RPC.register_handler(&pair.peer, Arc::new(move |options| {
        let call = recorded.fetch_add(1, Ordering::Relaxed);
        if options.disk_id != DISK_ID {
            return ok(DiskInfo { error: StorageError::DiskStale.to_string(), ..Default::default() });
        }
        assert_eq!(options.metrics, !options.no_op);
        ok(DiskInfo { free: 50 - call as u64, id: options.disk_id.clone(), ..Default::default() })
    }), &[DRIVE]).unwrap();

    let client = grid_drive(&pair);
    let port: &dyn StorageAPI = &client;
    assert_eq!(port.disk_info(&pair.ctx, DiskInfoOptions::default()).await.unwrap().free, 50);
    assert_eq!(port.disk_info(&pair.ctx, DiskInfoOptions::default()).await.unwrap().free, 50);
    let no_op = DiskInfoOptions { no_op: true, ..Default::default() };
    assert_eq!(port.disk_info(&pair.ctx, no_op.clone()).await.unwrap().free, 49);
    port.set_disk_id("disk-before-reformat");
    assert_eq!(port.get_disk_id().unwrap(), "disk-before-reformat");
    let error = port.disk_info(&pair.ctx, no_op).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&StorageError::DiskNotFound));
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn the_drive_port_reports_remote_identity_and_refuses_local_volume_operations() {
    let pair = GridPair::connected().await;
    let client = grid_drive(&pair);
    let port: &dyn StorageAPI = &client;
    assert!(!port.is_local());
    assert!(port.is_online());
    assert!(port.healing().is_none());
    assert_eq!(port.string(), endpoint_string());
    assert_eq!(port.get_disk_loc(), (1, 2, 3));
    assert_eq!(port.hostname(), client.endpoint.host);
    assert_eq!(port.endpoint().path, DRIVE);
    assert!(port.last_conn() <= s3lite_time::Timestamp::now());
    assert!(port.make_vol(&pair.ctx, VOLUME.into()).await.is_err());
    assert!(port.make_vol_bulk(&pair.ctx, vec![VOLUME.into()]).await.is_err());
    assert!(port.list_vols(&pair.ctx).await.is_err());
    assert!(port.delete_vol(&pair.ctx, VOLUME.into(), false).await.is_err());
    port.close().unwrap();
    assert!(!client.rest_client.is_online());
    assert!(port.is_online());
}

#[tokio::test]
async fn an_offline_grid_drive_cannot_return_cached_disk_identity_or_metrics() {
    let pair = GridPair::waiting();
    let client = grid_drive(&pair);
    assert!(!client.is_online_ws());
    client.close().unwrap();
    assert!(!client.is_online());
    let error = client.get_disk_id().unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&StorageError::DiskNotFound));
    let error = client.disk_info(&pair.ctx, DiskInfoOptions::default()).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&StorageError::DiskNotFound));
    assert!(client.ns_scanner(&pair.ctx, DataUsageCache::default(), NSScannerOpts {
        updates: None, scan_mode: Default::default(), should_sleep: Box::new(|| false),
    }).await.is_err());
    assert!(client.list_dir(&pair.ctx, VOLUME.into(), path(), 1).await.is_err());
    assert!(client.check_parts(&pair.ctx, VOLUME.into(), OBJECT.into(), FileInfo::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_storage_health_probe_uses_the_drive_route_and_detects_a_removed_drive() {
    let pair = GridPair::connected().await;
    let path = "/s3lite/storage/archive-drive/v63/health";
    for (status, body, expected) in [(200, "", true), (403, "drive not found", false)] {
        let host = Arc::new(TestHost { grid: pair.client.clone(), transport: Some(health_transport(path, status, body)) });
        let client = new_storage_rest_client(endpoint(), true, &pair.client, host.clone()).unwrap();
        assert_eq!(client.get_disk_id().unwrap(), EMPTY_DISK_ID);
        assert_eq!(client.rest_client.health_check_fn().await, expected);
        let no_probe = new_storage_rest_client(endpoint(), false, &pair.client, host.clone()).unwrap();
        assert!(no_probe.rest_client.health_check_fn.is_none());
        let mut missing = endpoint();
        missing.url.host = "missing-drive.example:9000".into();
        let error = new_storage_rest_client(missing, false, &pair.client, host).err().unwrap();
        assert!(error.to_string().contains("unable to find connection"));
    }
}

#[tokio::test]
async fn metadata_only_reads_and_small_files_use_the_drive_subroute() {
    let pair = GridPair::connected().await;
    register_grid_reads(&pair);
    let client = grid_drive(&pair);
    let port: &dyn StorageAPI = &client;
    assert_eq!(port.stat_vol(&pair.ctx, VOLUME.into()).await.unwrap().name, VOLUME);
    let error = port.stat_vol(&pair.ctx, "unknown".into()).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&StorageError::VolumeNotFound));
    assert_eq!(port.read_all(&pair.ctx, VOLUME.into(), OBJECT.into()).await.unwrap(), b"archived report");
    let error = port.read_all(&pair.ctx, VOLUME.into(), "missing".into()).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&StorageError::FileNotFound));
    let version = VersionLoc { origvolume: VOLUME.into(), path: path(), version_id: "revision-2".into() };
    let info = port.read_version(&pair.ctx, version, ReadOptions::default()).await.unwrap();
    assert_eq!((info.name.as_str(), info.size), (OBJECT, 15));
    let xl = port.read_xl(&pair.ctx, VOLUME.into(), OBJECT.into(), false).await.unwrap();
    assert_eq!(xl.buf.unwrap(), b"grid metadata");
}

#[tokio::test]
async fn file_edits_use_the_requested_grid_handler_with_version_and_content() {
    let pair = GridPair::connected().await;
    register_metadata_edits(&pair);
    let client = grid_drive(&pair);
    let port: &dyn StorageAPI = &client;
    let info = FileInfo { version_id: "revision-2".into(), ..Default::default() };
    port.write_metadata(&pair.ctx, "staging".into(), path(), info.clone()).await.unwrap();
    port.update_metadata(&pair.ctx, path(), info.clone(), UpdateMetadataOpts::default()).await.unwrap();
    let options = DeleteVersionOpts { force_del_marker: true, opts: DeleteOptions::default() };
    port.delete_version(&pair.ctx, path(), info, options).await.unwrap();
    port.write_all(&pair.ctx, VOLUME.into(), OBJECT.into(), b"small file".to_vec()).await.unwrap();
    for immediate in [false, true] {
        let options = DeleteOptions { immediate, ..Default::default() };
        port.delete(&pair.ctx, VOLUME.into(), OBJECT.into(), options).await.unwrap();
    }
}

#[tokio::test]
async fn move_requests_select_inline_wire_data_only_when_data_is_present() {
    let pair = GridPair::connected().await;
    register_renames(&pair);
    let client = grid_drive(&pair);
    let port: &dyn StorageAPI = &client;
    port.rename_file(&pair.ctx, movement()).await.unwrap();
    port.rename_part(&pair.ctx, movement(), b"part metadata".to_vec(), "daily".into()).await.unwrap();
    let info = FileInfo::default();
    let response = port.rename_data(&pair.ctx, movement(), info.clone(), RenameOptions::default()).await.unwrap();
    assert_eq!(response.old_data_dir, "old-revision");
    let inline = FileInfo { data: Some(b"inline".to_vec()), ..Default::default() };
    assert_eq!(port.rename_data(&pair.ctx, movement(), inline, RenameOptions::default()).await.unwrap().sign, [1, 2]);
    let missing = RenameMove { dst: StoragePath::new(VOLUME, "missing"), ..movement() };
    let error = port.rename_data(&pair.ctx, missing, info, RenameOptions::default()).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&StorageError::FileNotFound));
}

#[tokio::test]
async fn listing_and_part_checks_decode_stream_frames_and_final_errors() {
    let pair = GridPair::connected().await;
    register_listing(&pair);
    let client = grid_drive(&pair);
    let port: &dyn StorageAPI = &client;
    let dir = StoragePath::new(VOLUME, "daily");
    assert_eq!(port.list_dir(&pair.ctx, VOLUME.into(), dir, 2).await.unwrap(), ["Monday", "Tuesday"]);
    let missing = StoragePath::new(VOLUME, "missing");
    assert!(port.list_dir(&pair.ctx, VOLUME.into(), missing, 2).await.is_err());
    let checked = port.check_parts(&pair.ctx, VOLUME.into(), OBJECT.into(), FileInfo::default()).await.unwrap();
    assert_eq!(checked.results, [0, 1]);
    assert!(port.check_parts(&pair.ctx, VOLUME.into(), "missing".into(), FileInfo::default()).await.is_err());
}

#[tokio::test]
async fn namespace_scans_deliver_progress_and_return_the_final_usage_cache() {
    let pair = GridPair::connected().await;
    for manager in [&pair.client, &pair.peer] {
        STORAGE_NS_SCANNER_RPC.register(manager, Arc::new(|_, request, out| Box::pin(async move {
            assert_eq!(request.disk_id, DISK_ID);
            let mut cache = request.cache.unwrap();
            if cache.info.name == "missing" {
                return remote_error(StorageError::VolumeNotFound);
            }
            let update = DataUsageEntry { size: 17, ..Default::default() };
            out.send(NsScannerResp { update: Some(Box::new(update)), final_: None }).await.unwrap();
            if cache.info.name != "interrupted-scan" {
                cache.info.next_cycle += 1;
                out.send(NsScannerResp { update: None, final_: Some(cache) }).await.unwrap();
            }
            None
        })), &[DRIVE]).unwrap();
    }
    check_scans(&pair).await;
}

#[tokio::test]
async fn walking_a_drive_copies_each_grid_frame_into_the_caller_writer() {
    let pair = GridPair::connected().await;
    for manager in [&pair.client, &pair.peer] {
        manager.register_streaming_handler(grid::HANDLER_WALK_DIR, grid::StreamHandler {
            handle: Arc::new(|_, request, out| Box::pin(async move {
                let mut options = WalkDirOptions::default();
                options.unmarshal_msg(&request).unwrap();
                assert_eq!(options.disk_id, DISK_ID);
                out.send(b"first".to_vec()).await.unwrap();
                out.send(b"second".to_vec()).await.unwrap();
                None
            })), out_capacity: 1, subroute: DRIVE.into(),
        }).unwrap();
    }
    let client = grid_drive(&pair);
    let port: &dyn StorageAPI = &client;
    let mut writer = Vec::new();
    port.walk_dir(&pair.ctx, WalkDirOptions::default(), &mut writer).await.unwrap();
    assert_eq!(writer, b"firstsecond");
}
