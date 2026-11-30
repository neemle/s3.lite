//! GetObjectAttributes: the actions a request is authorized for, how the stored part sizes relate to the uploaded bytes,
//! and how a stored part becomes the part the answer reports.
use super::*;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;

fn part(number: usize, size: i64, actual_size: i64, checksums: Option<HashMap<String, String>>) -> ObjectPartInfo {
    ObjectPartInfo { e_tag: format!("etag-{number}"), number, size, actual_size, checksums, ..Default::default() }
}

fn stored(user_defined: &[(&str, &str)], parts: Vec<ObjectPartInfo>) -> ObjectInfo {
    let mut oi = ObjectInfo { parts, ..Default::default() };
    for (name, value) in user_defined {
        oi.user_defined.insert((*name).to_string(), (*value).to_string());
    }
    oi
}

#[test]
fn a_request_for_the_current_object_needs_the_attribute_and_the_read_action() {
    assert_eq!(actions_for(""), [policy::GET_OBJECT_ATTRIBUTES_ACTION, policy::GET_OBJECT_ACTION]);
}

#[test]
fn a_request_that_names_a_version_needs_the_versioned_pair_of_actions() {
    assert_eq!(actions_for("v-9"), [policy::GET_OBJECT_VERSION_ATTRIBUTES_ACTION, policy::GET_OBJECT_VERSION_ACTION]);
}

#[test]
fn a_plain_multipart_object_reports_the_stored_size_of_every_part() {
    let sizes = PartSizes::of(&stored(&[], vec![part(1, 100, 100, None), part(2, 50, 50, None)]));
    assert!(!sizes.compressed);
    assert!(!sizes.encrypted_parts);
}

#[test]
fn a_compressed_object_is_recognised_by_its_compression_marker() {
    let key = format!("{RESERVED_METADATA_PREFIX}compression");
    let sizes = PartSizes::of(&stored(&[(key.as_str(), "v2")], vec![part(1, 100, 70, None)]));
    assert!(sizes.compressed, "the stored size is the compressed one, so the answer must use the actual size");
    assert!(!sizes.encrypted_parts);
}

#[test]
fn a_part_of_an_encrypted_multipart_object_is_a_stream_of_its_own() {
    let sizes = PartSizes::of(&stored(
        &[(crypto::META_SEALED_KEY_S3, "sealed"), (crypto::META_MULTIPART, "")],
        vec![part(1, 128, 100, None), part(2, 128, 100, None)],
    ));
    assert!(sizes.encrypted_parts, "each part was encrypted as its own stream, so its stored size carries its own padding");
    assert!(!sizes.compressed);
}

#[test]
fn the_single_part_of_an_encrypted_object_is_a_stream_of_its_own() {
    let sizes = PartSizes::of(&stored(&[(crypto::META_SEALED_KEY_S3, "sealed")], vec![part(1, 128, 100, None)]));
    assert!(sizes.encrypted_parts, "one part means one object, and one object is one encrypted stream");
}

#[test]
fn a_legacy_encrypted_object_split_by_the_writer_keeps_its_stored_sizes() {
    let sizes = PartSizes::of(&stored(&[(crypto::META_SEALED_KEY_S3, "sealed")], vec![part(1, 128, 100, None), part(2, 128, 100, None)]));
    assert!(!sizes.encrypted_parts, "without the multipart marker the parts are fragments of one stream: only the last carries the padding");
}

#[test]
fn an_unencrypted_object_never_has_encrypted_parts() {
    let sizes = PartSizes::of(&stored(&[], vec![part(1, 100, 100, None)]));
    assert!(!sizes.encrypted_parts);
}

#[test]
fn a_part_with_its_checksums_reports_each_of_them() {
    let mut sums = HashMap::new();
    for (name, value) in [
        ("CRC32", "c3"),
        ("CRC32C", "c3c"),
        ("CRC64NVME", "c64"),
        ("SHA1", "s1"),
        ("SHA256", "s256"),
    ] {
        sums.insert(name.to_string(), value.to_string());
    }
    let entry = part_entry(&part(3, 512, 512, Some(sums)), 500);
    assert_eq!(entry.part_number, Some(3));
    assert_eq!(entry.size, Some(500), "the answer reports the uploaded length, not the stored one");
    assert_eq!(entry.checksum_crc32.as_deref(), Some("c3"));
    assert_eq!(entry.checksum_crc32c.as_deref(), Some("c3c"));
    assert_eq!(entry.checksum_crc64nvme.as_deref(), Some("c64"));
    assert_eq!(entry.checksum_sha1.as_deref(), Some("s1"));
    assert_eq!(entry.checksum_sha256.as_deref(), Some("s256"));
}

#[test]
fn a_part_whose_checksum_is_empty_is_not_reported() {
    let mut sums = HashMap::new();
    sums.insert("CRC32".to_string(), String::new());
    sums.insert("SHA256".to_string(), "s256".to_string());
    let entry = part_entry(&part(1, 10, 10, Some(sums)), 10);
    assert_eq!(entry.checksum_crc32, None, "a stored empty checksum is no checksum");
    assert_eq!(entry.checksum_sha256.as_deref(), Some("s256"));
}

#[test]
fn a_part_without_a_checksum_map_reports_no_checksum_at_all() {
    let entry = part_entry(&part(7, 10, 10, None), 10);
    assert_eq!(entry.part_number, Some(7));
    assert_eq!(entry.checksum_crc32, None);
    assert_eq!(entry.checksum_crc32c, None);
    assert_eq!(entry.checksum_crc64nvme, None);
    assert_eq!(entry.checksum_sha1, None);
    assert_eq!(entry.checksum_sha256, None);
}
