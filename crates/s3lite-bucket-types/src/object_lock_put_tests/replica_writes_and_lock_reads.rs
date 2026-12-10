use super::*;

#[test]
fn marker_overwrite_rejects_an_active_hold_or_unreadable_version() {
    let ctx = Ctx::background();
    let object = ObjectRef::new("bucket", "object");
    let protected = ObjectInfo {
        user_defined: HashMap::from([(crate::legal_hold_key(), "ON".to_string())]),
        ..Default::default()
    };
    let err = crate::refuse_locked_marker_overwrite(&ctx, object, "v", &protected, None).unwrap_err();
    let locked = s3lite_errkit::find::<_, ObjectLocked>(&err).unwrap();
    assert_eq!(locked.version_id, "v");

    let read_error = s3lite_errkit::Shared::new(StorageError::DiskNotFound.into());
    let err = crate::refuse_locked_marker_overwrite(&ctx, object, "v", &protected, Some(&read_error)).unwrap_err();
    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound));
    let absent = s3lite_errkit::Shared::new(MethodNotAllowed::default().into());
    crate::refuse_locked_marker_overwrite(&ctx, object, "v", &protected, Some(&absent)).unwrap();

    let marker = ObjectInfo { delete_marker: true, ..protected };
    crate::refuse_locked_marker_overwrite(&ctx, object, "v", &marker, None).unwrap();
}

#[test]
fn pool_selection_prefers_the_longer_live_compliance_deadline_to_a_newer_revision() {
    let first = lock_state("COMPLIANCE", "9990-01-01T00:00:00Z", "2025-01-03T00:00:00Z", "OFF", "");
    let longest = lock_state("COMPLIANCE", "9991-01-01T00:00:00Z", "2025-01-01T00:00:00Z", "ON", "");
    let no_lock = lock_state("", "", "2025-01-04T00:00:00Z", "", "");
    let a = to_pool_obj_info(first.clone());
    let b = to_pool_obj_info(longest.clone());
    let c = to_pool_obj_info(no_lock);
    let read = crate::stored_object_lock_state;
    let selected = crate::reduce_pool_lock_state(&[a, b, c], &read);
    assert_eq!(selected.retain_until, longest.retain_until);
    assert_eq!(selected.legal_hold, "ON");
    let now = crate::parse_rfc3339_nano("2025-01-01T00:00:00Z").unwrap();
    assert!(crate::compare_pool_retention(&longest, &first, now) > 0);
    let updated = lock_state("COMPLIANCE", &longest.retain_until, "2025-01-02T00:00:00Z", "", "");
    assert!(crate::compare_pool_retention(&updated, &longest, now) > 0);
    let left = lock_state("GOVERNANCE", "2026-01-01T00:00:00Z", "", "", "");
    let right = lock_state("GOVERNANCE", "2026-01-01T01:00:00+01:00", "", "", "");
    assert_eq!(
        crate::compare_pool_retention(&left, &right, now),
        left.retain_until.cmp(&right.retain_until) as i32
    );
}

#[test]
fn local_and_replica_writes_respect_compliance_and_independent_legal_hold_revisions() {
    let until = crate::parse_rfc3339_nano("9990-01-01T00:00:00Z").unwrap();
    let at = crate::parse_rfc3339_nano("2025-01-01T00:00:00Z").unwrap();
    let status = objectlock::ObjectLegalHold {
        status: objectlock::LEGAL_HOLD_ON.clone(),
        ..Default::default()
    };
    let mut metadata = HashMap::new();
    let mut change = crate::ReplicatedObjectLock {
        stored: ObjectLockState::default(),
        replica_trusted: false,
        lock: crate::PutObjectLock {
            mode: objectlock::RET_COMPLIANCE.clone(),
            retain_until: objectlock::RetentionDate { time: Some(until) },
            legal_hold: status,
        },
        source_retention_timestamp: Timestamp::default(),
        source_legal_hold_timestamp: Timestamp::default(),
    };
    change.apply_to(&mut metadata);
    let written = crate::stored_object_lock_state(&metadata);
    assert_eq!(written.mode, "COMPLIANCE");
    assert_eq!(written.legal_hold, "ON");
    assert!(crate::parse_rfc3339_nano(&written.retention_timestamp).unwrap() > at);
    assert!(crate::parse_rfc3339_nano(&written.legal_hold_timestamp).unwrap() > at);

    change.replica_trusted = true;
    change.source_retention_timestamp = at;
    change.stored = written;
    change.lock = crate::PutObjectLock::default();
    metadata.clear();
    change.apply_to(&mut metadata);
    assert_eq!(crate::stored_object_lock_state(&metadata).mode, "COMPLIANCE");
    assert_eq!(crate::stored_object_lock_state(&metadata).legal_hold, "ON");

    let expired = lock_state("COMPLIANCE", "2000-01-01T00:00:00Z", "", "", "");
    let unreadable = lock_state("COMPLIANCE", "corrupt-date", "", "", "");
    assert!(!expired.compliance_would_weaken(&ObjectLockState::default()));
    assert!(unreadable.compliance_would_weaken(&ObjectLockState::default()));
    assert!(change.stored.compliance_would_weaken(&ObjectLockState::default()));
    let shorter = lock_state("COMPLIANCE", "9000-01-01T00:00:00Z", "", "", "");
    assert!(change.stored.compliance_would_weaken(&shorter));
    assert!(!shorter.compliance_would_weaken(&change.stored));

    let mut removal = HashMap::from([(crate::retention_timestamp_key(), "9992-01-01T00:00:00Z".into())]);
    crate::reconcile_stored_object_lock(&mut removal, change.stored);
    assert_eq!(crate::stored_object_lock_state(&removal).mode, "COMPLIANCE");
}

#[tokio::test]
async fn overwrite_consults_live_version_retention_when_legal_hold_is_absent() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let read: GetObjectInfoFn = Arc::new(|_, _, _, _| {
        Box::pin(async {
            Ok(ObjectInfo {
                user_defined: HashMap::from([
                    (crate::mode_key(), "GOVERNANCE".into()),
                    (crate::retain_until_key(), "9990-01-01T00:00:00Z".into()),
                ]),
                ..Default::default()
            })
        })
    });
    let error = crate::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", "object"), &read)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, ObjectLocked>(&error).is_some());
}

#[test]
fn old_lock_values_remain_effective_without_replication_revision_headers() {
    let state = lock_state("GOVERNANCE", "2027-01-01T00:00:00Z", "", "ON", "");
    let mut output = HashMap::new();
    state.restore_retention(&mut output);
    state.restore_legal_hold(&mut output);
    assert_eq!(output.get(&crate::mode_key()).map(String::as_str), Some("GOVERNANCE"));
    assert_eq!(output.get(&crate::legal_hold_key()).map(String::as_str), Some("ON"));
    assert!(!output.contains_key(&crate::retention_timestamp_key()));
    assert!(!output.contains_key(&crate::legal_hold_timestamp_key()));
    output.clear();
    ObjectLockState::default().restore_legal_hold(&mut output);
    assert!(output.is_empty());
}

#[tokio::test]
async fn object_lock_slot_and_replica_reads_propagate_the_underlying_storage_error() {
    use crate::BucketObjectLockQueries;

    struct RetentionStore;
    s3lite_host_ports::impl_hub_any!(RetentionStore);

    #[async_trait::async_trait]
    impl BucketObjectLockQueries for RetentionStore {
        async fn get_value(&self, bucket: &str) -> anyhow::Result<objectlock::Retention> {
            assert_eq!(bucket, "locked-bucket");
            Ok(objectlock::Retention {
                lock_enabled: true,
                ..Default::default()
            })
        }
    }

    let slot: s3lite_state::Svc<dyn crate::BucketObjectLockHandle> = s3lite_state::Svc::with(Arc::new(RetentionStore));
    let port: &dyn BucketObjectLockQueries = &slot;
    assert!(port.get_value("locked-bucket").await.unwrap().lock_enabled);

    let ctx = Ctx::background();
    let failure: GetObjectInfoFn =
        Arc::new(|_, _, _, _| Box::pin(async { Err(StorageError::DiskAccessDenied.into()) }));
    let error = crate::replica_stored_lock(&ctx, &failure, "locked-bucket", "object", "v")
        .await
        .err()
        .unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied));
    let error = crate::check_version_locked_for_overwrite(
        &ctx,
        &SysDirs::standard(),
        ("locked-bucket", "object", "v"),
        &failure,
        TransitionOptions::default(),
    )
    .await
    .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied));
}

#[test]
fn migration_lock_log_reads_the_error_once_per_report_attempt() {
    use s3lite_logger::internal::logger::AsLogErr;
    use std::cell::Cell;

    struct ObservedError(Cell<u32>, anyhow::Error);
    impl AsLogErr for ObservedError {
        fn as_log_err(&self) -> Option<&anyhow::Error> {
            self.0.set(self.0.get() + 1);
            Some(&self.1)
        }
    }

    let source = ObservedError(Cell::new(0), StorageError::DiskAccessDenied.into());
    let ctx = Ctx::background();
    crate::internal_log_once_if(&ctx, &source, "bucket-metadata-lock-reports", &[]);
    assert_eq!(source.0.get(), 1);
}
