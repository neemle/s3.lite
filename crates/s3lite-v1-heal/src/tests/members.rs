//! Members are found by name, in any order and any number of times; unknown ones are passed over.

use super::support::{busy, single};
use crate::V1HealRecords;
use s3lite_msgp as msgp;
use s3lite_ports::ports::heal::HealRecords;
use s3lite_stored_model::{HealProgress, StoredInstant};

fn read(record: &[u8]) -> HealProgress {
    let mut progress = HealProgress::default();
    V1HealRecords.decode_progress(record, &mut progress).unwrap();
    progress
}

#[test]
fn an_empty_record_is_a_progress_with_nothing_done() {
    assert_eq!(read(&msgp::append_map_header(Vec::new(), 0)), HealProgress::default());
}

#[test]
fn every_member_is_found_by_its_name_alone() {
    let wanted = busy();
    let record = V1HealRecords.encode_progress(&wanted);
    // the members of the record, one by one, each in a record of its own
    let mut rest = &record[..];
    let (members, after_header) = msgp::read_map_header_bytes(rest).unwrap();
    rest = after_header;
    let mut seen = HealProgress::default();
    for _ in 0..members {
        let (key, after_key) = msgp::read_map_key_zc(rest).unwrap();
        let after_value = msgp::skip(after_key).unwrap();
        let value = &after_key[..after_key.len() - after_value.len()];
        let name = msgp::unsafe_string(key);
        let mut alone = HealProgress::default();
        V1HealRecords.decode_progress(&single(name, value), &mut alone).unwrap();
        assert_ne!(alone, HealProgress::default(), "{name}");
        V1HealRecords.decode_progress(&single(name, value), &mut seen).unwrap();
        rest = after_value;
    }
    assert_eq!(seen, wanted);
}

#[test]
fn members_the_record_does_not_have_keep_what_the_reader_holds() {
    let mut progress = HealProgress {
        bucket: "kept".to_string(),
        ..HealProgress::default()
    };
    let record = single("Object", &msgp::append_string(Vec::new(), "read"));
    V1HealRecords.decode_progress(&record, &mut progress).unwrap();
    assert_eq!((progress.bucket.as_str(), progress.object.as_str()), ("kept", "read"));
}

#[test]
fn a_member_that_occurs_twice_is_read_as_the_last_one() {
    let mut record = msgp::append_map_header(Vec::new(), 2);
    for value in ["first", "second"] {
        record = msgp::append_string(msgp::append_string(record, "Bucket"), value);
    }
    assert_eq!(read(&record).bucket, "second");
}

#[test]
fn members_nobody_knows_are_passed_over_whatever_they_hold() {
    let nested = [0x82, 0xa1, b'a', 0x91, 0x01, 0xa1, b'b', 0xc0];
    let mut record = msgp::append_map_header(Vec::new(), 3);
    record = msgp::append_string(record, "Future");
    record.extend_from_slice(&nested);
    record = msgp::append_string(msgp::append_string(record, "Bucket"), "photos");
    record = msgp::append_string(record, "id");
    record = msgp::append_int(record, 1);
    let progress = read(&record);
    assert_eq!(
        progress,
        HealProgress {
            bucket: "photos".to_string(),
            ..HealProgress::default()
        }
    );
}

#[test]
fn a_key_that_is_not_text_names_no_member() {
    let mut record = msgp::append_map_header(Vec::new(), 1);
    record.extend_from_slice(&[0xa2, 0xff, 0xfe]);
    record = msgp::append_int(record, 7);
    assert_eq!(read(&record), HealProgress::default());
}

#[test]
fn a_time_is_read_to_the_nanosecond() {
    let mut value = vec![0xc7, 12, 5];
    value.extend_from_slice(&(-5_i64).to_be_bytes());
    value.extend_from_slice(&6_u32.to_be_bytes());
    let started = read(&single("Started", &value)).started;
    assert_eq!(started, StoredInstant { seconds: -5, nanos: 6 });
}

#[test]
fn a_number_is_read_from_every_width_the_writer_may_use() {
    let cases: [(&[u8], u64); 4] = [
        (&[0x07], 7),
        (&[0xcc, 0xff], 255),
        (&[0xcd, 1, 0], 256),
        (&[0xce, 0, 1, 0, 0], 65_536),
    ];
    for (value, wanted) in cases {
        assert_eq!(read(&single("ItemsHealed", value)).items_healed, wanted);
    }
    assert_eq!(read(&single("SetIndex", &[0xff])).set_index, -1);
    assert_eq!(read(&single("SetIndex", &[0xd1, 0xff, 0x00])).set_index, -256);
}
