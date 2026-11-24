use s3lite_grid::internal::grid::RemoteErr;
use crate::cmd::STORAGE_DISK_INFO_RPC;
use std::sync::Arc;
use crate::it_tests::storage_calls::constants::DISK;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::*;
use s3lite_types::cmd::*;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use crate::it_tests::storage_calls::serve_metadata::pair;

// The calls that open a stream or ask the drive over the grid cannot start when the context of the caller is over:
// every one of them fails with an error and none leaves a call behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_grid_calls_of_a_caller_that_has_ended_fail_before_the_drive_is_asked() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    let ended = Ctx::background().child();
    ended.cancel();

    assert!(api.list_dir(&ended, String::new(), StoragePath::new("vol", "dir"), 1).await.is_err());
    assert!(api.check_parts(&ended, "vol".into(), "obj".into(), FileInfo::default()).await.is_err());
    let scan = NSScannerOpts { updates: None, scan_mode: s3lite_admin_types::HealScanMode(1), should_sleep: Box::new(|| false) };
    assert!(api.ns_scanner(&ended, DataUsageCache::default(), scan).await.is_err());
    assert!(api.disk_info(&ended, DiskInfoOptions::default()).await.is_err());
    let (writer, _reader) = tokio::io::duplex(1024);
    assert!(api.walk_dir(&ended, WalkDirOptions::default(), &mut { writer }).await.is_err());
    grid.cleanup();
}

// A drive that answers the info call with an error: the call fails with it, cached or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_fails_its_info_call_fails_the_caller() {
    let (grid, client) = pair().await;
    let api: &dyn StorageAPI = &client;
    STORAGE_DISK_INFO_RPC
        .register_handler(&grid.managers[1], Arc::new(|_: &mut DiskInfoOptions| (DiskInfo::default(), Some(RemoteErr(StorageError::FaultyDisk.to_string())))), &[DISK])
        .unwrap();

    let error = api.disk_info(&Ctx::background(), DiskInfoOptions { no_op: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, StorageError>(&error), Some(&StorageError::FaultyDisk));
    assert!(api.disk_info(&Ctx::background(), DiskInfoOptions::default()).await.is_err());
    grid.cleanup();
}
