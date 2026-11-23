use crate::prelude::*;
use s3lite_services::internal::bucket::object::lock as objectlock;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use crate::lock_state::constants::{FUTURE, LATER_FUTURE, PAST, STAMP_NEW, STAMP_OLD};

pub(super) fn state(mode: &str, until: &str, retention_stamp: &str, hold: &str, hold_stamp: &str) -> ObjectLockState {
    ObjectLockState { mode: mode.into(), retain_until: until.into(), retention_timestamp: retention_stamp.into(), legal_hold: hold.into(), legal_hold_timestamp: hold_stamp.into() }
}

fn retention(mode: &str, until: &str) -> ObjectLockState {
    state(mode, until, "", "", "")
}

pub(super) fn moment(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).unwrap()
}

pub(super) fn fields(state: &ObjectLockState) -> [String; 5] {
    [state.mode.clone(), state.retain_until.clone(), state.retention_timestamp.clone(), state.legal_hold.clone(), state.legal_hold_timestamp.clone()]
}

pub(super) fn metadata_of(entries: &ObjectLockState) -> HashMap<String, String> {
    let mut metadata = HashMap::new();
    entries.restore_retention(&mut metadata);
    entries.restore_legal_hold(&mut metadata);
    metadata
}

#[test]
fn a_valid_revision_beats_an_invalid_one_and_the_newer_valid_one_wins() {
    assert_eq!(compare_lock_revision("junk", "other junk"), 0);
    assert_eq!(compare_lock_revision("", ""), 0);
    assert!(compare_lock_revision(STAMP_OLD, "junk") > 0);
    assert!(compare_lock_revision("junk", STAMP_OLD) < 0);
    assert!(compare_lock_revision(STAMP_NEW, STAMP_OLD) > 0);
    assert!(compare_lock_revision(STAMP_OLD, STAMP_NEW) < 0);
    assert_eq!(compare_lock_revision(STAMP_OLD, STAMP_OLD), 0);
    assert_eq!(compare_lock_revision("0001-01-01T00:00:00Z", "junk"), 0, "the zero time is not a revision");
}

#[test]
fn the_copy_with_active_compliance_retention_wins_over_any_other_retention() {
    let now = moment(1_700_000_000);
    let compliance = retention("COMPLIANCE", FUTURE);
    let governance = state("GOVERNANCE", LATER_FUTURE, STAMP_NEW, "", "");
    assert!(compare_pool_retention(&compliance, &governance, now) > 0);
    assert!(compare_pool_retention(&governance, &compliance, now) < 0);

    // an expired compliance copy is not protected, so the revisions decide
    let expired = state("COMPLIANCE", PAST, STAMP_OLD, "", "");
    assert!(compare_pool_retention(&expired, &state("GOVERNANCE", FUTURE, STAMP_NEW, "", ""), now) < 0);

    // two protected copies: the longer retention wins, also against a newer revision
    let longer = state("COMPLIANCE", LATER_FUTURE, STAMP_OLD, "", "");
    let shorter = state("COMPLIANCE", FUTURE, STAMP_NEW, "", "");
    assert!(compare_pool_retention(&longer, &shorter, now) > 0);
    assert!(compare_pool_retention(&shorter, &longer, now) < 0);
}

#[test]
fn a_compliance_copy_with_an_unreadable_deadline_or_an_unknown_clock_counts_as_protected() {
    let unreadable = retention("COMPLIANCE", "never");
    let expired = retention("COMPLIANCE", PAST);
    let now = moment(1_700_000_000);
    assert!(compare_pool_retention(&unreadable, &expired, now) > 0);
    // without a clock (the zero time) every compliance copy may still be protected
    let unknown_clock = Timestamp::zero();
    assert!(compare_pool_retention(&expired, &retention("GOVERNANCE", FUTURE), unknown_clock) > 0);
    // the readable deadline orders before an unreadable one when nothing is protected
    let governance_readable = retention("GOVERNANCE", FUTURE);
    let governance_unreadable = retention("GOVERNANCE", "never");
    assert!(compare_pool_retention(&governance_readable, &governance_unreadable, now) < 0);
    assert!(compare_pool_retention(&governance_unreadable, &governance_readable, now) > 0);
}

#[test]
fn copies_without_protection_are_ordered_by_revision_then_mode_then_deadline_then_the_text_of_the_values() {
    let now = moment(1_700_000_000);
    // revision
    assert!(compare_pool_retention(&state("GOVERNANCE", FUTURE, STAMP_NEW, "", ""), &state("GOVERNANCE", LATER_FUTURE, STAMP_OLD, "", ""), now) > 0);
    // equal revisions: a retained mode beats an absence, then the later deadline
    assert!(compare_pool_retention(&retention("GOVERNANCE", FUTURE), &retention("", ""), now) > 0);
    assert!(compare_pool_retention(&retention("", ""), &retention("GOVERNANCE", FUTURE), now) < 0);
    assert!(compare_pool_retention(&retention("GOVERNANCE", LATER_FUTURE), &retention("GOVERNANCE", FUTURE), now) > 0);
    // equal instants written differently: the text decides
    assert!(compare_pool_retention(&retention("GOVERNANCE", FUTURE), &retention("GOVERNANCE", "2999-01-01T00:00:00.0Z"), now) > 0);
    // equal in everything but the stamps, which are not revisions: the text of the stamp decides
    assert!(compare_pool_retention(&state("GOVERNANCE", FUTURE, "b", "", ""), &state("GOVERNANCE", FUTURE, "a", "", ""), now) > 0);
    assert_eq!(compare_pool_retention(&retention("GOVERNANCE", FUTURE), &retention("GOVERNANCE", FUTURE), now), 0);
}

fn copy(index: usize, lock: &ObjectLockState) -> PoolObjInfo {
    PoolObjInfo { index, obj_info: ObjectInfo { user_defined: metadata_of(lock), ..Default::default() }, err: None }
}

fn reduced(copies: &[ObjectLockState]) -> ObjectLockState {
    let copies: Vec<PoolObjInfo> = copies.iter().enumerate().map(|(index, lock)| copy(index, lock)).collect();
    reduce_pool_lock_state(&copies, &|user_defined| stored_object_lock_state(user_defined))
}

#[test]
fn the_state_of_a_version_over_several_pools_takes_the_best_of_each_field() {
    // a single copy is its own state
    let only = state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_OLD);
    assert_eq!(fields(&reduced(&[only.clone()])), fields(&only));

    // the newer retention revision and the newer legal hold revision may come from different copies
    let first = state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_NEW);
    let second = state("GOVERNANCE", LATER_FUTURE, STAMP_NEW, "OFF", STAMP_OLD);
    let merged = reduced(&[first, second]);
    assert_eq!((merged.mode.as_str(), merged.retain_until.as_str(), merged.retention_timestamp.as_str()), ("GOVERNANCE", LATER_FUTURE, STAMP_NEW));
    assert_eq!((merged.legal_hold.as_str(), merged.legal_hold_timestamp.as_str()), ("ON", STAMP_NEW));

    // active compliance retention beats a newer governance revision; the clock is read for it once
    let compliance = state("COMPLIANCE", FUTURE, STAMP_OLD, "", "");
    let newer_governance = state("GOVERNANCE", LATER_FUTURE, STAMP_NEW, "", "");
    let merged = reduced(&[newer_governance.clone(), compliance.clone(), newer_governance.clone()]);
    assert_eq!(merged.mode, "COMPLIANCE");
    assert_eq!(merged.retain_until, FUTURE);
    let merged = reduced(&[compliance.clone(), newer_governance.clone(), compliance]);
    assert_eq!(merged.mode, "COMPLIANCE");
}

#[test]
fn legal_holds_of_equal_revision_resolve_to_on_then_off_then_absence() {
    let on = state("", "", "", "ON", STAMP_OLD);
    let off = state("", "", "", "OFF", STAMP_OLD);
    let none = state("", "", "", "", STAMP_OLD);
    assert_eq!(reduced(&[off.clone(), on.clone()]).legal_hold, "ON");
    assert_eq!(reduced(&[on.clone(), off.clone()]).legal_hold, "ON");
    assert_eq!(reduced(&[none.clone(), off.clone()]).legal_hold, "OFF");
    assert_eq!(reduced(&[off.clone(), none.clone()]).legal_hold, "OFF");
    // a strictly newer valid OFF releases a prior hold
    let newer_off = state("", "", "", "OFF", STAMP_NEW);
    assert_eq!(reduced(&[on.clone(), newer_off]).legal_hold, "OFF");
    // equal holds with equal instants written differently: the text of the revision decides
    let spelled = state("", "", "", "ON", "2020-01-01T00:00:00.0Z");
    assert_eq!(reduced(&[spelled, on]).legal_hold_timestamp, STAMP_OLD);
    // holds without a valid revision: the stronger value wins
    let unordered_on = state("", "", "", "ON", "junk");
    let unordered_off = state("", "", "", "OFF", "other");
    assert_eq!(reduced(&[unordered_off, unordered_on]).legal_hold, "ON");
    assert_eq!(reduced(&[none, state("", "", "", "ON", "junk")]).legal_hold, "", "a valid revision of an absence beats an unordered hold");
}

#[test]
fn a_stored_revision_is_older_when_missing_unreadable_or_earlier_and_a_zero_source_never_wins() {
    let stored = state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_OLD);
    let newer = Timestamp::parse_rfc3339(STAMP_NEW).unwrap();
    let older = Timestamp::parse_rfc3339("2019-01-01T00:00:00Z").unwrap();
    assert!(stored.retention_is_older_than(newer));
    assert!(stored.legal_hold_is_older_than(newer));
    assert!(!stored.retention_is_older_than(older));
    assert!(!stored.legal_hold_is_older_than(older));
    assert!(!stored.retention_is_older_than(Timestamp::parse_rfc3339(STAMP_OLD).unwrap()), "an equal revision is not older");
    assert!(!stored.retention_is_older_than(Timestamp::zero()), "a source without a revision never wins");
    assert!(ObjectLockState::default().retention_is_older_than(newer), "nothing stored is older than anything");
    assert!(older_than("junk", newer));
    assert!(!older_than("junk", Timestamp::zero()));
}

#[test]
fn a_replicated_update_never_weakens_an_active_compliance_lock() {
    let stored = retention("COMPLIANCE", FUTURE);
    assert!(stored.compliance_would_weaken(&retention("GOVERNANCE", LATER_FUTURE)), "another mode");
    assert!(stored.compliance_would_weaken(&retention("", "")), "a removal");
    assert!(stored.compliance_would_weaken(&retention("COMPLIANCE", "2998-01-01T00:00:00Z")), "a shorter retention");
    assert!(stored.compliance_would_weaken(&retention("COMPLIANCE", "never")), "an unreadable deadline");
    assert!(!stored.compliance_would_weaken(&retention("COMPLIANCE", LATER_FUTURE)), "an extension");
    assert!(!stored.compliance_would_weaken(&retention("COMPLIANCE", FUTURE)), "the same lock");
    assert!(retention("COMPLIANCE", "never").compliance_would_weaken(&retention("COMPLIANCE", FUTURE)), "a stored deadline that cannot be read cannot be shortened");
    assert!(!retention("COMPLIANCE", PAST).compliance_would_weaken(&retention("", "")), "an expired compliance lock may go");
    assert!(!retention("GOVERNANCE", FUTURE).compliance_would_weaken(&retention("", "")), "only compliance is protected");
}

#[test]
fn the_stored_state_is_put_back_into_rebuilt_metadata() {
    let mut metadata = HashMap::new();
    state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_NEW).restore_retention(&mut metadata);
    state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_NEW).restore_legal_hold(&mut metadata);
    assert_eq!(metadata[&mode_key()], "GOVERNANCE");
    assert_eq!(metadata[&retain_until_key()], FUTURE);
    assert_eq!(metadata[&retention_timestamp_key()], STAMP_OLD);
    assert_eq!(metadata[&legal_hold_key()], "ON");
    assert_eq!(metadata[&legal_hold_timestamp_key()], STAMP_NEW);

    // a removal is recorded by its revision alone
    let mut removed = HashMap::new();
    state("", "", STAMP_OLD, "", STAMP_NEW).restore_retention(&mut removed);
    state("", "", STAMP_OLD, "", STAMP_NEW).restore_legal_hold(&mut removed);
    assert_eq!(removed.len(), 2);
    assert!(removed.contains_key(&retention_timestamp_key()) && removed.contains_key(&legal_hold_timestamp_key()));

    let mut nothing = HashMap::new();
    ObjectLockState::default().restore_retention(&mut nothing);
    ObjectLockState::default().restore_legal_hold(&mut nothing);
    assert!(nothing.is_empty());
}

fn request(lock: PutObjectLock, trusted: bool, stored: ObjectLockState) -> ReplicatedObjectLock {
    ReplicatedObjectLock { stored, replica_trusted: trusted, lock, source_retention_timestamp: Timestamp::parse_rfc3339(STAMP_NEW).unwrap(), source_legal_hold_timestamp: Timestamp::parse_rfc3339(STAMP_NEW).unwrap() }
}

fn requested(mode: &str, hold: &str) -> PutObjectLock {
    PutObjectLock {
        mode: objectlock::RetMode(mode.to_string()),
        retain_until: objectlock::RetentionDate { time: Some(Timestamp::parse_rfc3339(FUTURE).unwrap()) },
        legal_hold: objectlock::ObjectLegalHold { status: objectlock::LegalHoldStatus(hold.to_string()), ..Default::default() },
    }
}

#[test]
fn an_ordinary_write_applies_a_valid_lock_stamped_now_and_leaves_a_missing_one_alone() {
    let mut metadata = HashMap::new();
    request(requested("GOVERNANCE", "ON"), false, ObjectLockState::default()).apply_to(&mut metadata);
    assert_eq!(metadata[&mode_key()], "GOVERNANCE");
    assert!(metadata[&retain_until_key()].starts_with("2999-01-01"));
    assert_eq!(metadata[&legal_hold_key()], "ON");
    assert!(metadata.contains_key(&retention_timestamp_key()) && metadata.contains_key(&legal_hold_timestamp_key()));

    let mut untouched = HashMap::from([("keep".to_string(), "me".to_string())]);
    request(requested("", ""), false, ObjectLockState::default()).apply_to(&mut untouched);
    assert_eq!(untouched.len(), 1);
}

#[test]
fn a_replica_update_wins_only_against_an_older_stored_one() {
    // newer than what is stored: the update is applied with the source revision
    let mut metadata = HashMap::new();
    let stored = state("GOVERNANCE", PAST, STAMP_OLD, "OFF", STAMP_OLD);
    request(requested("COMPLIANCE", "ON"), true, stored).apply_to(&mut metadata);
    assert_eq!(metadata[&mode_key()], "COMPLIANCE");
    assert_eq!(metadata[&legal_hold_key()], "ON");
    assert_eq!(metadata[&retention_timestamp_key()], STAMP_NEW);
    assert_eq!(metadata[&legal_hold_timestamp_key()], STAMP_NEW);

    // a removal still records the revision that orders it
    let mut removal = HashMap::new();
    request(requested("", ""), true, state("GOVERNANCE", FUTURE, STAMP_OLD, "", "")).apply_to(&mut removal);
    assert!(!removal.contains_key(&mode_key()));
    assert_eq!(removal[&retention_timestamp_key()], STAMP_NEW);

    // a stale retransmit: what is stored is put back
    let mut stale = HashMap::new();
    let newer_stored = state("GOVERNANCE", FUTURE, "2022-01-01T00:00:00Z", "ON", "2022-01-01T00:00:00Z");
    request(requested("COMPLIANCE", "OFF"), true, newer_stored.clone()).apply_to(&mut stale);
    assert_eq!(stale[&mode_key()], "GOVERNANCE");
    assert_eq!(stale[&legal_hold_key()], "ON");
}
