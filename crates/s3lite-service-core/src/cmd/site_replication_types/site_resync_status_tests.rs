//! The record of a resync of a whole site: the status of every bucket, the counters of the target being resynced, and
//! how all of that survives the copy and the message format the site writes it in.
use crate::cmd::*;
use crate::cmd::replication_types::{NO_RESYNC, RESYNC_COMPLETED, RESYNC_STARTED};
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::collections::HashMap;

/// A resync in progress: two buckets finished, one running, and a target that has already moved some objects.
fn running() -> SiteResyncStatus {
    SiteResyncStatus {
        version: 1,
        status: RESYNC_STARTED,
        depl_id: "depl-2".to_string(),
        bucket_statuses: HashMap::from([("a".to_string(), RESYNC_COMPLETED), ("b".to_string(), RESYNC_STARTED)]),
        tot_buckets: 3,
        target_replication_resync_status: TargetReplicationResyncStatus {
            start_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
            last_update: Timestamp::from_secs_nanos(1_700_000_600, 0),
            resync_id: "resync-1".to_string(),
            resync_before_date: Timestamp::from_secs_nanos(1_600_000_000, 0),
            resync_status: RESYNC_STARTED,
            failed_size: 10,
            failed_count: 1,
            replicated_size: 4_000,
            replicated_count: 8,
            bucket: "b".to_string(),
            object: "b/part".to_string(),
            ..Default::default()
        },
    }
}

#[test]
fn the_record_of_a_site_resync_survives_the_message_format_it_is_written_in() {
    let original = running();
    let bytes = original.marshal_msg(Vec::new()).expect("the record can always be written");
    let mut read = SiteResyncStatus::default();
    assert!(read.unmarshal_msg(&bytes).expect("the record reads back").is_empty(), "the whole message was consumed");
    assert_eq!((read.version, read.depl_id.as_str(), read.tot_buckets), (1, "depl-2", 3));
    assert_eq!(read.status, RESYNC_STARTED);
    assert_eq!(read.bucket_statuses.get("a"), Some(&RESYNC_COMPLETED), "the status of every bucket travels");
    assert_eq!(read.bucket_statuses.get("b"), Some(&RESYNC_STARTED));
    assert_eq!(read.target_replication_resync_status.resync_id, "resync-1", "the target the resync works on travels inside the record");
    assert_eq!(read.target_replication_resync_status.replicated_count, 8);
    assert_eq!(read.target_replication_resync_status.object, "b/part");
    assert_eq!(read.target_replication_resync_status.resync_before_date, Timestamp::from_secs_nanos(1_600_000_000, 0));
}

#[test]
fn a_record_read_from_an_empty_message_keeps_the_status_of_no_resync() {
    let original = SiteResyncStatus::default();
    let bytes = original.encode_msg(Vec::new());
    let mut read = SiteResyncStatus { status: RESYNC_STARTED, tot_buckets: 9, ..Default::default() };
    read.unmarshal_msg(&bytes).expect("an empty record reads back");
    assert_eq!(read.status, original.status, "the fields of the message replace what the reader started with");
    assert_eq!(read.tot_buckets, 0);
    assert!(!read.status.is_valid(), "a record with no resync is not a resync in progress");
}

#[test]
fn a_copy_of_the_record_shares_no_bucket_table_and_no_counters_with_the_original() {
    let original = running();
    let mut copy = original.clone();
    copy.bucket_statuses.insert("c".to_string(), RESYNC_COMPLETED);
    copy.bucket_statuses.remove("a");
    copy.target_replication_resync_status.replicated_size = 0;
    copy.target_replication_resync_status.object = "elsewhere".to_string();

    assert_eq!(original.bucket_statuses.len(), 2, "the copy keeps its own table of buckets");
    assert_eq!(original.bucket_statuses.get("a"), Some(&RESYNC_COMPLETED));
    assert_eq!(original.target_replication_resync_status.replicated_size, 4_000, "the counters of the target are copied, not shared");
    assert_eq!(original.target_replication_resync_status.object, "b/part");
    assert_eq!(copy.depl_id, original.depl_id);
}

#[test]
fn the_record_reads_and_writes_the_target_through_the_embedded_struct() {
    let mut record = running();
    assert_eq!(record.resync_id, "resync-1", "the record answers for the target it embeds");
    record.replicated_count = 12;
    record.bucket = "c".to_string();
    assert_eq!(record.target_replication_resync_status.replicated_count, 12, "writing through the record writes the embedded target");
    assert_eq!(record.target_replication_resync_status.bucket, "c");
}

#[test]
fn a_field_the_reader_does_not_know_is_skipped_and_a_message_that_stops_early_is_no_record() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "tb");
    bytes = msgp::append_int(bytes, 4);
    bytes = msgp::append_string(bytes, "future");
    bytes = msgp::append_string(bytes, "written by a newer build");

    let mut read = SiteResyncStatus::default();
    assert!(read.unmarshal_msg(&bytes).expect("an unknown field is skipped").is_empty());
    assert_eq!(read.tot_buckets, 4, "the fields that are known were still read");
    assert_eq!(read.status, NO_RESYNC, "a field the message does not carry keeps its zero value");

    let mut read = SiteResyncStatus::default();
    assert!(read.unmarshal_msg(&bytes[..6]).is_err(), "a message that stops in the middle is no record");
}