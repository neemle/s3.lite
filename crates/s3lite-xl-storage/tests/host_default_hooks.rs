//! The default engine hooks, reached through the drive: a host that only switches CI mode on (so a drive on the root
//! filesystem may be opened) and leaves the four hooks at their defaults.
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_types::cmd::{NewEndpoint, StorageError};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::dataUsageCache;
use s3lite_xl_storage::cmd::newXLStorage;
use s3lite_xl_storage::cmd::osMetrics;
use s3lite_xl_storage::host::{DefaultXlStorageHost, NsScanRequest, TraceBus, XlStorageHost};
use std::sync::atomic::Ordering;
use std::sync::Arc;

struct CiOnly(DefaultXlStorageHost);
#[async_trait]
impl XlStorageHost for CiOnly {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &osMetrics {
        self.0.os_metrics()
    }
}

fn ci_only() -> Arc<dyn XlStorageHost> {
    Arc::new(CiOnly(DefaultXlStorageHost::new()))
}

struct TmpDir(std::path::PathBuf);
impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn drive_dir(tag: &str) -> TmpDir {
    TmpDir(std::env::temp_dir().join(format!("s3lite-xl-defhooks-{}-{}", tag, std::process::id())))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_scanner_the_scan_fails_and_the_drive_stays_balanced() {
    let dir = drive_dir("scan");
    let xl = newXLStorage(NewEndpoint(dir.0.to_str().unwrap()).unwrap(), false, ci_only(), SysDirs::new(".minio.sys").unwrap()).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let cache = dataUsageCache::default();
    let r = xl
        .NSScanner(
            &Ctx::background(),
            NsScanRequest {
                cache,
                updates: Some(tx),
                scanMode: admin_types::HealScanMode::default(),
                weSleep: Arc::new(|| false),
            },
        )
        .await;
    let err = r.unwrap_err();
    assert!(err.to_string().contains("not installed"), "{err:#}");
    assert!(rx.recv().await.is_none(), "the updates channel is closed");
    assert_eq!(xl.scanning.load(Ordering::SeqCst), 0, "the scan count is released");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_walker_the_walk_fails() {
    let dir = drive_dir("walk");
    let xl = newXLStorage(NewEndpoint(dir.0.to_str().unwrap()).unwrap(), false, ci_only(), SysDirs::new(".minio.sys").unwrap()).unwrap();
    let err = xl
        .WalkDir(
            &Ctx::background(),
            WalkDirOptions::default(),
            Box::new(tokio::io::sink()),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not installed"), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_default_migration_reads_format_json_as_it_is() {
    let dir = drive_dir("format");
    std::fs::create_dir_all(dir.0.join(".minio.sys")).unwrap();
    let format = concat!(
        r#"{"version":"1","format":"xl","id":"d","#,
        r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"SIPMOD+PARITY"}}"#
    );
    std::fs::write(dir.0.join(".minio.sys/format.json"), format).unwrap();
    let mut ep = NewEndpoint(dir.0.to_str().unwrap()).unwrap();
    (ep.PoolIdx, ep.SetIdx, ep.DiskIdx) = (0, 0, 0);
    let xl = newXLStorage(ep, false, ci_only(), SysDirs::new(".minio.sys").unwrap()).unwrap();
    assert_eq!(xl.GetDiskID().unwrap(), "disk-a");
    assert_eq!(
        std::fs::read_to_string(dir.0.join(".minio.sys/format.json")).unwrap(),
        format,
        "the file is untouched"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_default_migration_of_a_drive_without_format_json_opens_unformatted() {
    let dir = drive_dir("noformat");
    let xl = newXLStorage(NewEndpoint(dir.0.to_str().unwrap()).unwrap(), false, ci_only(), SysDirs::new(".minio.sys").unwrap()).unwrap();
    let err = xl.GetDiskID().unwrap_err();
    assert!(s3lite_errkit::has(&err, &StorageError::UnformattedDisk), "{err:#}");
}
