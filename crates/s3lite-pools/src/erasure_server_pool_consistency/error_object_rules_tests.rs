//! The rules that merge the copies of one version which every pool holds: which lock state and which tags the
//! merged answer carries, what a metadata update changes in the raw write map, and what a replica read answers
//! when a pool refuses or the version is a marker.
use super::super::*;
use super::error_object::{absent_object_error, changed_metadata, context_error, ilm_deletes_version_only, is_expired_version, merge_pool_lock_state, merged_pool_object_info, replace_object_lock_metadata, replica_copies_info};
use super::metadata_change::MetadataChange;
use super::*;
use crate::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use crate::prelude::*;
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

const OLD: &str = "2024-01-01T00:00:00.000000001Z";
const NEW: &str = "2024-01-01T00:00:00.000000002Z";
const MODE: &str = "x-amz-object-lock-mode";
const RETAIN_UNTIL: &str = "x-amz-object-lock-retain-until-date";
const LEGAL_HOLD: &str = "x-amz-object-lock-legal-hold";

fn retention_stamp_key() -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}")
}

fn copy(index: usize, info: ObjectInfo) -> PoolObjInfo {
    PoolObjInfo { index, obj_info: info, err: None }
}

fn locked_copy(index: usize, tags: &str, stamp: &str) -> PoolObjInfo {
    let mut info = ObjectInfo { name: "obj".to_string(), user_tags: tags.to_string(), ..Default::default() };
    info.user_defined.insert(tagging_timestamp_key(), stamp.to_string());
    info.user_defined.insert(MODE.to_string(), "GOVERNANCE".to_string());
    info.user_defined.insert(RETAIN_UNTIL.to_string(), "2030-01-01T00:00:00Z".to_string());
    info.user_defined.insert(retention_stamp_key(), stamp.to_string());
    copy(index, info)
}

#[test]
fn a_version_no_pool_holds_is_answered_as_object_or_version_not_found() {
    let err = absent_object_error("bkt", "dir/inner__XLDIR__", "");
    assert!(is_err_object_not_found(&err), "{err}");
    assert_eq!(err.to_string(), "Object not found: bkt/dir/inner/", "the encoded name is decoded for the answer");
    let err = absent_object_error("bkt", "obj", "v-1");
    assert!(is_err_version_not_found(&err), "{err}");
    assert!(err.to_string().contains("v-1"), "the caller learns which version is gone");
}

#[test]
fn a_context_that_is_over_is_an_error_and_a_live_one_is_not() {
    let live = Ctx::background();
    assert!(context_error(&live).is_none(), "a running request has no context error");
    let stopped = Ctx::background();
    stopped.cancel();
    let err = context_error(&stopped).expect("a cancelled context is an error");
    assert!(s3lite_errkit::has(&err, &s3lite_ctx::CtxError::Canceled), "{err}");
}

#[test]
fn only_a_delete_of_the_version_itself_is_applied_to_a_moved_version() {
    assert!(ilm_deletes_version_only(lifecycle::DELETE_ACTION), "delete this version");
    assert!(ilm_deletes_version_only(lifecycle::DELETE_VERSION_ACTION), "delete this version, the rule of the object");
    assert!(!ilm_deletes_version_only(lifecycle::TRANSITION_ACTION), "a transition is not a delete");
    assert!(!ilm_deletes_version_only(lifecycle::Action(0)), "no action at all");
}

#[test]
fn a_pending_expiry_is_the_same_version_only_in_id_time_and_deletion() {
    let version = FileInfo { version_id: "v-1".to_string(), mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(), deleted: false, ..Default::default() };
    let expired = [MigrationExpiredVersion { version: version.clone(), ..Default::default() }];
    assert!(is_expired_version(&expired, &version));
    // another write of the same version id, or a version that was already marked deleted, is not the pending one
    let other_id = FileInfo { version_id: "v-2".to_string(), ..version.clone() };
    let other_time = FileInfo { mod_time: Timestamp::from_unix(1_700_000_001, 0).unwrap(), ..version.clone() };
    let other_deletion = FileInfo { deleted: true, ..version.clone() };
    for other in [other_id, other_time, other_deletion] {
        assert!(!is_expired_version(&expired, &other), "{other:?} is not the pending expiry");
    }
    assert!(!is_expired_version(&[], &version), "nothing is pending");
}

#[test]
fn the_copies_of_one_version_keep_each_ordered_field_and_the_newest_tags() {
    let older = locked_copy(0, "a=1", OLD);
    let mut newer = locked_copy(1, "a=2", NEW);
    newer.obj_info.user_defined.insert(LEGAL_HOLD.to_string(), "ON".to_string());

    let merged = merged_pool_object_info(&[older.clone(), newer.clone()]);
    assert_eq!(merged.user_tags, "a=2", "the tags of the newer revision of the metadata");
    assert_eq!(merged.user_defined[&tagging_timestamp_key()], NEW);
    assert_eq!(merged.user_defined[MODE], "GOVERNANCE", "the retention only the first copy carries is kept");
    assert_eq!(merged.user_defined[LEGAL_HOLD], "ON", "the legal hold only the second copy carries is kept");
    // the merge does not touch the copies it read
    assert_eq!(older.obj_info.user_defined[&tagging_timestamp_key()], OLD);
    // the order of the copies does not change the answer
    let reversed = merged_pool_object_info(&[newer.clone(), older.clone()]);
    assert_eq!(reversed.user_defined[MODE], "GOVERNANCE");
    assert_eq!(reversed.user_defined[LEGAL_HOLD], "ON");
    assert_eq!(reversed.user_tags, "a=2", "the newest tags win whatever the order");
    // a copy without a stamp at all cannot move the tags
    let untagged = copy(2, ObjectInfo { name: "obj".to_string(), user_tags: "a=3".to_string(), ..Default::default() });
    assert_eq!(merged_pool_object_info(&[older.clone(), untagged]).user_tags, "a=1");
}

#[test]
fn the_lock_state_of_the_merged_answer_is_the_one_the_copies_agree_on() {
    let held = locked_copy(0, "", NEW);
    assert_eq!(merge_pool_lock_state(&[held.clone()]).mode, "GOVERNANCE");
    assert_eq!(merge_pool_lock_state(&[held.clone()]).retention_timestamp, NEW);
    // a copy that lost the retention does not remove it from the merged state
    let plain = copy(1, ObjectInfo { name: "obj".to_string(), ..Default::default() });
    assert_eq!(merge_pool_lock_state(&[held, plain]).mode, "GOVERNANCE");
}

#[test]
fn a_metadata_update_clears_the_lock_keys_it_writes_and_keeps_a_removal_recorded() {
    let mut metadata = HashMap::new();
    metadata.insert(MODE.to_string(), "GOVERNANCE".to_string());
    metadata.insert(RETAIN_UNTIL.to_string(), "2030-01-01T00:00:00Z".to_string());
    metadata.insert(retention_stamp_key(), NEW.to_string());
    metadata.insert("x-amz-user-key".to_string(), "kept".to_string());
    // an empty state removes the retention: the keys are written empty, the ordering stamp survives
    replace_object_lock_metadata(&mut metadata, &ObjectLockState { retention_timestamp: NEW.to_string(), ..Default::default() });
    assert_eq!(metadata[MODE], "");
    assert_eq!(metadata[RETAIN_UNTIL], "");
    assert_eq!(metadata[&retention_stamp_key()], NEW, "a removal is recorded by its timestamp");
    assert_eq!(metadata["x-amz-user-key"], "kept", "the metadata of the client is not touched");
    // a key that was never there is not created by the clear
    let mut empty = HashMap::new();
    replace_object_lock_metadata(&mut empty, &ObjectLockState::default());
    assert!(empty.is_empty(), "nothing is written for a copy that never had a lock");
}

#[test]
fn a_metadata_update_reports_new_changed_and_removed_entries() {
    let before: HashMap<String, String> = [("keep", "1"), ("change", "1"), ("gone", "1")].map(|(k, v)| (k.to_string(), v.to_string())).into_iter().collect();
    let after: HashMap<String, String> = [("keep", "1"), ("change", "2"), ("added", "3")].map(|(k, v)| (k.to_string(), v.to_string())).into_iter().collect();
    let changes = changed_metadata(&before, &after);
    assert_eq!(changes.get("change"), Some(&"2".to_string()), "a changed entry carries its new value");
    assert_eq!(changes.get("added"), Some(&"3".to_string()), "a new entry is written");
    assert_eq!(changes.get("gone"), Some(&String::new()), "a removed entry is written empty so every copy loses it");
    assert!(!changes.contains_key("keep"), "an unchanged entry is not rewritten");
    assert_eq!(changed_metadata(&before, &before).len(), 0, "nothing changed");
    assert_eq!(changed_metadata(&HashMap::new(), &HashMap::new()).len(), 0);
}

#[tokio::test]
async fn a_replica_read_answers_the_error_of_the_pool_or_refuses_a_marker() {
    let object = ObjectInfo { name: "obj".to_string(), ..Default::default() };
    let merged = replica_copies_info(&[copy(0, object.clone())], None, "bkt", "dir/x__XLDIR__", "v-1").expect("one healthy copy");
    assert_eq!(merged.name, "obj");

    let refused = replica_copies_info(&[copy(0, object.clone())], Some(anyhow!("the drive is down")), "bkt", "obj", "v-1").unwrap_err();
    assert_eq!(refused.to_string(), "the drive is down", "the error of the pool is the answer");

    let marker = ObjectInfo { name: "obj".to_string(), delete_marker: true, ..Default::default() };
    let refused = replica_copies_info(&[copy(0, marker)], None, "bkt", "obj", "v-1").unwrap_err();
    assert!(s3lite_errkit::find::<_, MethodNotAllowed>(&refused).is_some(), "a marker has no contents to read: {refused}");
    let carried = object_info_of_err(&refused).expect("the marker itself is carried with the error");
    assert!(carried.delete_marker && carried.version_id.is_empty(), "the caller still learns what it hit");
}

fn copies_for_update() -> Vec<PoolObjInfo> {
    let mut first = ObjectInfo { name: "obj".to_string(), version_id: "v-1".to_string(), user_tags: "t=1".to_string(), ..Default::default() };
    first.user_defined.insert("keep".to_string(), "1".to_string());
    first.user_defined.insert("gone".to_string(), "1".to_string());
    first.user_defined.insert(MODE.to_string(), "GOVERNANCE".to_string());
    vec![copy(0, first)]
}

#[tokio::test]
async fn an_update_without_a_callback_changes_nothing_and_keeps_the_merged_tags() {
    let change = MetadataChange::evaluate(&copies_for_update(), &ObjectOptions::default()).await.unwrap();
    assert!(change.changes.is_empty(), "nothing was asked to change");
    assert_eq!(change.tags, "t=1", "the tags of the merged answer are kept");
    assert_eq!(change.version_id, "v-1");
    assert_eq!(change.lock_state.mode, "GOVERNANCE", "the lock of the copy is kept as it is");
    assert!(change.tagging_timestamp.is_none(), "no tagging revision was stored");
}

#[tokio::test]
async fn an_update_records_what_its_callback_changed_and_stops_at_its_error() {
    let options = ObjectOptions {
        eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _| {
            info.user_defined.remove("gone");
            info.user_defined.insert("change".to_string(), "2".to_string());
            (ReplicateDecision::default(), None)
        })),
        ..Default::default()
    };
    let change = MetadataChange::evaluate(&copies_for_update(), &options).await.unwrap();
    assert_eq!(change.changes.get("change"), Some(&"2".to_string()));
    assert_eq!(change.changes.get("gone"), Some(&String::new()));
    assert!(!change.changes.contains_key("keep"));

    let refusing = ObjectOptions {
        eval_metadata_fn: Some(eval_metadata_fn_sync(|_: &mut ObjectInfo, _| (ReplicateDecision::default(), Some(anyhow!("the state is not allowed"))))),
        ..Default::default()
    };
    let error = match MetadataChange::evaluate(&copies_for_update(), &refusing).await {
        Ok(_) => panic!("the update stops at the callback"),
        Err(error) => error,
    };
    assert_eq!(error.to_string(), "the state is not allowed", "the update is not applied when the callback refuses");
}

#[tokio::test]
async fn a_callback_that_writes_the_tags_makes_them_the_tags_of_the_update() {
    let options = ObjectOptions {
        eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _| {
            info.user_defined.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), "t=2".to_string());
            info.user_defined.insert(tagging_timestamp_key(), NEW.to_string());
            (ReplicateDecision::default(), None)
        })),
        ..Default::default()
    };
    let change = MetadataChange::evaluate(&copies_for_update(), &options).await.unwrap();
    assert_eq!(change.tags, "t=2", "a callback may replace the tags in the raw write map");
    assert_eq!(change.tagging_timestamp.as_deref(), Some(NEW), "and its ordering revision");
}

#[tokio::test]
async fn an_update_that_carries_the_revision_of_the_tags_stores_it_in_a_copy_that_had_none() {
    let options = ObjectOptions {
        eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _| {
            info.user_defined.insert(tagging_timestamp_key(), NEW.to_string());
            (ReplicateDecision::default(), None)
        })),
        ..Default::default()
    };
    let change = MetadataChange::evaluate(&copies_for_update(), &options).await.unwrap();
    let mut target = ObjectInfo { name: "obj".to_string(), ..Default::default() };

    change.apply(&mut target);

    assert_eq!(target.user_defined[&tagging_timestamp_key()], NEW, "the copy takes the revision the update carries");
}

#[tokio::test]
async fn an_update_writes_its_changes_its_lock_and_its_tags_into_the_copy() {
    let options = ObjectOptions {
        eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _| {
            info.user_defined.remove("gone");
            info.user_defined.insert("added".to_string(), "3".to_string());
            (ReplicateDecision::default(), None)
        })),
        ..Default::default()
    };
    let change = MetadataChange::evaluate(&copies_for_update(), &options).await.unwrap();
    let mut target = ObjectInfo { name: "obj".to_string(), ..Default::default() };
    target.user_defined.insert("gone".to_string(), "1".to_string());
    target.user_defined.insert(MODE.to_string(), "GOVERNANCE".to_string());
    change.apply(&mut target);
    assert_eq!(target.user_defined["added"], "3");
    assert_eq!(target.user_defined["gone"], "", "the removal reaches every copy");
    assert_eq!(target.user_defined[MODE], "GOVERNANCE", "the lock of the version is rewritten from the merged state");
    assert_eq!(target.user_defined[xhttp::AMZ_OBJECT_TAGGING], "t=1", "the tags are stored again with the update");
    assert!(!target.user_defined.contains_key(&tagging_timestamp_key()), "no revision to store when none was read");
}