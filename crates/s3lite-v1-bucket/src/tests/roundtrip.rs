use super::full_record;
use crate::{BucketRecord, CorsKeys, Document, decode, decode_onto, encode};
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

#[test]
fn a_record_reads_back_as_it_was_written() {
    let record = full_record();
    assert_eq!(decode(&encode(&record, CorsKeys::Written)).expect("a record"), record);
}

#[test]
fn a_record_without_the_cors_keys_reads_back_with_no_cors() {
    let mut record = full_record();
    let file = encode(&record, CorsKeys::Left);
    record.set_document(Document::Cors, Vec::new());
    record.set_stamp(Document::Cors, Timestamp::zero());
    assert_eq!(decode(&file).expect("a record"), record);
}

#[test]
fn what_the_file_does_not_say_stays_as_the_base_has_it() {
    let mut base = BucketRecord::empty();
    base.name = "kept".to_owned();
    base.set_document(Document::Quota, b"base".to_vec());
    let mut body = msgp::append_map_header(Vec::new(), 1);
    body = msgp::append_string(body, "Created");
    body = msgp::append_wire_time(body, Timestamp::from_unix(10, 0).expect("a valid time"));
    let file = [&[1, 0, 1, 0][..], &body].concat();
    let record = decode_onto(base, &file).expect("a record");
    assert_eq!(record.name, "kept");
    assert_eq!(record.document(Document::Quota), b"base");
    assert_eq!(record.created, Timestamp::from_unix(10, 0).expect("a valid time"));
}

#[test]
fn a_key_nobody_knows_is_skipped_and_the_last_of_a_key_wins() {
    let mut body = msgp::append_map_header(Vec::new(), 4);
    body = msgp::append_string(body, "Name");
    body = msgp::append_string(body, "first");
    body = msgp::append_string(body, "Future");
    body = msgp::append_map_header(body, 1);
    body = msgp::append_string(body, "inner");
    body = msgp::append_bool(body, true);
    body = msgp::append_string(body, "Name");
    body = msgp::append_string(body, "second");
    body = msgp::append_string(body, "LockEnabled");
    body = msgp::append_bool(body, true);
    let record = decode(&[&[1, 0, 1, 0][..], &body].concat()).expect("a record");
    assert_eq!(record.name, "second");
    assert!(record.legacy_lock);
}

#[test]
fn bytes_after_the_document_are_not_read() {
    let mut file = encode(&full_record(), CorsKeys::Written);
    file.extend_from_slice(&[0xff, 0xff]);
    assert_eq!(decode(&file).expect("a record"), full_record());
}
