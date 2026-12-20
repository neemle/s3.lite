//! The bucket metadata file the V1 codec writes and reads is the one the earlier generated codec writes and reads: the same
//! bytes for every metadata, the same verdict and the same values for every file, whole or damaged.
use super::*;
use crate::bucket_meta_types::bucket_metadata_parse_targets::without_cors_keys;
use crate::bucket_meta_types::constants::{BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION};
use s3lite_msgp as msgp;
use s3lite_v1_bucket::{CorsKeys, encode};

fn at(seconds: i64, nanos: u32) -> Timestamp {
    Timestamp::from_unix(seconds, nanos).unwrap()
}

fn samples() -> Vec<BucketMetadata> {
    let full = BucketMetadata {
        name: "reports".into(),
        created: at(1_700_000_000, 123),
        lock_enabled: true,
        policy_config_json: b"policy".to_vec(),
        notification_config_xml: b"notification".to_vec(),
        lifecycle_config_xml: b"lifecycle".to_vec(),
        object_lock_config_xml: b"object lock".to_vec(),
        versioning_config_xml: b"versioning".to_vec(),
        encryption_config_xml: b"encryption".to_vec(),
        tagging_config_xml: b"tagging".to_vec(),
        quota_config_json: b"quota".to_vec(),
        replication_config_xml: b"replication".to_vec(),
        bucket_targets_config_json: b"targets".to_vec(),
        bucket_targets_config_meta_json: b"targets meta".to_vec(),
        cors_config_xml: b"cors".to_vec(),
        policy_config_updated_at: at(1_700_000_001, 1),
        object_lock_config_updated_at: at(1_700_000_002, 2),
        encryption_config_updated_at: at(1_700_000_003, 3),
        tagging_config_updated_at: at(1_700_000_004, 4),
        quota_config_updated_at: at(1_700_000_005, 5),
        replication_config_updated_at: at(1_700_000_006, 6),
        versioning_config_updated_at: at(1_700_000_007, 7),
        lifecycle_config_updated_at: at(1_700_000_008, 8),
        notification_config_updated_at: at(1_700_000_009, 9),
        bucket_targets_config_updated_at: at(1_700_000_010, 10),
        bucket_targets_config_meta_updated_at: at(1_700_000_011, 11),
        cors_config_updated_at: at(1_700_000_012, 12),
        ..Default::default()
    };
    let removed_cors = BucketMetadata { name: "cors".into(), cors_config_updated_at: at(5, 0), ..Default::default() };
    vec![BucketMetadata::default(), BucketMetadata { name: "plain".into(), ..Default::default() }, removed_cors, full]
}

fn header() -> Vec<u8> {
    [BUCKET_METADATA_FORMAT.to_le_bytes(), BUCKET_METADATA_VERSION.to_le_bytes()].concat()
}

/// The decode of the earlier generated codec, with the checks of the header it did in front of it.
fn earlier_decode(metadata: &mut BucketMetadata, data: &[u8]) -> Result<()> {
    if data.len() <= 4 {
        return Err(anyhow::anyhow!("loadBucketMetadata: no data"));
    }
    let format = u16::from_le_bytes([data[0], data[1]]);
    if format != BUCKET_METADATA_FORMAT {
        return Err(anyhow::anyhow!("loadBucketMetadata: unknown format: {format}"));
    }
    let version = u16::from_le_bytes([data[2], data[3]]);
    if version != BUCKET_METADATA_VERSION {
        return Err(anyhow::anyhow!("loadBucketMetadata: unknown version: {version}"));
    }
    msgp::decode_guard("BucketMetadata", || metadata.unmarshal_msg(&data[4..]).map(|_| ()))
}

fn assert_same_verdict(base: &BucketMetadata, data: &[u8], what: &str) {
    let mut earlier = base.clone();
    let mut current = base.clone();
    let earlier_result = earlier_decode(&mut earlier, data);
    let current_result = current.decode_file(data);
    match (earlier_result, current_result) {
        (Ok(()), Ok(())) => assert_eq!(earlier.record(), current.record(), "{what}"),
        (Err(earlier_error), Err(current_error)) => {
            assert_eq!(earlier_error.to_string(), current_error.to_string(), "{what}");
            assert_eq!(current.record(), base.record(), "{what}: a refused file changed the metadata");
        }
        (earlier_result, current_result) => panic!("{what}: earlier {earlier_result:?}, current {current_result:?}"),
    }
}

#[test]
fn the_files_written_are_the_files_of_the_earlier_codec() {
    for metadata in samples() {
        let earlier = metadata.encode_msg(header());
        assert_eq!(encode(&metadata.record(), CorsKeys::Written), earlier, "{}", metadata.name);
        let earlier_left = [header(), without_cors_keys(&metadata.encode_msg(Vec::new())).unwrap()].concat();
        assert_eq!(encode(&metadata.record(), CorsKeys::Left), earlier_left, "{}", metadata.name);
    }
}

#[test]
fn every_file_of_the_earlier_codec_reads_the_same() {
    let prior = BucketMetadata { name: "prior".into(), policy_config_json: b"prior policy".to_vec(), ..Default::default() };
    for metadata in samples() {
        let file = metadata.encode_msg(header());
        assert_same_verdict(&prior, &file, &metadata.name);
        assert_same_verdict(&BucketMetadata::default(), &file, &metadata.name);
    }
}

#[test]
fn damaged_files_get_the_verdict_of_the_earlier_codec() {
    let prior = BucketMetadata { name: "prior".into(), ..Default::default() };
    for metadata in samples() {
        let file = metadata.encode_msg(header());
        for length in 0..file.len() {
            assert_same_verdict(&prior, &file[..length], &format!("{} cut at {length}", metadata.name));
        }
        for position in 0..file.len() {
            for byte in [0x00, 0xc0, 0xc1, 0xff] {
                let mut damaged = file.clone();
                damaged[position] = byte;
                assert_same_verdict(&prior, &damaged, &format!("{} byte {position} set to {byte:#x}", metadata.name));
            }
        }
    }
}

#[test]
fn the_cors_keys_are_left_out_on_a_volume_of_another_server_until_a_cors_was_kept() {
    let plain = BucketMetadata::default();
    let with_document = BucketMetadata { cors_config_xml: b"cors".to_vec(), ..Default::default() };
    let with_removal = BucketMetadata { cors_config_updated_at: at(5, 0), ..Default::default() };
    assert_eq!(plain.cors_keys(true), CorsKeys::Written);
    assert_eq!(plain.cors_keys(false), CorsKeys::Left);
    assert_eq!(with_document.cors_keys(false), CorsKeys::Written);
    assert_eq!(with_removal.cors_keys(false), CorsKeys::Written);
}
