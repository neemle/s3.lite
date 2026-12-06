//! GetObjectAttributes: the actions a request is authorized for, how the stored part sizes relate to the uploaded bytes,
//! and how a stored part becomes the part the answer reports.
use super::*;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use http::Method;
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::S3;
use std::sync::Arc;

fn part(number: usize, size: i64, actual_size: i64, checksums: Option<HashMap<String, String>>) -> ObjectPartInfo {
    ObjectPartInfo {
        e_tag: format!("etag-{number}"),
        number,
        size,
        actual_size,
        checksums,
        ..Default::default()
    }
}

fn stored(user_defined: &[(&str, &str)], parts: Vec<ObjectPartInfo>) -> ObjectInfo {
    let mut oi = ObjectInfo {
        parts,
        ..Default::default()
    };
    for (name, value) in user_defined {
        oi.user_defined.insert((*name).to_string(), (*value).to_string());
    }
    oi
}

const VERSION: &str = "2bcbecb7-b4ca-4df3-adbf-a268db2311b8";

fn request(
    input: GetObjectAttributesInput,
    object: Option<ObjectInfo>,
    access: ScriptPolicy,
) -> (
    S3Request<GetObjectAttributesInput>,
    Arc<ScriptedObjects>,
    Arc<ScriptNotifier>,
) {
    let uri = match &input.version_id {
        Some(version) => format!("/records/archive?attributes&versionId={version}"),
        None => "/records/archive?attributes".to_string(),
    };
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObjectAttributes",
        ("records", "archive"),
        Method::GET,
        &uri,
        headers(&[]),
        input,
        ScriptedObjects {
            object,
            ..Default::default()
        },
        access,
        ScriptMetadata {
            versioning: Some(Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    (request, objects, notifier)
}

fn attributes(names: &'static str) -> GetObjectAttributesInput {
    GetObjectAttributesInput {
        bucket: "records".into(),
        key: "archive".into(),
        object_attributes: vec![ObjectAttributes::from_static(names)],
        ..Default::default()
    }
}

#[tokio::test]
async fn an_attributes_request_requires_its_own_permission_before_reading_metadata() {
    let (request, objects, notifier) = request(
        attributes("ETag"),
        Some(ObjectInfo {
            e_tag: "5d41402abc4b2a76b9719d911017c592".into(),
            ..Default::default()
        }),
        ScriptPolicy {
            only: Some(vec![policy::GET_OBJECT_ACTION]),
            ..Default::default()
        },
    );

    let error = Adapter.get_object_attributes(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn attributes_honor_an_etag_match_before_announcing_the_read() {
    use crate::ctx::Prepared;

    let object = ObjectInfo {
        e_tag: "5d41402abc4b2a76b9719d911017c592".into(),
        mod_time: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..Default::default()
    };
    let (mut request, objects, notifier) = request(attributes("ETag"), Some(object), ScriptPolicy::default());
    request.headers = headers(&[("if-match", "\"098f6bcd4621d373cade4e832627b4f6\"")]);
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).headers = request.headers.clone();

    let error = Adapter.get_object_attributes(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::PreconditionFailed);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn attributes_return_the_selected_version_and_a_page_of_sparse_parts() {
    let input = GetObjectAttributesInput {
        max_parts: Some(1),
        part_number_marker: Some(1),
        version_id: Some(VERSION.into()),
        ..attributes("ETag, ObjectParts, ObjectSize, StorageClass, Checksum")
    };
    let object = ObjectInfo {
        version_id: VERSION.into(),
        e_tag: "5d41402abc4b2a76b9719d911017c592-3".into(),
        size: 30,
        storage_class: "STANDARD".into(),
        parts: vec![part(1, 10, 10, None), part(3, 11, 11, None), part(7, 9, 9, None)],
        ..Default::default()
    };
    let (request, objects, notifier) = request(input, Some(object), ScriptPolicy::default());

    let output = Adapter.get_object_attributes(request).await.unwrap().output;

    assert_eq!(output.version_id.as_deref(), Some(VERSION));
    assert_eq!(output.e_tag.unwrap().value(), "5d41402abc4b2a76b9719d911017c592-3");
    assert_eq!(output.storage_class.unwrap().as_str(), "STANDARD");
    assert_eq!(output.object_size, Some(30));
    assert!(output.checksum.is_none());
    let page = output.object_parts.unwrap();
    assert_eq!(page.is_truncated, Some(true));
    assert_eq!(page.part_number_marker, Some(1));
    assert_eq!(page.next_part_number_marker, Some(3));
    assert_eq!(page.total_parts_count, Some(3));
    let parts = page.parts.unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!((parts[0].part_number, parts[0].size), (Some(3), Some(11)));
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_ACCESSED_ATTRIBUTES)]
    );
}

#[tokio::test]
async fn invalid_attribute_names_and_part_paging_are_rejected_before_storage() {
    let invalid_limit = GetObjectAttributesInput {
        max_parts: Some(-1),
        ..attributes("ObjectParts")
    };
    let invalid_marker = GetObjectAttributesInput {
        part_number_marker: Some(-1),
        ..attributes("ObjectParts")
    };
    let no_attributes = GetObjectAttributesInput {
        object_attributes: Vec::new(),
        ..attributes("ETag")
    };
    for (input, code) in [
        (invalid_limit, ERR_INVALID_MAX_PARTS),
        (invalid_marker, ERR_INVALID_PART_NUMBER_MARKER),
        (no_attributes, ERR_INVALID_ATTRIBUTE_NAME),
        (attributes("ETag, ContentType"), ERR_INVALID_ATTRIBUTE_NAME),
    ] {
        let (request, objects, _) = request(input, None, ScriptPolicy::default());

        assert_eq!(
            get_object_attributes(request).await.unwrap_err().code(),
            from_code(code).code()
        );
        assert!(objects.asked().is_empty());
    }
}

#[tokio::test]
async fn attributes_reject_an_invalid_version_before_looking_up_the_object() {
    let input = GetObjectAttributesInput {
        version_id: Some("yesterday".into()),
        ..attributes("ETag")
    };
    let (request, objects, notifier) = request(input, None, ScriptPolicy::default());

    let error = Adapter.get_object_attributes(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InvalidArgument);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn attributes_require_the_customer_key_and_report_plaintext_part_sizes() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use crate::ctx::Prepared;
    use md5::{Digest, Md5};
    use s3lite_services::cmd::{AppState, ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};

    let customer_key = [27; 32];
    let config = AppState::new();
    let first_size = 5 << 20;
    let last_size = 45;
    let sealed_size = |size| ObjectInfo { size, ..Default::default() }.encrypted_size();
    let first_sealed = sealed_size(first_size);
    let last_sealed = sealed_size(last_size);
    let mut object = ObjectInfo {
        bucket: "records".into(), name: "archive".into(), size: first_sealed + last_sealed,
        parts: vec![part(1, first_sealed, 0, None), part(2, last_sealed, 0, None)],
        ..Default::default()
    };
    let key = new_encrypt_metadata_with(
        config.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC), key_id: "", key: &customer_key,
            bucket: "records", object: "archive", crypto_ctx: Default::default(),
        },
        &mut object.user_defined,
    ).await.unwrap();
    object.user_defined.insert(crypto::META_MULTIPART.into(), String::new());
    object.e_tag = hex::encode(key.seal_e_tag(&Md5::digest(b"private archive")));
    let (without_key, objects, notifier) = request(attributes("ObjectParts"), Some(object.clone()), ScriptPolicy::default());

    let error = Adapter.get_object_attributes(without_key).await.unwrap_err();

    let expected = from_code(s3lite_types::reloc::api_errors::ERR_SSE_ENCRYPTED_OBJECT);
    assert_eq!(error.code(), expected.code());
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());

    let request_headers = headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &STANDARD.encode(customer_key)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &STANDARD.encode(Md5::digest(customer_key))),
    ]);
    for corrupt_part in [false, true] {
        let mut stored = object.clone();
        if corrupt_part {
            // The last part cannot describe a sealed stream if its stored size omits the authentication overhead.
            stored.parts[1].size = 1;
        }
        let (mut with_key, objects, notifier) = request(attributes("ObjectParts"), Some(stored), ScriptPolicy::default());
        with_key.headers = request_headers.clone();
        let prepared = with_key.extensions.get_mut::<Prepared>().unwrap();
        let head = Arc::make_mut(&mut prepared.head);
        head.secure = true;
        head.headers = request_headers.clone();

        let response = Adapter.get_object_attributes(with_key).await;

        assert_eq!(objects.asked(), ["get_object_info records archive"]);
        if corrupt_part {
            assert_eq!(response.unwrap_err().code().as_str(), "XS3liteObjectTampered");
            assert!(notifier.calls.lock().is_empty());
        } else {
            let parts = response.unwrap().output.object_parts.unwrap().parts.unwrap();
            assert_eq!(parts.iter().map(|part| part.size).collect::<Vec<_>>(), [Some(first_size), Some(last_size)]);
            assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_ACCESSED_ATTRIBUTES)]);
        }
    }
}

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
