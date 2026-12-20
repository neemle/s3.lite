//! The records are the ones the original design writes and reads, byte for byte.

use super::support::{busy, tracker_of};
use crate::V1HealRecords;
use s3lite_ports::ports::heal::HealRecords;
use s3lite_stored_model::{HealProgress, StoredInstant};

fn samples() -> Vec<HealProgress> {
    let nothing = HealProgress::default();
    let epoch = StoredInstant { seconds: 0, nanos: 0 };
    let before_epoch = StoredInstant {
        seconds: -1,
        nanos: 999_999_999,
    };
    let far = StoredInstant {
        seconds: 253_402_300_799,
        nanos: 0,
    };
    let times = HealProgress {
        started: epoch,
        last_update: before_epoch,
        ..HealProgress::default()
    };
    let wide = HealProgress {
        last_update: far,
        pool_index: i64::MIN,
        set_index: i64::MAX,
        ..busy()
    };
    let long = HealProgress {
        object: "x".repeat(70_000),
        queued_buckets: vec![String::new(); 20],
        ..busy()
    };
    vec![nothing, busy(), times, wide, long]
}

#[test]
fn the_record_of_a_progress_is_what_the_original_writes() {
    for progress in samples() {
        let expected = tracker_of(&progress).encode_msg(Vec::new());
        assert_eq!(V1HealRecords.encode_progress(&progress), expected);
    }
}

#[test]
fn a_record_of_the_original_is_read_back_whole() {
    for progress in samples() {
        let record = tracker_of(&progress).encode_msg(Vec::new());
        let mut read = HealProgress::default();
        V1HealRecords.decode_progress(&record, &mut read).unwrap();
        assert_eq!(read, progress);
    }
}

#[test]
fn trailing_bytes_after_the_record_are_not_looked_at() {
    let mut record = V1HealRecords.encode_progress(&busy());
    record.extend_from_slice(&[0xc1, 0xc1]);
    let mut read = HealProgress::default();
    V1HealRecords.decode_progress(&record, &mut read).unwrap();
    assert_eq!(read, busy());
}

#[test]
fn the_original_reads_the_record_written_here() {
    let record = V1HealRecords.encode_progress(&busy());
    let mut tracker = s3lite_ports::cmd::new_healing_tracker();
    assert!(tracker.unmarshal_msg(&record).unwrap().is_empty());
    assert_eq!(tracker.progress(), busy());
}
