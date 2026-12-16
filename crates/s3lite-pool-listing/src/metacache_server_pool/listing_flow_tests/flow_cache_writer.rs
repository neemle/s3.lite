use super::{CacheWrites, listing_disk, listing_options, pools_with_disks};
use crate::metacache_server_pool::ErasureServerPoolsMetacacheServerPool3;
use crate::{ErasureServerPools, ListPathOptions};
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;

// The writer task cancels its context as its last step, so waiting for that covers the whole task, both ways a save
// can end. The record has a context of its own: the save cancels that one earlier.
async fn run_cache_writer(refuse: bool) -> (Option<anyhow::Error>, usize) {
    let writes = Arc::new(CacheWrites {
        refuse,
        ..Default::default()
    });
    let mut disk = listing_disk(None, None);
    Arc::get_mut(&mut disk).unwrap().cache_writes = Some(writes.clone());
    let pools = pools_with_disks(vec![disk]);
    let options = ListPathOptions {
        id: "written-listing".into(),
        ..listing_options()
    };
    let record = pools.listing_record(&options, &Ctx::background());
    let writer_ctx = Ctx::background();
    let (entries, blocks) = tokio::sync::mpsc::channel(1);
    drop(entries);

    let saver = pools.server_pools[0].sets[0].clone();
    ErasureServerPools::spawn_cache_writer(saver, &writer_ctx, record.clone(), blocks);
    tokio::time::timeout(Duration::from_secs(3), writer_ctx.cancelled())
        .await
        .unwrap();

    let saved = writes.objects.lock().unwrap().len();
    (record.get_err().await, saved)
}

#[tokio::test]
async fn the_cache_writer_records_a_refused_save_before_it_cancels_its_context() {
    let (failure, saved) = run_cache_writer(true).await;

    assert!(failure.is_some());
    assert_eq!(saved, 0);
}

#[tokio::test]
async fn the_cache_writer_leaves_no_failure_after_an_accepted_save() {
    let (failure, saved) = run_cache_writer(false).await;

    assert!(failure.is_none(), "{failure:?}");
    assert!(saved > 0);
}
