//! The options a replica is written with, built from the metadata of the version it copies, and the small types of the
//! replication of deletes and of multipart uploads.
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_types::reloc::{api_errors::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, replication::*, reserved::*, usage::*, usage_cache::*};
use s3lite_iam::*;
use s3lite_replication::*;
use s3lite_site_repl::*;
use s3lite_pools::*;
use s3lite_services::cmd::*;
use s3lite_services::internal::crypto;
use s3lite_services::internal::hash;
use s3lite_services::internal::http as xhttp;
use s3lite_ctx::Ctx;
use std::collections::HashMap;

fn config() -> HostPorts<'static> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.host_ports()
}

fn version_with(user_defined: &[(&str, &str)]) -> ObjectInfo {
    ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), user_defined: user_defined.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }
}

async fn options_of(version: &ObjectInfo) -> (s3lite_services::s3_client::PutObjectOptions, bool) {
    put_replication_opts(config(), &Ctx::background(), "", version).await.expect("the options")
}

/// A version with the checksum of the algorithm `algorithm` stored the way the object layer stores it, with the flags of `kind`.
fn checksummed(algorithm: hash::ChecksumType, kind: hash::ChecksumType, parts: i64) -> ObjectInfo {
    let mut checksum = hash::new_checksum_from_data(algorithm, b"object data").unwrap();
    checksum.type_ = kind;
    checksum.want_parts = parts;
    ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), checksum: checksum.append_to(Vec::new(), None), ..Default::default() }
}

#[tokio::test]
async fn a_compressed_version_that_the_client_encrypted_is_refused_and_one_that_is_not_compressed_keeps_its_sealed_checksum() {
    let compressed = version_with(&[(crypto::META_SEALED_KEY_SSEC, "sealed"), (&format!("{RESERVED_METADATA_PREFIX}compression"), "klauspost/compress/s2")]);
    let error = put_replication_opts(config(), &Ctx::background(), "", &compressed).await.expect_err("refused");
    assert!(error.to_string().contains("compressed SSE-C object is not supported"), "{error}");

    let version = ObjectInfo { checksum: vec![1, 2, 3, 4], ..version_with(&[(crypto::META_SEALED_KEY_SSEC, "sealed")]) };
    let (options, multipart) = options_of(&version).await;
    assert!(!multipart);
    assert_eq!(options.user_metadata.get(REPLICATION_SSEC_CHECKSUM_HEADER.get()).map(String::as_str), Some("AQIDBA=="), "the checksum travels sealed");
}

#[tokio::test]
async fn the_checksum_of_a_version_decides_whether_it_is_written_as_a_multipart_upload() {
    let full = checksummed(hash::CHECKSUM_CRC32_C, hash::CHECKSUM_CRC32_C | hash::CHECKSUM_FULL_OBJECT | hash::CHECKSUM_MULTIPART, 3);
    let (options, multipart) = options_of(&full).await;
    assert!(multipart, "a multipart upload goes as one");
    assert!(options.user_metadata.contains_key(&hash::CHECKSUM_CRC32_C.key()));

    let single = checksummed(hash::CHECKSUM_CRC32_C, hash::CHECKSUM_CRC32_C | hash::CHECKSUM_FULL_OBJECT, 0);
    let (options, multipart) = options_of(&single).await;
    assert!(!multipart, "a checksum of the whole object is the cheaper put");
    assert!(options.user_metadata.contains_key(&hash::CHECKSUM_CRC32_C.key()));

    let composite = checksummed(hash::CHECKSUM_SHA256, hash::CHECKSUM_SHA256 | hash::CHECKSUM_MULTIPART, 2);
    assert!(options_of(&composite).await.1, "a composite checksum needs the parts");
}

#[tokio::test]
async fn the_headers_the_retention_and_the_encryption_of_a_version_go_to_its_replica() {
    let version = version_with(&[
        ("Content-Language", "en"),
        ("Cache-Control", "no-cache"),
        ("Content-Disposition", "inline"),
        (xhttp::AMZ_OBJECT_LOCK_MODE, "COMPLIANCE"),
        (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2090-01-02T03:04:05.000Z"),
        (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"),
    ]);
    let (options, _) = options_of(&version).await;
    assert_eq!((options.content_language.as_str(), options.cache_control.as_str(), options.content_disposition.as_str()), ("en", "no-cache", "inline"));
    assert_eq!(options.mode.0, "COMPLIANCE");
    assert_eq!(options.legal_hold.0, "ON");
    assert!(options.server_side_encryption.is_none());

    let sealed_by_the_server = version_with(&[(crypto::META_SEALED_KEY_S3, "sealed")]);
    assert!(options_of(&sealed_by_the_server).await.0.server_side_encryption.is_some(), "an object encrypted by the server is replicated as such");
    let sealed_by_kms = version_with(&[(crypto::META_SEALED_KEY_KMS, "sealed")]);
    assert!(options_of(&sealed_by_kms).await.0.server_side_encryption.is_some());
}

#[test]
fn the_replication_status_is_left_out_of_a_copy_of_the_metadata_and_a_failed_delete_is_kept_by_its_marker() {
    let plain = HashMap::from([("a".to_string(), "b".to_string())]);
    assert!(matches!(filter_replication_status_metadata(&plain), std::borrow::Cow::Borrowed(_)), "metadata without the status is not copied");
    let with_status = HashMap::from([("a".to_string(), "b".to_string()), (xhttp::AMZ_BUCKET_REPLICATION_STATUS.to_string(), "PENDING".to_string())]);
    let filtered = filter_replication_status_metadata(&with_status);
    assert_eq!(filtered.len(), 1);
    assert!(!filtered.contains_key(xhttp::AMZ_BUCKET_REPLICATION_STATUS));

    let deletion = DeletedObjectReplicationInfo { bucket: "bucket".to_string(), retry_count: 2, ..Default::default() };
    let task: &dyn ReplicationWorkerOperation = &deletion;
    assert_eq!(task.to_mrf_entry().retry_count, 2);
    assert_eq!(task.to_mrf_entry().bucket, "bucket");
    assert!(task.as_any().downcast_ref::<DeletedObjectReplicationInfo>().is_some());
}

#[test]
fn the_part_of_an_upload_reads_nothing_when_it_has_no_bytes_left_or_is_given_no_room() {
    use std::io::Read;
    let mut source = tokio::io::BufReader::new(std::io::Cursor::new(b"abcdef".to_vec()));
    let mut part = PartReader::new(&mut source, 0);
    let mut buffer = [0u8; 4];
    assert_eq!(part.read(&mut buffer).unwrap(), 0, "no bytes left");
    let mut part = PartReader::new(&mut source, 3);
    assert_eq!(part.read(&mut []).unwrap(), 0, "no room");
}

#[tokio::test]
async fn tags_that_are_no_tags_are_left_out_and_a_recorded_retention_time_is_sent_without_a_retention() {
    let mut tagged = version_with(&[]);
    tagged.user_tags = "key=1&key=2".to_string();
    assert!(options_of(&tagged).await.0.user_tags.is_empty(), "two tags of one key are no tags");

    let recorded = version_with(&[(&format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}"), "2024-01-02T03:04:05.000000006Z")]);
    let (options, _) = options_of(&recorded).await;
    assert_eq!(options.internal.retention_timestamp.timestamp_subsec_nanos(), 6, "the ordering time of the removal is sent");

    // a checksum of the whole object of a version that no parts built is the cheaper put whatever the parts say
    let single = ObjectInfo { e_tag: "0123456789abcdef0123456789abcdef".to_string(), ..checksummed(hash::CHECKSUM_CRC32_C, hash::CHECKSUM_CRC32_C | hash::CHECKSUM_FULL_OBJECT | hash::CHECKSUM_MULTIPART, 3) };
    assert!(!options_of(&single).await.1);
}
