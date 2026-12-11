use super::*;

#[tokio::test]
async fn a_missing_key_is_disclosed_only_to_a_caller_that_can_list_the_bucket() {
    for (access, expected) in [
        (ScriptPolicy::default(), s3s::S3ErrorCode::NoSuchKey),
        (
            ScriptPolicy {
                only: Some(vec![policy::GET_OBJECT_ATTRIBUTES_ACTION, policy::GET_OBJECT_ACTION]),
                ..Default::default()
            },
            s3s::S3ErrorCode::AccessDenied,
        ),
    ] {
        let (request, objects, notifier) = request(attributes("ETag"), None, access);

        assert_eq!(get_object_attributes(request).await.unwrap_err().code(), &expected);
        assert_eq!(objects.asked(), ["get_object_info records archive"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn an_authorized_attribute_read_reports_quorum_failure_without_list_permission() {
    use s3lite_types::cmd::InsufficientReadQuorum;
    use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_READ;

    let (request, objects, notifier) = request(
        attributes("ETag"),
        None,
        ScriptPolicy {
            only: Some(vec![policy::GET_OBJECT_ATTRIBUTES_ACTION, policy::GET_OBJECT_ACTION]),
            ..Default::default()
        },
    );
    *objects.object_info_error.lock() = Some(InsufficientReadQuorum::default().into());

    let error = Adapter.get_object_attributes(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_SLOW_DOWN_READ).code());
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn object_attributes_report_the_composite_digest_and_each_visible_part_checksum() {
    use s3lite_services::internal::hash;

    let header = hash::CHECKSUM_SHA256;
    const MIN_PART: usize = 5 << 20;
    let first = hash::new_checksum_from_data(header, &vec![b'a'; MIN_PART]).unwrap();
    let second = hash::new_checksum_from_data(header, b"part two").unwrap();
    let part_digests = [first.raw.clone(), second.raw.clone()].concat();
    let composite_type = header | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
    let mut composite = hash::new_checksum_from_data(composite_type, &part_digests).unwrap();
    let object = ObjectInfo {
        parts: vec![part(1, MIN_PART as i64, MIN_PART as i64, None), part(2, 8, 8, None)],
        checksum: composite.append_to(Vec::new(), Some(&part_digests)),
        size: (MIN_PART + 8) as i64,
        ..Default::default()
    };
    let input = GetObjectAttributesInput {
        part_number_marker: Some(1),
        ..attributes("Checksum, ObjectParts")
    };
    let (request, objects, _) = request(input, Some(object), ScriptPolicy::default());

    let output = Adapter.get_object_attributes(request).await.unwrap().output;

    let checksum = output.checksum.unwrap();
    assert_eq!(checksum.checksum_sha256.as_deref(), Some(composite.encoded.as_str()));
    assert_eq!(checksum.checksum_type.unwrap().as_str(), "COMPOSITE");
    assert!(checksum.checksum_crc32.is_none());
    let page = output.object_parts.unwrap();
    assert_eq!(page.is_truncated, Some(false));
    assert_eq!(page.next_part_number_marker, None);
    let parts = page.parts.unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].part_number, Some(2));
    assert_eq!(parts[0].checksum_sha256.as_deref(), Some(second.encoded.as_str()));
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
}

#[tokio::test]
async fn multipart_attributes_use_original_sizes_for_compressed_parts() {
    const FIRST_PART: i64 = 5 << 20;
    const LAST_PART: i64 = 1024;
    let actual = FIRST_PART + LAST_PART;
    let object = ObjectInfo {
        parts: vec![part(1, 32 << 10, FIRST_PART, None), part(2, 256, LAST_PART, None)],
        user_defined: HashMap::from([
            (
                format!("{RESERVED_METADATA_PREFIX}compression"),
                s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2.into(),
            ),
            (format!("{RESERVED_METADATA_PREFIX}actual-size"), actual.to_string()),
        ]),
        size: (32 << 10) + 256,
        ..Default::default()
    };
    let (request, _, _) = request(
        attributes("ObjectParts, ObjectSize"),
        Some(object),
        ScriptPolicy::default(),
    );

    let output = Adapter.get_object_attributes(request).await.unwrap().output;

    assert_eq!(output.object_size, Some(actual));
    let parts = output.object_parts.unwrap().parts.unwrap();
    assert_eq!(
        parts.iter().map(|part| part.size).collect::<Vec<_>>(),
        [Some(FIRST_PART), Some(LAST_PART)]
    );
}

#[tokio::test]
async fn compressed_part_metadata_can_carry_an_unknown_original_length() {
    use s3lite_types::cmd::{NoDecrypter, new_file_info};

    const STORED: i64 = 256;
    const ORIGINAL: i64 = 1024;
    let mut file = new_file_info("archive", 2, 1);
    file.erasure.index = 1;
    file.size = STORED;
    file.parts = vec![part(1, STORED, -1, None)];
    file.metadata = HashMap::from([
        (format!("{RESERVED_METADATA_PREFIX}compression"), s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2.into()),
        (format!("{RESERVED_METADATA_PREFIX}actual-size"), ORIGINAL.to_string()),
    ]);
    assert!(file.is_valid());
    let object = file.to_object_info(&NoDecrypter, "records", "archive", false);
    let (request, _, _) = request(attributes("ObjectParts, ObjectSize"), Some(object), ScriptPolicy::default());

    let output = Adapter.get_object_attributes(request).await.unwrap().output;

    assert_eq!(output.object_size, Some(ORIGINAL));
    assert_eq!(output.object_parts.unwrap().parts.unwrap()[0].size, Some(STORED));
}

#[test]
fn a_request_for_the_current_object_needs_the_attribute_and_the_read_action() {
    assert_eq!(
        actions_for(""),
        [policy::GET_OBJECT_ATTRIBUTES_ACTION, policy::GET_OBJECT_ACTION]
    );
}

#[test]
fn a_request_that_names_a_version_needs_the_versioned_pair_of_actions() {
    assert_eq!(
        actions_for("v-9"),
        [
            policy::GET_OBJECT_VERSION_ATTRIBUTES_ACTION,
            policy::GET_OBJECT_VERSION_ACTION
        ]
    );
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
    assert!(
        sizes.compressed,
        "the stored size is the compressed one, so the answer must use the actual size"
    );
    assert!(!sizes.encrypted_parts);
}

#[test]
fn a_part_of_an_encrypted_multipart_object_is_a_stream_of_its_own() {
    let sizes = PartSizes::of(&stored(
        &[(crypto::META_SEALED_KEY_S3, "sealed"), (crypto::META_MULTIPART, "")],
        vec![part(1, 128, 100, None), part(2, 128, 100, None)],
    ));
    assert!(
        sizes.encrypted_parts,
        "each part was encrypted as its own stream, so its stored size carries its own padding"
    );
    assert!(!sizes.compressed);
}

#[test]
fn the_single_part_of_an_encrypted_object_is_a_stream_of_its_own() {
    let sizes = PartSizes::of(&stored(
        &[(crypto::META_SEALED_KEY_S3, "sealed")],
        vec![part(1, 128, 100, None)],
    ));
    assert!(
        sizes.encrypted_parts,
        "one part means one object, and one object is one encrypted stream"
    );
}

#[test]
fn a_legacy_encrypted_object_split_by_the_writer_keeps_its_stored_sizes() {
    let sizes = PartSizes::of(&stored(
        &[(crypto::META_SEALED_KEY_S3, "sealed")],
        vec![part(1, 128, 100, None), part(2, 128, 100, None)],
    ));
    assert!(
        !sizes.encrypted_parts,
        "without the multipart marker the parts are fragments of one stream: only the last carries the padding"
    );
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
    assert_eq!(
        entry.size,
        Some(500),
        "the answer reports the uploaded length, not the stored one"
    );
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
