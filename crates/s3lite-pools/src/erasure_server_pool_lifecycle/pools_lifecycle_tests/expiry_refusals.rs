use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_write_of_one_version_that_object_lock_protects_refuses_the_lifecycle_decision_of_the_object() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    bucket_configuration(
        &pools,
        Some(rule(AGE_LATEST_AND_NONCURRENT)),
        None,
        Some(objectlock::Config { object_lock_enabled: objectlock::ENABLED.into(), ..Default::default() }),
    );
    write_copy(&pools, 0, at(1_700_000_100), HashMap::new()).await;
    let mut legal_hold = HashMap::new();
    legal_hold.insert(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    write_copy(&pools, 1, at(1_700_000_000), legal_hold).await;

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("the pools cannot name one version when an older write of it is protected");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_some(), "the protected older write of the version is the reason: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "nothing is decided for an object the merge cannot settle: {versions:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_every_version_whose_tier_state_a_drive_cannot_confirm_is_moved_instead_of_left_to_the_expiry() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if pool == 0 && disk == 0 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), StorageError::DiskNotFound));
        }
    });
    bucket_configuration(&pools, Some(rule(AGE_ALL_VERSIONS)), None, None);
    write_copy(&pools, 0, at(1_700_000_000), HashMap::new()).await;

    let info = walked_version("", at(1_700_000_000));
    let mut history = MigrationHistory::default();

    assert!(!pools.migration_expiry_applies(&Ctx::background(), &info, &decided(lifecycle::DELETE_ALL_VERSIONS_ACTION), &mut history).await, "a drive that will not answer for the key may not be purged under the expiry");
    assert!(history.tier_loaded && history.tier_blocked, "the tier scan of the key ran once for the whole walk and refused");
    assert!(!history.loaded, "the walk stops at the tier scan and never reads the history of the key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_every_version_the_pools_still_support_leaves_the_version_to_the_expiry_and_is_read_once_for_the_walk() {
    let (pools, _) = writable_pools(2, 4);
    bucket_configuration(&pools, Some(rule(AGE_ALL_VERSIONS)), None, None);
    write_copy(&pools, 0, at(1_700_000_000), HashMap::new()).await;

    let info = walked_version("", at(1_700_000_000));
    let purge = decided(lifecycle::DELETE_ALL_VERSIONS_ACTION);
    let mut history = MigrationHistory::default();

    assert!(pools.migration_expiry_applies(&Ctx::background(), &info, &purge, &mut history).await, "no drive holds remote data for the key, so the purge may run here");
    assert!(history.tier_loaded && !history.tier_blocked, "the tier scan answered and found no live revision");
    assert!(history.loaded && history.all.err.is_none(), "the history of the key was read once for the whole walk: {:?}", history.all.err.as_ref().map(|err| err.error()));

    assert!(pools.migration_expiry_applies(&Ctx::background(), &info, &purge, &mut history).await, "the next version of the same key is judged on the history the walk already read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_a_walk_would_expire_is_left_to_the_expiry_only_when_the_history_of_all_pools_expires_that_same_version_by_itself() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let newest = write_version(&pools, 0, at(1_700_000_100)).await;
    let older = write_version(&pools, 0, at(1_700_000_000)).await;

    let mut history = MigrationHistory::default();
    assert!(
        pools.migration_expiry_applies(&Ctx::background(), &walked_version(&older.version_id, at(1_700_000_000)), &decided(lifecycle::DELETE_VERSION_ACTION), &mut history).await,
        "the noncurrent version expires by itself in every pool, so the walk may leave it"
    );
    assert!(history.loaded, "the walk read the history of the key once");

    assert!(
        !pools.migration_expiry_applies(&Ctx::background(), &walked_version(&newest.version_id, at(1_700_000_100)), &decided(lifecycle::DELETE_VERSION_ACTION), &mut history).await,
        "the same walk decision on the latest version is not what ILM decides there, so the version moves"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_of_a_restored_copy_judges_no_version_against_the_other_versions_and_needs_no_history_at_all() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let older = write_version(&pools, 0, at(1_700_000_000)).await;

    let info = walked_version(&older.version_id, at(1_700_000_000));
    let mut history = MigrationHistory::default();

    assert!(pools.migration_expiry_applies(&Ctx::background(), &info, &decided(lifecycle::DELETE_RESTORED_ACTION), &mut history).await, "a restored copy expires by its own restore date, in this pool alone");
    assert!(!history.tier_loaded && !history.loaded, "the walk asked the pools for nothing at all");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_object_lock_default_cannot_be_read_stops_the_lifecycle_before_a_single_version_is_read() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 0, at(1_700_000_100)).await;
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(UnreadableDocument::Lock)));

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("an expiry has to be judged against the Object Lock default of the bucket");
    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the unreadable document is the reason, not the rule: {err:#}");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_none(), "this bucket does carry an ILM rule: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "the pools are never asked for the versions of the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_replication_set_cannot_be_read_stops_the_lifecycle_although_the_rule_and_the_lock_are_readable() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 0, at(1_700_000_100)).await;
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(UnreadableDocument::Replication)));

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("a transition or replication event is judged on the replication set of the bucket");
    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the unreadable document is the reason, not the rule: {err:#}");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_none(), "this bucket does carry an ILM rule: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "the pools are never asked for the versions of the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_a_walk_is_refused_when_the_object_lock_default_of_the_bucket_cannot_be_read() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(UnreadableDocument::Lock)));

    let err = pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &[queued_expiry("one")]).await.expect_err("a retention that cannot be read cannot judge an expiry");

    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the unreadable document is the reason: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_a_walk_is_refused_when_the_replication_set_of_the_bucket_cannot_be_read() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(UnreadableDocument::Replication)));

    let err = pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &[queued_expiry("one")]).await.expect_err("a replication set that cannot be read cannot judge an expiry");

    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the unreadable document is the reason: {err:#}");
}
