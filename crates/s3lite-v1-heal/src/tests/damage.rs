//! A damaged record is refused with what the original says, and keeps what was read before the damage.

use super::support::{busy, single, tracker_of};
use crate::V1HealRecords;
use s3lite_msgp as msgp;
use s3lite_ports::cmd::HealingTracker;
use s3lite_ports::ports::heal::HealRecords;
use s3lite_stored_model::{HealProgress, HealRecordError, StoredInstant};

/// What this crate says to `record`: the verdict and the progress left behind.
fn ours(record: &[u8]) -> (Result<(), HealRecordError>, HealProgress) {
    let mut progress = HealProgress::default();
    let verdict = V1HealRecords.decode_progress(record, &mut progress);
    (verdict, progress)
}

/// What the original says to `record`: the verdict as text and the progress left behind.
fn original(record: &[u8]) -> (Result<(), String>, HealProgress) {
    let mut tracker = HealingTracker::default();
    let verdict = tracker
        .unmarshal_msg(record)
        .map(|_| ())
        .map_err(|refused| refused.to_string());
    (verdict, tracker.progress())
}

fn assert_alike(record: &[u8], why: &str) {
    let (verdict, progress) = ours(record);
    let (original_verdict, original_progress) = original(record);
    assert_eq!(
        verdict.map_err(|refused| refused.to_string()),
        original_verdict,
        "{why}"
    );
    assert_eq!(progress, original_progress, "{why}");
}

fn bad_time(nanos: u32) -> Vec<u8> {
    let mut value = vec![0xc7, 12, 5];
    value.extend_from_slice(&0_i64.to_be_bytes());
    value.extend_from_slice(&nanos.to_be_bytes());
    value
}

#[test]
fn a_record_cut_short_anywhere_is_refused_as_the_original_refuses_it() {
    let record = V1HealRecords.encode_progress(&busy());
    for length in 0..record.len() {
        assert_alike(&record[..length], &format!("cut at {length}"));
    }
}

#[test]
fn a_record_that_is_no_map_is_refused_as_the_original_refuses_it() {
    let cases: [&[u8]; 6] = [&[], &[0xc1], &[0x01], &[0xa3, b'a', b'b', b'c'], &[0x91, 0x01], &[0xc0]];
    for garbage in cases {
        assert!(
            matches!(ours(garbage).0, Err(HealRecordError::Unreadable(_))),
            "{garbage:?}"
        );
        assert_alike(garbage, &format!("{garbage:?}"));
    }
}

#[test]
fn a_member_of_the_wrong_kind_is_refused_as_the_original_refuses_it() {
    let text = msgp::append_string(Vec::new(), "two");
    let number = msgp::append_int(Vec::new(), 2);
    let flag = msgp::append_bool(Vec::new(), true);
    let names: [u8; 2] = [0x91, 0x05];
    let record = V1HealRecords.encode_progress(&busy());
    let (members, mut rest) = msgp::read_map_header_bytes(&record).unwrap();
    for _ in 0..members {
        let (key, after_key) = msgp::read_map_key_zc(rest).unwrap();
        let name = msgp::unsafe_string(key).to_string();
        for wrong in [text.as_slice(), number.as_slice(), flag.as_slice(), names.as_slice()] {
            assert_alike(&single(&name, wrong), &name);
        }
        rest = msgp::skip(after_key).unwrap();
    }
}

#[test]
fn a_member_that_is_wrong_names_itself_and_leaves_the_earlier_ones() {
    let mut record = msgp::append_map_header(Vec::new(), 2);
    record = msgp::append_string(msgp::append_string(record, "Bucket"), "photos");
    record = msgp::append_string(msgp::append_string(record, "DiskIndex"), "two");
    let (verdict, progress) = ours(&record);
    assert!(verdict.unwrap_err().to_string().contains("DiskIndex"));
    assert_eq!(progress.bucket, "photos");
}

#[test]
fn a_time_that_is_no_time_is_refused_as_the_original_refuses_it() {
    let record = single("Started", &bad_time(u32::MAX));
    assert_alike(&record, "nanoseconds out of range");
    assert!(ours(&record).0.is_err());
}

#[test]
fn a_progress_with_a_time_that_is_no_time_does_not_become_a_tracker() {
    let instant = StoredInstant {
        seconds: 0,
        nanos: u32::MAX,
    };
    let mut tracker = tracker_of(&busy());
    let late = HealProgress {
        last_update: instant,
        ..busy()
    };
    assert_eq!(
        tracker.restore_progress(late),
        Err(HealRecordError::InvalidInstant(instant))
    );
    let early = HealProgress {
        started: instant,
        ..HealProgress::default()
    };
    assert_eq!(
        tracker.restore_progress(early),
        Err(HealRecordError::InvalidInstant(instant))
    );
    assert_eq!(tracker.progress(), busy());
}
