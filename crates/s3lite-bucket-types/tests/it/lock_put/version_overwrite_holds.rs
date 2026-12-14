use super::{Arc, BucketLock, CURRENT_DEADLINE, CURRENT_REVISION, Ctx, GetObjectInfoFn, HashMap, INCOMING_DEADLINE, MethodNotAllowed, Mutex, NEW_REVISION, OLD_REVISION, ObjectInfo, ObjectLockState, ObjectLocked, ObjectNotFound, StorageError, SysDirs, TransitionOptions, VersionNotFound, encode_dir_object, lock_metadata, lock_state, objectlock, to_pool_obj_info};

#[test]
fn pool_reduction_selects_retention_and_legal_hold_independently_without_compliance_clock() {
    use s3lite_bucket_rules::internal::bucket::object::lock::RET_GOVERNANCE;

    let older = lock_state(
        &RET_GOVERNANCE.to_string(),
        "2026-01-01T00:00:00Z",
        "2025-01-01T00:00:00Z",
        "OFF",
        "2025-01-01T00:00:00Z",
    );
    let retention_winner = lock_state(
        &RET_GOVERNANCE.to_string(),
        "2027-01-01T00:00:00Z",
        "2025-03-01T00:00:00Z",
        "OFF",
        "2025-02-01T00:00:00Z",
    );
    let hold_winner = lock_state(
        &RET_GOVERNANCE.to_string(),
        "2025-06-01T00:00:00Z",
        "2025-02-01T00:00:00Z",
        "ON",
        "2025-04-01T00:00:00Z",
    );
    let copies = [older, retention_winner, hold_winner].map(to_pool_obj_info);
    let state = s3lite_bucket_types::reduce_pool_lock_state(&copies, &s3lite_bucket_types::stored_object_lock_state);
    assert_eq!(state.retain_until, "2027-01-01T00:00:00Z");
    assert_eq!(state.retention_timestamp, "2025-03-01T00:00:00Z");
    assert_eq!(state.legal_hold, "ON");
    assert_eq!(state.legal_hold_timestamp, "2025-04-01T00:00:00Z");
}

type Lookups = Arc<Mutex<Vec<(String, String, String, bool, bool)>>>;

/// A lookup that finds no version and records what it was asked.
fn recording_missing_versions() -> (GetObjectInfoFn, Lookups) {
    let calls = Lookups::default();
    let observed = calls.clone();
    let missing: GetObjectInfoFn = Arc::new(move |_, bucket, object, options| {
        observed.lock().unwrap().push((bucket, object, options.version_id, options.no_lock, options.no_audit_log));
        Box::pin(async { Err(VersionNotFound { version_id: "null".into(), ..Default::default() }.into()) })
    });
    (missing, calls)
}

#[tokio::test]
async fn version_overwrite_check_skips_metadata_and_treats_missing_versions_as_unprotected() {
    let dirs = SysDirs::standard();
    let ctx = Ctx::background();
    let (missing, calls) = recording_missing_versions();
    let options = TransitionOptions::default;

    s3lite_bucket_types::check_version_locked_for_overwrite(&ctx, &dirs, ("b", "o", ""), &missing, options()).await.unwrap();
    assert_eq!(calls.lock().unwrap().as_slice(), &[("b".into(), "o".into(), "null".into(), true, true)]);

    calls.lock().unwrap().clear();
    let system = (dirs.meta(), "o", "v1");
    s3lite_bucket_types::check_version_locked_for_overwrite(&ctx, &dirs, system, &missing, options()).await.unwrap();
    assert!(calls.lock().unwrap().is_empty(), "metadata buckets do not perform an object lookup");
}

#[test]
fn replica_reconciliation_orders_retention_and_legal_hold_independently() {
    let stored = lock_state("GOVERNANCE", CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION);
    let cases = [
        (OLD_REVISION, NEW_REVISION, CURRENT_DEADLINE, CURRENT_REVISION, "OFF", NEW_REVISION),
        (NEW_REVISION, OLD_REVISION, INCOMING_DEADLINE, NEW_REVISION, "ON", CURRENT_REVISION),
        (CURRENT_REVISION, CURRENT_REVISION, CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION),
        ("", "invalid time", CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION),
    ];
    for (retention_at, hold_at, until, expected_retention_at, hold, expected_hold_at) in cases {
        let mut incoming = lock_metadata(lock_state("GOVERNANCE", INCOMING_DEADLINE, retention_at, "OFF", hold_at));
        s3lite_bucket_types::reconcile_stored_object_lock(&mut incoming, stored.clone());
        let expected = lock_state("GOVERNANCE", until, expected_retention_at, hold, expected_hold_at);
        assert_eq!(incoming, lock_metadata(expected), "retention at {retention_at}, legal hold at {hold_at}");
    }
}

#[test]
fn replica_reconciliation_retains_a_stored_removal_and_ignores_an_absent_hold() {
    let stored = lock_state("", "", CURRENT_REVISION, "ON", CURRENT_REVISION);
    let mut stale = lock_metadata(lock_state("GOVERNANCE", INCOMING_DEADLINE, OLD_REVISION, "OFF", OLD_REVISION));
    s3lite_bucket_types::reconcile_stored_object_lock(&mut stale, stored.clone());
    assert!(!stale.contains_key(&s3lite_bucket_types::mode_key()));
    assert!(!stale.contains_key(&s3lite_bucket_types::retain_until_key()));
    assert_eq!(stale, lock_metadata(stored.clone()));

    let mut next = lock_metadata(lock_state("GOVERNANCE", INCOMING_DEADLINE, NEW_REVISION, "", NEW_REVISION));
    s3lite_bucket_types::reconcile_stored_object_lock(&mut next, stored);
    assert_eq!(next, lock_metadata(lock_state("GOVERNANCE", INCOMING_DEADLINE, NEW_REVISION, "ON", CURRENT_REVISION)));

    let mut removal = lock_metadata(lock_state("", "", NEW_REVISION, "OFF", NEW_REVISION));
    let prior = lock_state("GOVERNANCE", CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION);
    s3lite_bucket_types::reconcile_stored_object_lock(&mut removal, prior);
    assert_eq!(removal, lock_metadata(lock_state("", "", NEW_REVISION, "OFF", NEW_REVISION)));
}

fn legal_hold_off() -> objectlock::ObjectLegalHold {
    objectlock::ObjectLegalHold { status: objectlock::LEGAL_HOLD_OFF.clone(), ..Default::default() }
}

/// A replica write of a newer retention and an older legal hold over the version that is stored.
async fn replica_retention() -> s3lite_bucket_types::ReplicatedObjectLock {
    let lookup: GetObjectInfoFn = Arc::new(|_, _, _, options| {
        assert_eq!(options.version_id, "stored-version");
        assert!(options.replication_request);
        let state = lock_state("GOVERNANCE", CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION);
        let stored = ObjectInfo { user_defined: lock_metadata(state), ..Default::default() };
        Box::pin(async { Ok(stored) })
    });
    let stored = s3lite_bucket_types::replica_stored_lock(&Ctx::background(), &lookup, "b", "o", "stored-version").await.unwrap();
    let deadline = s3lite_bucket_types::parse_rfc3339_nano(INCOMING_DEADLINE).unwrap();
    s3lite_bucket_types::ReplicatedObjectLock {
        stored,
        replica_trusted: true,
        lock: s3lite_bucket_types::PutObjectLock {
            mode: objectlock::RET_GOVERNANCE.clone(),
            retain_until: objectlock::RetentionDate { time: Some(deadline) },
            legal_hold: legal_hold_off(),
        },
        source_retention_timestamp: s3lite_bucket_types::parse_rfc3339_nano(NEW_REVISION).unwrap(),
        source_legal_hold_timestamp: s3lite_bucket_types::parse_rfc3339_nano(OLD_REVISION).unwrap(),
    }
}

#[tokio::test]
async fn a_replica_applies_source_timestamps_and_preserves_the_other_destination_field() {
    let mut metadata = lock_metadata(ObjectLockState::default());
    replica_retention().await.apply_to(&mut metadata);
    let expected = lock_state("GOVERNANCE", "2028-01-01T00:00:00.000Z", NEW_REVISION, "ON", CURRENT_REVISION);
    assert_eq!(metadata, lock_metadata(expected));
}

#[tokio::test]
async fn a_replica_removes_a_legal_hold_with_a_newer_source_timestamp() {
    let removal = s3lite_bucket_types::ReplicatedObjectLock {
        lock: s3lite_bucket_types::PutObjectLock { legal_hold: legal_hold_off(), ..Default::default() },
        source_legal_hold_timestamp: s3lite_bucket_types::parse_rfc3339_nano(NEW_REVISION).unwrap(),
        ..replica_retention().await
    };
    let mut metadata = lock_metadata(ObjectLockState::default());
    removal.apply_to(&mut metadata);
    assert_eq!(metadata, lock_metadata(lock_state("", "", NEW_REVISION, "OFF", NEW_REVISION)));
}

/// A lookup of the null version that reports the version as absent.
fn absent_null_version(absent: fn() -> anyhow::Error) -> GetObjectInfoFn {
    Arc::new(move |_, bucket, object, options| {
        assert_eq!((bucket.as_str(), object.as_str(), options.version_id.as_str()), ("bucket", "object", "null"));
        assert!(options.no_lock && options.no_audit_log && !options.replication_request);
        Box::pin(async move { Err(absent()) })
    })
}

#[tokio::test]
async fn overwrite_lookup_allows_absence_or_delete_markers_and_returns_other_read_errors() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let place = (&dirs, "bucket", "object");
    let absent_versions: [fn() -> anyhow::Error; 3] = [
        || ObjectNotFound::default().into(),
        || VersionNotFound::default().into(),
        || MethodNotAllowed::default().into(),
    ];
    for absent in absent_versions {
        let lookup = absent_null_version(absent);
        s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, place, &lookup).await.unwrap();
    }

    let failing: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Err(StorageError::DiskNotFound.into()) }));
    let error = s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, place, &failing)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound));
}

/// A lookup of a version under legal hold that checks what each kind of request asks for.
fn held_version_of(expected_object: String) -> GetObjectInfoFn {
    Arc::new(move |_, bucket, object, options| {
        assert_eq!((bucket.as_str(), object), ("bucket", expected_object.clone()));
        assert!(options.no_lock && options.no_audit_log && !options.replication_request);
        let tier = if options.version_id == "version" { "COLD" } else { "" };
        assert!(["null", "version"].contains(&options.version_id.as_str()), "unexpected version");
        assert_eq!(options.transition.tier, tier);
        assert_eq!(options.transition.expire_restored, !tier.is_empty());
        let held = HashMap::from([(s3lite_bucket_types::legal_hold_key(), "ON".to_string())]);
        Box::pin(async { Ok(ObjectInfo { user_defined: held, ..Default::default() }) })
    })
}

#[tokio::test]
async fn overwrite_refuses_an_active_legal_hold_and_keeps_the_addressed_version() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let object = encode_dir_object("directory/");
    let lookup = held_version_of(object.clone());
    let place = (&dirs, "bucket", object.as_str());
    let null = s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, place, &lookup).await.unwrap_err();
    let transition = TransitionOptions { tier: "COLD".to_string(), expire_restored: true, ..Default::default() };
    let version = ("bucket", object.as_str(), "version");
    let named = s3lite_bucket_types::check_version_locked_for_overwrite(&ctx, &dirs, version, &lookup, transition).await.unwrap_err();
    for (error, version) in [(&null, "null"), (&named, "version")] {
        let locked = s3lite_errkit::find::<_, ObjectLocked>(error).expect("the legal hold protects the stored version");
        assert_eq!((locked.bucket.as_str(), locked.object.as_str(), locked.version_id.as_str()), ("bucket", "directory/", version));
    }
}

#[tokio::test]
async fn overwrite_of_a_version_without_protection_is_allowed() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let object = encode_dir_object("directory/");
    let open: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Ok(ObjectInfo::default()) }));
    let place = (&dirs, "bucket", object.as_str());
    s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, place, &open).await.unwrap();
    let version = ("bucket", object.as_str(), "version");
    s3lite_bucket_types::check_version_locked_for_overwrite(&ctx, &dirs, version, &open, TransitionOptions::default()).await.unwrap();
}

#[tokio::test]
async fn overwrite_check_needs_no_lookup_without_bucket_lock_or_in_a_metadata_bucket() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let unneeded: GetObjectInfoFn = Arc::new(|_, _, _, _| panic!("no lookup needed without bucket lock"));
    let plain = (&dirs, "bucket", "object");
    s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(false), &ctx, plain, &unneeded).await.unwrap();
    let system = (&dirs, dirs.meta(), "object");
    s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, system, &unneeded).await.unwrap();
}
