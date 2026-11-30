//! The record of an upload or delete that reached quorum but not every drive: what the heal queue keeps of it, and how it
//! survives the message format the queue is written in.
use super::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

fn operation() -> PartialOperation {
    PartialOperation {
        bucket: "bucket".to_string(),
        object: "dir/object".to_string(),
        version_id: "v1".to_string(),
        versions: vec![0, 1, 255],
        set_index: 4,
        pool_index: 1,
        queued: Timestamp::from_secs_nanos(1_700_000_000, 0),
        bitrot_scan: true,
    }
}

#[test]
fn a_partial_operation_survives_the_message_format_the_heal_queue_is_written_in() {
    let original = operation();
    let bytes = original.marshal_msg(Vec::new()).expect("the operation can always be written");
    let mut read = PartialOperation::default();
    assert!(read.unmarshal_msg(&bytes).expect("the operation reads back").is_empty(), "the whole message was consumed");
    assert_eq!(read.bucket, original.bucket);
    assert_eq!(read.object, original.object);
    assert_eq!(read.version_id, original.version_id);
    assert_eq!(read.versions, original.versions, "the version bytes travel as bytes");
    assert_eq!((read.set_index, read.pool_index), (original.set_index, original.pool_index));
    assert_eq!(read.queued, original.queued);
    assert!(read.bitrot_scan);
}

#[test]
fn an_empty_operation_reads_back_as_an_empty_operation() {
    let original = PartialOperation::default();
    let bytes = original.marshal_msg(Vec::new()).expect("an empty operation is written too");
    let mut read = PartialOperation { bucket: "left over".to_string(), ..Default::default() };
    read.unmarshal_msg(&bytes).expect("the operation reads back");
    assert_eq!(read.bucket, "", "the fields of the message replace what the reader started with");
    assert!(!read.bitrot_scan);
}

#[test]
fn a_field_the_reader_does_not_know_is_skipped_and_a_message_that_stops_early_is_no_operation() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "LaterField");
    bytes = msgp::append_string(bytes, "written by a newer build");
    bytes = msgp::append_string(bytes, "Object");
    bytes = msgp::append_string(bytes, "object");

    let mut read = PartialOperation::default();
    assert!(read.unmarshal_msg(&bytes).expect("an unknown field is skipped").is_empty());
    assert_eq!(read.object, "object", "the fields that are known were still read");

    let mut read = PartialOperation::default();
    assert!(read.unmarshal_msg(&bytes[..3]).is_err(), "a message that stops in the middle is no operation");
}