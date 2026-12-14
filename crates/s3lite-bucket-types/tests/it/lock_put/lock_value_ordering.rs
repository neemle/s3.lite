use s3lite_bucket_types::ObjectLockStateOps;
use super::{Arc, CURRENT_DEADLINE, CURRENT_REVISION, Ctx, GetObjectInfoFn, HashMap, Mutex, NEW_REVISION, OLD_REVISION, ObjectInfo, ObjectLockState, ObjectNotFound, Timestamp, VersionNotFound, compare_lock_revision, lock_metadata, lock_state, objectlock, older_than};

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
    assert_eq!(metadata.get(&s3lite_bucket_types::mode_key()).map(String::as_str), Some("GOVERNANCE"));
    assert_eq!(
        metadata.get(&s3lite_bucket_types::retain_until_key()).map(String::as_str),
        Some(later)
    );
    assert_eq!(metadata.get(&s3lite_bucket_types::legal_hold_key()).map(String::as_str), Some("ON"));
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
    let absent = s3lite_bucket_types::replica_stored_object_info(&s3lite_ctx::Ctx::background(), &missing, "b", "o", "v1")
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
        s3lite_bucket_types::replica_stored_object_info(&s3lite_ctx::Ctx::background(), &missing_version, "b", "o", "v1")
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
    let found_info = s3lite_bucket_types::replica_stored_object_info(&s3lite_ctx::Ctx::background(), &found, "b", "o", "v2")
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
        s3lite_bucket_types::replica_stored_object_info(&s3lite_ctx::Ctx::background(), &failed, "b", "o", "v1")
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
    assert!(s3lite_bucket_types::compare_pool_retention(&compliance_long, &compliance_short, fixed_now) > 0);

    let governance_old = lock_state("GOVERNANCE", "2027-01-01T00:00:00Z", "2025-01-01T00:00:00Z", "", "");
    let governance_new = lock_state("GOVERNANCE", "2026-01-01T00:00:00Z", "2025-04-01T00:00:00Z", "", "");
    assert!(s3lite_bucket_types::compare_pool_retention(&governance_new, &governance_old, fixed_now) > 0);

    let hold_on_old = lock_state("", "", "", "ON", "2025-01-01T00:00:00Z");
    let hold_off_new = lock_state("", "", "", "OFF", "2025-02-01T00:00:00Z");
    assert!(s3lite_bucket_types::compare_pool_legal_hold(&hold_off_new, &hold_on_old) > 0);
    let hold_on_same = lock_state("", "", "", "ON", "2025-01-01T00:00:00Z");
    let hold_off_same = lock_state("", "", "", "OFF", "2025-01-01T00:00:00Z");
    assert!(s3lite_bucket_types::compare_pool_legal_hold(&hold_on_same, &hold_off_same) > 0);
}

#[test]
fn uncertain_compliance_deadlines_sort_ahead_of_readable_protection_and_revisions() {
    let now = s3lite_bucket_types::parse_rfc3339_nano("2026-01-01T00:00:00Z").unwrap();
    let unreadable = lock_state("COMPLIANCE", "unreadable", OLD_REVISION, "", "");
    let active = lock_state("COMPLIANCE", "2027-01-01T00:00:00Z", CURRENT_REVISION, "", "");
    let expired = lock_state("COMPLIANCE", "2026-01-01T00:00:00Z", NEW_REVISION, "", "");
    let governance = lock_state("GOVERNANCE", "2028-01-01T00:00:00Z", NEW_REVISION, "", "");
    let compare = |left, right| s3lite_bucket_types::compare_pool_retention(left, right, now);
    assert!(compare(&unreadable, &active) > 0);
    assert!(compare(&active, &governance) > 0);
    assert!(compare(&active, &expired) > 0);
    assert!(compare(&governance, &expired) > 0, "protection ends at the deadline");
    assert!(unreadable.compliance_would_weaken(&governance));
    assert!(!governance.compliance_would_weaken(&ObjectLockState::default()));
}

#[test]
fn unordered_lock_values_have_a_stable_winner() {
    let now = s3lite_bucket_types::parse_rfc3339_nano("2026-01-01T00:00:00Z").unwrap();
    let absent = ObjectLockState::default();
    let early = lock_state("GOVERNANCE", "2026-02-01T00:00:00Z", "", "OFF", "legacy-a");
    let late = lock_state("GOVERNANCE", "2026-03-01T00:00:00Z", "", "OFF", "legacy-b");
    assert_eq!(compare_lock_revision("legacy-a", "legacy-b"), 0);
    assert!(s3lite_bucket_types::compare_pool_retention(&early, &absent, now) > 0);
    assert!(s3lite_bucket_types::compare_pool_retention(&late, &early, now) > 0);
    assert_eq!(s3lite_bucket_types::compare_pool_retention(&early, &early, now), 0);
    assert!(s3lite_bucket_types::compare_pool_legal_hold(&late, &early) > 0);
    assert!(s3lite_bucket_types::compare_pool_legal_hold(&early, &late) < 0);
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
        assert!(s3lite_bucket_types::retention_active_at(&retention, before));
        assert!(!s3lite_bucket_types::retention_active_at(&retention, boundary));
        retention.retain_until_date.time = None;
        assert!(!s3lite_bucket_types::retention_active_at(&retention, before));
    }
    let no_mode = objectlock::ObjectRetention {
        retain_until_date: objectlock::RetentionDate { time: Some(boundary) },
        ..Default::default()
    };
    assert!(!s3lite_bucket_types::retention_active_at(&no_mode, before));
}

#[test]
fn deletion_checks_protect_a_held_version_with_no_retention_even_when_markers_are_ignored() {
    let ctx = Ctx::background();
    let mut object = ObjectInfo::default();
    assert!(!s3lite_bucket_types::enforce_retention_for_deletion(&ctx, &object));
    object.user_defined.insert(s3lite_bucket_types::legal_hold_key(), "ON".to_string());
    assert!(s3lite_bucket_types::enforce_retention_for_deletion(&ctx, &object));
    object.delete_marker = true;
    assert!(!s3lite_bucket_types::enforce_retention_for_deletion(&ctx, &object));
}

#[test]
fn lock_metadata_is_left_intact_when_an_ordinary_request_supplies_no_lock_fields() {
    let state = lock_state("GOVERNANCE", CURRENT_DEADLINE, CURRENT_REVISION, "ON", CURRENT_REVISION);
    let mut metadata = lock_metadata(state.clone());
    let original = metadata.clone();
    s3lite_bucket_types::ReplicatedObjectLock {
        stored: state,
        replica_trusted: false,
        lock: s3lite_bucket_types::PutObjectLock::default(),
        source_retention_timestamp: Timestamp::default(),
        source_legal_hold_timestamp: Timestamp::default(),
    }.apply_to(&mut metadata);
    assert_eq!(metadata, original);
}
