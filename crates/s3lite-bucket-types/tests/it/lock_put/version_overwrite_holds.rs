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

#[tokio::test]
async fn version_overwrite_check_skips_metadata_and_treats_missing_versions_as_unprotected() {
    let dirs = SysDirs::standard();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let observed = calls.clone();
    let missing: GetObjectInfoFn = Arc::new(move |_, bucket, object, options| {
        observed.lock().unwrap().push((bucket, object, options.version_id, options.no_lock, options.no_audit_log));
        Box::pin(async {
            Err(anyhow::Error::new(VersionNotFound {
                bucket: "b".into(),
                object: "o".into(),
                version_id: "null".into(),
                ..Default::default()
            }))
        })
    });

    s3lite_bucket_types::check_version_locked_for_overwrite(
        &s3lite_ctx::Ctx::background(),
        &dirs,
        ("b", "o", ""),
        &missing,
        TransitionOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(calls.lock().unwrap().as_slice(), &[("b".into(), "o".into(), "null".into(), true, true)]);

    calls.lock().unwrap().clear();
    s3lite_bucket_types::check_version_locked_for_overwrite(
        &s3lite_ctx::Ctx::background(),
        &dirs,
        (dirs.meta(), "o", "v1"),
        &missing,
        TransitionOptions::default(),
    )
    .await
    .unwrap();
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

#[tokio::test]
async fn a_replica_applies_source_timestamps_and_preserves_the_other_destination_field() {
    let lookup: GetObjectInfoFn = Arc::new(|_, _, _, options| {
        assert_eq!(options.version_id, "stored-version");
        assert!(options.replication_request);
        Box::pin(async {
            Ok(ObjectInfo {
                user_defined: lock_metadata(lock_state("GOVERNANCE", CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION)),
                ..Default::default()
            })
        })
    });
    let stored = s3lite_bucket_types::replica_stored_lock(&Ctx::background(), &lookup, "b", "o", "stored-version")
        .await.unwrap();
    let revision = s3lite_bucket_types::parse_rfc3339_nano(NEW_REVISION).unwrap();
    let deadline = s3lite_bucket_types::parse_rfc3339_nano(INCOMING_DEADLINE).unwrap();
    let older = s3lite_bucket_types::parse_rfc3339_nano(OLD_REVISION).unwrap();
    let fresh_retention = s3lite_bucket_types::ReplicatedObjectLock {
        stored: stored.clone(),
        replica_trusted: true,
        lock: s3lite_bucket_types::PutObjectLock {
            mode: objectlock::RET_GOVERNANCE.clone(),
            retain_until: objectlock::RetentionDate { time: Some(deadline) },
            legal_hold: objectlock::ObjectLegalHold { status: objectlock::LEGAL_HOLD_OFF.clone(), ..Default::default() },
        },
        source_retention_timestamp: revision,
        source_legal_hold_timestamp: older,
    };
    let mut metadata = lock_metadata(ObjectLockState::default());
    fresh_retention.apply_to(&mut metadata);
    assert_eq!(metadata, lock_metadata(lock_state("GOVERNANCE", "2028-01-01T00:00:00.000Z", NEW_REVISION, "ON", CURRENT_REVISION)));

    let removal = s3lite_bucket_types::ReplicatedObjectLock {
        lock: s3lite_bucket_types::PutObjectLock {
            legal_hold: objectlock::ObjectLegalHold { status: objectlock::LEGAL_HOLD_OFF.clone(), ..Default::default() },
            ..Default::default()
        },
        source_legal_hold_timestamp: revision,
        ..fresh_retention
    };
    let mut metadata = lock_metadata(ObjectLockState::default());
    removal.apply_to(&mut metadata);
    assert_eq!(metadata, lock_metadata(lock_state("", "", NEW_REVISION, "OFF", NEW_REVISION)));
}

#[tokio::test]
async fn overwrite_lookup_allows_absence_or_delete_markers_and_returns_other_read_errors() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let absent_versions: [fn() -> anyhow::Error; 3] = [
        || ObjectNotFound::default().into(),
        || VersionNotFound::default().into(),
        || MethodNotAllowed::default().into(),
    ];
    for absent in absent_versions {
        let lookup: GetObjectInfoFn = Arc::new(move |_, bucket, object, options| {
            assert_eq!((bucket.as_str(), object.as_str(), options.version_id.as_str()), ("bucket", "object", "null"));
            assert!(options.no_lock && options.no_audit_log);
            assert!(!options.replication_request);
            Box::pin(async move { Err(absent()) })
        });
        s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", "object"), &lookup)
            .await.unwrap();
    }

    let failing: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Err(StorageError::DiskNotFound.into()) }));
    let error = s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", "object"), &failing)
        .await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound));

    let unneeded: GetObjectInfoFn = Arc::new(|_, _, _, _| panic!("no lookup needed without bucket lock"));
    s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(false), &ctx, (&dirs, "bucket", "object"), &unneeded)
        .await.unwrap();
    s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, dirs.meta(), "object"), &unneeded)
        .await.unwrap();
}

#[tokio::test]
async fn overwrite_refuses_an_active_legal_hold_and_keeps_the_addressed_version() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let object = encode_dir_object("directory/");
    let expected_object = object.clone();
    let lookup: GetObjectInfoFn = Arc::new(move |_, bucket, object, options| {
        assert_eq!(bucket, "bucket");
        assert_eq!(object, expected_object);
        assert!(options.no_lock && options.no_audit_log);
        assert!(!options.replication_request);
        let version = options.version_id;
        Box::pin(async move {
            match version.as_str() {
                "null" => assert!(options.transition.tier.is_empty()),
                "version" => {
                    assert_eq!(options.transition.tier, "COLD");
                    assert!(options.transition.expire_restored);
                }
                _ => panic!("unexpected version {version}"),
            }
            Ok(ObjectInfo {
                user_defined: HashMap::from([(s3lite_bucket_types::legal_hold_key(), "ON".to_string())]),
                ..Default::default()
            })
        })
    });
    let null = s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", &object), &lookup)
        .await.unwrap_err();
    let transition = TransitionOptions { tier: "COLD".to_string(), expire_restored: true, ..Default::default() };
    let named = s3lite_bucket_types::check_version_locked_for_overwrite(&ctx, &dirs, ("bucket", &object, "version"), &lookup, transition)
        .await.unwrap_err();
    for (error, version) in [(&null, "null"), (&named, "version")] {
        let locked = s3lite_errkit::find::<_, ObjectLocked>(error).expect("the legal hold protects the stored version");
        assert_eq!((locked.bucket.as_str(), locked.object.as_str(), locked.version_id.as_str()), ("bucket", "directory/", version));
    }

    let unprotected: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Ok(ObjectInfo::default()) }));
    s3lite_bucket_types::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", &object), &unprotected)
        .await.unwrap();
    s3lite_bucket_types::check_version_locked_for_overwrite(&ctx, &dirs, ("bucket", &object, "version"), &unprotected, TransitionOptions::default())
        .await.unwrap();
}
