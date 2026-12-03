use super::*;
use crate::admin_types::HEAL_NORMAL_SCAN;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_time::Timestamp;
use std::time::Duration;
use tokio::sync::mpsc;

async fn scan(set: &ErasureObjects, ctx: &Ctx, cycle: u32) -> DataUsageCache {
    let buckets = ["billing", "reports"].map(|name| BucketInfo { name: name.into(), ..Default::default() });
    let (updates, mut receiver) = mpsc::channel(1);
    let cycle = ScanCycle { want_cycle: cycle, heal_scan_mode: HEAL_NORMAL_SCAN };
    let (status, latest) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(set.ns_scanner(ctx, buckets.to_vec(), updates, cycle), async {
            let mut latest = None;
            while let Some(next) = receiver.recv().await {
                latest = Some(next);
            }
            latest
        })
    }).await.unwrap();
    status.unwrap();
    latest.expect("the scan publishes its final totals")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_reuses_the_previous_total_when_one_bucket_temporarily_fails() {
    let disks: Vec<_> = (0..4).map(|_| {
        let disk = drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Ok(DiskInfo::default()));
        Arc::new(disk)
    }).collect();
    let set = erasure_set(disks.iter().cloned().map(|disk| Some(disk as Arc<dyn StorageAPI>)).collect());
    let ctx = Ctx::background();
    for disk in &disks {
        disk.report_usage("billing", Ok(DataUsageEntry { objects: 1, size: 1024, ..Default::default() }));
        disk.report_usage("reports", Ok(DataUsageEntry { objects: 2, size: 4096, ..Default::default() }));
    }
    let first = scan(&set, &ctx, 8).await;
    assert_eq!(first.info.next_cycle, 8);
    assert_eq!(first.find("billing").unwrap().size, 1024);
    assert_eq!(first.find("reports").unwrap().size, 4096);

    for disk in &disks {
        disk.report_usage("billing", Err(StorageError::FaultyDisk));
        disk.report_usage("reports", Ok(DataUsageEntry { objects: 3, size: 8192, ..Default::default() }));
    }
    let second = scan(&set, &ctx, 9).await;
    assert_eq!(second.info.next_cycle, 9);
    assert_eq!(second.find("billing").unwrap().size, 1024);
    assert_eq!(second.find("reports").unwrap().size, 8192);
    let scanned: Vec<_> = disks.iter().flat_map(|disk| disk.scanned()).collect();
    assert_eq!(scanned.iter().filter(|(_, cycle, _)| *cycle == 8).count(), 2);
    assert_eq!(scanned.iter().filter(|(_, cycle, _)| *cycle == 9).count(), 2);
}

#[tokio::test]
async fn an_offline_set_exits_scanning_without_publishing_totals() {
    let set = erasure_set(vec![None; 4]);
    let ctx = Ctx::background();
    let cycle = ScanCycle { want_cycle: 8, heal_scan_mode: HEAL_NORMAL_SCAN };
    let (updates, mut receiver) = mpsc::channel(1);
    let bucket = BucketInfo { name: "reports".into(), ..Default::default() };
    set.ns_scanner(&ctx, vec![bucket], updates, cycle).await.unwrap();
    assert!(receiver.recv().await.is_none());
}

#[tokio::test]
async fn scanning_a_set_without_buckets_closes_the_updates_channel() {
    let set = erasure_set(vec![None; 4]);
    let ctx = Ctx::background();
    let cycle = ScanCycle { want_cycle: 1, heal_scan_mode: HEAL_NORMAL_SCAN };
    let (updates, mut receiver) = mpsc::channel(1);
    set.ns_scanner(&ctx, Vec::new(), updates, cycle).await.unwrap();
    assert!(receiver.recv().await.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_longer_than_the_cache_save_period_publishes_the_totals_it_holds() {
    use std::sync::atomic::Ordering;

    let disks: Vec<_> = (0..4).map(|_| {
        let disk = drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Ok(DiskInfo::default()));
        Arc::new(disk)
    }).collect();
    let set = erasure_set(disks.iter().cloned().map(|disk| Some(disk as Arc<dyn StorageAPI>)).collect());
    for disk in &disks {
        disk.report_usage("billing", Ok(DataUsageEntry { objects: 1, size: 1024, ..Default::default() }));
        disk.report_usage("reports", Ok(DataUsageEntry { objects: 2, size: 4096, ..Default::default() }));
    }
    set.deps.scanner.cache_save_period.store(1, Ordering::SeqCst);
    let cache = scan(&set, &Ctx::background(), 4).await;
    set.deps.scanner.cache_save_period.store(30_000_000_000, Ordering::SeqCst);

    assert_eq!(cache.find("billing").unwrap().size, 1024);
    assert_eq!(cache.find("reports").unwrap().size, 4096);
    assert_eq!(cache.info.next_cycle, 4);
}

#[tokio::test]
async fn a_scanner_takes_no_further_bucket_once_the_scan_is_canceled() {
    let disks: Vec<_> = (0..4).map(|_| {
        let disk = drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Ok(DiskInfo::default()));
        disk.cancel_context_on_scan();
        Arc::new(disk)
    }).collect();
    let set = erasure_set(disks.iter().cloned().map(|disk| Some(disk as Arc<dyn StorageAPI>)).collect());
    let ctx = Ctx::background();
    let buckets = vec![BucketInfo { name: "billing".into(), ..Default::default() }];
    let (updates, mut receiver) = mpsc::channel(1);

    set.ns_scanner(&ctx, buckets, updates, ScanCycle { want_cycle: 6, heal_scan_mode: HEAL_NORMAL_SCAN }).await.unwrap();

    assert!(ctx.err().is_some(), "the drive canceled the scan of the set");
    let scanned: Vec<_> = disks.iter().flat_map(|disk| disk.scanned()).collect();
    assert_eq!(scanned.len(), 1, "the scanner that scanned the bucket leaves the queue to the others");
    let mut latest = None;
    while let Some(next) = receiver.recv().await {
        latest = Some(next);
    }
    let cache = latest.expect("the saver still publishes the totals of a canceled scan");
    assert_eq!(cache.info.next_cycle, 6);
    assert!(cache.cache.is_empty(), "the canceled scan counted no bucket");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cache_left_by_a_different_bucket_is_not_counted_for_this_bucket() {
    let disks: Vec<_> = (0..4).map(|_| {
        let disk = drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Ok(DiskInfo::default()));
        Arc::new(disk)
    }).collect();
    let set = erasure_set(disks.iter().cloned().map(|disk| Some(disk as Arc<dyn StorageAPI>)).collect());
    let ctx = Ctx::background();
    for disk in &disks {
        disk.report_usage("billing", Ok(DataUsageEntry { objects: 1, size: 1024, ..Default::default() }));
        disk.report_usage("reports", Ok(DataUsageEntry { objects: 2, size: 4096, ..Default::default() }));
    }
    // The name of the bucket came back to it after the bucket was renamed away: the cache object on the
    // drives still describes the old bucket and carries that bucket's totals.
    let mut stale = DataUsageCache {
        info: DataUsageCacheInfo { name: "renamed-away".into(), last_update: Timestamp::from_secs_nanos(1_650_000_000, 0), ..Default::default() },
        cache: HashMap::new(),
    };
    stale.replace("renamed-away", "", DataUsageEntry { objects: 9, size: 999_999, ..Default::default() });
    let saves = &set.deps.scanner.max_concurrent_scanner_saves;
    stale.save(saves, &ctx.to_token(), Arc::new(set.clone()) as Arc<dyn ObjectIO>, &path_join(&["reports", DATA_USAGE_CACHE_NAME])).await.unwrap();

    let total = scan(&set, &ctx, 3).await;
    let scanned: Vec<_> = disks.iter().flat_map(|disk| disk.scanned()).collect();
    assert_eq!(
        scanned.iter().filter(|(name, _, _)| name == "reports").count(),
        1,
        "the bucket is scanned under its own name, not the one its cache carries: {scanned:?}"
    );
    assert_eq!(total.find("reports").unwrap().size, 4096, "the scan recounted the bucket from scratch");
    assert!(total.find("renamed-away").is_none(), "the totals of the renamed-away bucket stay out of the set: {:?}", total.cache.keys().collect::<Vec<_>>());
}

#[tokio::test]
async fn a_scanner_that_finds_the_scan_canceled_takes_no_further_bucket() {
    let usable = drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Ok(DiskInfo::default()));
    usable.cancel_context_on_scan();
    let canceled = Arc::new(usable);
    let offline = Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Err(StorageError::DiskNotFound)));
    let set = erasure_set(vec![
        Some(canceled.clone() as Arc<dyn StorageAPI>),
        Some(offline.clone() as Arc<dyn StorageAPI>),
        Some(offline.clone() as Arc<dyn StorageAPI>),
        Some(offline as Arc<dyn StorageAPI>),
    ]);
    let ctx = Ctx::background();
    let buckets = ["billing", "invoices", "reports"].map(|name| BucketInfo { name: name.into(), ..Default::default() }).to_vec();
    let (updates, mut receiver) = mpsc::channel(1);

    set.ns_scanner(&ctx, buckets, updates, ScanCycle { want_cycle: 7, heal_scan_mode: HEAL_NORMAL_SCAN }).await.unwrap();

    assert!(ctx.err().is_some(), "the one usable drive canceled the scan of the set");
    assert_eq!(canceled.scanned().len(), 1, "the scanner that canceled leaves the queue instead of taking the next bucket");
    let mut latest = None;
    while let Some(next) = receiver.recv().await {
        latest = Some(next);
    }
    let cache = latest.expect("the saver still publishes the totals of a canceled scan");
    assert_eq!(cache.info.next_cycle, 7);
    assert!(cache.cache.is_empty(), "the buckets left in the queue were never scanned: {:?}", cache.cache.keys().collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_that_cannot_deliver_its_totals_stops_when_the_request_is_canceled() {
    use std::sync::atomic::Ordering;

    const BUCKETS: [&str; 8] = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta"];
    let usable = drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Ok(DiskInfo::default()));
    for bucket in BUCKETS {
        usable.report_usage(bucket, Ok(DataUsageEntry { objects: 1, size: 1024, ..Default::default() }));
    }
    usable.pause_first_scan();
    let usable = Arc::new(usable);
    let offline = Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Err(StorageError::DiskNotFound)));
    let set = erasure_set(vec![
        Some(usable.clone() as Arc<dyn StorageAPI>),
        Some(offline.clone() as Arc<dyn StorageAPI>),
        Some(offline.clone() as Arc<dyn StorageAPI>),
        Some(offline as Arc<dyn StorageAPI>),
    ]);

    // The saver owns the totals of the set and hands them to a caller that must read them. The one
    // publication this test is given is never read, so the saver parks inside that publish and stops
    // draining the reports of the scan. The scanner of the one usable drive parks handing the report
    // of its first bucket to that saver, and the canceled request is the only way out of it.
    set.deps.scanner.cache_save_period.store(1, Ordering::SeqCst);
    let (updates, mut published) = mpsc::channel(1);
    updates.send(DataUsageCache::default()).await.unwrap();
    let ctx = Ctx::background();
    let buckets: Vec<_> = BUCKETS.iter().map(|name| BucketInfo { name: (*name).into(), ..Default::default() }).collect();

    let scan = {
        let (scanned_set, scan_ctx) = (set.clone(), ctx.clone());
        tokio::spawn(async move { scanned_set.ns_scanner(&scan_ctx, buckets, updates, ScanCycle { want_cycle: 7, heal_scan_mode: HEAL_NORMAL_SCAN }).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    ctx.cancel();

    let mut totals = None;
    while let Some(next) = published.recv().await {
        totals = Some(next);
    }
    scan.await.unwrap().unwrap();

    assert!(ctx.err().is_some(), "the request of the scan was canceled");
    let scanned = usable.scanned();
    assert_eq!(scanned.len(), 1, "the scanner leaves where it handed over the totals of a bucket instead of taking the next one: {scanned:?}");
    let cache = totals.expect("the saver still publishes the totals of the set it holds");
    assert_eq!(cache.info.next_cycle, 7);
}
