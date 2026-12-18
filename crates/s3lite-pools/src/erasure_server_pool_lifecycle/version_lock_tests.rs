//! The history of an object that the drives of a set hold (which revision of each version most of them agree on) and the
//! version that the copies of one version ID in several pools stand for: every arm that decides to refuse the history or the copies.
use super::super::*;

use super::drive_metas::DriveMetas;
use super::version_lock::{accepted_version, authoritative_history, group_copies_by_version_id, logical_version, verify_merged};
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication::VersionPurgeStatusType;
use super::version_lock::{lock_revisions_ordered, replication_states_agree, set_lifecycle_lock_state};
use crate::internal::bucket::object::lock as objectlock;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Listed, MetadataError, ShardCounts, UnreadableVersion, Version, VersionEntry, VersionFlags, VersionId, VersionKind};
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::drive_format;

// A version of the history whose body cannot be read: the drives tell versions of the kind apart by their bytes alone.
fn listed_with(id: u8, mod_time: i64, flags: VersionFlags, meta: &[u8]) -> VersionEntry {
    let listed = Listed { id: VersionId([id; 16]), modified_ns: mod_time, kind: VersionKind::Object };
    let version = Version::Unreadable(UnreadableVersion { id: listed.id, modified_ns: mod_time, kind: listed.kind, reason: MetadataError::Damaged, body: meta.to_vec() });
    VersionEntry { version, listed, fingerprint: [0; 4], flags, shards: ShardCounts::default(), writer_stamp: 0, carried: None }
}

fn version(id: u8, mod_time: i64, meta: &[u8]) -> VersionEntry {
    listed_with(id, mod_time, VersionFlags::default(), meta)
}

fn free_version(id: u8, mod_time: i64) -> VersionEntry {
    listed_with(id, mod_time, VersionFlags { free_version: true, ..Default::default() }, &[])
}

fn format() -> impl MetadataFormat {
    drive_format(XlMetaSettings::default())
}

fn drives(lists: Vec<Vec<VersionEntry>>) -> DriveMetas {
    let revisions = lists.iter().map(|list| list.iter().map(|entry| format().revision(entry)).collect()).collect();
    DriveMetas { metas: lists, revisions, ..Default::default() }
}

fn is_read_quorum(error: &Error) -> bool {
    s3lite_errkit::find::<_, ErasureError>(error).is_some_and(|found| matches!(found, ErasureError::ReadQuorum))
}

#[test]
fn a_history_that_the_majority_of_the_drives_holds_is_the_history_of_the_object() {
    // a drive may list a version twice (an older write of it under the newer one): the first listing counts
    let history = || vec![version(1, 30, b"a"), version(2, 20, b"b"), version(2, 15, b"b-older"), free_version(9, 10)];
    let held = authoritative_history(&Ctx::background(), &drives(vec![history(), history(), history()]), 2, &|_| 2).unwrap().expect("a history");
    assert_eq!(held.iter().filter(|ver| !ver.flags.free_version).count(), 2);

    let nothing = authoritative_history(&Ctx::background(), &drives(vec![Vec::new(), Vec::new(), Vec::new()]), 2, &|_| 2).unwrap();
    assert!(nothing.is_none(), "no live version: no history");
}

#[test]
fn a_history_that_the_drives_cannot_tell_is_refused_with_the_read_quorum() {
    // three drives, three revisions of the version
    let scattered = drives(vec![vec![version(1, 30, b"a")], vec![version(1, 30, b"b")], vec![version(1, 30, b"c")]]);
    assert!(is_read_quorum(&authoritative_history(&Ctx::background(), &scattered, 2, &|_| 1).unwrap_err()));
    // the revision is held by the majority, but not by as many drives as its erasure set reads
    let same = || vec![version(1, 30, b"a")];
    assert!(is_read_quorum(&authoritative_history(&Ctx::background(), &drives(vec![same(), same(), same()]), 2, &|_| 4).unwrap_err()));
}

#[test]
fn a_history_is_not_read_for_a_request_that_is_over() {
    let same = || vec![version(1, 30, b"a")];
    let ended = Ctx::background().child();
    ended.cancel();
    let error = authoritative_history(&ended, &drives(vec![same(), same(), same()]), 2, &|_| 2).unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));

    // the request ends while the quorum of the revisions is asked
    let ctx = Ctx::background().child();
    let canceler = ctx.clone();
    let error = authoritative_history(&ctx, &drives(vec![same(), same(), same()]), 2, &|_| {
        canceler.cancel();
        2
    })
    .unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));
}

#[test]
fn the_merge_of_a_history_holds_each_accepted_revision_once_and_nothing_else_but_free_versions() {
    let first = version(1, 30, b"a");
    let second = version(2, 20, b"b");
    let accepted = HashMap::from([(first.listed.id.0, format().revision(&first)), (second.listed.id.0, format().revision(&second))]);
    let verify = |merged: &[VersionEntry]| verify_merged(&format(), merged, &accepted);
    verify(&[first.clone(), free_version(9, 5), second.clone()]).unwrap();
    assert!(is_read_quorum(&verify(&[first.clone(), first.clone(), second.clone()]).unwrap_err()), "a version twice");
    assert!(is_read_quorum(&verify(&[first.clone(), version(3, 10, b"c"), second.clone()]).unwrap_err()), "a version that was not accepted");
    assert!(is_read_quorum(&verify(&[first.clone(), version(2, 20, b"another revision")]).unwrap_err()), "another revision of an accepted version");
    assert!(is_read_quorum(&verify(&[first]).unwrap_err()), "an accepted version that the merge lost");
}

#[test]
fn a_version_is_in_the_merge_only_as_its_accepted_revision_and_a_free_version_always() {
    let accepted_one = version(1, 30, b"a");
    let key = format().revision(&accepted_one);
    let accepted = HashMap::from([(accepted_one.listed.id.0, key)]);
    assert!(accepted_version(&free_version(9, 5), &None, &accepted).is_some());
    assert!(accepted_version(&accepted_one, &Some(key), &accepted).is_some());
    let other = version(1, 30, b"another revision");
    assert!(accepted_version(&other, &Some(format().revision(&other)), &accepted).is_none(), "a revision that is not the accepted one");
    assert!(accepted_version(&accepted_one, &None, &accepted).is_none(), "a version that its drive lists again");
    assert!(accepted_version(&version(7, 1, b"x"), &Some(key), &accepted).is_none(), "a version that is not accepted at all");
}

fn copy(index: usize, change: impl Fn(&mut ObjectInfo)) -> PoolObjInfo {
    let mut obj_info = ObjectInfo { bucket: "bkt".into(), name: "obj".into(), version_id: "v1".into(), mod_time: s3lite_time::Timestamp::from_secs_nanos(10, 0), ..Default::default() };
    change(&mut obj_info);
    PoolObjInfo { index, obj_info, err: None }
}

fn locked_evaluator() -> lifecycle::Evaluator {
    lifecycle::new_evaluator(lifecycle::Lifecycle::default()).with_lock_retention(Some(objectlock::Retention { lock_enabled: true, ..Default::default() }))
}

fn not_applicable(result: Result<ObjectInfo>) -> bool {
    result.is_err_and(|error| s3lite_errkit::find::<_, LifecycleError>(&error).is_some())
}

#[test]
fn the_version_that_the_copies_of_one_version_id_stand_for_is_the_newest_write_and_an_older_protected_one_refuses() {
    let evaluator = locked_evaluator();
    let newer = |index| copy(index, |info| info.mod_time = s3lite_time::Timestamp::from_secs_nanos(20, 0));
    // one copy is the version
    assert_eq!(logical_version(&evaluator, vec![copy(0, |_| {})]).unwrap().version_id, "v1");
    // an older write that is not protected is dropped
    assert_eq!(logical_version(&evaluator, vec![newer(0), copy(1, |_| {})]).unwrap().mod_time.unix(), 20);
    // one that is under a legal hold keeps the object whole
    let held = copy(1, |info| {
        info.user_defined.insert(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string());
    });
    assert!(not_applicable(logical_version(&evaluator, vec![newer(0), held])));
}

#[test]
fn copies_of_one_write_that_disagree_on_their_protection_or_their_replication_refuse_and_those_that_agree_are_merged() {
    let evaluator = locked_evaluator();
    let hold = |stamp: &'static str, status: &'static str| {
        move |info: &mut ObjectInfo| {
            info.user_defined.insert(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), status.to_string());
            info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}"), stamp.to_string());
        }
    };
    // the holds differ and nothing tells which is the newest
    assert!(not_applicable(logical_version(&evaluator, vec![copy(0, hold("", "ON")), copy(1, hold("", "OFF"))])));
    // the holds differ with distinct stamps: the newest is known
    let merged = logical_version(&evaluator, vec![copy(0, hold("2026-01-01T00:00:00Z", "ON")), copy(1, hold("2026-02-01T00:00:00Z", "OFF"))]).unwrap();
    assert_eq!(merged.version_id, "v1");
    // the same stamp for different holds orders nothing
    assert!(not_applicable(logical_version(&evaluator, vec![copy(0, hold("2026-01-01T00:00:00Z", "ON")), copy(1, hold("2026-01-01T00:00:00Z", "OFF"))])));
    // a copy that carries a replication state the merge would drop
    let pending = |info: &mut ObjectInfo| info.version_purge_status = VersionPurgeStatusType("PENDING".into());
    assert!(not_applicable(logical_version(&evaluator, vec![copy(0, |_| {}), copy(1, pending)])));
    let replicated = |info: &mut ObjectInfo| info.replication_status_internal = "arn1=COMPLETED;".to_string();
    assert!(not_applicable(logical_version(&evaluator, vec![copy(0, |_| {}), copy(1, replicated)])));
    // copies that agree on everything are one version
    assert!(logical_version(&evaluator, vec![copy(0, |_| {}), copy(1, |_| {})]).is_ok());
}

#[test]
fn the_copies_of_the_versions_of_an_object_are_grouped_by_version_id_in_the_order_of_their_first_copy() {
    let named = |index: usize, id: &str| copy(index, |info| info.version_id = id.to_string());
    let groups = group_copies_by_version_id(vec![named(0, "a"), named(1, "b"), named(2, "a")]);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].iter().map(|copy| copy.index).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(groups[1].len(), 1);
}

#[test]
fn the_lock_state_of_a_version_is_written_in_lowercase_and_an_empty_value_overwrites_only_a_key_that_exists() {
    let state = |mode: &str, legal_hold: &str| ObjectLockState { mode: mode.into(), legal_hold: legal_hold.into(), ..Default::default() };
    let lower_mode = objectlock::AMZ_OBJECT_LOCK_MODE.to_lowercase();
    let lower_hold = objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase();

    // nothing is stored for a field the state leaves empty and the metadata does not mention
    let mut metadata = HashMap::new();
    set_lifecycle_lock_state(&mut metadata, &state("COMPLIANCE", ""));
    assert_eq!(metadata.get(&lower_mode).map(String::as_str), Some("COMPLIANCE"));
    assert!(!metadata.contains_key(&lower_hold), "an empty legal hold that was never set stays unset");

    // an empty value replaces the lowercase key it finds, so that the old value no longer wins
    let mut metadata = HashMap::from([(lower_hold.clone(), "ON".to_string())]);
    set_lifecycle_lock_state(&mut metadata, &state("", ""));
    assert_eq!(metadata.get(&lower_hold).map(String::as_str), Some(""));

    // and the canonical key the copy carries is answered by a lowercase key with the empty value, which takes precedence
    let mut metadata = HashMap::from([(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string())]);
    set_lifecycle_lock_state(&mut metadata, &state("", ""));
    assert_eq!(metadata.get(&lower_hold).map(String::as_str), Some(""), "the removal of the hold is not lost behind the canonical key");
    assert_eq!(metadata.get(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD).map(String::as_str), Some("ON"), "the canonical key itself is left as it was");
}

#[test]
fn copies_that_differ_in_their_retention_are_ordered_only_by_distinct_valid_stamps() {
    let retention = |mode: &'static str, until: &'static str, stamp: &'static str| {
        move |info: &mut ObjectInfo| {
            info.user_defined.insert(objectlock::AMZ_OBJECT_LOCK_MODE.to_string(), mode.to_string());
            info.user_defined.insert(objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_string(), until.to_string());
            info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}{OBJECT_LOCK_RETENTION_TIMESTAMP}"), stamp.to_string());
        }
    };
    let governance = |stamp| retention("GOVERNANCE", "2030-01-01T00:00:00Z", stamp);
    let compliance = |stamp| retention("COMPLIANCE", "2031-01-01T00:00:00Z", stamp);

    assert!(lock_revisions_ordered(&[copy(0, governance("2026-01-01T00:00:00Z")), copy(1, governance("2026-01-01T00:00:00Z"))]), "the same retention with the same stamp is one revision");
    assert!(lock_revisions_ordered(&[copy(0, governance("2026-01-01T00:00:00Z")), copy(1, compliance("2026-02-01T00:00:00Z"))]), "two retentions with two valid stamps are in order");
    assert!(!lock_revisions_ordered(&[copy(0, governance("2026-01-01T00:00:00Z")), copy(1, compliance("2026-01-01T00:00:00Z"))]), "two retentions revised at the same instant are not");
    assert!(!lock_revisions_ordered(&[copy(0, governance("2026-01-01T00:00:00Z")), copy(1, compliance("not a time"))]), "a stamp that is no time orders nothing");
    assert!(!lock_revisions_ordered(&[copy(0, governance("")), copy(1, compliance(""))]), "and neither does the absence of one");
}

#[test]
fn an_older_write_of_a_version_that_is_still_waiting_to_replicate_keeps_the_whole_object() {
    let replication = crate::internal::bucket::replication::parse_config(&mut std::io::Cursor::new(
        "<ReplicationConfiguration><Role>arn:aws:s3:::archive</Role><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority>         <Destination><Bucket>arn:aws:s3:::archive</Bucket></Destination></Rule></ReplicationConfiguration>",
    ))
    .expect("a replication document the S3 layer accepts");
    let evaluator = lifecycle::new_evaluator(lifecycle::Lifecycle::default()).with_replication_config(Some(replication));
    let pending = copy(1, |info| info.version_purge_status = VersionPurgeStatusType("PENDING".into()));
    let newer = copy(0, |info| info.mod_time = s3lite_time::Timestamp::from_secs_nanos(20, 0));

    assert!(not_applicable(logical_version(&evaluator, vec![newer, pending])), "the older write would be dropped with its replication state");
}

#[test]
fn copies_of_one_write_agree_on_replication_only_when_each_status_and_each_target_state_is_the_same() {
    let status = |status: &'static str| move |info: &mut ObjectInfo| info.replication_status = crate::internal::bucket::replication::StatusType(status.into());
    let internal = |text: &'static str| move |info: &mut ObjectInfo| info.replication_status_internal = text.to_string();
    let purge = |text: &'static str| move |info: &mut ObjectInfo| info.version_purge_status_internal = text.to_string();

    assert!(replication_states_agree(&[copy(0, |_| {}), copy(1, |_| {})]));
    assert!(!replication_states_agree(&[copy(0, |_| {}), copy(1, status("COMPLETED"))]), "the status of the version differs");
    assert!(!replication_states_agree(&[copy(0, |_| {}), copy(1, internal("arn1=FAILED;"))]), "the state of a target differs");
    assert!(replication_states_agree(&[copy(0, internal("arn1=COMPLETED;arn2=PENDING;")), copy(1, internal("arn2=PENDING;arn1=COMPLETED;"))]), "the order of the targets does not matter");
    assert!(!replication_states_agree(&[copy(0, |_| {}), copy(1, purge("arn1=PENDING;"))]), "the purge state of a target differs");
    assert!(!replication_states_agree(&[copy(0, |_| {}), copy(1, |info| info.version_purge_status = VersionPurgeStatusType("FAILED".into()))]), "the purge status of the version differs");
}

#[test]
fn a_history_that_the_merge_cannot_hold_whole_is_refused_with_the_read_quorum() {
    // every drive holds both versions, but two list them oldest first: the merge selects the older version
    // first and drops the newer one from their streams, so the history it gives is not the one the drives hold
    let newest_first = || vec![version(1, 30, b"a"), version(2, 20, b"b")];
    let oldest_first = || vec![version(2, 20, b"b"), version(1, 30, b"a")];
    let error = authoritative_history(&Ctx::background(), &drives(vec![newest_first(), oldest_first(), oldest_first()]), 2, &|_| 2).unwrap_err();
    assert!(is_read_quorum(&error));
}
