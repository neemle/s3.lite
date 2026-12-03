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