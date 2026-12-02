//! The purge barrier rules that decide without any drive: what a record says, where it lives, which request the
//! barrier may reject, which purge it must remember, and what one pass of the sweeper does with a record.
use super::*;
use crate::internal::bucket::replication;
use s3lite_time::Timestamp;

const RETENTION_NANOS: i64 = 30 * 24 * 3600 * 1_000_000_000;

fn options(marker: bool, replication_request: bool, version_id: &str) -> ObjectOptions {
    ObjectOptions { delete_marker: marker, replication_request, version_id: version_id.to_string(), ..Default::default() }
}

fn marker_info(status: &replication::VersionPurgeStatusType) -> ObjectInfo {
    ObjectInfo { delete_marker: true, version_purge_status: status.clone(), ..Default::default() }
}

#[test]
fn a_record_keeps_every_field_it_writes_and_a_body_that_is_not_a_record_is_an_error() {
    let record = PurgeRecord::new("photos/one.jpg", "aaaa-bbbb", 1_700_000_000_000_000_000);
    assert!(!record.confirmed, "a fresh record has not seen every drive without the version");
    let body = record.encode();
    assert_eq!(PurgeRecord::decode(&body).unwrap(), record, "the body round-trips");
    // the field names on disk are the Go ones: a reader of the older node must find them
    let text = String::from_utf8(body.clone()).unwrap();
    for name in ["\"object\"", "\"versionId\"", "\"purgedAt\"", "\"confirmed\""] {
        assert!(text.contains(name), "{name} is written as {text}");
    }
    assert!(PurgeRecord::decode(b"not a record").is_err(), "a broken body is an error, not a default record");
    assert!(PurgeRecord::decode(&[]).is_err(), "no body at all is an error");
}

#[test]
fn the_sweeper_verifies_an_unconfirmed_record_and_reclaims_a_confirmed_one_only_after_the_retention() {
    let purged_at = 1_700_000_000_000_000_000;
    let unconfirmed = PurgeRecord { purged_at, ..PurgeRecord::new("o", "v", purged_at) };
    // an unconfirmed record is never reclaimed: its heal has not converged
    assert_eq!(unconfirmed.action(purged_at), SweepAction::Verify);
    assert_eq!(unconfirmed.action(purged_at + RETENTION_NANOS * 4), SweepAction::Verify);

    let confirmed = PurgeRecord { confirmed: true, ..unconfirmed.clone() };
    assert_eq!(confirmed.action(purged_at), SweepAction::Keep, "the record was just written");
    // the retention is exclusive: exactly at the horizon the record still rejects a late creation
    assert_eq!(confirmed.action(purged_at + RETENTION_NANOS), SweepAction::Keep);
    assert_eq!(confirmed.action(purged_at + RETENTION_NANOS + 1), SweepAction::Reclaim, "one nanosecond later it is gone");
    // a record whose clock ran ahead of the caller is not reclaimed by an underflow
    assert_eq!(confirmed.action(purged_at - RETENTION_NANOS), SweepAction::Keep);
}

#[test]
fn the_records_of_a_bucket_live_under_its_system_prefix_and_the_object_name_is_hashed() {
    assert_eq!(purge_record_prefix("data"), "buckets/data/.purged-markers/");
    let path = purge_record_path("data", "a/b c#d", "v-1");
    assert!(path.starts_with("buckets/data/.purged-markers/"), "{path}");
    let hashed = path.trim_start_matches("buckets/data/.purged-markers/");
    let (name_hash, version_id) = hashed.split_once('/').expect("the hash and the version id");
    assert_eq!(version_id, "v-1", "the version the record answers for names the record");
    assert_eq!(name_hash.len(), 64, "the object name is a sha256 hex digest: it can hold any character");
    assert_eq!(name_hash, hex::encode(sha2::Sha256::digest(b"a/b c#d")));
    // a different object of the same version is a different record, and so is another version of one object
    assert_ne!(path, purge_record_path("data", "a/b c#e", "v-1"));
    assert_ne!(path, purge_record_path("data", "a/b c#d", "v-2"));
    assert_ne!(path, purge_record_path("other", "a/b c#d", "v-1"));
}

#[test]
fn only_a_replicated_creation_of_an_addressable_marker_can_be_rejected() {
    assert!(!creation_barred(&options(true, false, "v-1")), "an ordinary delete is not a replicated creation");
    assert!(!creation_barred(&options(false, true, "v-1")), "a replicated delete of an object, not a marker");
    assert!(!creation_barred(&options(true, true, "")), "the latest marker has no version to answer for");
    assert!(!creation_barred(&options(true, true, NULL_VERSION_ID)), "the null id is reused by later null markers");
    assert!(creation_barred(&options(true, true, "v-1")), "a replicated marker creation with its own VersionID");
}

#[test]
fn a_purge_is_recorded_only_when_the_marker_is_really_gone() {
    assert!(!records_purge(false, &marker_info(&replication::VersionPurgeStatusType::default())), "not a purge at all");
    let object = ObjectInfo { delete_marker: false, ..Default::default() };
    assert!(!records_purge(true, &object), "a purge of a version that is not a marker leaves no barrier");
    // a purge still waiting for its replication may still bring the marker back: the barrier is written later
    assert!(!records_purge(true, &marker_info(&replication::VERSION_PURGE_PENDING)));
    assert!(!records_purge(true, &marker_info(&replication::VERSION_PURGE_FAILED)));
    assert!(records_purge(true, &marker_info(&replication::VERSION_PURGE_COMPLETE)));
    assert!(records_purge(true, &marker_info(&replication::VersionPurgeStatusType::default())), "no replication involved");
}

#[test]
fn the_barrier_is_kept_by_a_replication_configuration_or_by_a_received_purge() {
    assert!(!keeps_barrier(false, false), "a bucket that replicates nothing needs no record");
    assert!(keeps_barrier(true, false), "a replicated bucket records every purge");
    assert!(keeps_barrier(false, true), "the target of a one-way replication has no configuration yet it is the side a late creation arrives at");
    assert!(keeps_barrier(true, true));
}

#[test]
fn a_rejected_creation_is_answered_as_done_with_the_identity_of_the_marker() {
    let mut options = options(true, true, "v-9");
    options.m_time = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let answer = barred_creation("dir/inner__XLDIR__", &options);
    assert!(answer.delete_marker, "the answer is a marker");
    assert_eq!(answer.version_id, "v-9", "the caller learns which version it did not write");
    assert_eq!(answer.name, "dir/inner/", "the encoded name is decoded back for the answer");
    assert_eq!(answer.mod_time, options.m_time, "the marker keeps the time the creation asked for");
    assert!(answer.e_tag.is_empty() && answer.size == 0, "a marker carries no contents");
}

#[test]
fn the_purge_time_is_a_unix_time_in_nanoseconds() {
    let first = unix_nanos();
    assert!(first > 1_700_000_000_000_000_000, "{first} is nanoseconds, not seconds");
    assert!(unix_nanos() >= first, "two reads of the clock do not go back");
}