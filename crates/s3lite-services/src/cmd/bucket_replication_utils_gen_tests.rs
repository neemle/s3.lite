//! The msgp codecs of the failed objects and of the resync targets: what goes to the drives and comes back from them.
use super::*;
use s3lite_time::Timestamp;

fn at(seconds: i64) -> Timestamp {
    Timestamp(chrono::DateTime::from_timestamp(seconds, 0).unwrap())
}

fn entry(bucket: &str, object: &str, retry_count: i32) -> MRFReplicateEntry {
    MRFReplicateEntry { bucket: bucket.to_string(), object: object.to_string(), retry_count, ..Default::default() }
}

fn resync_target(arn: &str, status: &str) -> ResyncTarget {
    ResyncTarget {
        arn: arn.to_string(),
        reset_id: "reset-1".to_string(),
        start_time: at(1_700_000_000),
        end_time: at(1_700_000_100),
        resync_status: status.to_string(),
        replicated_size: 1024,
        failed_size: 7,
        failed_count: 2,
        replicated_count: 11,
        bucket: "bucket".to_string(),
        object: "dir/object".to_string(),
    }
}

#[test]
fn a_failed_object_goes_to_the_drives_as_a_map_of_its_bucket_object_and_retry_count() {
    let original = entry("bucket", "dir/object", 2);
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    let mut expected = vec![0x83, 0xa1, b'b', 0xa6];
    expected.extend_from_slice(b"bucket");
    expected.extend_from_slice(&[0xa1, b'o', 0xaa]);
    expected.extend_from_slice(b"dir/object");
    expected.extend_from_slice(&[0xa2, b'r', b'c', 0x02]);
    assert_eq!(bytes, expected);

    let mut read = MRFReplicateEntry::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((read.bucket.as_str(), read.object.as_str(), read.retry_count), ("bucket", "dir/object", 2));
    assert!(read.version_id.is_empty() && read.sz == 0, "the version and the size are not stored: the map key and the queue know them");
}

#[test]
fn the_codec_appends_to_what_is_given_and_skips_the_fields_it_does_not_know() {
    let marshaled = entry("b", "o", 0).marshal_msg(b"head".to_vec()).unwrap();
    assert!(marshaled.starts_with(b"head"));

    // {"zz": [1, 2], "o": "kept", "rc": 3}
    let mut bytes = vec![0x83, 0xa2, b'z', b'z', 0x92, 0x01, 0x02, 0xa1, b'o', 0xa4];
    bytes.extend_from_slice(b"kept");
    bytes.extend_from_slice(&[0xa2, b'r', b'c', 0x03]);
    bytes.extend_from_slice(b"tail");
    let mut read = MRFReplicateEntry::default();
    assert_eq!(read.unmarshal_msg(&bytes).unwrap(), b"tail");
    assert_eq!((read.bucket.as_str(), read.object.as_str(), read.retry_count), ("", "kept", 3));
}

#[test]
fn a_failed_object_that_is_cut_short_or_of_another_type_is_refused() {
    let bytes = entry("bucket", "object", 1).marshal_msg(Vec::new()).unwrap();
    for length in [0, 1, 4, bytes.len() - 1] {
        assert!(MRFReplicateEntry::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} bytes");
    }
    // {"b": 5}: a number where the bucket name is
    let wrong = [0x81, 0xa1, b'b', 0x05];
    assert!(MRFReplicateEntry::default().unmarshal_msg(&wrong).is_err());
    // {"rc": "x"}: a string where the count is
    let wrong = [0x81, 0xa2, b'r', b'c', 0xa1, b'x'];
    assert!(MRFReplicateEntry::default().unmarshal_msg(&wrong).is_err());
    assert!(MRFReplicateEntry::default().unmarshal_msg(&[0x01]).is_err(), "not a map");
}

#[test]
fn the_failed_objects_of_a_node_come_back_with_their_version_keys() {
    let mut original = MRFReplicateEntries { version: MRF_META_VERSION, ..Default::default() };
    original.entries.insert("00000000-0000-4000-8000-000000000001".to_string(), entry("one", "a", 0));
    original.entries.insert("00000000-0000-4000-8000-000000000002".to_string(), entry("two", "dir/b", 3));
    let bytes = original.marshal_msg(Vec::new()).unwrap();

    let mut read = MRFReplicateEntries::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.version, MRF_META_VERSION);
    assert_eq!(read.entries.len(), 2);
    let second = &read.entries["00000000-0000-4000-8000-000000000002"];
    assert_eq!((second.bucket.as_str(), second.object.as_str(), second.retry_count), ("two", "dir/b", 3));
    assert_eq!(read.entries["00000000-0000-4000-8000-000000000001"].object, "a");

    let empty = MRFReplicateEntries::default().marshal_msg(Vec::new()).unwrap();
    let mut read = MRFReplicateEntries { version: 9, ..Default::default() };
    read.entries.insert("stale".to_string(), entry("x", "y", 1));
    read.unmarshal_msg(&empty).unwrap();
    assert_eq!(read.version, 0);
    assert!(read.entries.is_empty(), "the stale entry is replaced by what the file says");

    assert!(MRFReplicateEntries::default().unmarshal_msg(&bytes[..bytes.len() - 3]).is_err());
}

#[test]
fn a_resync_target_keeps_every_counter_and_the_last_object_through_the_codec() {
    let original = resync_target("arn:replication::1:bucket", "Completed");
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    assert_eq!(bytes[0], 0x80 | 11, "eleven fields");

    let mut read = ResyncTarget::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((read.arn.as_str(), read.reset_id.as_str(), read.resync_status.as_str()), ("arn:replication::1:bucket", "reset-1", "Completed"));
    assert_eq!((read.replicated_size, read.failed_size, read.failed_count, read.replicated_count), (1024, 7, 2, 11));
    assert_eq!((read.bucket.as_str(), read.object.as_str()), ("bucket", "dir/object"));
    assert_eq!(read.start_time.timestamp(), 1_700_000_000);
    assert_eq!(read.end_time.timestamp(), 1_700_000_100);

    assert!(ResyncTarget::default().unmarshal_msg(&bytes[..bytes.len() - 5]).is_err());
    // {"StartTime": 1}: a number where a time is
    assert!(ResyncTarget::default().unmarshal_msg(&[0x81, 0xa9, b'S', b't', b'a', b'r', b't', b'T', b'i', b'm', b'e', 0x01]).is_err());
}

#[test]
fn the_targets_of_a_resync_keep_their_order_through_the_codec() {
    let original = ResyncTargetsInfo { targets: vec![resync_target("arn-1", "Started"), resync_target("arn-2", "Failed")] };
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    let mut read = ResyncTargetsInfo::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    let names: Vec<(&str, &str)> = read.targets.iter().map(|target| (target.arn.as_str(), target.resync_status.as_str())).collect();
    assert_eq!(names, vec![("arn-1", "Started"), ("arn-2", "Failed")]);

    let none = ResyncTargetsInfo::default().marshal_msg(Vec::new()).unwrap();
    let mut read = ResyncTargetsInfo { targets: vec![resync_target("stale", "")] };
    read.unmarshal_msg(&none).unwrap();
    assert!(read.targets.is_empty());
    assert!(ResyncTargetsInfo::default().unmarshal_msg(&bytes[..bytes.len() - 2]).is_err());
}
