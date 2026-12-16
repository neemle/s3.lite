use super::*;

// The writer task cancels its context as its last step, so waiting for that covers the whole task, the recording of a
// failed save included. The record has a context of its own: the failed save cancels that one earlier.
#[tokio::test]
async fn the_cache_writer_records_a_refused_save_before_it_cancels_its_context() {
    let mut disk = listing_disk(None, None);
    Arc::get_mut(&mut disk).unwrap().cache_writes = Some(Arc::new(CacheWrites {
        refuse: true,
        ..Default::default()
    }));
    let pools = pools_with_disks(vec![disk]);
    let options = ListPathOptions {
        id: "refused-listing".into(),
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

    assert!(record.get_err().await.is_some());
}
