//! The pure rules of the consistency layer over pools: which revision of the tags of an object wins, how a metadata revision
//! is kept ahead of the one it overwrites, and when a tier reference is still owned by another copy.
use super::super::*;
use super::*;
use crate::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;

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
