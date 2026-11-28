use super::*;
use crate::cmd::AppState;
use crate::scanner_drive_tests::TempDrive;
use std::sync::atomic::AtomicUsize;
use s3lite_types::cmd::DiskInfo;
use s3lite_types::reloc::usage_cache::SizeSummary;

fn data_scan(drive: Arc<XlStorage>, bucket: &str) -> DataFolderScan {
    let app = Box::leak(Box::new(AppState::new()));
    let mut cache = DataUsageCache::default();
    cache.info.name = bucket.to_owned();
    cache.info.next_cycle = 7;
    DataFolderScan {
        svc: ScannerService::of(app),
        disks: Vec::new(),
        drive,
        cache,
        get_size: Arc::new(|item| Ok(SizeSummary {
            total_size: std::fs::metadata(&item.path)?.len() as i64,
            ..Default::default()
        })),
        scan_mode: admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| false),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_successful_bucket_scan_replaces_the_usage_and_keeps_the_cycle() {
    let temp = TempDrive::new();
    temp.write("bucket/object", b"object data");
    let scan = data_scan(temp.drive(DiskInfo::default), "bucket");
    let (cache, result) = scan.run(&Ctx::background()).await;
    result.unwrap();
    let usage = cache.size_recursive("bucket").unwrap();
    assert_eq!((usage.objects, usage.size), (1, 11));
    assert_eq!(cache.info.next_cycle, 7);
    assert_ne!(cache.info.last_update, Timestamp::default());
}

#[tokio::test]
async fn a_scan_of_an_empty_name_or_the_root_preserves_the_input_cache() {
    let temp = TempDrive::new();
    let drive = temp.drive(DiskInfo::default);
    for name in ["", DATA_USAGE_ROOT] {
        let (cache, result) = data_scan(drive.clone(), name).run(&Ctx::background()).await;
        assert_eq!(result.unwrap_err().to_string(), "internal error: root scan attempted");
        assert_eq!((cache.info.name.as_str(), cache.info.next_cycle), (name, 7));
    }
}

#[tokio::test]
async fn a_missing_bucket_is_empty_and_a_canceled_scan_preserves_the_input_cache() {
    let temp = TempDrive::new();
    let drive = temp.drive(DiskInfo::default);
    let ctx = Ctx::background().child();
    let (cache, result) = data_scan(drive.clone(), "vanished").run(&ctx).await;
    result.unwrap();
    assert_eq!(cache.size_recursive("vanished").unwrap().objects, 0);
    assert_ne!(cache.info.last_update, Timestamp::default());
    ctx.cancel();
    let (cache, result) = data_scan(drive, "bucket").run(&ctx).await;
    assert_eq!(result.unwrap_err().to_string(), "context canceled");
    assert_eq!(cache.info.next_cycle, 7);
}

#[cfg(unix)]
#[tokio::test]
async fn a_directory_read_failure_preserves_the_previous_cache() {
    let temp = TempDrive::new();
    temp.cyclic_link("bucket");
    let mut scan = data_scan(temp.drive(DiskInfo::default), "bucket");
    scan.cache.replace("bucket/doc", "bucket", DataUsageEntry { size: 9, ..Default::default() });
    let (cache, result) = scan.run(&Ctx::background()).await;
    assert!(result.is_err());
    assert_eq!(cache.find("bucket/doc").unwrap().size, 9);
    assert_eq!(cache.info.last_update, Timestamp::default());
}

#[test]
fn heal_checks_stop_when_the_drive_starts_healing_itself() {
    let temp = TempDrive::new();
    let reads = Arc::new(AtomicUsize::new(0));
    let counter = reads.clone();
    let drive = temp.drive(move || DiskInfo {
        healing: counter.fetch_add(1, Ordering::SeqCst) == 1,
        ..Default::default()
    });
    let mut scan = data_scan(drive, "bucket");
    scan.svc.app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    scan.svc.scanner.heal_object_select.store(8, Ordering::SeqCst);
    let ctx = Ctx::background();
    let scanner = scan.folder_scanner(&ctx, "drive".into(), Arc::new(|_| {}));
    assert_eq!(scanner.heal_object_select, 8);
    assert!((scanner.should_heal)());
    assert!(!(scanner.should_heal)());
    assert!(!(scanner.should_heal)());
    assert_eq!(reads.load(Ordering::SeqCst), 2);

    scan.cache.info.skip_healing = true;
    let scanner = scan.folder_scanner(&ctx, "drive".into(), Arc::new(|_| {}));
    assert_eq!(scanner.heal_object_select, 0);
    assert!(!(scanner.should_heal)());
    assert_eq!(reads.load(Ordering::SeqCst), 2);
}
