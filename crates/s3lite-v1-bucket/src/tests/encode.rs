use super::full_record;
use crate::{BucketRecord, CorsKeys, Document, encode};
use s3lite_msgp as msgp;

/// The keys of the document of a file, in the order they are written in.
fn keys(file: &[u8]) -> Vec<String> {
    let (count, mut rest) = msgp::read_map_header_bytes(&file[4..]).expect("a map");
    let mut keys = Vec::new();
    for _ in 0..count {
        let (key, after_key) = msgp::read_string_bytes(rest).expect("a key");
        rest = msgp::skip(after_key).expect("a value");
        keys.push(key);
    }
    assert!(rest.is_empty());
    keys
}

#[test]
fn a_file_starts_with_the_format_and_version_and_a_map_of_twenty_seven_keys() {
    let file = encode(&BucketRecord::empty(), CorsKeys::Written);
    assert_eq!(&file[..7], &[1, 0, 1, 0, 0xde, 0, 27]);
    assert_eq!(&file[7..13], &[0xa4, b'N', b'a', b'm', b'e', 0xa0]);
}

#[test]
fn the_keys_are_written_in_the_order_of_the_format() {
    let expected = [
        "Name", "Created", "LockEnabled", "PolicyConfigJSON", "NotificationConfigXML", "LifecycleConfigXML", "ObjectLockConfigXML",
        "VersioningConfigXML", "EncryptionConfigXML", "TaggingConfigXML", "QuotaConfigJSON", "ReplicationConfigXML",
        "BucketTargetsConfigJSON", "BucketTargetsConfigMetaJSON", "CorsConfigXML", "PolicyConfigUpdatedAt", "ObjectLockConfigUpdatedAt",
        "EncryptionConfigUpdatedAt", "TaggingConfigUpdatedAt", "QuotaConfigUpdatedAt", "ReplicationConfigUpdatedAt",
        "VersioningConfigUpdatedAt", "LifecycleConfigUpdatedAt", "NotificationConfigUpdatedAt", "BucketTargetsConfigUpdatedAt",
        "BucketTargetsConfigMetaUpdatedAt", "CorsConfigUpdatedAt",
    ];
    assert_eq!(keys(&encode(&full_record(), CorsKeys::Written)), expected);
}

#[test]
fn the_cors_keys_can_be_left_out_and_nothing_else() {
    let all = keys(&encode(&full_record(), CorsKeys::Written));
    let left = encode(&full_record(), CorsKeys::Left);
    assert_eq!(&left[4..7], &[0xde, 0, 25]);
    let expected: Vec<String> = all.into_iter().filter(|key| key != "CorsConfigXML" && key != "CorsConfigUpdatedAt").collect();
    assert_eq!(keys(&left), expected);
}

#[test]
fn a_document_is_written_as_binary_data() {
    let mut record = BucketRecord::empty();
    record.set_document(Document::Policy, b"{}".to_vec());
    let file = encode(&record, CorsKeys::Written);
    let needle = [&[0xb0][..], b"PolicyConfigJSON", &[0xc4, 2, b'{', b'}']].concat();
    assert!(file.windows(needle.len()).any(|window| window == needle));
}
