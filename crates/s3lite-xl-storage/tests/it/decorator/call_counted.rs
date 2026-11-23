use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{DeleteVersionOpts, NSScannerOpts, RenameMove, StoragePath};
use s3lite_types::cmd::{DeleteOptions, DiskInfoOptions, FileInfoVersions};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_xl_storage::cmd::{OsMetrics, XlStorageDiskIDCheck, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, WalkDirWriter, XlStorageHost};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use crate::decorator::slow_meta::SlowMeta;
use crate::decorator::reentrant::Reentrant;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_outlasts_the_drive_deadline_is_abandoned_and_counted_as_a_timeout() {
    let directory = unformatted_dir("timeout");
    let host: Arc<dyn XlStorageHost> = Arc::new(SlowMeta(DefaultXlStorageHost::new()));
    let xl = new_xl_storage(endpoint(&directory, 0, 0, 0), false, host, sys()).unwrap();
    let guard = Drive { dir: directory, xl: xl.clone(), disk: new_xl_storage_disk_id_check(xl, false) };
    guard.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();

    let started = std::time::Instant::now();
    let error = guard
        .api()
        .write_metadata(&ctx(), String::new(), StoragePath::new(BUCKET, "obj"), object_version("obj", "", 1))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("deadline exceeded"), "{error:#}");
    assert!(started.elapsed() < Duration::from_millis(400), "the call did not wait for the slow work");
    let info = guard.api().disk_info(&ctx(), DiskInfoOptions { metrics: true, no_op: true, ..Default::default() }).await.unwrap();
    assert_eq!(info.metrics.total_errors_timeout, 1);
    assert_eq!(info.metrics.total_errors_availability, 1, "a timeout is an availability error as well");
    assert_eq!(info.metrics.total_waiting, 0, "the abandoned call no longer waits");
}

fn unformatted_dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("s3lite-xl-it-{tag}-{}", std::process::id()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_made_from_inside_a_tracked_call_is_counted_but_does_not_wait_again() {
    let directory = unformatted_dir("reenter");
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    std::fs::write(directory.join(".minio.sys/format.json"), format_json("disk-a", layout, "SIPMOD+PARITY")).unwrap();
    let host = Arc::new(Reentrant {
        disk: OnceLock::new(),
        bus: s3lite_kernel::domain::kernel::pubsub::new(8),
        os: OsMetrics::default(),
        seen: Mutex::new(Vec::new()),
        scanner_sleeps: Mutex::new(None),
    });
    let xl = new_xl_storage(endpoint(&directory, 0, 0, 0), false, host.clone(), sys()).unwrap();
    let disk = new_xl_storage_disk_id_check(xl.clone(), false);
    host.disk.set(disk.clone()).ok();
    let guard = Drive { dir: directory, xl, disk: disk.clone() };

    guard.api().walk_dir(&ctx(), WalkDirOptions::default(), &mut tokio::io::sink()).await.unwrap();
    assert_eq!(*host.seen.lock().unwrap(), vec![(true, 1)], "only the walk waits, not the call it makes");
    let options = NSScannerOpts { updates: None, scan_mode: Default::default(), should_sleep: Box::new(|| false) };
    guard.api().ns_scanner(&ctx(), DataUsageCache::default(), options).await.unwrap();
    assert_eq!(*host.scanner_sleeps.lock().unwrap(), Some(true), "the hook asks the host whether the scanner should sleep");
    let info = guard
        .api()
        .disk_info(&ctx(), DiskInfoOptions { metrics: true, ..Default::default() })
        .await
        .unwrap();
    assert_eq!(info.metrics.api_calls["StatVol"], 1, "the nested call is counted");
    assert_eq!(info.metrics.total_waiting, 0);
}
