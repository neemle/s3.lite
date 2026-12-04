use super::*;
use crate::restore_generation_tests::erasure_set;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;

// The saver wakes on a ticker as well as on the reports of the scanners, so a tick can arrive when nothing was
// added since the previous save. It must then leave the cache alone instead of writing the same state again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_saver_writes_the_cache_again_only_when_a_scanner_changed_it() {
    let set = erasure_set(vec![None; 4]);
    set.deps.scanner.cache_save_period.store(1_000_000, Ordering::SeqCst);

    let (updates, mut published) = mpsc::channel(8);
    let (results, results_receiver) = mpsc::channel(4);
    results.send(DataUsageEntryInfo { name: "billing".into(), parent: DATA_USAGE_ROOT.into(), entry: DataUsageEntry { objects: 1, size: 1024, ..Default::default() } }).await.unwrap();

    let saver = CacheSaver { ctx: Ctx::background(), set, want_cycle: 7, updates };
    let running = tokio::spawn(saver.run(DataUsageCache::default(), results_receiver));

    let first = published.recv().await.expect("a tick publishes the totals the scanners delivered");
    assert_eq!(first.find("billing").map(|entry| entry.size), Some(1024));
    assert_eq!(first.info.next_cycle, 0, "the wanted cycle appears only in the save of a finished scan");

    // Many more ticks pass while no scanner reports anything: none of them may publish.
    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    drop(results);

    let last = published.recv().await.expect("the closed channel publishes the final state once");
    assert_eq!(last.info.next_cycle, 7);
    assert!(published.recv().await.is_none(), "the saver stops after the save of the closed channel");
    running.await.unwrap();
}

// The totals of a set are an ordinary object of the meta bucket, and its stored metadata names the
// drives that version was written across. When the drives of the set no longer match that many - the
// way manually moved disks leave it, which is what the objects layer calls out in its own message -
// reading the totals of the previous cycle answers with something that is neither "missing" nor "no
// read quorum", and the scan of the set is abandoned instead of starting over from empty totals.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_set_that_does_not_hold_the_drives_its_usage_cache_was_written_across_never_starts_a_scan() {
    use crate::admin_types::HEAL_NORMAL_SCAN;
    use crate::restore_generation_tests::drive::MetadataDrive;

    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(Ok(DiskInfo::default()))))
        .collect();
    let disks: Vec<_> = drives.iter().cloned().map(|drive| Some(drive as Arc<dyn StorageAPI>)).collect();
    let ctx = Ctx::background();

    // A cycle of a three-drive set wrote the totals of these drives: its version spans three of them.
    {
        let small = erasure_set(disks[..3].to_vec());
        let mut cache = DataUsageCache::default();
        cache.replace("billing", DATA_USAGE_ROOT, DataUsageEntry { objects: 1, size: 1024, ..Default::default() });
        let saves = &small.deps.scanner.max_concurrent_scanner_saves;
        cache.save(saves, &ctx.to_token(), Arc::new(small.clone()) as Arc<dyn ObjectIO>, DATA_USAGE_CACHE_NAME)
            .await
            .expect("a scan writes the totals of the set as an object of the meta bucket");
    }

    let mut read_back = DataUsageCache::default();
    read_back.load(&ctx.to_token(), Arc::new(erasure_set(disks[..3].to_vec())) as Arc<dyn ObjectIO>, DATA_USAGE_CACHE_NAME).await.unwrap();
    assert_eq!(read_back.find("billing").map(|entry| entry.size), Some(1024), "the same set reads its totals of the previous cycle back");

    // The same drives now answer to a four-drive set, which is where the scan of the cycle runs.
    let set = erasure_set(disks.clone());
    let (updates, mut published) = mpsc::channel(1);
    let error = NamespaceScan::new(set, ctx.clone(), ScanCycle { want_cycle: 3, heal_scan_mode: HEAL_NORMAL_SCAN }, false)
        .run(vec![BucketInfo { name: "reports".into(), ..Default::default() }], disks, updates)
        .await
        .expect_err("the totals of the previous cycle cannot be read");
    assert!(format!("{error:#}").contains("unexpected file distribution"), "the scan stops where the previous totals are read: {error:#}");
    assert!(published.recv().await.is_none(), "the set publishes no totals for a cycle it never started");
}
