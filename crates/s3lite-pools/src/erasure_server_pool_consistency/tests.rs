//! The pure rules of the consistency layer over pools: which revision of the tags of an object wins, how a metadata revision
//! is kept ahead of the one it overwrites, and when a tier reference is still owned by another copy.
use super::super::*;
use super::*;
use crate::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use crate::prelude::*;

const OLD: &str = "2024-01-01T00:00:00.000000001Z";
const NEW: &str = "2024-01-01T00:00:00.000000002Z";

fn metadata_with(stamp: Option<&str>) -> HashMap<String, String> {
    let mut metadata = HashMap::new();
    if let Some(stamp) = stamp {
        metadata.insert(tagging_timestamp_key(), stamp.to_string());
    }
    metadata
}

#[test]
fn a_stored_revision_without_a_valid_time_leaves_the_incoming_tags_alone() {
    let mut metadata = metadata_with(Some(OLD));
    reconcile_stored_object_tags(&mut metadata, "stored=1", "not a time");
    assert_eq!(metadata, metadata_with(Some(OLD)));
}

#[test]
fn a_stored_revision_that_is_not_older_replaces_the_incoming_tags() {
    // The incoming revision is older than the stored one.
    let mut metadata = metadata_with(Some(OLD));
    reconcile_stored_object_tags(&mut metadata, "stored=1", NEW);
    assert_eq!(metadata[&tagging_timestamp_key()], NEW);
    assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], "stored=1");
    // The two revisions are the same.
    let mut metadata = metadata_with(Some(NEW));
    reconcile_stored_object_tags(&mut metadata, "stored=2", NEW);
    assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], "stored=2");
}

#[test]
fn an_incoming_revision_without_a_valid_time_is_replaced_by_the_stored_one() {
    for stamp in [None, Some("garbage")] {
        let mut metadata = metadata_with(stamp);
        reconcile_stored_object_tags(&mut metadata, "stored=3", OLD);
        assert_eq!(metadata[&tagging_timestamp_key()], OLD);
        assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], "stored=3");
    }
}

#[test]
fn a_newer_incoming_revision_keeps_its_own_tags() {
    let mut metadata = metadata_with(Some(NEW));
    metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), "incoming=1".to_string());
    reconcile_stored_object_tags(&mut metadata, "stored=1", OLD);
    assert_eq!(metadata[&tagging_timestamp_key()], NEW);
    assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], "incoming=1");
}

#[test]
fn a_metadata_revision_that_is_not_a_time_is_taken_as_it_is() {
    assert_eq!(monotonic_metadata_timestamp("later", NEW), "later");
}

#[test]
fn a_metadata_revision_ahead_of_the_stored_one_is_taken_as_it_is() {
    assert_eq!(monotonic_metadata_timestamp(NEW, OLD), NEW);
    // Nothing valid is stored yet.
    assert_eq!(monotonic_metadata_timestamp(OLD, ""), OLD);
    assert_eq!(monotonic_metadata_timestamp(OLD, "garbage"), OLD);
}

#[test]
fn a_metadata_revision_behind_the_stored_one_moves_a_nanosecond_past_it() {
    assert_eq!(monotonic_metadata_timestamp(OLD, NEW), "2024-01-01T00:00:00.000000003Z");
    // The same revision is not ahead either.
    assert_eq!(monotonic_metadata_timestamp(NEW, NEW), "2024-01-01T00:00:00.000000003Z");
}

fn tiered(status: &str, tier: &str, name: &str, version_id: &str) -> ObjectInfo {
    let mut info = ObjectInfo::default();
    info.transitioned_object = TransitionedObject { name: name.to_string(), version_id: version_id.to_string(), tier: tier.to_string(), status: status.to_string(), ..Default::default() };
    info
}

fn copy(info: ObjectInfo) -> PoolObjInfo {
    PoolObjInfo { obj_info: info, ..Default::default() }
}

#[test]
fn only_a_completed_transition_can_share_a_tier_object() {
    let pending = tiered("pending", "COLD", "name", "v1");
    let same = [copy(tiered(lifecycle::TRANSITION_COMPLETE, "COLD", "name", "v1"))];
    assert!(!shares_tier_object(&pending, &same));
    assert!(!shares_tier_object(&ObjectInfo::default(), &[]));
}

#[test]
fn a_tier_object_is_shared_when_another_completed_copy_names_the_same_object() {
    let complete = tiered(lifecycle::TRANSITION_COMPLETE, "COLD", "name", "v1");
    assert!(shares_tier_object(&complete, &[copy(complete.clone())]));
    // The same object among several copies, the first of which differs.
    let copies = [copy(tiered(lifecycle::TRANSITION_COMPLETE, "COLD", "other", "v1")), copy(complete.clone())];
    assert!(shares_tier_object(&complete, &copies));
}

#[test]
fn a_tier_object_is_not_shared_by_copies_that_differ_in_status_tier_name_or_version() {
    let complete = tiered(lifecycle::TRANSITION_COMPLETE, "COLD", "name", "v1");
    let others = [
        copy(tiered("pending", "COLD", "name", "v1")),
        copy(tiered(lifecycle::TRANSITION_COMPLETE, "WARM", "name", "v1")),
        copy(tiered(lifecycle::TRANSITION_COMPLETE, "COLD", "other", "v1")),
        copy(tiered(lifecycle::TRANSITION_COMPLETE, "COLD", "name", "v2")),
    ];
    for other in others {
        assert!(!shares_tier_object(&complete, &[other]));
    }
    assert!(!shares_tier_object(&complete, &[]));
}

fn moved_copy(index: usize, mod_time: i64, e_tag: &str, size: i64, delete_marker: bool) -> PoolObjInfo {
    let obj_info = ObjectInfo { bucket: "bkt".into(), name: "obj".into(), mod_time: s3lite_time::Timestamp::from_secs_nanos(mod_time, 0), e_tag: e_tag.into(), size, delete_marker, ..Default::default() };
    PoolObjInfo { index, obj_info, err: None }
}

#[test]
fn a_version_may_be_moved_out_of_its_source_pool_only_while_the_source_still_holds_what_the_mover_read() {
    use super::data_movement_check::DataMovementCheck;
    let options = ObjectOptions { src_pool_idx: 0, m_time: s3lite_time::Timestamp::from_secs_nanos(10, 0), ..Default::default() };
    let check = DataMovementCheck { object: ObjectRef::new("bkt", "obj"), version_id: "v1", options: &options };
    // the source holds the version: nothing else is newer
    check.verify(&[moved_copy(0, 10, "e", 5, false), moved_copy(1, 5, "e", 5, false)]).expect("the source is the winner");
    // the source lost the version, or holds another write of it
    assert!(check.verify(&[moved_copy(1, 10, "e", 5, false)]).is_err());
    assert!(check.verify(&[moved_copy(0, 9, "e", 5, false)]).is_err());
    assert!(check.verify(&[moved_copy(0, 10, "e", 5, true)]).is_err(), "the source holds a marker where the mover read an object");
    // another pool has a newer write
    assert!(check.verify(&[moved_copy(1, 20, "e", 5, false), moved_copy(0, 10, "e", 5, false)]).is_err());
    // another pool wrote the same time with another content: the winner is not the source
    for other in [moved_copy(1, 10, "other", 5, false), moved_copy(1, 10, "e", 6, false), moved_copy(1, 10, "e", 5, true)] {
        assert!(check.verify(&[other, moved_copy(0, 10, "e", 5, false)]).is_err());
    }
    // the same content in both pools is one write
    check.verify(&[moved_copy(1, 10, "e", 5, false), moved_copy(0, 10, "e", 5, false)]).expect("a copy of the same write");
}
