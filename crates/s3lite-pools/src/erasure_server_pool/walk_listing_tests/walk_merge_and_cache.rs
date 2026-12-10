use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cached_bucket_list_is_answered_by_the_cache_the_node_installs() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();

    let buckets = pools.list_buckets(&ctx, BucketOptions { cached: true, ..Default::default() }).await.expect("the cache of the node lists the buckets");
    assert!(buckets.iter().any(|bucket| bucket.name == WRITABLE_BUCKET), "the cached list holds the bucket of the node: {buckets:?}");
    assert_eq!(buckets[0].created, at(1_700_000_000), "the cached list carries the creation time of the metadata");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bucket_list_of_drives_that_refuse_to_answer_their_volumes_fails() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.volume_listing_failure = Some(StorageError::DiskFull));
    let ctx = Ctx::background();

    let err = pools.list_buckets(&ctx, BucketOptions::default()).await.expect_err("a listing no drive answers cannot be reduced to a quorum");
    assert!(err.to_string().contains("full"), "the error of the drives travels to the caller: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_and_the_set_of_a_drive_answer_where_its_disk_sits() {
    let (pools, drives) = formatted_writable_pools(2, 4);
    let ids: Vec<String> = drives.iter().map(|drive| drive.get_disk_id().expect("a test drive has an id")).collect();

    assert_eq!(pools.get_pool_and_set(&ids[0]).expect("the first drive of the first pool is placed"), (0, 0, 0));
    assert_eq!(pools.get_pool_and_set(&ids[6]).expect("the third drive of the second pool is placed"), (1, 0, 2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_is_in_no_set_of_the_node_is_not_found() {
    let (pools, _) = formatted_writable_pools(1, 4);

    let err = pools.get_pool_and_set("the-disk-of-another-node").expect_err("a drive of another node is not placed here");
    assert!(err.to_string().contains("DriveID(the-disk-of-another-node)"), "the refusal names the drive: {err:#}");
    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the sentinel stays in the chain of the refusal");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_two_pools_that_both_hold_a_name_streams_that_name_once() {
    let (pools, _) = writable_pools(2, 4);
    for (pool, bytes) in [(0, &b"the older copy"[..]), (1, &b"the newer copy, a little longer"[..])] {
        let mut body = body_of(bytes);
        let options = ObjectOptions { m_time: at(1_700_000_000 + pool as i64), ..Default::default() };
        pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
    }
    write(&pools, "only-here.txt", b"body").await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions::default()).await;

    started.expect("the walk of a bucket that exists starts");
    let listed = names(&items);
    assert_eq!(listed.iter().filter(|name| name.as_str() == WRITABLE_OBJECT).count(), 1, "the pools resolve the copies of a name to one entry: {listed:?}");
    assert!(listed.contains(&"only-here.txt".to_string()), "{listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_an_entry_with_a_version_no_reader_decodes_ends_with_the_error_of_that_version() {
    for latest_only in [true, false] {
        let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
            *drive.initial_walk_entries.lock() = Some(vec![undecodable_version_entry()]);
        });

        let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only, ..Default::default() }).await;

        started.expect("the walk starts; the entry is listed and only its conversion fails");
        assert_eq!(items.len(), 1, "latest_only {latest_only}: the walk streams the error of the record and stops");
        assert!(items[0].err.is_some(), "latest_only {latest_only}: the item is an error, not an object");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_stops_reading_ends_the_walk_before_its_last_name() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;
    let (out, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);

    pools.walk(&Ctx::background(), BucketPrefix::new(WRITABLE_BUCKET, ""), out, WalkOptions::default()).await.expect("the walk starts");
    let first = received.recv().await.expect("the walk streams its first name");
    drop(received);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    assert_eq!(first.item.name, "archive/image.jpg", "the caller read the first name and stopped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_that_ends_while_the_walk_waits_to_stream_a_version_loses_the_versions_after_it() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_version(&pools, WRITABLE_OBJECT, b"the first body").await;
    let second = write_version(&pools, WRITABLE_OBJECT, b"the second body, which is longer").await;
    let request = Ctx::background().child();
    let (out, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);

    pools.walk(&request, BucketPrefix::new(WRITABLE_BUCKET, ""), out, WalkOptions::default()).await.expect("the walk starts");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    request.cancel();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let mut streamed = Vec::new();
    let drained = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        while let Some(item) = received.recv().await {
            streamed.push(item);
        }
    })
    .await;

    drained.expect("a walk closes the results of its caller once its request ends");
    assert_eq!(version_ids(&streamed[..1]), [first.version_id.clone()], "the version that fit in the results was streamed");
    assert!(!version_ids(&streamed).contains(&second.version_id), "the version the walk was waiting to stream was not");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_the_drives_of_a_set_disagree_about_is_settled_by_the_administration_and_streamed_as_it_decided() {
    let (pools, engine) = disputing_pools();
    engine.answer_resolution(vec![Ok(Some(disputed_entry(2)))]);

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only: true, ..Default::default() }).await;

    started.expect("the walk starts");
    assert_eq!(engine.resolved_groups(), [["disputed.bin"]], "the merge handed the name over once");
    assert_eq!(items.len(), 1, "{:?}", items.iter().map(|item| item.err.as_ref().map(|error| error.to_string())).collect::<Vec<_>>());
    assert!(items[0].err.is_none());
    assert_eq!((items[0].item.name.as_str(), items[0].item.delete_marker), ("disputed.bin", true), "the entry the administration chose is the one that is streamed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_the_administration_finds_gone_is_not_streamed() {
    let (pools, engine) = disputing_pools();
    engine.answer_resolution(vec![Ok(None)]);

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only: true, ..Default::default() }).await;

    started.expect("the walk starts");
    assert_eq!(engine.resolved_groups(), [["disputed.bin"]]);
    assert!(items.is_empty(), "the name is gone, so the walk streams nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_whose_name_the_administration_cannot_settle_ends_with_its_failure() {
    let (pools, engine) = disputing_pools();
    engine.answer_resolution(vec![Err(StorageError::DiskNotFound.into())]);

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only: true, ..Default::default() }).await;

    started.expect("the walk starts");
    assert_eq!(items.len(), 1, "the failure is streamed once");
    let error = items[0].err.as_ref().expect("the item is the failure of the resolution");
    assert!(s3lite_errkit::has(error, &StorageError::DiskNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_whose_input_closes_after_the_walk_was_cancelled_may_report_the_cause_of_the_cancellation() {
    use crate::erasure_server_pool::listing_merge::ListingMerge;
    use crate::erasure_server_pool::walk_cancel::WalkCancel;
    let (pools, _) = writable_pools(1, 4);
    let mut with_cause = 0;
    // The cancellation and the closing of the input are both there when the merger looks: it takes one of them at
    // random. Either way the merge fails, and the attempts say that the cause of the walk is reported at least once.
    for _ in 0..48 {
        let cancel = Arc::new(WalkCancel { ctx: Ctx::background().child(), cause: Default::default() });
        cancel.cancel(Some(anyhow::anyhow!("the walk of the set failed")));
        let (input_tx, input_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
        drop(input_tx);
        let (merged_tx, _merged_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
        let (err_tx, err_rx) = tokio::sync::oneshot::channel::<Option<anyhow::Error>>();

        ListingMerge { pools: pools.clone(), cancel, bucket: WRITABLE_BUCKET.to_string() }.run(vec![input_rx], merged_tx, err_tx).await;

        let error = err_rx.await.unwrap().expect("the merge of a cancelled walk is not a success");
        if format!("{error:#}").contains("the walk of the set failed") {
            with_cause += 1;
        } else {
            assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
        }
    }
    assert!(with_cause > 0, "the cause of the walk was never reported in 48 merges");
}
