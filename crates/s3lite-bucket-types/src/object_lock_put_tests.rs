use crate::{ObjectLockStateOps, compare_lock_revision, older_than};
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::{GetObjectInfoFn, ObjectLockState, TransitionOptions};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{MethodNotAllowed, ObjectInfo, ObjectLocked, ObjectNotFound, StorageError, VersionNotFound};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[test]
fn lock_revision_helpers_restore_independent_values_without_touching_other_metadata() {
    let earlier = "2025-01-01T00:00:00Z";
    let later = "2025-01-02T00:00:00Z";
    assert!(compare_lock_revision(later, earlier) > 0);
    assert!(compare_lock_revision("unreadable", earlier) < 0);
    assert!(!older_than(earlier, Timestamp::default()));
    assert!(older_than("unreadable", Timestamp::from_secs_nanos(1_735_776_000, 0)));

    let stored = s3lite_ports::cmd::engine_vocab::ObjectLockState {
        mode: "GOVERNANCE".into(),
        retain_until: later.into(),
        retention_timestamp: earlier.into(),
        legal_hold: "ON".into(),
        legal_hold_timestamp: later.into(),
    };
    let mut metadata = HashMap::from([("unrelated".to_string(), "keep".to_string())]);
    stored.restore_retention(&mut metadata);
    stored.restore_legal_hold(&mut metadata);
    assert_eq!(metadata.get("unrelated").map(String::as_str), Some("keep"));
    assert_eq!(metadata.get(&crate::mode_key()).map(String::as_str), Some("GOVERNANCE"));
    assert_eq!(
        metadata.get(&crate::retain_until_key()).map(String::as_str),
        Some(later)
    );
    assert_eq!(metadata.get(&crate::legal_hold_key()).map(String::as_str), Some("ON"));
}

#[tokio::test]
async fn replica_lookup_defaults_missing_versions_and_preserves_other_results() {
    let missing: GetObjectInfoFn = Arc::new(|_, _, _, _| {
        Box::pin(async {
            Err(anyhow::Error::new(ObjectNotFound {
                bucket: "b".into(),
                object: "o".into(),
                ..Default::default()
            }))
        })
    });
    let absent = crate::replica_stored_object_info(&s3lite_ctx::Ctx::background(), &missing, "b", "o", "v1")
        .await
        .unwrap();
    assert!(absent.bucket.is_empty() && absent.name.is_empty() && absent.version_id.is_empty());

    let missing_version: GetObjectInfoFn = Arc::new(|_, _, _, _| {
        Box::pin(async {
            Err(anyhow::Error::new(VersionNotFound {
                bucket: "b".into(),
                object: "o".into(),
                version_id: "v1".into(),
                ..Default::default()
            }))
        })
    });
    let absent_version =
        crate::replica_stored_object_info(&s3lite_ctx::Ctx::background(), &missing_version, "b", "o", "v1")
            .await
            .unwrap();
    assert!(absent_version.bucket.is_empty() && absent_version.name.is_empty() && absent_version.version_id.is_empty());

    let seen = Arc::new(Mutex::new(None));
    let seen_args = seen.clone();
    let found: GetObjectInfoFn = Arc::new(move |_, bucket, object, options| {
        *seen_args.lock().unwrap() = Some((bucket, object, options.version_id, options.replication_request));
        Box::pin(async {
            Ok(ObjectInfo {
                bucket: "b".into(),
                name: "o".into(),
                version_id: "v2".into(),
                size: 7,
                ..Default::default()
            })
        })
    });
    let found_info = crate::replica_stored_object_info(&s3lite_ctx::Ctx::background(), &found, "b", "o", "v2")
        .await
        .unwrap();
    assert_eq!(
        (
            found_info.bucket.as_str(),
            found_info.name.as_str(),
            found_info.version_id.as_str(),
            found_info.size
        ),
        ("b", "o", "v2", 7)
    );
    assert_eq!(
        seen.lock().unwrap().as_ref().unwrap(),
        &("b".into(), "o".into(), "v2".into(), true)
    );

    let failed: GetObjectInfoFn =
        Arc::new(|_, _, _, _| Box::pin(async { Err(anyhow::anyhow!("replica lookup failed")) }));
    assert!(
        crate::replica_stored_object_info(&s3lite_ctx::Ctx::background(), &failed, "b", "o", "v1")
            .await
            .unwrap_err()
            .to_string()
            .contains("replica lookup failed")
    );
}

#[test]
fn pool_retention_and_legal_hold_ordering_is_deterministic_for_fixed_state_values() {
    use s3lite_bucket_rules::internal::bucket::object::lock::RET_COMPLIANCE;

    let fixed_now = Timestamp::from_secs_nanos(1_735_689_600, 0);
    let compliance_short = lock_state(
        &RET_COMPLIANCE.to_string(),
        "2026-01-01T00:00:00Z",
        "2025-03-01T00:00:00Z",
        "",
        "",
    );
    let compliance_long = lock_state(
        &RET_COMPLIANCE.to_string(),
        "2027-01-01T00:00:00Z",
        "2025-02-01T00:00:00Z",
        "",
        "",
    );
    assert!(crate::compare_pool_retention(&compliance_long, &compliance_short, fixed_now) > 0);

    let governance_old = lock_state("GOVERNANCE", "2027-01-01T00:00:00Z", "2025-01-01T00:00:00Z", "", "");
    let governance_new = lock_state("GOVERNANCE", "2026-01-01T00:00:00Z", "2025-04-01T00:00:00Z", "", "");
    assert!(crate::compare_pool_retention(&governance_new, &governance_old, fixed_now) > 0);

    let hold_on_old = lock_state("", "", "", "ON", "2025-01-01T00:00:00Z");
    let hold_off_new = lock_state("", "", "", "OFF", "2025-02-01T00:00:00Z");
    assert!(crate::compare_pool_legal_hold(&hold_off_new, &hold_on_old) > 0);
    let hold_on_same = lock_state("", "", "", "ON", "2025-01-01T00:00:00Z");
    let hold_off_same = lock_state("", "", "", "OFF", "2025-01-01T00:00:00Z");
    assert!(crate::compare_pool_legal_hold(&hold_on_same, &hold_off_same) > 0);
}

#[test]
fn uncertain_compliance_deadlines_sort_ahead_of_readable_protection_and_revisions() {
    let now = crate::parse_rfc3339_nano("2026-01-01T00:00:00Z").unwrap();
    let unreadable = lock_state("COMPLIANCE", "unreadable", OLD_REVISION, "", "");
    let active = lock_state("COMPLIANCE", "2027-01-01T00:00:00Z", CURRENT_REVISION, "", "");
    let expired = lock_state("COMPLIANCE", "2026-01-01T00:00:00Z", NEW_REVISION, "", "");
    let governance = lock_state("GOVERNANCE", "2028-01-01T00:00:00Z", NEW_REVISION, "", "");
    let compare = |left, right| crate::compare_pool_retention(left, right, now);
    assert!(compare(&unreadable, &active) > 0);
    assert!(compare(&active, &governance) > 0);
    assert!(compare(&active, &expired) > 0);
    assert!(compare(&governance, &expired) > 0, "protection ends at the deadline");
    assert!(unreadable.compliance_would_weaken(&governance));
    assert!(!governance.compliance_would_weaken(&ObjectLockState::default()));
}

#[test]
fn unordered_lock_values_have_a_stable_winner() {
    let now = crate::parse_rfc3339_nano("2026-01-01T00:00:00Z").unwrap();
    let absent = ObjectLockState::default();
    let early = lock_state("GOVERNANCE", "2026-02-01T00:00:00Z", "", "OFF", "legacy-a");
    let late = lock_state("GOVERNANCE", "2026-03-01T00:00:00Z", "", "OFF", "legacy-b");
    assert_eq!(compare_lock_revision("legacy-a", "legacy-b"), 0);
    assert!(crate::compare_pool_retention(&early, &absent, now) > 0);
    assert!(crate::compare_pool_retention(&late, &early, now) > 0);
    assert_eq!(crate::compare_pool_retention(&early, &early, now), 0);
    assert!(crate::compare_pool_legal_hold(&late, &early) > 0);
    assert!(crate::compare_pool_legal_hold(&early, &late) < 0);
}

#[test]
fn retention_protection_at_a_fixed_instant_ends_at_the_deadline() {
    let boundary = Timestamp::from_secs_nanos(1_770_000_000, 0);
    let before = Timestamp::from_secs_nanos(1_769_999_999, 999_999_999);
    for mode in [objectlock::RET_COMPLIANCE.clone(), objectlock::RET_GOVERNANCE.clone()] {
        let mut retention = objectlock::ObjectRetention {
            mode,
            retain_until_date: objectlock::RetentionDate { time: Some(boundary) },
            ..Default::default()
        };
        assert!(crate::retention_active_at(&retention, before));
        assert!(!crate::retention_active_at(&retention, boundary));
        retention.retain_until_date.time = None;
        assert!(!crate::retention_active_at(&retention, before));
    }
    let no_mode = objectlock::ObjectRetention {
        retain_until_date: objectlock::RetentionDate { time: Some(boundary) },
        ..Default::default()
    };
    assert!(!crate::retention_active_at(&no_mode, before));
}

#[test]
fn deletion_checks_protect_a_held_version_with_no_retention_even_when_markers_are_ignored() {
    let ctx = Ctx::background();
    let mut object = ObjectInfo::default();
    assert!(!crate::enforce_retention_for_deletion(&ctx, &object));
    object.user_defined.insert(crate::legal_hold_key(), "ON".to_string());
    assert!(crate::enforce_retention_for_deletion(&ctx, &object));
    object.delete_marker = true;
    assert!(!crate::enforce_retention_for_deletion(&ctx, &object));
}

#[test]
fn lock_metadata_is_left_intact_when_an_ordinary_request_supplies_no_lock_fields() {
    let state = lock_state("GOVERNANCE", CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION);
    let mut metadata = lock_metadata(state.clone());
    let original = metadata.clone();
    crate::ReplicatedObjectLock {
        stored: state,
        replica_trusted: false,
        lock: crate::PutObjectLock::default(),
        source_retention_timestamp: Timestamp::default(),
        source_legal_hold_timestamp: Timestamp::default(),
    }.apply_to(&mut metadata);
    assert_eq!(metadata, original);
}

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
    let state = crate::reduce_pool_lock_state(&copies, &crate::stored_object_lock_state);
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

    crate::check_version_locked_for_overwrite(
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
    crate::check_version_locked_for_overwrite(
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

const OLD_REVISION: &str = "2025-01-01T00:00:00Z";
const CURRENT_REVISION: &str = "2025-02-01T00:00:00Z";
const NEW_REVISION: &str = "2025-03-01T00:00:00Z";
const CURRENT_DEADLINE: &str = "2027-01-01T00:00:00Z";
const INCOMING_DEADLINE: &str = "2028-01-01T00:00:00Z";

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
        crate::reconcile_stored_object_lock(&mut incoming, stored.clone());
        let expected = lock_state("GOVERNANCE", until, expected_retention_at, hold, expected_hold_at);
        assert_eq!(incoming, lock_metadata(expected), "retention at {retention_at}, legal hold at {hold_at}");
    }
}

#[test]
fn replica_reconciliation_retains_a_stored_removal_and_ignores_an_absent_hold() {
    let stored = lock_state("", "", CURRENT_REVISION, "ON", CURRENT_REVISION);
    let mut stale = lock_metadata(lock_state("GOVERNANCE", INCOMING_DEADLINE, OLD_REVISION, "OFF", OLD_REVISION));
    crate::reconcile_stored_object_lock(&mut stale, stored.clone());
    assert!(!stale.contains_key(&crate::mode_key()));
    assert!(!stale.contains_key(&crate::retain_until_key()));
    assert_eq!(stale, lock_metadata(stored.clone()));

    let mut next = lock_metadata(lock_state("GOVERNANCE", INCOMING_DEADLINE, NEW_REVISION, "", NEW_REVISION));
    crate::reconcile_stored_object_lock(&mut next, stored);
    assert_eq!(next, lock_metadata(lock_state("GOVERNANCE", INCOMING_DEADLINE, NEW_REVISION, "ON", CURRENT_REVISION)));

    let mut removal = lock_metadata(lock_state("", "", NEW_REVISION, "OFF", NEW_REVISION));
    let prior = lock_state("GOVERNANCE", CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION);
    crate::reconcile_stored_object_lock(&mut removal, prior);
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
    let stored = crate::replica_stored_lock(&Ctx::background(), &lookup, "b", "o", "stored-version")
        .await.unwrap();
    let revision = crate::parse_rfc3339_nano(NEW_REVISION).unwrap();
    let deadline = crate::parse_rfc3339_nano(INCOMING_DEADLINE).unwrap();
    let older = crate::parse_rfc3339_nano(OLD_REVISION).unwrap();
    let fresh_retention = crate::ReplicatedObjectLock {
        stored: stored.clone(),
        replica_trusted: true,
        lock: crate::PutObjectLock {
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

    let removal = crate::ReplicatedObjectLock {
        lock: crate::PutObjectLock {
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

fn lock_metadata(state: ObjectLockState) -> HashMap<String, String> {
    let mut metadata = to_pool_obj_info(state).obj_info.user_defined;
    metadata.retain(|_, value| !value.is_empty());
    metadata.insert("x-amz-meta-unrelated".to_string(), "preserve this".to_string());
    metadata
}

struct BucketLock(bool);

#[async_trait::async_trait]
impl crate::BucketObjectLockQueries for BucketLock {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<objectlock::Retention> {
        assert_eq!(bucket, "bucket");
        Ok(objectlock::Retention { lock_enabled: self.0, ..Default::default() })
    }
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
        crate::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", "object"), &lookup)
            .await.unwrap();
    }

    let failing: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Err(StorageError::DiskNotFound.into()) }));
    let error = crate::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", "object"), &failing)
        .await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound));

    let unneeded: GetObjectInfoFn = Arc::new(|_, _, _, _| panic!("no lookup needed without bucket lock"));
    crate::check_object_locked_for_overwrite(&BucketLock(false), &ctx, (&dirs, "bucket", "object"), &unneeded)
        .await.unwrap();
    crate::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, dirs.meta(), "object"), &unneeded)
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
                user_defined: HashMap::from([(crate::legal_hold_key(), "ON".to_string())]),
                ..Default::default()
            })
        })
    });
    let null = crate::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", &object), &lookup)
        .await.unwrap_err();
    let transition = TransitionOptions { tier: "COLD".to_string(), expire_restored: true, ..Default::default() };
    let named = crate::check_version_locked_for_overwrite(&ctx, &dirs, ("bucket", &object, "version"), &lookup, transition)
        .await.unwrap_err();
    for (error, version) in [(&null, "null"), (&named, "version")] {
        let locked = s3lite_errkit::find::<_, ObjectLocked>(error).expect("the legal hold protects the stored version");
        assert_eq!((locked.bucket.as_str(), locked.object.as_str(), locked.version_id.as_str()), ("bucket", "directory/", version));
    }

    let unprotected: GetObjectInfoFn = Arc::new(|_, _, _, _| Box::pin(async { Ok(ObjectInfo::default()) }));
    crate::check_object_locked_for_overwrite(&BucketLock(true), &ctx, (&dirs, "bucket", &object), &unprotected)
        .await.unwrap();
    crate::check_version_locked_for_overwrite(&ctx, &dirs, ("bucket", &object, "version"), &unprotected, TransitionOptions::default())
        .await.unwrap();
}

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

fn lock_state(
    mode: &str,
    retain_until: &str,
    retention_timestamp: &str,
    legal_hold: &str,
    legal_hold_timestamp: &str,
) -> s3lite_ports::cmd::engine_vocab::ObjectLockState {
    s3lite_ports::cmd::engine_vocab::ObjectLockState {
        mode: mode.into(),
        retain_until: retain_until.into(),
        retention_timestamp: retention_timestamp.into(),
        legal_hold: legal_hold.into(),
        legal_hold_timestamp: legal_hold_timestamp.into(),
    }
}

fn to_pool_obj_info(state: s3lite_ports::cmd::engine_vocab::ObjectLockState) -> crate::PoolObjInfo {
    let user_defined = HashMap::from([
        (crate::mode_key(), state.mode),
        (crate::retain_until_key(), state.retain_until),
        (crate::retention_timestamp_key(), state.retention_timestamp),
        (crate::legal_hold_key(), state.legal_hold),
        (crate::legal_hold_timestamp_key(), state.legal_hold_timestamp),
    ]);
    crate::PoolObjInfo {
        obj_info: ObjectInfo {
            user_defined,
            ..Default::default()
        },
        ..Default::default()
    }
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

#[test]
fn retention_is_conservative_when_configured_clock_address_cannot_be_parsed() {
    const CHILD: &str = "S3LITE_BUCKET_TYPES_CLOCK_CASE";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "object_lock_put_tests::retention_is_conservative_when_configured_clock_address_cannot_be_parsed",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("S3LITE_NTP_SERVER", "127.0.0.1:invalid-port")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }

    let ctx = Ctx::background();
    assert!(crate::clock_now(&ctx).is_none());
    let retention = objectlock::ObjectRetention {
        mode: objectlock::RET_COMPLIANCE.clone(),
        retain_until_date: objectlock::RetentionDate {
            time: Some(crate::wire_zero_time()),
        },
        ..Default::default()
    };
    assert!(crate::retention_protects(&ctx, &retention));
    let stored = lock_state("COMPLIANCE", "2000-01-01T00:00:00Z", "", "", "");
    assert!(stored.compliance_would_weaken(&ObjectLockState::default()));
    let current = to_pool_obj_info(stored);
    let removal = to_pool_obj_info(lock_state("", "", "2025-01-01T00:00:00Z", "", ""));
    let selected = crate::reduce_pool_lock_state(&[removal, current], &crate::stored_object_lock_state);
    assert_eq!(selected.mode, "COMPLIANCE");
}
