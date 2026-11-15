//! Contract tests of the type stems that moved into this crate in W3 phase 2, through the public API only: the range
//! header parser, the setup type names, the digest helpers, the typed error texts that travel between nodes, the
//! endpoint parser, the usage-info JSON shape and the restore attempt marker.
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_types::reloc::xl_consts::nullVersionID;

#[test]
fn range_headers_parse_into_start_end_and_suffix_forms() {
    let r = parseRequestRangeSpec("bytes=0-9").unwrap();
    assert_eq!((r.IsSuffixLength, r.Start, r.End), (false, 0, 9));
    let r = parseRequestRangeSpec("bytes=5-").unwrap();
    assert_eq!((r.IsSuffixLength, r.Start, r.End), (false, 5, -1));
    let r = parseRequestRangeSpec("bytes=-3").unwrap();
    assert_eq!((r.IsSuffixLength, r.Start, r.End), (true, -3, -1));
}

#[test]
fn range_headers_reject_malformed_and_inverted_ranges() {
    assert!(parseRequestRangeSpec("0-9").unwrap_err().to_string().contains("does not start with"));
    assert_eq!(parseRequestRangeSpec("bytes=9-0").unwrap_err().to_string(), "Invalid range");
    assert_eq!(parseRequestRangeSpec("bytes=-0").unwrap_err().to_string(), "Invalid range");
    assert!(parseRequestRangeSpec("bytes=a-b").is_err());
}

#[test]
fn setup_types_print_the_server_mode_strings() {
    assert_eq!(SetupType::FSSetupType.String(), "mode-server-fs");
    assert_eq!(SetupType::ErasureSDSetupType.String(), "mode-server-xl-single");
    assert_eq!(SetupType::ErasureSetupType.String(), "mode-server-xl");
    assert_eq!(SetupType::DistErasureSetupType.String(), "mode-server-distributed-xl");
    assert_eq!(SetupType::DistErasureSetupType.to_string(), globalSrvModeDistErasure);
    assert_eq!(SetupType::UnknownSetupType.String(), "unknown");
}

#[test]
fn digest_helpers_return_the_known_empty_input_digests() {
    assert_eq!(getSHA256Hash(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(getMD5Hash(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(getMD5Hash(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
}

#[test]
fn erasure_and_request_errors_keep_their_wire_texts() {
    assert_eq!(ErasureError::ReadQuorum.to_string(), "Read failed. Insufficient number of drives online");
    assert_eq!(ErasureError::WriteQuorum.to_string(), "Write failed. Insufficient number of drives online");
    assert_eq!(StorageError::FileNotFound.to_string(), "file not found");
    assert_eq!(StorageError::VolumeNotFound.to_string(), "volume not found");
    assert_eq!(StorageError::FileCorrupt.to_string(), "file is corrupted");
}

#[test]
fn endpoints_parse_paths_and_urls() {
    let p = NewEndpoint("/tmp/disk1").unwrap();
    assert_eq!(p.Type(), PathEndpointType);
    assert!(p.IsLocal);
    assert_eq!(p.String(), "/tmp/disk1");

    let u = NewEndpoint("https://node-7:9000/data/d1").unwrap();
    assert_eq!(u.Type(), URLEndpointType);
    assert!(u.HTTPS());
    assert_eq!(u.String(), "https://node-7:9000/data/d1");
    assert_eq!(u.GridHost(), "https://node-7:9000", "the grid host is the scheme and authority of the endpoint");
}

#[test]
fn endpoints_reject_empty_arguments_and_unsupported_schemes() {
    assert!(NewEndpoint("").is_err());
    assert!(NewEndpoint("/").is_err());
    // A URL without a host is not a URL endpoint: it is taken as a local path, as in the Go parser.
    assert_eq!(NewEndpoint("http:///path").unwrap().Type(), PathEndpointType);
    assert!(NewEndpoint("ftp://host/path").is_err());
}

#[test]
fn set_sizes_follow_the_erasure_set_table() {
    for ok in [2u64, 4, 8, 16] {
        assert!(isValidSetSize(ok), "{ok}");
    }
    for bad in [0u64, 1, 17, 18] {
        assert!(!isValidSetSize(bad), "{bad}");
    }
    assert_eq!(getDivisibleSize(&[64, 32, 16]), 16);
}

#[test]
fn bucket_usage_replication_maps_serialize_as_null_when_empty() {
    let json = serde_json::to_value(BucketUsageInfo::default()).unwrap();
    assert_eq!(json["objectsReplicationInfo"], serde_json::Value::Null, "an empty map is null, never {{}}, like Go");
    let back: BucketUsageInfo = serde_json::from_value(serde_json::json!({ "objectsReplicationInfo": null })).unwrap();
    assert!(back.ReplicationInfo.is_empty());
}

#[test]
fn restore_attempt_targets_only_the_version_it_was_made_for() {
    let mut oi = ObjectInfo::default();
    oi.VersionID = "v1".into();
    oi.ETag = "etag".into();
    oi.Size = 7;
    oi.TransitionedObject.Status = s3lite_bucket_rules::internal::bucket::lifecycle::TransitionComplete.to_string();
    let attempt = newRestoreAttempt(&oi);
    assert_eq!(attempt.VersionID, "v1");
    assert!(attempt.targets(&oi));
    let mut replaced = oi.clone();
    replaced.ETag = "other".into();
    assert!(!attempt.targets(&replaced), "a replacement under the same version id has another ETag");
    assert!(!attempt.owns(&oi), "owns needs the ongoing marker of this attempt");
    oi.RestoreOngoing = true;
    oi.UserDefined.insert(restoreAttemptKey.to_string(), attempt.ID.clone());
    assert!(attempt.owns(&oi));
}

#[test]
fn the_null_version_restores_under_its_explicit_id() {
    assert_eq!(restoreVersionID(""), nullVersionID);
    assert_eq!(restoreVersionID("abc"), "abc");
}
