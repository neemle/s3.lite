//! The MessagePack codec of the lock table records (the `get locks` peer call carries a lock map): what is written reads
//! back, unknown members are skipped, and every cut of the stream is an error.
use s3lite_service_core::cmd::{
    LocalLockMap, LockRequesterInfo, LockStats, local_lock_map_marshal_msg,
    local_lock_map_unmarshal_msg,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_time::Timestamp;

fn holder(name: &str, uid: &str, writer: bool) -> LockRequesterInfo {
    LockRequesterInfo {
        name: name.to_string(),
        writer,
        uid: uid.to_string(),
        timestamp: 1_700_000_000_000_000_000,
        time_last_refresh: 1_700_000_000_000_000_007,
        source: "[cmd/test.go:12:test()]".to_string(),
        group: true,
        owner: "node-1".to_string(),
        quorum: 3,
    }
}

fn assert_same(left: &LockRequesterInfo, right: &LockRequesterInfo) {
    assert_eq!(serde_json::to_value(left).unwrap(), serde_json::to_value(right).unwrap());
}

#[test]
fn a_lock_record_reads_back_what_was_written() {
    let record = holder("bucket/object", "uid-1", true);
    let bytes = record.marshal_msg(Vec::new()).unwrap();
    let mut read = LockRequesterInfo::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty(), "the whole record is consumed");
    assert_same(&record, &read);
}

#[test]
fn a_lock_record_is_appended_after_what_the_buffer_holds() {
    let bytes = holder("a", "u", false).marshal_msg(vec![0xc0]).unwrap();
    assert_eq!(bytes[0], 0xc0);
    let mut read = LockRequesterInfo::default();
    assert!(read.unmarshal_msg(&bytes[1..]).unwrap().is_empty());
    assert!(!read.writer);
}

#[test]
fn every_cut_of_a_lock_record_is_an_error() {
    let bytes = holder("bucket/object", "uid-1", true).marshal_msg(Vec::new()).unwrap();
    for length in 0..bytes.len() {
        assert!(LockRequesterInfo::default().unmarshal_msg(&bytes[..length]).is_err(), "cut at {length} of {}", bytes.len());
    }
}

#[test]
fn a_member_of_a_lock_record_with_the_wrong_type_is_an_error() {
    // {"Name": 5}: a number where a string belongs
    assert!(LockRequesterInfo::default().unmarshal_msg(&[0x81, 0xa4, b'N', b'a', b'm', b'e', 0x05]).is_err());
}

#[test]
fn unknown_members_of_a_lock_record_are_skipped() {
    // {"Zz": 5, "Name": "n"}
    let bytes = [0x82, 0xa2, b'Z', b'z', 0x05, 0xa4, b'N', b'a', b'm', b'e', 0xa1, b'n'];
    let mut read = LockRequesterInfo::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.name, "n");
    // {"Zz": <cut>}
    assert!(LockRequesterInfo::default().unmarshal_msg(&[0x81, 0xa2, b'Z', b'z']).is_err(), "the value of an unknown member must be skippable");
}

#[test]
fn lock_statistics_read_back_with_and_without_a_cleanup_time() {
    let with_cleanup = LockStats { total: 4, writes: 1, reads: 3, lock_queue: 2, locks_abandoned: 1, last_cleanup: Some(Timestamp::now()) };
    let bytes = with_cleanup.marshal_msg(Vec::new()).unwrap();
    let mut read = LockStats::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((read.total, read.writes, read.reads, read.lock_queue, read.locks_abandoned), (4, 1, 3, 2, 1));
    assert_eq!(read.last_cleanup, with_cleanup.last_cleanup);

    let without = LockStats { last_cleanup: None, ..with_cleanup };
    let bytes = without.marshal_msg(Vec::new()).unwrap();
    let mut read = LockStats { last_cleanup: Some(Timestamp::now()), ..Default::default() };
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert!(read.last_cleanup.is_none(), "a nil time clears the field");
}

#[test]
fn every_cut_of_the_lock_statistics_is_an_error() {
    let bytes = LockStats { total: 4, last_cleanup: Some(Timestamp::now()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    for length in 0..bytes.len() {
        assert!(LockStats::default().unmarshal_msg(&bytes[..length]).is_err(), "cut at {length} of {}", bytes.len());
    }
}

#[test]
fn unknown_members_of_the_lock_statistics_are_skipped() {
    // {"Zz": 5, "Total": 9}
    let bytes = [0x82, 0xa2, b'Z', b'z', 0x05, 0xa5, b'T', b'o', b't', b'a', b'l', 0x09];
    let mut read = LockStats::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.total, 9);
    assert!(LockStats::default().unmarshal_msg(&[0x81, 0xa2, b'Z', b'z']).is_err());
}

#[test]
fn a_lock_map_reads_back_what_was_written() {
    let mut locks = LocalLockMap::new();
    locks.insert("bucket/a".to_string(), vec![holder("bucket/a", "uid-1", true)]);
    locks.insert("bucket/b".to_string(), vec![holder("bucket/b", "uid-2", false), holder("bucket/b", "uid-3", false)]);
    let bytes = local_lock_map_marshal_msg(&locks, Vec::new()).unwrap();

    let mut read = LocalLockMap::from([("stale".to_string(), Vec::new())]);
    assert!(local_lock_map_unmarshal_msg(&mut read, &bytes).unwrap().is_empty());
    assert_eq!(read.len(), 2, "the map is replaced, not merged");
    assert_eq!(read["bucket/b"].len(), 2);
    assert_same(&read["bucket/a"][0], &locks["bucket/a"][0]);
}

#[test]
fn every_cut_of_a_lock_map_is_an_error() {
    let locks = LocalLockMap::from([("bucket/a".to_string(), vec![holder("bucket/a", "uid-1", true)])]);
    let bytes = local_lock_map_marshal_msg(&locks, Vec::new()).unwrap();
    for length in 0..bytes.len() {
        assert!(local_lock_map_unmarshal_msg(&mut LocalLockMap::new(), &bytes[..length]).is_err(), "cut at {length} of {}", bytes.len());
    }
}

#[test]
fn a_lock_map_that_announces_more_records_than_it_holds_bytes_is_refused_up_front() {
    // {"k": array32 with 1 000 000 records, no bytes}
    let bytes = [0x81, 0xa1, b'k', 0xdd, 0x00, 0x0f, 0x42, 0x40];
    assert!(local_lock_map_unmarshal_msg(&mut LocalLockMap::new(), &bytes).is_err());
}

#[test]
fn a_member_of_the_lock_statistics_with_the_wrong_type_is_an_error() {
    // {"Total": "x"}
    assert!(LockStats::default().unmarshal_msg(&[0x81, 0xa5, b'T', b'o', b't', b'a', b'l', 0xa1, b'x']).is_err());
}
