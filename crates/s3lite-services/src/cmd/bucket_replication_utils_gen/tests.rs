//! The MessagePack form of the replication state saved on the drives: what is written is read back, a field this version does
//! not know is skipped, and bytes that stop early or hold the wrong type are refused.
use super::*;
use s3lite_time::Timestamp;

fn at(nanoseconds: i64) -> Timestamp {
    Timestamp(chrono::DateTime::from_timestamp_nanos(nanoseconds))
}

fn target_status(seed: i64) -> TargetReplicationResyncStatus {
    TargetReplicationResyncStatus {
        start_time: at(1_700_000_000_000_000_000 + seed),
        last_update: at(1_700_000_100_000_000_000 + seed),
        resync_id: format!("resync-{seed}"),
        resync_before_date: at(1_600_000_000_000_000_000 + seed),
        resync_status: ResyncStatusType(3),
        failed_size: 10 + seed,
        failed_count: 2,
        replicated_size: 1 << 40,
        replicated_count: 77,
        bucket: "bucket".to_string(),
        object: format!("object-{seed}"),
        error: None,
    }
}

fn resync_status() -> BucketReplicationResyncStatus {
    BucketReplicationResyncStatus {
        version: 1,
        targets_map: HashMap::from([("arn:one".to_string(), target_status(1)), ("arn:two".to_string(), target_status(2))]),
        id: 9,
        last_update: at(1_700_000_200_000_000_000),
    }
}

fn mrf_entries() -> MRFReplicateEntries {
    let entry = MRFReplicateEntry { bucket: "bucket".to_string(), object: "dir/object".to_string(), retry_count: 4, ..Default::default() };
    MRFReplicateEntries { entries: HashMap::from([("bucket/dir/object".to_string(), entry)]), version: 1 }
}

fn resync_target() -> ResyncTarget {
    ResyncTarget {
        arn: "arn:target".to_string(),
        reset_id: "reset".to_string(),
        start_time: at(1_700_000_000_000_000_000),
        end_time: at(1_700_000_300_000_000_000),
        resync_status: "complete".to_string(),
        replicated_size: 1 << 33,
        failed_size: 5,
        failed_count: 1,
        replicated_count: 12,
        bucket: "bucket".to_string(),
        object: "object".to_string(),
    }
}

fn targets_info() -> ResyncTargetsInfo {
    ResyncTargetsInfo { targets: vec![resync_target()] }
}

/// The bytes of a map with a single key this version does not know and the given fields after it.
fn with_unknown_field(known: &[(&str, i64)]) -> Vec<u8> {
    let mut bytes = msgp::append_map_header(Vec::new(), 1 + known.len() as u32);
    bytes = msgp::append_string(bytes, "unknown-field");
    bytes = msgp::append_map_header(bytes, 0);
    for (name, value) in known {
        bytes = msgp::append_string(bytes, name);
        bytes = msgp::append_int(bytes, *value);
    }
    bytes
}

/// What `marshal` writes is read back by `unmarshal` into the same value, no strict prefix of it is a whole value, and
/// the same bytes with trailing data hand the rest back.
fn check_round_trip<T: Default + std::fmt::Debug>(value: &T, marshal: impl Fn(&T) -> Vec<u8>, unmarshal: impl Fn(&mut T, &[u8]) -> Result<usize>) {
    check_round_trip_described(value, marshal, unmarshal, |value| format!("{value:?}"));
}

fn check_round_trip_described<T: Default>(value: &T, marshal: impl Fn(&T) -> Vec<u8>, unmarshal: impl Fn(&mut T, &[u8]) -> Result<usize>, describe: impl Fn(&T) -> String) {
    let bytes = marshal(value);
    let mut read = T::default();
    assert_eq!(unmarshal(&mut read, &bytes).expect("the written bytes are read back"), 0, "nothing is left over");
    assert_eq!(describe(&read), describe(value));
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[0xc0, 0xc0]);
    assert_eq!(unmarshal(&mut T::default(), &longer).unwrap(), 2, "the bytes after the value are left to the caller");
    for length in 0..bytes.len() {
        assert!(unmarshal(&mut T::default(), &bytes[..length]).is_err(), "{length} of {} bytes are no whole value", bytes.len());
    }
}

#[test]
fn the_resync_status_of_a_bucket_is_written_and_read_back() {
    let describe = |status: &BucketReplicationResyncStatus| format!("{} {} {:?} {:?}", status.version, status.id, status.last_update, status.targets_map.iter().collect::<std::collections::BTreeMap<_, _>>());
    check_round_trip_described(&resync_status(), |value| value.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).map(<[u8]>::len), describe);
    check_round_trip(&BucketReplicationResyncStatus::default(), |value| value.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).map(<[u8]>::len));
}

#[test]
fn the_failed_entries_waiting_for_a_retry_are_written_and_read_back() {
    check_round_trip(&mrf_entries(), |value| value.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).map(<[u8]>::len));
    let entry = mrf_entries().entries.remove("bucket/dir/object").unwrap();
    check_round_trip(&entry, |value| value.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).map(<[u8]>::len));
}

#[test]
fn a_resync_status_type_is_a_number() {
    check_round_trip(&ResyncStatusType(4), |value| value.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).map(<[u8]>::len));
}

#[test]
fn the_resync_targets_of_the_admin_api_are_written_and_read_back() {
    check_round_trip(&resync_target(), |value| value.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).map(<[u8]>::len));
    check_round_trip(&targets_info(), |value| value.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).map(<[u8]>::len));
    check_round_trip(&ResyncTargetsInfo::default(), |value| value.marshal_msg(Vec::new()).unwrap(), |value, bytes| value.unmarshal_msg(bytes).map(<[u8]>::len));
}

#[test]
fn a_field_of_a_newer_version_is_skipped_and_the_known_ones_after_it_are_kept() {
    let bytes = with_unknown_field(&[("v", 5), ("id", 6)]);
    let mut status = BucketReplicationResyncStatus::default();
    status.unmarshal_msg(&bytes).unwrap();
    assert_eq!((status.version, status.id), (5, 6));

    let bytes = with_unknown_field(&[("v", 7)]);
    let mut entries = MRFReplicateEntries::default();
    entries.unmarshal_msg(&bytes).unwrap();
    assert_eq!(entries.version, 7);

    let bytes = with_unknown_field(&[("rc", 3)]);
    let mut entry = MRFReplicateEntry::default();
    entry.unmarshal_msg(&bytes).unwrap();
    assert_eq!(entry.retry_count, 3);

    let bytes = with_unknown_field(&[("ReplicatedCount", 8)]);
    let mut target = ResyncTarget::default();
    target.unmarshal_msg(&bytes).unwrap();
    assert_eq!(target.replicated_count, 8);

    let bytes = with_unknown_field(&[]);
    ResyncTargetsInfo::default().unmarshal_msg(&bytes).unwrap();
    TargetReplicationResyncStatus::default().unmarshal_msg(&bytes).unwrap();
}

#[test]
fn a_field_with_the_wrong_type_is_refused_with_its_name() {
    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes = msgp::append_string(bytes, "v");
    bytes = msgp::append_string(bytes, "one");
    let error = BucketReplicationResyncStatus::default().unmarshal_msg(&bytes).unwrap_err();
    assert!(format!("{error:?}").contains("Version"), "{error:?}");

    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes = msgp::append_string(bytes, "ReplicatedSize");
    bytes = msgp::append_string(bytes, "big");
    assert!(ResyncTarget::default().unmarshal_msg(&bytes).is_err());
    assert!(MRFReplicateEntry::default().unmarshal_msg(&[0xc0]).is_err(), "nil is no map");
    assert!(ResyncStatusType::default().unmarshal_msg(&[0xa0]).is_err(), "a string is no number");
}
