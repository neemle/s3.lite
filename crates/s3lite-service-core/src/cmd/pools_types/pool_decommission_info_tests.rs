//! The record of a pool decommission: which buckets are still queued, which are done, where the walk stopped, and how all
//! of that survives the message format the pools write it in.
use super::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

/// A record in the middle of a decommission that has already lost some objects.
fn walking() -> PoolDecommissionInfo {
    PoolDecommissionInfo {
        start_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        start_size: 1_000,
        total_size: 900,
        current_size: 100,
        complete: true,
        failed: false,
        canceled: true,
        queued_buckets: vec!["b".to_string(), "c/".to_string()],
        decommissioned_buckets: vec!["a/".to_string()],
        bucket: "b".to_string(),
        prefix: "p/".to_string(),
        object: "p/o".to_string(),
        items_decommissioned: 7,
        items_decommission_failed: 2,
        bytes_done: 4_000,
        bytes_failed: 50,
    }
}

#[test]
fn a_copy_of_the_record_holds_the_same_walk_and_shares_nothing_with_it() {
    let original = walking();
    let mut copy = original.duplicate();
    copy.current_size = 0;
    copy.queued_buckets.clear();
    assert_eq!(original.current_size, 100, "the copy does not write over the record");
    assert_eq!(original.queued_buckets.len(), 2);
    assert_eq!(copy.decommissioned_buckets, original.decommissioned_buckets);
    assert_eq!(copy.start_time, original.start_time);
    assert_eq!(copy.bytes_failed, original.bytes_failed);
}

#[test]
fn a_decommission_starts_at_the_zero_time_of_the_reference_format() {
    let fresh = PoolDecommissionInfo::default();
    assert!(fresh.queued_buckets.is_empty() && fresh.decommissioned_buckets.is_empty());
    assert!(!fresh.complete && !fresh.failed && !fresh.canceled);
    assert_eq!(fresh.start_size, 0);
}

#[test]
fn the_bucket_that_is_done_leaves_the_queue_and_the_walk_starts_the_next_one_clean() {
    let mut info = walking();
    assert!(info.bucket_pop("b"), "the bucket the walk was in is in the queue");
    assert_eq!(info.queued_buckets, vec!["c/".to_string()]);
    assert!(info.decommissioned_buckets.contains(&"b".to_string()));
    assert!(info.bucket.is_empty() && info.prefix.is_empty() && info.object.is_empty(), "the tracker of the finished bucket is cleared for the next one");
}

#[test]
fn a_queued_entry_that_names_a_prefix_of_another_bucket_leaves_the_walk_where_it_is() {
    let mut info = walking();
    assert!(info.bucket_pop("c/"), "the queue holds the entry");
    assert_eq!(info.bucket, "b", "the walk is in another bucket, so its tracker stays");
    assert_eq!(info.prefix, "p/");
    assert_eq!(info.object, "p/o");
}

#[test]
fn a_bucket_that_is_not_in_the_queue_is_still_recorded_as_done() {
    let mut info = walking();
    assert!(!info.bucket_pop("z/"), "nothing was taken out of the queue");
    assert!(info.is_bucket_decommissioned("z/"), "the bucket is nevertheless recorded as done");
    assert_eq!(info.bucket, "b", "the walk of the current bucket is left where it was");
    assert!(!info.is_bucket_decommissioned("c/"), "a bucket still in the queue is not done");
}

#[test]
fn a_bucket_is_queued_once_and_the_walk_moves_to_it() {
    let wanted = DecomBucketInfo { name: "a".to_string(), prefix: "p/".to_string() };
    let mut info = PoolDecommissionInfo::default();
    info.bucket_push(&wanted);
    assert_eq!(info.queued_buckets, vec![wanted.string()]);
    assert_eq!(info.bucket, "a");
    assert_eq!(info.prefix, "p/");

    info.bucket_push(&wanted);
    assert_eq!(info.queued_buckets.len(), 1, "the same bucket is not queued twice");
}

#[test]
fn a_queue_that_still_holds_a_finished_bucket_takes_no_new_bucket() {
    let done = DecomBucketInfo { name: "a".to_string(), prefix: "".to_string() };
    let mut info = PoolDecommissionInfo { queued_buckets: vec![done.string()], decommissioned_buckets: vec![done.string()], ..Default::default() };
    info.bucket_push(&DecomBucketInfo { name: "b".to_string(), prefix: "".to_string() });
    assert_eq!(info.queued_buckets, vec![done.string()], "the queue still names a bucket that is already done, so nothing new is added");
    assert!(info.bucket.is_empty(), "the walk did not move");
}

#[test]
fn the_record_of_a_decommission_survives_the_message_format_it_is_written_in() {
    let original = walking();
    let bytes = original.marshal_msg(Vec::new()).expect("the record can always be written");
    let mut read = PoolDecommissionInfo::default();
    assert!(read.unmarshal_msg(&bytes).expect("the record reads back").is_empty(), "the whole message was consumed");
    assert_eq!(read.start_time, original.start_time);
    assert_eq!((read.start_size, read.total_size, read.current_size), (original.start_size, original.total_size, original.current_size));
    assert_eq!((read.complete, read.failed, read.canceled), (original.complete, original.failed, original.canceled));
    assert_eq!(read.queued_buckets, original.queued_buckets);
    assert_eq!(read.decommissioned_buckets, original.decommissioned_buckets);
    assert_eq!((read.bucket.as_str(), read.prefix.as_str(), read.object.as_str()), (original.bucket.as_str(), original.prefix.as_str(), original.object.as_str()));
    assert_eq!((read.items_decommissioned, read.items_decommission_failed), (original.items_decommissioned, original.items_decommission_failed));
    assert_eq!((read.bytes_done, read.bytes_failed), (original.bytes_done, original.bytes_failed));
}

#[test]
fn a_field_the_reader_does_not_know_is_skipped_and_a_message_that_stops_early_is_no_record() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "future");
    bytes = msgp::append_string(bytes, "written by a newer build");
    bytes = msgp::append_string(bytes, "bkt");
    bytes = msgp::append_string(bytes, "bucket");

    let mut read = PoolDecommissionInfo::default();
    assert!(read.unmarshal_msg(&bytes).expect("an unknown field is skipped").is_empty());
    assert_eq!(read.bucket, "bucket", "the fields that are known were still read");

    let mut read = PoolDecommissionInfo::default();
    assert!(read.unmarshal_msg(&bytes[..4]).is_err(), "a message that stops in the middle is no record");
}