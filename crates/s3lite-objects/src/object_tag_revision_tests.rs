use crate::internal::http as xhttp;
use crate::object_tag_revision::{monotonic_metadata_timestamp, reconcile_stored_object_tags, tagging_timestamp_key};
use std::collections::HashMap;

#[test]
fn replicas_preserve_newer_tags_and_use_the_stored_value_when_revisions_tie() {
    let key = tagging_timestamp_key();
    let older = "2026-11-28T10:00:00.000000001Z";
    let newest = "2026-11-28T10:00:00.000000002Z";
    let stored_tags = "state=reviewed";
    let mut meta = HashMap::from([
        (key.clone(), newest.to_owned()),
        (xhttp::AMZ_OBJECT_TAGGING.to_owned(), "state=draft".to_owned()),
    ]);

    reconcile_stored_object_tags(&mut meta, stored_tags, older);
    assert_eq!(meta[&key], newest);
    assert_eq!(meta[xhttp::AMZ_OBJECT_TAGGING], "state=draft");

    reconcile_stored_object_tags(&mut meta, stored_tags, newest);
    assert_eq!(meta[&key], newest);
    assert_eq!(meta[xhttp::AMZ_OBJECT_TAGGING], stored_tags);
}

#[test]
fn a_tag_update_without_an_orderable_revision_keeps_the_stored_tag_revision() {
    let key = tagging_timestamp_key();
    let stored = "2026-11-28T10:00:00Z";
    let mut meta = HashMap::from([(xhttp::AMZ_OBJECT_TAGGING.to_owned(), "state=draft".to_owned())]);
    let original = meta.clone();
    reconcile_stored_object_tags(&mut meta, "state=reviewed", "");
    assert_eq!(meta, original);

    reconcile_stored_object_tags(&mut meta, "state=reviewed", stored);
    assert_eq!(meta[&key], stored);
    assert_eq!(meta[xhttp::AMZ_OBJECT_TAGGING], "state=reviewed");
}

#[test]
fn a_local_metadata_write_advances_a_stored_revision_when_the_clock_did_not() {
    let older = "2026-11-28T10:00:00.000000001Z";
    let stored = "2026-11-28T10:00:00.000000002Z";
    let next = "2026-11-28T10:00:00.000000003Z";
    assert_eq!(monotonic_metadata_timestamp(older, stored), next);
    assert_eq!(monotonic_metadata_timestamp(stored, stored), next);
    assert_eq!(monotonic_metadata_timestamp(next, stored), next);
    assert_eq!(monotonic_metadata_timestamp(older, ""), older);
    assert_eq!(monotonic_metadata_timestamp("", stored), "");
}
