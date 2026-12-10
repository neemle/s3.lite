use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_a_canceled_request_changes_no_record() {
    let (pools, _) = writable_pools(1, 4);
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, V_FRESH, unix_nanos(), false)).await;
    let canceled = Ctx::background();
    canceled.cancel();

    sweep_purged_markers(&canceled, &pools).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.expect("a canceled sweep writes no record of its own");
    assert!(!left.confirmed, "the canceled sweep verified nothing, so the record still waits for a pass that finished");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_verification_whose_request_ended_before_the_lock_of_the_name_is_taken_judges_nothing() {
    let (pools, _) = writable_pools(1, 4);
    let path = purge_record_path(WRITABLE_BUCKET, RECORDED, V_FRESH);
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, V_FRESH, unix_nanos(), false)).await;
    // the scanner that runs the sweep is told to stop; a verification already reached for a name of the bucket still runs
    let ended = Ctx::background();
    ended.cancel();

    verify_purged(&ended, &pools, WRITABLE_BUCKET, &path, record_of(RECORDED, V_FRESH, unix_nanos(), false)).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.expect("a verification that never started writes no record");
    assert!(!left.confirmed, "no drive holds the version, yet a pass whose request ended makes no claim about it");
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, RECORDED);
    let taken = lock.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await;
    assert!(taken.is_ok(), "the pass that never took the lock of the name left it for the next one");
    if let Ok(context) = taken {
        lock.unlock_exclusive(context);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_a_node_whose_drives_answer_nothing_for_its_buckets_leaves_every_record_alone() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.volume_listing_failure = Some(StorageError::VolumeAccessDenied);
    });
    let written = record_of(RECORDED, V_FRESH, long_ago(), true);
    store_record(&pools, WRITABLE_BUCKET, &written).await;

    sweep_purged_markers(&Ctx::background(), &pools).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.expect("a sweep that never learned the buckets touched no record");
    assert_eq!(left, written, "a confirmed record past its retention would have been reclaimed: the pass stopped before it read a single one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_a_bucket_whose_records_the_drives_cannot_list_leaves_them_alone() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        *drive.walk_failures.lock() = std::collections::VecDeque::from_iter([StorageError::DiskAccessDenied]);
    });
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, V_FRESH, long_ago(), true)).await;

    sweep_purged_markers(&Ctx::background(), &pools).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.is_some(), "a listing the drives refuse stops the pass for this bucket, it reclaims nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_that_cannot_write_the_confirmation_back_loses_the_record_it_had_and_its_lock() {
    let path = purge_record_path(WRITABLE_BUCKET, RECORDED, V_FRESH);
    let refused = path.clone();
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.object_write_failure = Some((refused.clone(), StorageError::DiskFull));
    });

    verify_purged(&Ctx::background(), &pools, WRITABLE_BUCKET, &path, record_of(RECORDED, V_FRESH, unix_nanos(), false)).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.is_none(), "the confirmation could not be written, so no record appeared");
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, RECORDED);
    let taken = lock.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await;
    assert!(taken.is_ok(), "the verification released the lock of the name even though its write failed");
    if let Ok(context) = taken {
        lock.unlock_exclusive(context);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_barrier_writes_no_record_when_the_node_cannot_read_the_metadata_of_the_bucket() {
    let unreadable = format!("{BUCKET_META_PREFIX}/{UNREADABLE_BUCKET}/.metadata.bin");
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.raw_read_failure = Some((unreadable.clone(), StorageError::FileCorrupt));
    });
    let error = refused_ok(get_replication_config(&pools.deps.buckets, &Ctx::background(), UNREADABLE_BUCKET).await);
    assert!(!s3lite_errkit::has(&error, &ConfigError::NotFound), "the node does not answer that the bucket carries no replication set; it cannot read the bucket at all: {error:#}");

    pools.write_purge_record(&Ctx::background(), UNREADABLE_BUCKET, RECORDED, (V_FRESH, true)).await;

    assert!(stored_record(&pools, UNREADABLE_BUCKET, RECORDED, V_FRESH).await.is_none(), "a purge whose bucket cannot be judged leaves no record: the purge itself is already committed");
}

// --------------------------------------------------------------------------- what the sweeper cannot reach

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_whose_record_the_drives_refuse_is_committed_and_its_barrier_is_lost() {
    let record = purge_record_path(WRITABLE_BUCKET, RECORDED, V_BARRIER);
    let refused = record.clone();
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.object_write_failure = Some((refused.clone(), StorageError::DiskFull));
    });

    // the marker of the peer is written: only the record that is to remember its purge is refused
    let made = pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, RECORDED, creation(V_BARRIER)).await.expect("the creation of a marker no record has seen is made");
    assert!(made.delete_marker && made.version_id == V_BARRIER, "the marker the peer sends is written: {made:?}");

    let removed = purge(&pools, WRITABLE_BUCKET, RECORDED, V_BARRIER, true).await.expect("the purge is committed even though its record cannot be written");
    assert!(removed.delete_marker, "the version the purge removed is the marker: {removed:?}");
    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_BARRIER).await.is_none(), "a record the drives refuse is not retried and rolls no purge back");

    let late = pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, RECORDED, creation(V_BARRIER)).await.expect("the late creation is answered; there is simply no barrier left to refuse it");
    assert!(late.delete_marker && late.version_id == V_BARRIER, "without the record the creation that arrives late is made again: {late:?}");
    let listed = versions_of(&pools, RECORDED).await;
    assert_eq!(listed.len(), 1, "the marker the lost barrier could not refuse is back on the drives: {listed:?}");
    assert_eq!((listed[0].version_id.as_str(), listed[0].delete_marker), (V_BARRIER, true), "and it is the very version the purge removed: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_leaves_a_record_alone_that_the_drives_can_no_longer_answer_for() {
    let (pools, drives) = writable_pools(1, 4);
    let written = record_of(RECORDED, V_FRESH, long_ago(), true);
    store_record(&pools, WRITABLE_BUCKET, &written).await;

    // the listing names the record; by the time the sweeper reads it, every drive answers that no version of the name is there
    let gone = purge_record_path(WRITABLE_BUCKET, RECORDED, V_FRESH);
    for drive in drives.iter() {
        *drive.initial_raw_versions.lock() = Some((gone.clone(), Vec::new()));
    }

    sweep_purged_markers(&Ctx::background(), &pools).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.expect("the record is on the drives again as soon as the drives are asked once more");
    assert_eq!(left, written, "a confirmed record past its retention is reclaimed only by a pass that could read what it reclaims: {left:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_stops_taking_the_next_bucket_when_the_request_ends_in_the_middle_of_the_first_one() {
    let (arrived_tx, mut arrived) = tokio::sync::watch::channel(false);
    let (open_tx, _open) = tokio::sync::watch::channel(false);
    let (arrived_gate, open_gate) = (std::sync::Arc::new(arrived_tx), std::sync::Arc::new(open_tx));
    let opener = open_gate.clone();
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.listing_wait = Some((arrived_gate.clone(), open_gate.clone()));
    });
    pools.make_bucket(&Ctx::background(), OTHER_BUCKET, MakeBucketOptions::default()).await.expect("a second bucket of the node, so that the sweep has one more bucket to take");
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, V_FRESH, long_ago(), true)).await;
    store_record(&pools, OTHER_BUCKET, &record_of(RECORDED, V_OLD, long_ago(), true)).await;

    let sweeping = Ctx::background();
    let ending = sweeping.clone();
    tokio::spawn(async move {
        let _ = arrived.changed().await;
        ending.cancel();
        let _ = opener.send(true);
    });

    sweep_purged_markers(&sweeping, &pools).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.is_some(), "the request ended while the records of the first bucket were listed, so not one of them was read");
    assert!(stored_record(&pools, OTHER_BUCKET, RECORDED, V_OLD).await.is_some(), "a pass whose request ended does not start the buckets that come after the one it was in");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_a_bucket_whose_records_do_not_fit_one_page_reads_the_page_after_it() {
    let (pools, _) = writable_pools(1, 4);
    // one record more than a listing page answers, so that the sweeper has to ask for the page after the first one
    let mut names: Vec<String> = (0..=MAX_OBJECT_LIST).map(|index| format!("album/page-{index:05}.jpg")).collect();
    names.sort_by_key(|name| purge_record_path(WRITABLE_BUCKET, name, V_PAGE));
    let (last, rest) = names.split_last().expect("more than one record");
    store_record(&pools, WRITABLE_BUCKET, &record_of(last, V_PAGE, long_ago(), true)).await;
    for name in rest.iter() {
        store_record(&pools, WRITABLE_BUCKET, &record_of(name, V_PAGE, unix_nanos(), true)).await;
    }

    sweep_purged_markers(&Ctx::background(), &pools).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, last, V_PAGE).await.is_none(), "the record that waits beyond the first page is reclaimed by the same pass: it is the last name of the second page");
    assert!(stored_record(&pools, WRITABLE_BUCKET, &names[0], V_PAGE).await.is_some(), "a confirmed record inside its retention still rejects a late creation");
}
