//! The Object Lock state of a version across copies and replicas: which copy of a version wins, how a replicated update is
//! ordered against what is stored, and what an update may never weaken.
use anyhow::{Error, Result, anyhow};
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_ports::cmd::engine_vocab::ObjectLockState;
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_service_core::cmd::{
    ObjectLockStateOps, PoolObjInfo, PutObjectLock, ReplicatedObjectLock, compare_lock_revision,
    compare_pool_retention, is_not_found_or_marker, legal_hold_key, legal_hold_timestamp_key,
    mode_key, older_than, reconcile_stored_object_lock, reduce_pool_lock_state,
    replica_stored_lock, replica_stored_object_info, retain_until_key, retention_active_at,
    retention_protects, retention_timestamp_key, stored_object_lock_state,
};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

fn state(mode: &str, until: &str, retention_stamp: &str, hold: &str, hold_stamp: &str) -> ObjectLockState {
    ObjectLockState { mode: mode.into(), retain_until: until.into(), retention_timestamp: retention_stamp.into(), legal_hold: hold.into(), legal_hold_timestamp: hold_stamp.into() }
}

fn retention(mode: &str, until: &str) -> ObjectLockState {
    state(mode, until, "", "", "")
}

fn moment(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).unwrap()
}

const PAST: &str = "2001-01-01T00:00:00Z";
const FUTURE: &str = "2999-01-01T00:00:00Z";
const LATER_FUTURE: &str = "2999-06-01T00:00:00Z";
const STAMP_OLD: &str = "2020-01-01T00:00:00Z";
const STAMP_NEW: &str = "2021-01-01T00:00:00Z";

fn fields(state: &ObjectLockState) -> [String; 5] {
    [state.mode.clone(), state.retain_until.clone(), state.retention_timestamp.clone(), state.legal_hold.clone(), state.legal_hold_timestamp.clone()]
}

fn metadata_of(entries: &ObjectLockState) -> HashMap<String, String> {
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

#[test]
fn reconciling_under_the_lock_puts_back_a_stored_value_that_is_not_older() {
    // the incoming update is newer and nothing is weakened: it stays
    let mut metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_NEW, "ON", STAMP_NEW));
    reconcile_stored_object_lock(&mut metadata, state("GOVERNANCE", PAST, STAMP_OLD, "OFF", STAMP_OLD));
    assert_eq!(metadata[&mode_key()], "GOVERNANCE");
    assert_eq!(metadata[&retain_until_key()], FUTURE);
    assert_eq!(metadata[&legal_hold_key()], "ON");

    // the stored update is newer: it replaces the incoming one, a stored removal clears the incoming value
    let mut metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_OLD));
    reconcile_stored_object_lock(&mut metadata, state("", "", STAMP_NEW, "OFF", STAMP_NEW));
    assert!(!metadata.contains_key(&mode_key()));
    assert_eq!(metadata[&retention_timestamp_key()], STAMP_NEW);
    assert_eq!(metadata[&legal_hold_key()], "OFF");

    // an unexpired compliance lock is not weakened even by a newer update
    let mut metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_NEW, "", ""));
    reconcile_stored_object_lock(&mut metadata, state("COMPLIANCE", FUTURE, STAMP_OLD, "", ""));
    assert_eq!(metadata[&mode_key()], "COMPLIANCE");

    // an incoming update without a legal hold keeps the stored hold
    let mut metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_NEW, "", ""));
    reconcile_stored_object_lock(&mut metadata, state("", "", "", "ON", STAMP_OLD));
    assert_eq!(metadata[&legal_hold_key()], "ON");
}

type Seen = Arc<Mutex<Vec<(String, String, String, bool)>>>;

fn lookup(result: impl Fn() -> Result<ObjectInfo> + Send + Sync + 'static, seen: Seen) -> GetObjectInfoFn {
    Arc::new(move |_ctx: Ctx, bucket: String, object: String, options: ObjectOptions| -> BoxFuture<'static, Result<ObjectInfo>> {
        seen.lock().unwrap().push((bucket, object, options.version_id.clone(), options.replication_request));
        let outcome = result();
        Box::pin(async move { outcome })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lock_stored_on_a_replica_destination_is_read_for_the_addressed_version() {
    let seen: Seen = Default::default();
    let stored_metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_NEW));
    let found = lookup(move || Ok(ObjectInfo { user_defined: stored_metadata.clone(), ..Default::default() }), seen.clone());
    let ctx = Ctx::background();
    let lock = replica_stored_lock(&ctx, &found, "bucket", "key", "v1").await.unwrap();
    assert_eq!((lock.mode.as_str(), lock.legal_hold.as_str()), ("GOVERNANCE", "ON"));
    assert_eq!(seen.lock().unwrap()[0], ("bucket".to_string(), "key".to_string(), "v1".to_string(), true));

    // a missing object or version is the first write of the version
    let no_object = lookup(|| Err(Error::new(ObjectNotFound::default())), Default::default());
    assert_eq!(fields(&replica_stored_lock(&ctx, &no_object, "bucket", "key", "").await.unwrap()), fields(&ObjectLockState::default()));
    let no_version = lookup(|| Err(Error::new(VersionNotFound::default())), Default::default());
    assert_eq!(replica_stored_object_info(&ctx, &no_version, "bucket", "key", "v").await.unwrap().name, "");

    // any other failure fails the write instead of ordering against a state that was not read
    let broken = lookup(|| Err(anyhow!("read timed out")), Default::default());
    assert!(replica_stored_lock(&ctx, &broken, "bucket", "key", "").await.err().expect("a failed read fails the write").to_string().contains("read timed out"));
}

#[test]
fn the_keys_of_the_lock_state_are_the_lower_case_headers_and_the_reserved_stamps() {
    assert_eq!(mode_key(), "x-amz-object-lock-mode");
    assert_eq!(retain_until_key(), "x-amz-object-lock-retain-until-date");
    assert_eq!(legal_hold_key(), "x-amz-object-lock-legal-hold");
    assert!(retention_timestamp_key().starts_with(RESERVED_METADATA_PREFIX_LOWER));
    assert!(legal_hold_timestamp_key().starts_with(RESERVED_METADATA_PREFIX_LOWER));
    assert_ne!(retention_timestamp_key(), legal_hold_timestamp_key());
    assert!(Timestamp::zero().is_zero());
    assert!(!moment(1).is_zero());
}

#[test]
fn retention_is_active_until_the_deadline_and_only_in_the_two_modes() {
    let until = objectlock::RetentionDate { time: Some(moment(2_000_000_000)) };
    let governance = objectlock::ObjectRetention { mode: objectlock::RetMode("GOVERNANCE".into()), retain_until_date: until.clone(), ..Default::default() };
    assert!(retention_active_at(&governance, moment(1_900_000_000)));
    assert!(!retention_active_at(&governance, moment(2_100_000_000)));
    let none = objectlock::ObjectRetention { mode: objectlock::RetMode(String::new()), retain_until_date: until, ..Default::default() };
    assert!(!retention_active_at(&none, moment(1_900_000_000)));
    let ctx = Ctx::background();
    assert!(!retention_protects(&ctx, &none));
    let forever = objectlock::ObjectRetention { mode: objectlock::RetMode("COMPLIANCE".into()), retain_until_date: objectlock::RetentionDate { time: Some(Timestamp::parse_rfc3339(FUTURE).unwrap()) }, ..Default::default() };
    assert!(retention_protects(&ctx, &forever));
    let over = objectlock::ObjectRetention { mode: objectlock::RetMode("COMPLIANCE".into()), retain_until_date: objectlock::RetentionDate { time: Some(Timestamp::parse_rfc3339(PAST).unwrap()) }, ..Default::default() };
    assert!(!retention_protects(&ctx, &over));
}

#[test]
fn a_version_that_cannot_be_read_because_there_is_nothing_to_protect_is_recognised() {
    assert!(is_not_found_or_marker(&Error::new(ObjectNotFound::default())));
    assert!(is_not_found_or_marker(&Error::new(VersionNotFound::default())));
    assert!(is_not_found_or_marker(&Error::new(MethodNotAllowed::default())));
    assert!(!is_not_found_or_marker(&anyhow!("disk gone")));
}
