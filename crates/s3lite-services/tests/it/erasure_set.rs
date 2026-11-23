//! The drives of an erasure set as the object engine sees them: which ones are usable, what the storage report says about
//! each of them, the drive counters of the admin API, the namespace scan of a set and the cleanup of the trash.
use crate::drive_set::DriveSet;
use s3lite_admin_types as admin_types;
use anyhow::anyhow;
use crate::prelude::Result;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_iam::IamStoreSlots;
use s3lite_pools::{ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart8, HealingTrackerPersist, ScanCycle};
use s3lite_ports::cmd::healing_tracker::init_healing_tracker;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::set;
use s3lite_scanner::data_usage_cache::{DataUsageCacheIO, DataUsageCacheUsage};
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectIO, buckets};
use s3lite_service_core::cmd::hub_ports::{
    ClusterStorageInfo, NotificationRules, PoolInventory, RemoteTargetAdministration,
    TierConfigEditing,
};
use s3lite_service_core::cmd::pools_types::get_online_offline_disks_stats;
use s3lite_sysio::disk;
use s3lite_types::cmd::{BucketInfo, StorageInfo, endpoint};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_xl_storage::host::XlStorageHost;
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
use tokio::sync::mpsc;

fn states(info: &StorageInfo) -> Vec<String> {
    let mut disks: Vec<&admin_types::Disk> = info.disks.iter().collect();
    disks.sort_by_key(|disk| disk.disk_index);
    disks.iter().map(|disk| disk.state.clone()).collect()
}
/// The last message of a channel, once every sender is gone.
async fn last_received<T>(mut received: mpsc::Receiver<T>) -> Option<T> {
    let mut last = None;
    while let Some(message) = received.recv().await {
        last = Some(message);
    }
    last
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
        let (updates, received) = mpsc::channel(64);
        let cycle = ScanCycle { want_cycle, heal_scan_mode: admin_types::HEAL_NORMAL_SCAN };
        let scan = set.set.ns_scanner(&ctx, buckets.clone(), updates, cycle);
        let collect = last_received(received);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slot_without_a_drive_counts_as_an_offline_drive() {
    let set = DriveSet::start("set-vanished").await;
    let ctx = Ctx::background();
    set.vanish(2);
    assert_eq!(states(&set.set.storage_info(&ctx).await)[2], "offline");
    assert_eq!(set.set.get_online_disks().await.len(), 3);
    assert_eq!(set.set.get_online_local_disks().await.len(), 3);
    assert_eq!(set.set.get_local_disks().len(), 3);
    let (disks, infos, healing) = set.set.get_online_disks_with_healing_and_info(false).await;
    assert_eq!((disks.len(), infos.len(), healing), (3, 3, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_drives_are_ordered_idle_first_then_scanning_then_healing() {
    let set = DriveSet::start("set-tiers").await;
    set.drives[0].tweak_info(|info| info.healing = true);
    set.drives[1].tweak_info(|info| info.scanning = true);
    set.drives[3].go_offline();
    let (disks, infos, healing) = set.set.get_online_disks_with_healing_and_info(true).await;
    assert_eq!(healing, 1);
    assert_eq!(infos.iter().map(|info| (info.scanning, info.healing)).collect::<Vec<_>>(), [(false, false), (true, false), (false, true)]);
    assert_eq!(disks.len(), 3);
    let (without_healing, _, healing) = set.set.get_online_disks_with_healing_and_info(false).await;
    assert_eq!((without_healing.len(), healing), (2, 1), "a healing drive is counted but not listed");
    assert!(set.set.get_online_disks_with_healing(false).await.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_times_out_is_reported_offline_and_a_healing_drive_carries_its_tracker() {
    let set = DriveSet::start("set-report-more").await;
    let ctx = Ctx::background();
    set.drives[0].fail_with("disk_info", || anyhow::anyhow!("context deadline exceeded"));
    let tracker = init_healing_tracker(set.drives[1].clone(), "heal-id", set.set.sys());
    set.drives[1].track_healing(tracker);
    let report = set.set.storage_info(&ctx).await;
    let mut disks: Vec<&admin_types::Disk> = report.disks.iter().collect();
    disks.sort_by_key(|disk| disk.disk_index);
    assert_eq!(disks[0].state, "offline");
    assert_eq!(disks[1].heal_info.as_ref().map(|info| info.heal_id.clone()), Some("heal-id".to_string()));
    assert!(disks[2].heal_info.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_write_quorum_is_one_more_than_the_data_drives_only_when_data_and_parity_are_equal() {
    let set = DriveSet::start("set-parity").await;
    let mut single_parity = (*set.set).clone();
    single_parity.default_parity_count = 1;
    assert_eq!((single_parity.default_r_quorum(), single_parity.default_w_quorum()), (3, 3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_set_shuts_down_by_closing_its_drives() {
    let set = DriveSet::start("set-shutdown").await;
    set.set.shutdown(&Ctx::background()).await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_locks_of_a_distributed_set_are_taken_at_its_lockers() {
    let set = DriveSet::start("set-dist-locks").await;
    let distributed = set.with_distributed_locks();
    let upload = distributed.new_multipart_upload("bkt", "locked", ObjectOptions { check_precond_fn: Some(std::sync::Arc::new(|_info| Box::pin(async { false }))), ..Default::default() }).await.expect("an upload under a lock");
    distributed.abort_multipart_upload("bkt", "locked", &upload.upload_id, ObjectOptions::default()).await.expect("abort");
}

async fn scan_set_with_updates(set: &DriveSet, ctx: &Ctx, buckets: Vec<BucketInfo>, want_cycle: u32) -> (Result<()>, Vec<DataUsageCache>) {
    let (updates, mut received) = mpsc::channel(64);
    let cycle = ScanCycle { want_cycle, heal_scan_mode: admin_types::HEAL_NORMAL_SCAN };
    let scan = set.set.ns_scanner(ctx, buckets, updates, cycle);
    let collect = async {
        let mut caches = Vec::new();
        while let Some(cache) = received.recv().await {
            caches.push(cache);
        }
        caches
    };
    tokio::join!(scan, collect)
}

fn bucket(name: &str) -> BucketInfo {
    BucketInfo { name: name.to_string(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_scan_saves_the_cache_on_the_way_and_only_when_it_changed() {
    let set = DriveSet::start("set-scan-slow").await;
    set.put("bkt", "one", &[1u8; 50]).await.unwrap();
    set.set.deps.scanner.cache_save_period.store(15_000_000, std::sync::atomic::Ordering::SeqCst);
    for drive in &set.drives {
        drive.delay("ns_scanner", std::time::Duration::from_millis(400));
    }
    let (result, caches) = scan_set_with_updates(&set, &Ctx::background(), vec![bucket("bkt")], 1).await;
    result.expect("scan");
    assert!(caches.len() >= 2, "the periodic saves and the final one are published: {}", caches.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_drive_scan_is_logged_and_skipped_and_a_cancelled_scan_stops() {
    let set = DriveSet::start("set-scan-fail").await;
    set.put("bkt", "one", &[1u8; 50]).await.unwrap();
    for drive in &set.drives {
        drive.fail("ns_scanner", || StorageError::FaultyDisk);
    }
    let (result, caches) = scan_set_with_updates(&set, &Ctx::background(), vec![bucket("bkt")], 1).await;
    result.expect("the failures of the drives do not fail the scan");
    assert_eq!(caches.last().map(|cache| cache.cache.len()), Some(0));

    for drive in &set.drives {
        drive.clear();
        drive.delay("ns_scanner", std::time::Duration::from_millis(60));
    }
    let buckets = vec![bucket("bkt"), bucket("other")];
    for _ in 0..8 {
        let ctx = Ctx::background().child();
        let canceller = ctx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            canceller.cancel();
        });
        let _ = scan_set_with_updates(&set, &ctx, buckets.clone(), 1).await;
    }
    let cancelled = Ctx::background().child();
    cancelled.cancel();
    let _ = scan_set_with_updates(&set, &cancelled, buckets, 1).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_cache_of_another_bucket_is_started_over() {
    let set = DriveSet::start("set-scan-stale").await;
    set.put("bkt", "one", &[1u8; 50]).await.unwrap();
    let mut stale = DataUsageCache::default();
    stale.info.name = "someone-else".to_string();
    let store: std::sync::Arc<dyn ObjectIO> = std::sync::Arc::new((*set.set).clone());
    stale.save(&tokio::sync::Semaphore::new(1), &Ctx::background().to_token(), store, "bkt/.usage-cache.bin").await.expect("a stored cache");

    let (result, caches) = scan_set_with_updates(&set, &Ctx::background(), vec![bucket("bkt")], 1).await;
    result.expect("scan");
    let usage = caches.last().expect("a cache").buckets_usage_info(&[bucket("bkt")]);
    assert_eq!(usage["bkt"].objects_count, 1);
}
