use crate::cmd::storage_datatypes::{
CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use crate::cmd::storage_errors::StorageError;
use crate::reloc::erasure::{
BLAKE2B512, BitrotAlgorithm, DEFAULT_BITROT_ALGORITHM, HIGHWAY_HASH256, HIGHWAY_HASH256_S,
HealthResult, HealthResultESHealth, SHA256, VERSION_PURGE_STATUS_KEY,
bitrot_algorithm_from_string, bitrot_shard_file_size, conv_part_err_to_int, hash_order,
multipart_marker_time, multipart_upload_time, new_bitrot_verifier,
parse_internal_replication_state,
};
use s3lite_bucket_rules::internal::bucket::replication as status;
use std::collections::HashMap;

#[test]
fn the_distribution_of_a_key_is_a_rotation_of_one_to_cardinality() {
    assert!(hash_order("object", 0).is_empty());
    assert!(hash_order("object", -3).is_empty());
    for cardinality in [1usize, 4, 16] {
        let order = hash_order("bucket/object", cardinality as i64);
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (1..=cardinality).collect::<Vec<_>>());
        for pair in order.windows(2) {
            assert_eq!(pair[1], pair[0] % cardinality + 1, "consecutive drives follow each other");
        }
    }
    assert_eq!(hash_order("same", 8), hash_order("same", 8));
}

#[test]
fn a_health_result_lists_the_sets() {
    let mut result = HealthResult::default();
    assert_eq!(result.string(), "");
    result.es_health = vec![
        HealthResultESHealth { pool_id: 0, set_id: 1, healthy: true, ..Default::default() },
        HealthResultESHealth { pool_id: 2, set_id: 3, healthy: false, ..Default::default() },
    ];
    // the separator follows every set but the first (as the reference does): the sets run together
    assert_eq!(result.string(), "(Pool: 0 Set: 1 Healthy: true)(Pool: 2 Set: 3 Healthy: false) | ");
}

const UPLOAD: &str = "9f1c6e0e-3b52-4f4e-8c57-0a0f6b0d2b11";

#[test]
fn a_multipart_upload_id_carries_its_creation_time() {
    let id = format!("{UPLOAD}x1700000000123456789");
    assert_eq!(multipart_upload_time(&id).unwrap().unix_nanos(), 1_700_000_000_123_456_789);
    for malformed in [
        UPLOAD.to_string(),
        format!("{UPLOAD}y1700000000123456789"),
        format!("not-a-uuid-not-a-uuid-not-a-uuid-xx{}", "x1"),
        format!("{UPLOAD}x0"),
        format!("{UPLOAD}x-5"),
        format!("{UPLOAD}x0123"),
        format!("{UPLOAD}xabc"),
        format!("{}\u{e9}x1700000000123456789", &UPLOAD[..35]),
    ] {
        assert!(multipart_upload_time(&malformed).is_none(), "{malformed:?}");
    }
}

#[test]
fn a_continuation_marker_wraps_the_upload_id_in_url_safe_base64() {
    use base64::Engine;
    let marker = |text: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text);
    let id = format!("{UPLOAD}x1700000000123456789");
    assert_eq!(multipart_marker_time(&marker(&format!("object.{id}"))).unwrap().unix_nanos(), 1_700_000_000_123_456_789);
    assert!(multipart_marker_time(&marker("no dot here")).is_none());
    assert!(multipart_marker_time(&marker("object.garbage")).is_none());
    assert!(multipart_marker_time("***").is_none());
}

#[test]
fn the_internal_replication_state_is_read_from_the_reserved_metadata() {
    let prefix = crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
    let map: HashMap<String, String> = [
        (format!("{prefix}replica-status"), "REPLICA".to_string()),
        (format!("{prefix}replica-timestamp"), "2024-01-02T03:04:05Z".to_string()),
        (format!("{prefix}replication-status"), "arn:one=COMPLETED;arn:two=PENDING;".to_string()),
        (VERSION_PURGE_STATUS_KEY.to_string(), "arn:one=COMPLETE;".to_string()),
        (format!("{prefix}replication-reset-arn:one"), "reset-id;2024-01-01".to_string()),
        ("x-amz-meta-other".to_string(), "ignored".to_string()),
    ]
    .into_iter()
    .collect();
    let state = parse_internal_replication_state(&map);
    assert_eq!(state.replica_status.0, "REPLICA");
    assert!(!state.replica_time_stamp.is_zero());
    assert_eq!(state.replication_status_internal, "arn:one=COMPLETED;arn:two=PENDING;");
    assert_eq!(state.targets.len(), 2);
    assert_eq!(state.version_purge_status_internal, "arn:one=COMPLETE;");
    assert_eq!(state.purge_targets.len(), 1);
    assert_eq!(state.reset_statuses_map.len(), 1);

    let replication_time = HashMap::from([(format!("{prefix}replication-timestamp"), "2024-01-02T03:04:05Z".to_string())]);
    assert!(!parse_internal_replication_state(&replication_time).replication_time_stamp.is_zero());
    assert!(parse_internal_replication_state(&HashMap::new()).replication_status_internal.is_empty());
}

#[test]
fn the_replication_time_of_a_version_is_not_its_replica_time() {
    let prefix = crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
    let stamp = "2024-01-02T03:04:05Z";

    let state = parse_internal_replication_state(&HashMap::from([(format!("{prefix}replication-timestamp"), stamp.to_string())]));
    assert_eq!(state.replication_time_stamp.unix_nanos(), 1_704_164_645_000_000_000, "the replication time is kept in its own field");
    assert!(state.replica_time_stamp.is_zero(), "a version that never received a replica mark has no replica time");

    let state = parse_internal_replication_state(&HashMap::from([(format!("{prefix}replica-timestamp"), stamp.to_string())]));
    assert_eq!(state.replica_time_stamp.unix_nanos(), 1_704_164_645_000_000_000, "the replica time is kept in its own field");
    assert!(state.replication_time_stamp.is_zero(), "a replica mark alone is no replication activity");

    // The two times decide the overall status of the object: when the replication time lands in the replica field,
    // the replica time is newer than the (never set) replication time and a completed replication is reported with
    // the empty replica status instead of COMPLETED.
    let state = parse_internal_replication_state(&HashMap::from([
        (format!("{prefix}replication-status"), "arn:one=COMPLETED;".to_string()),
        (format!("{prefix}replication-timestamp"), stamp.to_string()),
    ]));
    assert_eq!(state.targets.len(), 1);
    assert_eq!(state.composite_replication_status(), *status::COMPLETED, "a completed replication keeps the COMPLETED overall status");
}

#[test]
fn the_bitrot_algorithms_hash_name_and_size_their_shards() {
    let mut sha = SHA256.new();
    sha.write_from(b"abc").unwrap();
    assert_eq!(hex::encode(sha.sum(&[])), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!((sha.size(), sha.block_size()), (32, 64));
    sha.reset();
    assert_eq!(hex::encode(sha.sum(&[])), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha.sum(b"prefix").len(), 6 + 32, "the sum is appended to what is given");

    assert_eq!((BLAKE2B512.new().size(), BLAKE2B512.new().block_size()), (64, 128));
}

#[test]
fn the_highway_hashes_are_deterministic_and_stream() {
    for algorithm in [HIGHWAY_HASH256, HIGHWAY_HASH256_S] {
        let mut hash = algorithm.new();
        std::io::Write::write_all(&mut hash, b"shard bytes").unwrap();
        std::io::Write::flush(&mut hash).unwrap();
        let sum = hash.sum(&[]);
        assert_eq!((sum.len(), hash.size(), hash.block_size()), (32, 32, 32));
        let mut again = algorithm.new();
        again.write_from(b"shard bytes").unwrap();
        assert_eq!(again.sum(&[]), sum, "the same bytes give the same sum");
    }
}

#[test]
fn the_bitrot_algorithms_have_names() {
    for (algorithm, name) in [(SHA256, "sha256"), (BLAKE2B512, "blake2b"), (HIGHWAY_HASH256, "highwayhash256"), (HIGHWAY_HASH256_S, "highwayhash256S")] {
        assert!(algorithm.available());
        assert_eq!(algorithm.string(), name);
        assert_eq!(format!("{algorithm}"), name);
        assert_eq!(bitrot_algorithm_from_string(name), algorithm);
    }
    assert_eq!(bitrot_algorithm_from_string("md5"), BitrotAlgorithm::default());
    assert!(!BitrotAlgorithm(99).available());
    assert_eq!(DEFAULT_BITROT_ALGORITHM, HIGHWAY_HASH256_S);
    assert_eq!(new_bitrot_verifier(SHA256, vec![1, 2]).sum, vec![1, 2]);
}

#[test]
fn only_the_streaming_algorithm_stores_a_hash_per_shard() {
    assert_eq!(bitrot_shard_file_size(100, 10, SHA256), 100);
    assert_eq!(bitrot_shard_file_size(100, 10, HIGHWAY_HASH256_S), 100 + 10 * 32);
    assert_eq!(bitrot_shard_file_size(101, 10, HIGHWAY_HASH256_S), 101 + 11 * 32);
    assert_eq!(bitrot_shard_file_size(0, 10, HIGHWAY_HASH256_S), 0);
}

#[test]
fn a_failed_part_check_is_told_to_the_caller_as_a_number() {
    assert_eq!(conv_part_err_to_int(None), CHECK_PART_SUCCESS);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileNotFound.into())), CHECK_PART_FILE_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileVersionNotFound.into())), CHECK_PART_FILE_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::FileCorrupt.into())), CHECK_PART_FILE_CORRUPT);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::VolumeNotFound.into())), CHECK_PART_VOLUME_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&StorageError::DiskNotFound.into())), CHECK_PART_DISK_NOT_FOUND);
    assert_eq!(conv_part_err_to_int(Some(&anyhow::anyhow!("other"))), CHECK_PART_UNKNOWN);
    assert_eq!(conv_part_err_to_int(Some(&anyhow::Error::new(StorageError::FileCorrupt).context("wrapped"))), CHECK_PART_FILE_CORRUPT);
}
