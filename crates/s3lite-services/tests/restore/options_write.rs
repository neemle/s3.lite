//! The object options of the calls that write or delete: puts, deletes, copies and completed uploads.
use crate::fixture::BUCKET;
use crate::request::{VERSION, head, head_with, object, ssec_headers, trusted};
use s3lite_ctx::Ctx;
use s3lite_errkit::{find, has};
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_services::cmd::{complete_multipart_opts, copy_dst_opts, copy_src_opts, del_opts, put_opts_from_req};
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::{InvalidArgument, InvalidVersionID};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

const STAMP: &str = "2024-05-06T07:08:09.123456789Z";
const STAMP_NANOS: i64 = 1_714_979_289_123_456_789;

async fn server(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    server.make_bucket(BUCKET).await;
    let versioned = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), "versioned", versioned).await.unwrap();
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_names_no_version_unless_the_peer_is_trusted_replication() {
    let node = server("opts-put-version").await;
    let buckets = &node.app.buckets;
    let request = head(&format!("/{BUCKET}/o?versionId={VERSION}"), &[]);
    let error = put_opts_from_req(buckets, &Ctx::background(), &request, object(BUCKET, "o"), None).await.err().expect("an error");
    assert!(has(&error, &AuthTokenError::Authentication));
    let bad = head(&format!("/{BUCKET}/o?versionId=nope"), &[]);
    let error = put_opts_from_req(buckets, &trusted(&bad), &bad, object(BUCKET, "o"), None).await.err().expect("an error");
    assert!(find::<_, InvalidVersionID>(&error).is_some());
    let error = put_opts_from_req(buckets, &trusted(&request), &request, object(BUCKET, "o"), None).await.err().expect("an error");
    assert!(find::<_, InvalidArgument>(&error).is_some(), "a version cannot be named on a bucket without versioning");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trusted_replica_write_keeps_the_version_and_the_source_timestamps() {
    let node = server("opts-put-replica").await;
    let pairs = [
        ("x-s3lite-source-mtime", STAMP),
        ("X-S3lite-Source-Replication-Retention-Timestamp", STAMP),
        ("X-S3lite-Source-Replication-LegalHold-Timestamp", STAMP),
        ("X-S3lite-Source-Replication-Tagging-Timestamp", STAMP),
        ("x-s3lite-source-etag", "abc"),
    ];
    let request = head(&format!("/versioned/o?versionId={VERSION}"), &pairs);
    let options = put_opts_from_req(&node.app.buckets, &trusted(&request), &request, object("versioned", "o"), None).await.unwrap();
    assert_eq!((options.version_id.as_str(), options.versioned, options.preserve_e_tag.as_str()), (VERSION, true, "abc"));
    assert_eq!(options.m_time.unix_nanos(), STAMP_NANOS);
    assert!(options.replication_request);
    assert_eq!(options.replication_source_retention_timestamp, options.m_time);
    assert_eq!(options.replication_source_legalhold_timestamp, options.m_time);
    assert_eq!(options.replication_source_tagging_timestamp, options.m_time);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_timestamp_that_is_not_rfc3339_is_an_invalid_argument() {
    let node = server("opts-put-stamp").await;
    let request = head(&format!("/{BUCKET}/o"), &[("x-s3lite-source-mtime", "yesterday")]);
    let error = put_opts_from_req(&node.app.buckets, &trusted(&request), &request, object(BUCKET, "o"), None).await.err().expect("an error");
    assert!(error.to_string().contains("Unable to parse x-s3lite-source-mtime"), "{error:#}");
    let ignored = put_opts_from_req(&node.app.buckets, &Ctx::background(), &request, object(BUCKET, "o"), None).await.unwrap();
    assert_eq!(ignored.m_time.unix_nanos(), s3lite_time::Timestamp::default().unix_nanos());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_directory_object_is_always_the_null_version() {
    let node = server("opts-put-dir").await;
    let request = head(&format!("/{BUCKET}/dir/"), &[]);
    let options = put_opts_from_req(&node.app.buckets, &Ctx::background(), &request, object(BUCKET, "dir/"), None).await.unwrap();
    assert_eq!(options.version_id, NULL_VERSION_ID);
    let file = put_opts_from_req(&node.app.buckets, &Ctx::background(), &request, object(BUCKET, "file"), None).await.unwrap();
    assert!(file.version_id.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_can_ask_for_a_kms_key_with_a_context() {
    let node = server("opts-put-kms").await;
    let context = {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(r#"{"project":"x"}"#)
    };
    let kms = [("x-amz-server-side-encryption", "aws:kms"), ("x-amz-server-side-encryption-aws-kms-key-id", "key-1"), ("x-amz-server-side-encryption-context", context.as_str())];
    let request = head(&format!("/{BUCKET}/o"), &kms);
    let metadata = std::collections::HashMap::from([("k".to_string(), "v".to_string())]);
    let options = put_opts_from_req(&node.app.buckets, &Ctx::background(), &request, object(BUCKET, "o"), Some(metadata)).await.unwrap();
    assert!(options.server_side_encryption.is_some());
    assert_eq!(options.user_defined.get("k").map(String::as_str), Some("v"));
    let broken = head(&format!("/{BUCKET}/o"), &[("x-amz-server-side-encryption", "aws:kms"), ("x-amz-server-side-encryption-context", "***")]);
    let error = put_opts_from_req(&node.app.buckets, &Ctx::background(), &broken, object(BUCKET, "o"), None).await.err().expect("an error");
    assert!(find::<_, InvalidArgument>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_reads_the_force_flag_and_the_versioning_of_the_bucket() {
    let node = server("opts-delete").await;
    let buckets = &node.app.buckets;
    let forced = head(&format!("/{BUCKET}/dir/"), &[("x-s3lite-force-delete", "true")]);
    let options = del_opts(buckets, &Ctx::background(), &forced, BUCKET, "dir/").await.unwrap();
    assert!(options.delete_prefix && !options.versioned);
    assert_eq!(options.version_id, NULL_VERSION_ID, "a directory object is deleted for good");
    let versioned = del_opts(buckets, &Ctx::background(), &forced, "versioned", "o").await.unwrap();
    assert!(versioned.versioned && !versioned.version_suspended);
    let garbled = head(&format!("/{BUCKET}/o"), &[("x-s3lite-force-delete", "perhaps")]);
    assert!(del_opts(buckets, &Ctx::background(), &garbled, BUCKET, "o").await.is_err());
    let missing = head("/missing/o", &[]);
    let unversioned = del_opts(buckets, &Ctx::background(), &missing, "missing", "o").await.expect("a bucket without configuration is not versioned");
    assert!(!unversioned.versioned);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trusted_replicated_delete_carries_the_marker_and_the_source_time() {
    let node = server("opts-delete-replica").await;
    let buckets = &node.app.buckets;
    let pairs = [("x-s3lite-source-deletemarker", "true"), ("x-s3lite-source-mtime", STAMP)];
    let request = head(&format!("/{BUCKET}/o"), &pairs);
    let options = del_opts(buckets, &trusted(&request), &request, BUCKET, "o").await.unwrap();
    assert!(options.delete_marker && options.m_time.unix_nanos() == STAMP_NANOS);
    let bad_time = head(&format!("/{BUCKET}/o"), &[("x-s3lite-source-mtime", "soon")]);
    let error = del_opts(buckets, &trusted(&bad_time), &bad_time, BUCKET, "o").await.err().expect("an error");
    assert!(find::<_, InvalidArgument>(&error).is_some());
    let bad_marker = head(&format!("/{BUCKET}/o"), &[("x-s3lite-source-deletemarker", "later")]);
    assert!(del_opts(buckets, &trusted(&bad_marker), &bad_marker, BUCKET, "o").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_checks_the_checksum_of_the_destination_and_the_key_of_the_source() {
    let node = server("opts-copy").await;
    let buckets = &node.app.buckets;
    let good = head(&format!("/{BUCKET}/o"), &[("x-amz-checksum-crc32", "AAAAAA==")]);
    assert!(copy_dst_opts(buckets, &Ctx::background(), &good, object(BUCKET, "o"), None).await.is_ok());
    let bad = head(&format!("/{BUCKET}/o"), &[("x-amz-checksum-crc32", "not base64!")]);
    assert!(copy_dst_opts(buckets, &Ctx::background(), &bad, object(BUCKET, "o"), None).await.is_err());
    let source = head_with(&format!("/{BUCKET}/o"), ssec_headers());
    let options = copy_src_opts(&trusted(&source), &source, BUCKET, "o").unwrap();
    assert!(options.server_side_encryption.is_some());
    assert!(!copy_src_opts(&Ctx::background(), &source, BUCKET, "o").unwrap().replication_request);
}

#[test]
fn completing_an_upload_accepts_the_two_checksum_types_and_a_key() {
    let plain = head("/b/o", &[("x-amz-checksum-type", "COMPOSITE"), ("x-amz-checksum-crc32", "AAAAAA==")]);
    let options = complete_multipart_opts(&Ctx::background(), &plain, "b", "o").unwrap();
    assert_eq!(options.want_checksum_type, "COMPOSITE");
    assert!(options.want_checksum.is_some() && options.encrypt_fn.is_none() && !options.replication_request);
    let full = head("/b/o", &[("x-amz-checksum-type", "FULL_OBJECT")]);
    assert!(complete_multipart_opts(&Ctx::background(), &full, "b", "o").is_ok());
    let wrong = head("/b/o", &[("x-amz-checksum-type", "SOMETIMES")]);
    assert!(complete_multipart_opts(&Ctx::background(), &wrong, "b", "o").is_err());
    let keyed = head_with("/b/o", ssec_headers());
    assert!(complete_multipart_opts(&Ctx::background(), &keyed, "b", "o").unwrap().encrypt_fn.is_some());
}

#[test]
fn completing_an_upload_as_a_replica_keeps_the_source_size_and_checksum_and_time() {
    let pairs = [("x-s3lite-source-mtime", STAMP), ("X-S3lite-Replication-Actual-Object-Size", "42"), ("X-S3lite-Replication-Ssec-Crc", "crc")];
    let request = head("/b/o", &pairs);
    let options = complete_multipart_opts(&trusted(&request), &request, "b", "o").unwrap();
    assert!(options.replication_request && options.m_time.unix_nanos() == STAMP_NANOS);
    assert_eq!(options.user_defined.get(&format!("{}Actual-Object-Size", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX)).map(String::as_str), Some("42"));
    assert_eq!(options.user_defined.get("X-S3lite-Replication-Ssec-Crc").map(String::as_str), Some("crc"));
    let without_crc = head("/b/o", &[("x-s3lite-source-mtime", STAMP)]);
    let options = complete_multipart_opts(&trusted(&without_crc), &without_crc, "b", "o").unwrap();
    assert!(!options.user_defined.contains_key("X-S3lite-Replication-Ssec-Crc"));
    let bad_time = head("/b/o", &[("x-s3lite-source-mtime", "soon")]);
    assert!(complete_multipart_opts(&trusted(&bad_time), &bad_time, "b", "o").is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replica_write_refuses_every_source_timestamp_that_is_not_rfc3339() {
    let node = server("opts-put-stamps").await;
    for header in ["X-S3lite-Source-Replication-Retention-Timestamp", "X-S3lite-Source-Replication-LegalHold-Timestamp", "X-S3lite-Source-Replication-Tagging-Timestamp"] {
        let request = head(&format!("/{BUCKET}/o"), &[(header, "never")]);
        let error = put_opts_from_req(&node.app.buckets, &trusted(&request), &request, object(BUCKET, "o"), None).await.err().expect("an error");
        assert!(error.to_string().contains("Unable to parse"), "{header}: {error:#}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_key_that_cannot_be_read_fails_the_put_and_the_copy_source_options() {
    let node = server("opts-ssec-broken").await;
    let broken = [("x-amz-server-side-encryption-customer-algorithm", "AES256")];
    let request = head(&format!("/{BUCKET}/o"), &broken);
    assert!(put_opts_from_req(&node.app.buckets, &Ctx::background(), &request, object(BUCKET, "o"), None).await.is_err());
    assert!(copy_src_opts(&Ctx::background(), &request, BUCKET, "o").is_err());
}

#[test]
fn completing_an_upload_refuses_a_checksum_that_is_not_base64() {
    let request = head("/b/o", &[("x-amz-checksum-crc32", "not base64!")]);
    assert!(complete_multipart_opts(&Ctx::background(), &request, "b", "o").is_err());
}
