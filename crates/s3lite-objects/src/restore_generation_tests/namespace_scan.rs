use super::*;
use crate::admin_types::HEAL_NORMAL_SCAN;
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
