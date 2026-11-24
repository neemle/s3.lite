//! The history of an object that the drives of a set hold (which revision of each version most of them agree on) and the
//! version that the copies of one version ID in several pools stand for: every arm that decides to refuse the history or the copies.
use super::super::*;

use super::drive_metas::DriveMetas;
use super::version_lock::{accepted_version, authoritative_history, group_copies_by_version_id, logical_version, verify_merged};
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication::VersionPurgeStatusType;
use crate::internal::bucket::object::lock as objectlock;
use crate::prelude::*;
use s3lite_ctx::Ctx;

fn version(id: u8, mod_time: i64, meta: &[u8]) -> XlMetaV2ShallowVersion {
    XlMetaV2ShallowVersion { header: XlMetaV2VersionHeader { version_id: [id; 16], mod_time, flags: XlFlags(0), ..Default::default() }, meta: meta.to_vec() }
}

fn free_version(id: u8, mod_time: i64) -> XlMetaV2ShallowVersion {
    XlMetaV2ShallowVersion { header: XlMetaV2VersionHeader { version_id: [id; 16], mod_time, flags: XL_FLAG_FREE_VERSION, ..Default::default() }, meta: Vec::new() }
}

fn drives(lists: Vec<Vec<XlMetaV2ShallowVersion>>) -> DriveMetas {
    DriveMetas { meta_versions: vec![XL_META_VERSION; lists.len()], meta_v: XL_META_VERSION, metas: lists, ..Default::default() }
}

fn is_read_quorum(error: &Error) -> bool {
    s3lite_errkit::find::<_, ErasureError>(error).is_some_and(|found| matches!(found, ErasureError::ReadQuorum))
}

#[test]
fn a_history_that_the_majority_of_the_drives_holds_is_the_history_of_the_object() {
    // a drive may list a version twice (an older write of it under the newer one): the first listing counts
    let history = || vec![version(1, 30, b"a"), version(2, 20, b"b"), version(2, 15, b"b-older"), free_version(9, 10)];
    let held = authoritative_history(&Ctx::background(), &drives(vec![history(), history(), history()]), 2, &|_, _| 2).unwrap().expect("a history");
    assert_eq!(held.iter().filter(|ver| !ver.header.free_version()).count(), 2);

    let nothing = authoritative_history(&Ctx::background(), &drives(vec![Vec::new(), Vec::new(), Vec::new()]), 2, &|_, _| 2).unwrap();
    assert!(nothing.is_none(), "no live version: no history");
}

#[test]
fn a_history_that_the_drives_cannot_tell_is_refused_with_the_read_quorum() {
    // three drives, three revisions of the version
    let scattered = drives(vec![vec![version(1, 30, b"a")], vec![version(1, 30, b"b")], vec![version(1, 30, b"c")]]);
    assert!(is_read_quorum(&authoritative_history(&Ctx::background(), &scattered, 2, &|_, _| 1).unwrap_err()));
    // the revision is held by the majority, but not by as many drives as its erasure set reads
    let same = || vec![version(1, 30, b"a")];
    assert!(is_read_quorum(&authoritative_history(&Ctx::background(), &drives(vec![same(), same(), same()]), 2, &|_, _| 4).unwrap_err()));
}

#[test]
fn a_history_is_not_read_for_a_request_that_is_over() {
    let same = || vec![version(1, 30, b"a")];
    let ended = Ctx::background().child();
    ended.cancel();
    let error = authoritative_history(&ended, &drives(vec![same(), same(), same()]), 2, &|_, _| 2).unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));

    // the request ends while the quorum of the revisions is asked
    let ctx = Ctx::background().child();
    let canceler = ctx.clone();
    let error = authoritative_history(&ctx, &drives(vec![same(), same(), same()]), 2, &|_, _| {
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
    let accepted = HashMap::from([(first.header.version_id, version_revision(&first, XL_META_VERSION)), (second.header.version_id, version_revision(&second, XL_META_VERSION))]);
    verify_merged(&[first.clone(), free_version(9, 5), second.clone()], &accepted, XL_META_VERSION).unwrap();
    assert!(is_read_quorum(&verify_merged(&[first.clone(), first.clone(), second.clone()], &accepted, XL_META_VERSION).unwrap_err()), "a version twice");
    assert!(is_read_quorum(&verify_merged(&[first.clone(), version(3, 10, b"c"), second.clone()], &accepted, XL_META_VERSION).unwrap_err()), "a version that was not accepted");
    assert!(is_read_quorum(&verify_merged(&[first.clone(), version(2, 20, b"another revision")], &accepted, XL_META_VERSION).unwrap_err()), "another revision of an accepted version");
    assert!(is_read_quorum(&verify_merged(&[first], &accepted, XL_META_VERSION).unwrap_err()), "an accepted version that the merge lost");
}

#[test]
fn a_version_is_in_the_merge_only_as_its_accepted_revision_and_a_free_version_always() {
    let accepted_one = version(1, 30, b"a");
    let key = version_revision(&accepted_one, XL_META_VERSION);
    let accepted = HashMap::from([(accepted_one.header.version_id, key.clone())]);
    assert!(accepted_version(&free_version(9, 5), &RevisionKey::default(), &accepted).is_some());
    assert!(accepted_version(&accepted_one, &key, &accepted).is_some());
    let other = version(1, 30, b"another revision");
    assert!(accepted_version(&other, &version_revision(&other, XL_META_VERSION), &accepted).is_none(), "a revision that is not the accepted one");
    assert!(accepted_version(&version(7, 1, b"x"), &key, &accepted).is_none(), "a version that is not accepted at all");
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
