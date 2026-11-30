//! The counters of one resync of one bucket on one target: what the peer sees of the progress, and what stays on this
//! node when the resync failed.
use crate::cmd::*;
use crate::cmd::replication_types::{NO_RESYNC, RESYNC_FAILED};
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

/// A resync that finished with one object refused.
fn finished() -> TargetReplicationResyncStatus {
    TargetReplicationResyncStatus {
        start_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        last_update: Timestamp::from_secs_nanos(1_700_000_900, 0),
        resync_id: "resync-7".to_string(),
        resync_before_date: Timestamp::from_secs_nanos(1_650_000_000, 0),
        resync_status: RESYNC_FAILED,
        failed_size: 512,
        failed_count: 2,
        replicated_size: 20_000,
        replicated_count: 40,
        bucket: "bucket".to_string(),
        object: "dir/object".to_string(),
        error: Some(std::sync::Arc::new(anyhow::anyhow!("the peer refused the object"))),
    }
}

#[test]
fn the_counters_of_a_resync_survive_the_message_format_they_are_written_in() {
    let original = finished();
    let bytes = original.marshal_msg(Vec::new()).expect("the counters can always be written");
    let mut read = TargetReplicationResyncStatus::default();
    assert!(read.unmarshal_msg(&bytes).expect("the counters read back").is_empty(), "the whole message was consumed");
    assert_eq!(read.resync_id, "resync-7");
    assert_eq!((read.start_time, read.last_update, read.resync_before_date), (original.start_time, original.last_update, original.resync_before_date));
    assert_eq!(read.resync_status, RESYNC_FAILED);
    assert_eq!((read.failed_size, read.failed_count), (512, 2));
    assert_eq!((read.replicated_size, read.replicated_count), (20_000, 40));
    assert_eq!((read.bucket.as_str(), read.object.as_str()), ("bucket", "dir/object"), "the object the resync stopped at travels too");
}

#[test]
fn the_reason_a_resync_failed_stays_on_the_node_that_ran_it() {
    let original = finished();
    assert!(original.error.is_some(), "the node that ran the resync holds the reason");

    let bytes = original.encode_msg(Vec::new());
    let mut read = TargetReplicationResyncStatus::default();
    read.unmarshal_msg(&bytes).expect("the counters read back");
    assert!(read.error.is_none(), "the reason is no part of the wire record: the peer sees the counts, not the local error");
}

#[test]
fn a_copy_of_the_counters_carries_the_same_progress() {
    let original = finished();
    let copy = original.clone();
    assert_eq!((copy.replicated_count, copy.failed_count, copy.resync_status), (40, 2, RESYNC_FAILED));
    assert_eq!(copy.resync_id, original.resync_id);
}

#[test]
fn a_field_the_reader_does_not_know_is_skipped_and_a_message_that_stops_early_is_no_record() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "id");
    bytes = msgp::append_string(bytes, "resync-3");
    bytes = msgp::append_string(bytes, "future");
    bytes = msgp::append_string(bytes, "written by a newer build");

    let mut read = TargetReplicationResyncStatus::default();
    assert!(read.unmarshal_msg(&bytes).expect("an unknown field is skipped").is_empty());
    assert_eq!(read.resync_id, "resync-3", "the fields that are known were still read");
    assert_eq!(read.resync_status, NO_RESYNC, "a status the message does not carry keeps its zero value");

    let mut read = TargetReplicationResyncStatus::default();
    assert!(read.unmarshal_msg(&bytes[..5]).is_err(), "a message that stops in the middle is no record");
}