use super::rest_tests::{drive, DISK_ID, OBJECT, VOLUME};
use super::*;
use crate::internal::{grid, rest};
use crate::rpc_test_support::{endpoint, health_transport, ok, GridPair, RestFixture, TestHost, DRIVE};
use s3lite_ports::ports::storage::{DeleteVersionOpts, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::*;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

fn grid_drive(pair: &GridPair) -> StorageRESTClient {
    drive(pair, Arc::new(RestFixture(|request: rest::HttpRequest| panic!("unexpected REST request to {}", request.url))))
}

fn path() -> StoragePath {
    StoragePath::new(VOLUME, OBJECT)
}

fn movement() -> RenameMove {
    RenameMove { src: StoragePath::new("staging", "incoming"), dst: path() }
}

fn remote_error(error: StorageError) -> Option<grid::RemoteErr> {
    Some(grid::RemoteErr(error.to_string()))
}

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

fn endpoint_string() -> String {
    crate::rpc_test_support::endpoint().string()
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

fn register_grid_reads(pair: &GridPair) {
    STORAGE_STAT_VOL_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(STORAGE_REST_DISK_ID), DISK_ID);
        let name = request.get_value(STORAGE_REST_VOLUME);
        if name != VOLUME {
            return (VolInfo::default(), remote_error(StorageError::VolumeNotFound));
        }
        ok(VolInfo { name, ..Default::default() })
    }), &[DRIVE]).unwrap();
    STORAGE_READ_ALL_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!((request.disk_id.as_str(), request.volume.as_str()), (DISK_ID, VOLUME));
        if request.file_path != OBJECT {
            return (grid::new_bytes(), remote_error(StorageError::FileNotFound));
        }
        ok(grid::new_bytes_with(b"archived report".to_vec()))
    }), &[DRIVE]).unwrap();
    STORAGE_READ_VERSION_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(STORAGE_REST_VERSION_ID), "revision-2");
        assert_eq!(request.get_value(STORAGE_REST_DISK_ID), DISK_ID);
        ok(FileInfo { name: request.get_value(STORAGE_REST_FILE_PATH), size: 15, ..Default::default() })
    }), &[DRIVE]).unwrap();
    STORAGE_READ_XLRPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.get_value(STORAGE_REST_FILE_PATH), OBJECT);
        ok(RawFileInfo { buf: Some(b"grid metadata".to_vec()) })
    }), &[DRIVE]).unwrap();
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

fn register_metadata_edits(pair: &GridPair) {
    for (handler, original_volume) in [(&*STORAGE_WRITE_METADATA_RPC, "staging"), (&*STORAGE_UPDATE_METADATA_RPC, "")] {
        handler.register_handler(&pair.peer, Arc::new(move |request| {
            assert_eq!(request.disk_id, DISK_ID);
            assert_eq!(request.orig_volume, original_volume);
            assert_eq!(request.fi.version_id, "revision-2");
            assert_eq!((request.volume.as_str(), request.file_path.as_str()), (VOLUME, OBJECT));
            ok(grid::new_no_payload())
        }), &[DRIVE]).unwrap();
    }
    STORAGE_DELETE_VERSION_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert!(request.force_del_marker);
        assert_eq!(request.fi.version_id, "revision-2");
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
    STORAGE_WRITE_ALL_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.file_path, OBJECT);
        assert_eq!(request.buf, b"small file");
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
    STORAGE_DELETE_FILE_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.file_path, OBJECT);
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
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

fn register_renames(pair: &GridPair) {
    STORAGE_RENAME_FILE_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.src_file_path, "incoming");
        assert_eq!(request.dst_file_path, OBJECT);
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
    STORAGE_RENAME_PART_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.meta, b"part metadata");
        assert_eq!(request.skip_parent, "daily");
        ok(grid::new_no_payload())
    }), &[DRIVE]).unwrap();
    STORAGE_RENAME_DATA_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert!(request.fi.data.is_none());
        if request.dst_path != OBJECT {
            return (RenameDataResp::default(), remote_error(StorageError::FileNotFound));
        }
        ok(RenameDataResp { old_data_dir: "old-revision".into(), ..Default::default() })
    }), &[DRIVE]).unwrap();
    STORAGE_RENAME_DATA_INLINE_RPC.register_handler(&pair.peer, Arc::new(|request| {
        assert_eq!(request.rename_data_handler_params.fi.data.as_deref(), Some(b"inline".as_slice()));
        ok(RenameDataResp { sign: vec![1, 2], ..Default::default() })
    }), &[DRIVE]).unwrap();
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

fn register_listing(pair: &GridPair) {
    for manager in [&pair.client, &pair.peer] {
        STORAGE_LIST_DIR_RPC.register(manager, Arc::new(|_, request, out| Box::pin(async move {
            assert_eq!(request.get_value(STORAGE_REST_DISK_ID), DISK_ID);
            if request.get_value(STORAGE_REST_DIR_PATH) != "daily" {
                return remote_error(StorageError::FileNotFound);
            }
            assert_eq!(request.get_value(STORAGE_REST_COUNT), "2");
            out.send(ListDirResult { entries: vec!["Monday".into(), "Tuesday".into()] }).await.unwrap();
            None
        })), &[DRIVE]).unwrap();
        STORAGE_CHECK_PARTS_RPC.register(manager, Arc::new(|_, request, out| Box::pin(async move {
            if request.file_path != OBJECT {
                return remote_error(StorageError::FileNotFound);
            }
            assert_eq!(request.disk_id, DISK_ID);
            out.send(CheckPartsResp { results: vec![0, 1] }).await.unwrap();
            None
        })), &[DRIVE]).unwrap();
    }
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

async fn check_scans(pair: &GridPair) {
    let client = grid_drive(pair);
    let port: &dyn StorageAPI = &client;
    let (send, mut receive) = mpsc::channel(1);
    let options = |updates| NSScannerOpts { updates, scan_mode: Default::default(), should_sleep: Box::new(|| false) };
    let cache = |name: &str| {
        let mut cache = DataUsageCache::default();
        cache.info.name = name.into();
        cache
    };
    let complete = port.ns_scanner(&pair.ctx, cache(VOLUME), options(Some(send))).await.unwrap();
    assert_eq!(complete.info.next_cycle, 1);
    assert_eq!(receive.recv().await.unwrap().size, 17);
    let error = port.ns_scanner(&pair.ctx, cache("interrupted-scan"), options(None)).await.unwrap_err();
    assert_eq!(error.to_string(), "no final cache");
    assert!(port.ns_scanner(&pair.ctx, cache("missing"), options(None)).await.is_err());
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
