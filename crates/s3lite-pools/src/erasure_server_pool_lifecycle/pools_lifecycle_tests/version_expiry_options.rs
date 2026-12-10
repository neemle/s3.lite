use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_versions_of_a_name_in_all_pools_come_back_newest_first_and_each_carries_the_event_ilm_decides_on_it() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let older = write_version(&pools, 0, at(1_700_000_000)).await;
    let newest = write_version(&pools, 0, at(1_700_000_100)).await;

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    assert!(err.is_none(), "the pools tell the whole history: {err:?}");
    assert_eq!(versions.len(), 2, "both writes of the name are versions of one object");
    assert_eq!(versions[0].version_id, newest.version_id, "the newest write is the first version");
    assert_eq!(versions[1].version_id, older.version_id, "and the older one follows it");
    assert_ne!(newest.version_id, older.version_id, "a versioned bucket gave each write its own version");
    assert_eq!((versions[0].bucket.as_str(), versions[0].name.as_str()), (WRITABLE_BUCKET, WRITABLE_OBJECT), "the version names the key it was read for");
    assert!(versions[0].is_latest && !versions[1].is_latest, "only the first version of the object is the latest");
    assert_eq!((versions[0].num_versions, versions[1].num_versions), (2, 2), "every version is counted against the same history");
    assert_eq!(versions[0].mod_time, at(1_700_000_100), "the time the write asked for is the time the version carries");
    assert_eq!(versions[1].mod_time, at(1_700_000_000));
    assert!(versions[0].successor_mod_time.is_zero(), "the latest version has no newer version before it");
    assert_eq!(versions[1].successor_mod_time, versions[0].mod_time, "a noncurrent version is judged by the version that replaced it");
    assert_eq!(events.len(), 2, "one event per version");
    assert_eq!(events[0].action, lifecycle::DELETE_ACTION, "the latest version expires by the age rule of the bucket");
    assert_eq!(events[1].action, lifecycle::DELETE_VERSION_ACTION, "the version that was replaced expires by itself");
    assert_eq!(events[0].rule_id, "age", "the event names the rule that decided it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_an_ilm_rule_has_no_lifecycle_to_evaluate_and_the_history_answers_empty() {
    let (pools, _) = writable_pools(2, 4);
    write_version(&pools, 0, at(1_700_000_000)).await;

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("a bucket without rules cannot be evaluated");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_some(), "the missing rule is the reason, not the drives: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "nothing is decided, so nothing is answered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_metadata_the_drives_cannot_answer_is_not_reported_as_a_bucket_without_an_ilm_rule() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| {
        drive.failure = Some(StorageError::DiskNotFound);
    });
    bucket_configuration(&pools, None, None, None);

    let (_, _, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;
    let loaded = err.expect("a bucket the node loaded answers even with every drive down");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&loaded).is_some(), "the node knows this bucket carries no ILM rule: {loaded:#}");

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), "not-yet-loaded", WRITABLE_OBJECT).await;

    let err = err.expect("the metadata of a bucket the node never loaded has to come off the drives");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_none(), "no ILM rule was refused for this bucket: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "a history that was never read is never evaluated");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_whose_drives_cannot_tell_the_history_has_no_lifecycle_events_at_all() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if pool == 0 && disk < 2 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), StorageError::DiskNotFound));
        }
    });
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 1, at(1_700_000_000)).await;

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("half of the drives of the set refused the read of the metadata");
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some(), "the refusal is a read quorum failure over the name: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "an incomplete history is never evaluated, whatever the other pool holds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_the_versions_of_all_pools_still_support_is_approved_and_carries_the_lock_of_the_version_it_addresses() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 0, at(1_700_000_100)).await;
    let older = write_version(&pools, 0, at(1_700_000_000)).await;

    let state = pools.check_expiry_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &expiry("", false)).await.expect("the latest version expires with the rule of the bucket");
    assert_eq!((state.mode.as_str(), state.retain_until.as_str(), state.legal_hold.as_str()), ("", "", ""), "a version without Object Lock carries no protection to recheck");

    let state = pools.check_expiry_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &expiry(&older.version_id, false)).await.expect("the noncurrent version expires by itself");
    assert_eq!((state.mode.as_str(), state.retain_until.as_str(), state.legal_hold.as_str()), ("", "", ""), "and neither does the addressed one");

    let refused = pools.check_expiry_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &expiry("00000000-0000-0000-0000-000000000001", false)).await;
    let err = match refused {
        Ok(_) => panic!("a version no pool holds was approved for expiry"),
        Err(err) => err,
    };
    assert!(s3lite_errkit::has(&err, &VersionNotFound { bucket: WRITABLE_BUCKET.into(), object: WRITABLE_OBJECT.into(), version_id: "00000000-0000-0000-0000-000000000001".into(), ..Default::default() }), "a missing version stays distinct from a refused expiry: {err:#}");
}

#[test]
fn an_expiry_needs_the_history_of_all_pools_only_when_its_rule_judges_a_version_against_the_other_versions() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    let expire = ExpirationOptions { expire: true, ..Default::default() };

    assert!(!pools.expiry_needs_all_pools(&ObjectOptions::default()), "an options set that expires nothing needs nothing");
    assert!(
        !pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), transition: TransitionOptions { expire_restored: true, ..Default::default() }, ..Default::default() }),
        "a restored copy expires by its own restore date, whatever the other versions do"
    );
    assert!(pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), delete_prefix: true, ..Default::default() }), "a purge of the key takes every version of the other pools");
    assert!(pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), version_id: "11111111-1111-4111-8111-111111111111".into(), ..Default::default() }), "an addressed version has to be a version of the object");
    assert!(pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), versioned: true, ..Default::default() }), "a versioned bucket expires versions by their place in the history");
    assert!(pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), version_suspended: true, ..Default::default() }), "a suspended bucket still has one current copy per pool to compare");
    assert!(!pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), ..Default::default() }), "without versions every copy is a write of its own and its set rechecks it");

    let (single, _) = configured_writable_pools(1, 4, |_, _, _| {});
    assert!(
        !single.expiry_needs_all_pools(&ObjectOptions { expiration: expire, delete_prefix: true, ..Default::default() }),
        "a node with one pool has no other pool whose versions could change the decision"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_options_a_migration_expiry_runs_with_follow_the_versioning_of_the_name_and_the_action_that_decided_it() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    let info = ObjectInfo { bucket: WRITABLE_BUCKET.into(), name: WRITABLE_OBJECT.into(), version_id: "11111111-1111-4111-8111-111111111111".into(), mod_time: at(1_700_000_000), ..Default::default() };
    let event = |action: lifecycle::Action| lifecycle::Event { action, ..Default::default() };

    bucket_configuration(&pools, None, Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }), None);
    let options = pools.migration_expiry_options(&info, &event(lifecycle::DELETE_VERSION_ACTION)).await;
    assert!(options.expiration.expire, "the options of a migration expiry always say expire");
    assert!(options.versioned && !options.version_suspended, "a versioned bucket deletes the version it names");
    assert_eq!(options.version_id, info.version_id, "the version the walk decided on is addressed by its id");
    assert!(!options.transition.expire_restored, "and it is not the expiry of a restored copy");

    let options = pools.migration_expiry_options(&info, &event(lifecycle::NONE_ACTION)).await;
    assert!(options.version_id.is_empty(), "an action that is not the delete of a version addresses no version");

    bucket_configuration(
        &pools,
        None,
        Some(versioning::Versioning { status: versioning::ENABLED.into(), excluded_prefixes: vec![versioning::ExcludedPrefix { prefix: "archive/".into() }], ..Default::default() }),
        None,
    );
    let options = pools.migration_expiry_options(&info, &event(lifecycle::DELETE_RESTORED_ACTION)).await;
    assert!(!options.versioned && options.version_suspended, "a name outside versioning is replaced in place, as a suspended bucket does");
    assert!(options.version_id.is_empty(), "the expiry of a restored copy is not the delete of one version of the history");
    assert!(options.transition.expire_restored, "and it leaves only the restored copy of the version behind");

    bucket_configuration(&pools, None, Some(versioning::Versioning { status: versioning::SUSPENDED.into(), ..Default::default() }), None);
    let options = pools.migration_expiry_options(&info, &event(lifecycle::DELETE_ALL_VERSIONS_ACTION)).await;
    assert!(!options.versioned && options.version_suspended, "a suspended bucket writes over the current copy");
    assert!(options.version_id.is_empty(), "the purge of all versions addresses no single version");
    assert!(!options.transition.expire_restored);
}
