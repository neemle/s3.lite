use s3lite_grid::internal::grid;
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::{NSScannerOpts, StoragePath};
use s3lite_rpc_proto::cmd::{NsScannerOptions, NsScannerResp};
use s3lite_types::cmd::{
    CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CheckPartsHandlerParams, CheckPartsResp, FileInfo, ListDirResult,
    StorageError,
};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};

use super::{DRIVE, GridPeer, storage_stream};

#[tokio::test]
async fn list_dir_returns_the_ordered_drive_listing_for_the_requested_prefix() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_LIST_DIR, DRIVE, 1);
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let entries = vec!["part.10".into(), "part.11".into()];
    let response = ListDirResult {
        entries: entries.clone(),
    };
    let (result, request) = storage_stream(
        &mut peer.wire,
        storage.list_dir(
            &peer.ctx,
            "catalog".into(),
            StoragePath::new(".s3lite.sys", "multipart/"),
            2,
        ),
        grid::HANDLER_LIST_DIR,
        vec![response.marshal_msg(Vec::new()).unwrap()],
        None,
    )
    .await;
    let mut fields = grid::new_mss();
    assert!(fields.unmarshal_msg(&request).unwrap().is_empty());
    assert_eq!(fields.get_value("did"), "drive-b-id");
    assert_eq!(fields.get_value("ovol"), "catalog");
    assert_eq!(fields.get_value("dpath"), "multipart/");
    assert_eq!(fields.get_value("count"), "2");
    assert_eq!(result.unwrap(), entries);
}

#[tokio::test]
async fn list_dir_returns_the_drives_missing_volume_error() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_LIST_DIR, DRIVE, 1);
    let drive = peer.drive();
    let (result, _) = storage_stream(
        &mut peer.wire,
        drive.list_dir(&peer.ctx, "retired".into(), StoragePath::new("retired", "reports/"), 10),
        grid::HANDLER_LIST_DIR,
        Vec::new(),
        Some(StorageError::VolumeNotFound),
    )
    .await;
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::VolumeNotFound)
    );
}

#[tokio::test]
async fn check_parts_keeps_the_drives_per_part_outcomes() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_CHECK_PARTS3, DRIVE, 1);
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let expected = vec![CHECK_PART_SUCCESS, CHECK_PART_FILE_NOT_FOUND];
    let response = CheckPartsResp {
        results: expected.clone(),
    };
    let fi = FileInfo {
        version_id: "4edd2782-bdb0-4b7b-ae3d-459401c5948a".into(),
        ..Default::default()
    };
    let (result, request) = storage_stream(
        &mut peer.wire,
        storage.check_parts(&peer.ctx, "catalog".into(), "report.csv".into(), fi.clone()),
        grid::HANDLER_CHECK_PARTS3,
        vec![response.marshal_msg(Vec::new()).unwrap()],
        None,
    )
    .await;
    let mut params = CheckPartsHandlerParams::default();
    assert!(params.unmarshal_msg(&request).unwrap().is_empty());
    assert_eq!(params.file_path, "report.csv");
    assert_eq!(params.fi.version_id, fi.version_id);
    assert_eq!(result.unwrap().results, expected);
}

#[tokio::test]
async fn walk_dir_writes_metacache_frames_in_order_and_sends_the_drive_id() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_WALK_DIR, DRIVE, 1);
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let options = WalkDirOptions {
        bucket: "catalog".into(),
        base_dir: "reports/".into(),
        forward_to: "reports/2025/".into(),
        ..Default::default()
    };
    let frames = vec![b"frame-one".to_vec(), b"frame-two".to_vec()];
    let mut output = Vec::new();
    let (result, request) = storage_stream(
        &mut peer.wire,
        storage.walk_dir(&peer.ctx, options, &mut output),
        grid::HANDLER_WALK_DIR,
        frames.clone(),
        None,
    )
    .await;
    let mut params = WalkDirOptions::default();
    assert!(params.unmarshal_msg(&request).unwrap().is_empty());
    assert_eq!(params.disk_id, "drive-b-id");
    assert_eq!(params.bucket, "catalog");
    assert_eq!(params.forward_to, "reports/2025/");
    result.unwrap();
    assert_eq!(output, frames.concat());
}

#[tokio::test]
async fn scanner_forwards_usage_updates_and_returns_the_finished_cache() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_NS_SCANNER, DRIVE, 1);
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let (updates, mut progress) = tokio::sync::mpsc::channel(1);
    let update = NsScannerResp {
        update: Some(Box::new(DataUsageEntry {
            size: 524,
            ..Default::default()
        })),
        final_: None,
    };
    let mut finished = DataUsageCache::default();
    finished.info.name = "catalog".into();
    finished.info.next_cycle = 18;
    let final_ = NsScannerResp {
        update: None,
        final_: Some(Box::new(finished)),
    };
    let (result, request) = storage_stream(
        &mut peer.wire,
        storage.ns_scanner(
            &peer.ctx,
            DataUsageCache::default(),
            NSScannerOpts {
                updates: Some(updates),
                scan_mode: Default::default(),
                should_sleep: Box::new(|| false),
            },
        ),
        grid::HANDLER_NS_SCANNER,
        vec![
            update.marshal_msg(Vec::new()).unwrap(),
            final_.marshal_msg(Vec::new()).unwrap(),
        ],
        None,
    )
    .await;
    let mut args = NsScannerOptions::default();
    assert!(args.unmarshal_msg(&request).unwrap().is_empty());
    assert_eq!(args.disk_id, "drive-b-id");
    assert!(args.cache.is_some());
    assert_eq!(progress.try_recv().unwrap().size, 524);
    let finished = result.unwrap();
    assert_eq!(finished.info.name, "catalog");
    assert_eq!(finished.info.next_cycle, 18);
}

#[tokio::test]
async fn scanner_does_not_treat_a_failed_or_unfinished_stream_as_a_complete_scan() {
    for remote_error in [Some(StorageError::DiskNotFound), None] {
        let mut peer = GridPeer::connect().await;
        peer.register_stream(grid::HANDLER_NS_SCANNER, DRIVE, 1);
        let drive = peer.drive();
        let options = NSScannerOpts {
            updates: None,
            scan_mode: Default::default(),
            should_sleep: Box::new(|| false),
        };
        let (result, _) = storage_stream(
            &mut peer.wire,
            drive.ns_scanner(&peer.ctx, DataUsageCache::default(), options),
            grid::HANDLER_NS_SCANNER,
            Vec::new(),
            remote_error,
        )
        .await;
        let error = result.unwrap_err();
        match remote_error {
            Some(typed) => assert_eq!(error.downcast_ref::<StorageError>(), Some(&typed)),
            None => assert_eq!(error.to_string(), "no final cache"),
        }
    }
}

#[tokio::test]
async fn scanner_can_finish_when_the_caller_does_not_subscribe_to_progress() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_NS_SCANNER, DRIVE, 1);
    let drive = peer.drive();
    let update = NsScannerResp {
        update: Some(Box::new(DataUsageEntry {
            size: 512,
            ..Default::default()
        })),
        final_: None,
    };
    let mut cache = DataUsageCache::default();
    cache.info.name = "catalog".into();
    let finished = NsScannerResp {
        update: None,
        final_: Some(Box::new(cache)),
    };
    let (result, _) = storage_stream(
        &mut peer.wire,
        drive.ns_scanner(
            &peer.ctx,
            DataUsageCache::default(),
            NSScannerOpts {
                updates: None,
                scan_mode: Default::default(),
                should_sleep: Box::new(|| false),
            },
        ),
        grid::HANDLER_NS_SCANNER,
        vec![
            update.marshal_msg(Vec::new()).unwrap(),
            finished.marshal_msg(Vec::new()).unwrap(),
        ],
        None,
    )
    .await;
    assert_eq!(result.unwrap().info.name, "catalog");
}

#[tokio::test]
async fn walk_dir_reports_the_listing_consumers_write_failure() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_WALK_DIR, DRIVE, 1);
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let (mut writer, reader) = tokio::io::duplex(16);
    drop(reader);
    let options = WalkDirOptions {
        bucket: "catalog".into(),
        base_dir: "reports/".into(),
        ..Default::default()
    };
    let (result, _) = storage_stream(
        &mut peer.wire,
        storage.walk_dir(&peer.ctx, options, &mut writer),
        grid::HANDLER_WALK_DIR,
        vec![b"metacache block".to_vec()],
        None,
    )
    .await;
    assert_eq!(
        result.unwrap_err().downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::BrokenPipe
    );
}

#[tokio::test]
async fn check_parts_returns_a_drive_error_instead_of_an_empty_verdict() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_CHECK_PARTS3, DRIVE, 1);
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let (result, _) = storage_stream(
        &mut peer.wire,
        storage.check_parts(&peer.ctx, "catalog".into(), "missing.csv".into(), FileInfo::default()),
        grid::HANDLER_CHECK_PARTS3,
        Vec::new(),
        Some(StorageError::FileNotFound),
    )
    .await;
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::FileNotFound)
    );
}
