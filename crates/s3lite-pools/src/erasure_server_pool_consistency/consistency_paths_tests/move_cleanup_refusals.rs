use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_refused_when_a_tie_reads_answer_another_pool() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_000).await;

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), no_lock: true, src_pool_idx: 1, ..Default::default() }).await;
    assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&err).is_some(), "the same time on two pools is won by the pool reads answer, and it is not the source: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_no_version_needs_no_lifecycle_at_all() {
    let (pools, _) = writable_pools(1, 4);

    pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &[]).await.expect("nothing expired, nothing to apply");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_of_a_bucket_without_a_lifecycle_rule_is_refused() {
    let (pools, _) = writable_pools(1, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let expired = [MigrationExpiredVersion { version: walked_version("", 1_700_000_000, FIRST.len() as i64), ..Default::default() }];

    let err = pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &expired).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the rule the expiry was queued under cannot be read again: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_call_retires_nothing() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];
    let ctx = Ctx::background().child();
    ctx.cancel();

    let err = pools.retire_moved_versions(&ctx, moved(0, &versions), &[]).await.unwrap_err();
    assert!(err.to_string().contains("canceled"), "the walk that ended retires nothing: {err:#}");
    let err = pools.remove_moved_versions(&ctx, moved(0, &versions), &[]).await.unwrap_err();
    assert!(err.to_string().contains("canceled"), "and it reports the end of the walk, not the count");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "both copies are where they were");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_that_moved_no_version_of_the_name_retires_nothing() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    pools.retire_moved_versions(&Ctx::background(), moved(0, &[]), &[]).await.expect("there is no source version to retire");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_source_version_a_move_left_behind_is_retired_once_another_pool_preserves_it() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

    pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.expect("another pool preserves the read result of the version");
    let copies = copies_of(&pools, NULL_VERSION_ID).await;
    assert_eq!(copies.iter().map(|copy| copy.index).collect::<Vec<usize>>(), [1], "only the source copy was retired");
    assert_eq!(copies[0].obj_info.size, SECOND.len() as i64, "the copy the move wrote is the one that stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_version_that_changed_since_the_walk_is_not_retired() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_699_999_999, FIRST.len() as i64)];

    let err = pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the source no longer holds what the walk saw: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_source_pool_no_longer_holds_is_not_retired() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let versions = [walked_version("no-such-version", 1_700_000_000, FIRST.len() as i64)];

    pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.expect("a client deleted that version before the cleanup");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1, "the copy the walk did see stays for the next walk");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_no_other_pool_preserves_keeps_its_source() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

    let err = pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the move is not finished until another pool reads the same result: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1, "the only copy of the version is kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_lifecycle_owns_is_left_to_the_expiry_path() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let version = walked_version("", 1_700_000_000, FIRST.len() as i64);
    let versions = [version.clone()];
    let expired = [MigrationExpiredVersion { version, ..Default::default() }];

    pools.retire_versions_locked(&Ctx::background(), moved(0, &versions), &expired).await.expect("the expiry path owns that version, not the move");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "the source stays until the ordinary expiry deleted it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_a_move_counts_the_source_versions_that_are_gone_from_its_drives() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];

    let removed = pools.remove_moved_versions(&Ctx::background(), moved(0, &versions), &[]).await.unwrap();
    assert_eq!(removed, 1, "the source version the move left is gone from the drives of its pool");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_refused_while_another_writer_holds_the_name_for_longer_than_the_move_waits() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), src_pool_idx: 0, ..Default::default() }).await;

    held.unlock_exclusive(holder);
    assert!(!s3lite_ctx::is_canceled(&err), "the move timed out on the lock, the request did not end: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_of_a_name_no_pool_holds_anymore_is_answered_as_a_version_that_is_gone() {
    let (pools, _) = writable_pools(2, 4);

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), src_pool_idx: 0, ..Default::default() }).await;

    assert!(is_err_version_not_found(&err), "a client deleted the version the walk saw: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_over_a_pool_that_cannot_be_read_is_refused_with_the_failure_of_that_pool() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.go_offline();
        }
    });
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), src_pool_idx: 0, no_lock: true, ..Default::default() }).await;

    assert!(!is_err_version_not_found(&err) && !is_err_object_not_found(&err), "a pool that cannot read may hold a newer copy: it is not absence: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_whose_source_version_changed_ends_the_cleanup_with_that_refusal_after_it_counted_what_is_gone() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_699_999_999, FIRST.len() as i64)];

    let err = pools.remove_moved_versions(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the refusal of the retire is the answer of the cleanup: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_a_version_the_lifecycle_owns_in_a_bucket_without_a_rule_is_refused_before_the_source_is_touched() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let version = walked_version("", 1_700_000_000, FIRST.len() as i64);
    let versions = [version.clone()];
    let expired = [MigrationExpiredVersion { version, ..Default::default() }];
    pools.deps.buckets.bucket_metadata_sys.set(WRITABLE_BUCKET, BucketMetadata { name: WRITABLE_BUCKET.into(), created: at(1_700_000_000), ..Default::default() });

    let err = pools.retire_moved_versions(&Ctx::background(), moved(0, &versions), &expired).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "an expiry that no rule of the bucket owns is refused: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_a_name_another_writer_holds_for_longer_than_it_waits_retires_nothing() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let versions = [walked_version("", 1_700_000_000, FIRST.len() as i64)];
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);

    let err = pools.retire_moved_versions(&Ctx::background(), moved(0, &versions), &[]).await.unwrap_err();

    held.unlock_exclusive(holder);
    assert!(!s3lite_ctx::is_canceled(&err), "the cleanup timed out on the lock, the walk did not end: {err:#}");
    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 2, "nothing was retired");
}
