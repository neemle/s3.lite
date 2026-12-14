//! The metadata of delete markers, the prefix of internal keys at the xl.meta boundary, the decrypter port and the pool of
//! metadata buffers.
use s3lite_types::cmd::VERSION_PURGE_STATUS_KEY;
use s3lite_types::cmd::{MetaDecrypter, NoDecrypter};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::XlMetaV1Object;
use s3lite_types::cmd::{META_DATA_READ_DEFAULT, meta_data_pool_get, meta_data_pool_put};
use s3lite_types::cmd::rekey_metadata;
use s3lite_types::reloc::erasure::{X_SRV_DATA_MOV, X_SRV_HEALING};
use crate::stored_constants::{TIER_FVID, TIER_FV_MARKER, TIER_SKIP_FVID};
use s3lite_types::reloc::replication::target_reset_header;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::xl_meta_fixtures_tests::{MARKER_VERSION, key, marker};
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn text(metadata: &HashMap<String, Vec<u8>>, name: &str) -> Option<String> {
    metadata.get(name).map(|value| String::from_utf8_lossy(value).to_string())
}

fn marker_with_metadata(entries: &[(String, &str)]) -> FileInfo {
    FileInfo { metadata: entries.iter().map(|(name, value)| (name.clone(), value.to_string())).collect(), ..marker(MARKER_VERSION, 1_000) }
}

/// A delete marker with no stored metadata and a typed replication state.
fn state_only_marker() -> FileInfo {
    let mut state_only = marker(MARKER_VERSION, 1_000);
    state_only.replication_state.replica_status = s3lite_bucket_rules::internal::bucket::replication::REPLICA.clone();
    state_only.replication_state.replica_time_stamp = Timestamp::from_secs_nanos(8_000, 500_000_000);
    state_only.replication_state.replication_status_internal = "arn=PENDING;".to_string();
    state_only.replication_state.replication_time_stamp = Timestamp::from_secs_nanos(7_000, 0);
    state_only.replication_state.version_purge_status_internal = "arn=PENDING;".to_string();
    state_only.replication_state.reset_statuses_map = HashMap::from([
        ("arn1".to_string(), "reset-1".to_string()),
        (target_reset_header("arn2"), "reset-2".to_string()),
    ]);
    state_only
}

#[test]
fn the_keys_of_a_map_are_rewritten_to_the_prefix_asked_for() {
    let mut metadata = HashMap::from([
        ("x-older-internal-actual-size".to_string(), "1".to_string()),
        ("X-Older-Internal-Compression".to_string(), "2".to_string()),
        (key("replication-status"), "3".to_string()),
        ("content-type".to_string(), "4".to_string()),
    ]);
    rekey_metadata(&mut metadata, MetaPrefix::S3lite);
    let mut names: Vec<_> = metadata.keys().cloned().collect();
    names.sort();
    assert_eq!(names, ["X-S3lite-Internal-Compression", "content-type", "x-s3lite-internal-actual-size", "x-s3lite-internal-replication-status"]);
    rekey_metadata(&mut metadata, upstream());
    assert!(metadata.contains_key("x-older-internal-actual-size") && metadata.contains_key("X-Older-Internal-Compression"));
    assert_eq!(metadata["content-type"], "4");
    let before = metadata.clone();
    rekey_metadata(&mut metadata, upstream());
    assert_eq!(metadata, before, "nothing changes when the prefix is the one asked for");
}

struct Opens;

impl MetaDecrypter for Opens {
    fn decrypt_object_meta(&self, _object_info: &ObjectInfo, _ssec_key: &[u8], _base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Ok(input)
    }
}

#[test]
fn a_decrypter_opens_metadata_unless_it_says_it_cannot() {
    assert!(Opens.decrypts(), "the default decrypter can open");
    assert_eq!(Opens.decrypt_object_meta(&ObjectInfo::default(), &[], "key", vec![1, 2]).unwrap(), [1, 2]);
    assert!(!NoDecrypter.decrypts());
}

#[test]
fn the_pool_keeps_the_metadata_buffers_of_a_useful_size_only() {
    meta_data_pool_put(Vec::with_capacity(8));
    meta_data_pool_put(Vec::with_capacity(META_DATA_READ_DEFAULT * 8));
    meta_data_pool_put(Vec::with_capacity(META_DATA_READ_DEFAULT));
    for _ in 0..20 {
        let buffer = meta_data_pool_get();
        assert!(buffer.is_empty());
        assert!(buffer.capacity() >= META_DATA_READ_DEFAULT && buffer.capacity() < META_DATA_READ_DEFAULT * 4, "{}", buffer.capacity());
    }
}

/// The prefix of the vendor name of an older server (any name that is not the default one).
fn upstream() -> MetaPrefix {
    MetaPrefix::upstream_of(&s3lite_kernel::domain::kernel::vendor::Vendor::new("older").expect("a vendor name"))
}
