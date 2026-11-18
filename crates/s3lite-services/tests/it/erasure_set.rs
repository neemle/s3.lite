//! The drives of an erasure set as the object engine sees them: which ones are usable, what the storage report says about
//! each of them, the drive counters of the admin API, the namespace scan of a set and the cleanup of the trash.
use crate::drive_set::DriveSet;
use s3lite_admin_types as admin_types;
use crate::prelude::*;
use tokio::sync::mpsc;

fn states(info: &StorageInfo) -> Vec<String> {
    let mut disks: Vec<&admin_types::Disk> = info.disks.iter().collect();
    disks.sort_by_key(|disk| disk.disk_index);
    disks.iter().map(|disk| disk.state.clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_storage_report_names_the_state_of_every_drive() {
    let set = DriveSet::start("set-report").await;
    let ctx = Ctx::background();
    let healthy = set.set.storage_info(&ctx).await;
    assert_eq!(healthy.backend.type_, admin_types::ERASURE);
    assert_eq!(states(&healthy), ["ok"; 4]);
    assert!(healthy.disks.iter().all(|disk| disk.total_space > 0 && disk.local));

    set.drives[0].go_offline();
    set.drives[1].fail("disk_info", || StorageError::CorruptedFormat);
    set.drives[2].fail("disk_info", || StorageError::UnformattedDisk);
    set.drives[3].fail("disk_info", || StorageError::DiskAccessDenied);
    assert_eq!(states(&set.set.storage_info(&ctx).await), ["offline", "corrupt", "unformatted", "permission-denied"]);
    let cases: [(fn() -> StorageError, &str); 3] = [(|| StorageError::FaultyDisk, "faulty"), (|| StorageError::DriveIsRoot, "root-mount"), (|| StorageError::CorruptedBackend, "corrupt")];
    for (error, state) in cases {
        set.drives[1].clear();
        set.drives[1].fail("disk_info", error);
        assert_eq!(states(&set.set.storage_info(&ctx).await)[1], state);
    }
    set.drives[1].clear();
    set.drives[1].fail("disk_info", || StorageError::FileNameTooLong);
    assert!(states(&set.set.storage_info(&ctx).await)[1].starts_with("unknown (cause:"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_report_of_the_local_drives_carries_the_metrics_when_asked() {
    let set = DriveSet::start("set-local").await;
    let ctx = Ctx::background();
    let report = set.set.local_storage_info(&ctx, true).await;
    assert_eq!(report.disks.len(), 4);
    assert!(report.disks.iter().all(|disk| disk.metrics.is_some()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drives_that_are_missing_or_healing_are_not_online_for_the_work_of_the_set() {
    let set = DriveSet::start("set-online").await;
    assert_eq!(set.set.get_online_disks().await.len(), 4);
    assert_eq!(set.set.get_online_local_disks().await.len(), 4);
    assert_eq!(set.set.get_local_disks().len(), 4);

    set.drives[0].go_offline();
    set.drives[1].tweak_info(|info| info.healing = true);
    assert_eq!(set.set.get_online_disks().await.len(), 2, "an offline drive and a healing drive do not count");
    assert_eq!(set.set.get_online_local_disks().await.len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_drive_counters_put_root_disks_with_the_offline_ones() {
    let drive = |endpoint: &str, state: &str, root_disk: bool| admin_types::Disk { endpoint: endpoint.to_string(), state: state.to_string(), root_disk, ..Default::default() };
    let ok = admin_types::DRIVE_STATE_OK;
    let (online, offline) = get_online_offline_disks_stats(&[drive("a", ok, false), drive("a", admin_types::DRIVE_STATE_UNFORMATTED, false), drive("a", admin_types::DRIVE_STATE_OFFLINE, false), drive("b", ok, false)]);
    assert_eq!((online["a"], offline["a"], online["b"], offline["b"]), (2, 1, 1, 0));
    // a root disk next to ordinary drives counts as offline, unless the host is only root disks or the offline drives already account for it
    let (online, offline) = get_online_offline_disks_stats(&[drive("a", ok, true), drive("a", ok, false)]);
    assert_eq!((online["a"], offline["a"]), (1, 1));
    let (online, offline) = get_online_offline_disks_stats(&[drive("a", ok, true), drive("a", ok, true)]);
    assert_eq!((online["a"], offline["a"]), (2, 0));
    let (online, offline) = get_online_offline_disks_stats(&[drive("a", ok, true), drive("a", admin_types::DRIVE_STATE_OFFLINE, false)]);
    assert_eq!((online["a"], offline["a"]), (1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_quorum_of_a_set_follows_its_parity() {
    let set = DriveSet::start("set-quorum").await;
    // four drives with parity two: as many data as parity drives, so the write quorum is one more than the data drives
    assert_eq!((set.set.default_r_quorum(), set.set.default_w_quorum()), (2, 3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_of_a_set_without_usable_drives_or_buckets_reports_nothing() {
    let set = DriveSet::start("set-scan-empty").await;
    let ctx = Ctx::background();
    let cycle = ScanCycle { want_cycle: 1, heal_scan_mode: admin_types::HEAL_NORMAL_SCAN };
    let (updates, mut received) = mpsc::channel(4);
    set.set.ns_scanner(&ctx, Vec::new(), updates.clone(), cycle).await.expect("nothing to scan");
    let bucket = BucketInfo { name: "bkt".to_string(), ..Default::default() };
    for drive in &set.drives {
        drive.go_offline();
    }
    set.set.ns_scanner(&ctx, vec![bucket], updates, cycle).await.expect("a set of offline drives is skipped");
    assert!(received.try_recv().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_of_a_set_publishes_the_usage_of_its_buckets_and_keeps_the_cache_between_cycles() {
    let set = DriveSet::start("set-scan").await;
    set.put("bkt", "one", &[1u8; 100]).await.unwrap();
    set.put("bkt", "dir/two", &[2u8; 5000]).await.unwrap();
    set.put("other", "three", &[3u8; 7]).await.unwrap();
    set.set.deps.scanner.cache_save_period.store(30_000_000, std::sync::atomic::Ordering::SeqCst);
    let buckets = vec![BucketInfo { name: "bkt".to_string(), ..Default::default() }, BucketInfo { name: "other".to_string(), ..Default::default() }];
    let ctx = Ctx::background();

    for want_cycle in [1, 2] {
        let (updates, mut received) = mpsc::channel(64);
        let cycle = ScanCycle { want_cycle, heal_scan_mode: admin_types::HEAL_NORMAL_SCAN };
        let scan = set.set.ns_scanner(&ctx, buckets.clone(), updates, cycle);
        let collect = async {
            let mut last = None;
            while let Some(cache) = received.recv().await {
                last = Some(cache);
            }
            last
        };
        let (scanned, last) = tokio::join!(scan, collect);
        scanned.expect("scan");
        let cache = last.expect("the final cache is published");
        assert_eq!(cache.info.next_cycle, want_cycle);
        let bucket_usage = cache.buckets_usage_info(&buckets);
        assert_eq!((bucket_usage["bkt"].objects_count, bucket_usage["bkt"].size), (2, 5100));
        assert_eq!(bucket_usage["other"].objects_count, 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_trash_of_a_local_drive_is_emptied() {
    let set = DriveSet::start("set-trash").await;
    for drive in 0..4 {
        let leftover = set.system_directory(drive).join("tmp").join(".trash").join("deleted-entry");
        std::fs::create_dir_all(leftover.join("inner")).unwrap();
        std::fs::write(leftover.join("inner").join("file"), b"x").unwrap();
    }
    set.set.cleanup_deleted_objects(&Ctx::background()).await;
    for drive in 0..4 {
        assert!(!set.system_directory(drive).join("tmp").join(".trash").join("deleted-entry").exists());
    }
}
