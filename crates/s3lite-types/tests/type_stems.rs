//! Contract tests of the type stems that moved into this crate in W3 phase 2, through the public API only: the range
//! header parser, the setup type names, the digest helpers, the typed error texts that travel between nodes, the
//! endpoint parser, the usage-info JSON shape and the restore attempt marker.
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo, endpoint, get_divisible_size, parse_request_range_spec};
use s3lite_types::cmd::data_usage_utils::BucketUsageInfo;
use s3lite_types::cmd::endpoint::{EndpointType, new_endpoint};
use s3lite_types::cmd::restore_attempt::{RESTORE_ATTEMPT_KEY, new_restore_attempt, restore_version_id};
use s3lite_types::cmd::setup_type::{GLOBAL_SRV_MODE_DIST_ERASURE, SetupType};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::domain::types::hasher::{get_md5_hash, get_sha256_hash};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

#[test]
fn range_headers_parse_into_start_end_and_suffix_forms() {
    let request_range_spec = parse_request_range_spec("bytes=0-9").unwrap();
    assert_eq!((request_range_spec.is_suffix_length, request_range_spec.start, request_range_spec.end), (false, 0, 9));
    let request_range_spec = parse_request_range_spec("bytes=5-").unwrap();
    assert_eq!((request_range_spec.is_suffix_length, request_range_spec.start, request_range_spec.end), (false, 5, -1));
    let request_range_spec = parse_request_range_spec("bytes=-3").unwrap();
    assert_eq!((request_range_spec.is_suffix_length, request_range_spec.start, request_range_spec.end), (true, -3, -1));
}

#[test]
fn range_headers_reject_malformed_and_inverted_ranges() {
    assert!(parse_request_range_spec("0-9").unwrap_err().to_string().contains("does not start with"));
    assert_eq!(parse_request_range_spec("bytes=9-0").unwrap_err().to_string(), "Invalid range");
    assert_eq!(parse_request_range_spec("bytes=-0").unwrap_err().to_string(), "Invalid range");
    assert!(parse_request_range_spec("bytes=a-b").is_err());
}

#[test]
fn setup_types_print_the_server_mode_strings() {
    assert_eq!(SetupType::FSSetupType.string(), "mode-server-fs");
    assert_eq!(SetupType::ErasureSDSetupType.string(), "mode-server-xl-single");
    assert_eq!(SetupType::ErasureSetupType.string(), "mode-server-xl");
    assert_eq!(SetupType::DistErasureSetupType.string(), "mode-server-distributed-xl");
    assert_eq!(SetupType::DistErasureSetupType.to_string(), GLOBAL_SRV_MODE_DIST_ERASURE);
    assert_eq!(SetupType::UnknownSetupType.string(), "unknown");
}

#[test]
fn digest_helpers_return_the_known_empty_input_digests() {
    assert_eq!(get_sha256_hash(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(get_md5_hash(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(get_md5_hash(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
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
    let endpoint = new_endpoint("/tmp/disk1").unwrap();
    assert_eq!(endpoint.type_(), EndpointType::Path);
    assert!(endpoint.is_local);
    assert_eq!(endpoint.string(), "/tmp/disk1");

    let other_endpoint = new_endpoint("https://node-7:9000/data/d1").unwrap();
    assert_eq!(other_endpoint.type_(), EndpointType::Url);
    assert!(other_endpoint.https());
    assert_eq!(other_endpoint.string(), "https://node-7:9000/data/d1");
    assert_eq!(other_endpoint.grid_host(), "https://node-7:9000", "the grid host is the scheme and authority of the endpoint");
}

#[test]
fn endpoints_reject_empty_arguments_and_unsupported_schemes() {
    assert!(new_endpoint("").is_err());
    assert!(new_endpoint("/").is_err());
    // A URL without a host is not a URL endpoint: it is taken as a local path, as in the Go parser.
    assert_eq!(new_endpoint("http:///path").unwrap().type_(), EndpointType::Path);
    assert!(new_endpoint("ftp://host/path").is_err());
}

#[test]
fn the_divisible_size_is_the_greatest_common_divisor_of_the_pattern_sizes() {
    assert_eq!(get_divisible_size(&[64, 32, 16]), 16);
}

#[test]
fn bucket_usage_replication_maps_serialize_as_null_when_empty() {
    let json = serde_json::to_value(BucketUsageInfo::default()).unwrap();
    assert_eq!(json["objectsReplicationInfo"], serde_json::Value::Null, "an empty map is null, never {{}}, like Go");
    let back: BucketUsageInfo = serde_json::from_value(serde_json::json!({ "objectsReplicationInfo": null })).unwrap();
    assert!(back.replication_info.is_empty());
}

#[test]
fn restore_attempt_targets_only_the_version_it_was_made_for() {
    let mut oi = ObjectInfo::default();
    oi.version_id = "v1".into();
    oi.e_tag = "etag".into();
    oi.size = 7;
    oi.transitioned_object.status = s3lite_bucket_rules::internal::bucket::lifecycle::TRANSITION_COMPLETE.to_string();
    let attempt = new_restore_attempt(&oi);
    assert_eq!(attempt.version_id, "v1");
    assert!(attempt.targets(&oi));
    let mut replaced = oi.clone();
    replaced.e_tag = "other".into();
    assert!(!attempt.targets(&replaced), "a replacement under the same version id has another ETag");
    assert!(!attempt.owns(&oi), "owns needs the ongoing marker of this attempt");
    oi.restore_ongoing = true;
    oi.user_defined.insert(RESTORE_ATTEMPT_KEY.to_string(), attempt.id.clone());
    assert!(attempt.owns(&oi));
}

#[test]
fn the_null_version_restores_under_its_explicit_id() {
    assert_eq!(restore_version_id(""), NULL_VERSION_ID);
    assert_eq!(restore_version_id("abc"), "abc");
}
