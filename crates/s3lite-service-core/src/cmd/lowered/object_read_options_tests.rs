use super::*;
use crate::cmd::{AppState, with_replication_trust};
use base64::Engine as _;
use md5::Digest as _;
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_bucket_types::BucketVersioningQueries;
use std::sync::Arc;

struct Versions;
s3lite_host_ports::impl_hub_any!(Versions);

#[async_trait::async_trait]
impl BucketVersioningQueries for Versions {
    async fn enabled(&self, _: &str) -> bool {
        unreachable!("reads check the prefix")
    }
    async fn suspended(&self, _: &str) -> bool {
        unreachable!("reads check the prefix")
    }
    async fn get_value(&self, _: &str) -> Result<versioning::Versioning> {
        unreachable!("reads check the prefix")
    }

    async fn prefix_enabled(&self, bucket: &str, prefix: &str) -> bool {
        assert_eq!(bucket, "records");
        prefix.starts_with("active/")
    }

    async fn prefix_suspended(&self, bucket: &str, prefix: &str) -> bool {
        assert_eq!(bucket, "records");
        prefix.starts_with("archived/")
    }
}

fn get_head(target: &str, headers: &::http::HeaderMap) -> ReqHead {
    ReqHead::new(
        &::http::Method::GET,
        &target.parse().unwrap(),
        headers,
        "192.0.2.29:9000",
        false,
    )
}

#[test]
fn explicit_part_numbers_must_be_positive_and_within_the_s3_part_limit() {
    let headers = ::http::HeaderMap::new();
    for (count, expected) in [(0, RequestError::InvalidArgument), (-1, RequestError::InvalidArgument), (10_001, RequestError::InvalidMaxParts)] {
        let head = get_head(&format!("/records/report?partNumber={count}"), &headers);
        assert!(s3lite_errkit::has(&requested_part_number(&head).unwrap_err(), &expected));
    }
    let last = get_head("/records/report?partNumber=10000", &headers);
    assert_eq!(requested_part_number(&last).unwrap(), 10_000);
}

#[test]
fn a_read_of_a_stored_sse_s3_object_keeps_the_server_encryption_setting() {
    let metadata = HashMap::from([(crypto::META_SEALED_KEY_S3.into(), "sealed-key-metadata".into())]);
    let options = get_default_opts(&::http::HeaderMap::new(), Some(metadata)).unwrap();
    assert_eq!(options.server_side_encryption, Some(encrypt::new_sse()));
}

#[tokio::test]
async fn object_reads_use_the_part_version_and_replication_headers_of_the_request() {
    let app = AppState::new();
    *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(Versions));
    let mut headers = ::http::HeaderMap::new();
    for (name, value) in [
        (xhttp::SRV_SOURCE_DELETE_MARKER.get(), "true"),
        (xhttp::SRV_CHECK_DM_REPLICATION_READY.get(), " true "),
        (xhttp::AMZ_TAG_DIRECTIVE, ACCESS_DIRECTIVE),
    ] {
        xhttp::hdr::set(&mut headers, name, value);
    }
    let background = Ctx::background();
    let trusted = with_replication_trust(&background, true, true);
    let head = get_head(
        "/records/active/report?versionId=bd27ca12-989f-4765-8fc6-8fc93a052a62&partNumber=3",
        &headers,
    );
    let read = get_opts(&app.buckets, &trusted, &head, "records", "active/report")
        .await
        .unwrap();
    assert_eq!(read.version_id, "bd27ca12-989f-4765-8fc6-8fc93a052a62");
    assert_eq!(read.part_number, 3);
    assert!(read.replication_request && read.delete_marker && read.check_dm_replication_ready);
    assert!(read.tagging && read.versioned && !read.version_suspended);

    let head = get_head("/records/archived/report?versionId=null", &headers);
    let read = get_opts(&app.buckets, &background, &head, "records", "archived/report")
        .await
        .unwrap();
    assert_eq!(read.version_id, NULL_VERSION_ID);
    assert_eq!(read.part_number, 0);
    assert!(!read.replication_request && !read.delete_marker && read.version_suspended);
}

#[tokio::test]
async fn object_reads_reject_out_of_range_part_numbers_and_invalid_peer_marker_flags() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let mut headers = ::http::HeaderMap::new();
    let overflow = get_head("/records/report?partNumber=2147483648", &headers);
    let error = get_opts(&app.buckets, &ctx, &overflow, "records", "report").await.err().unwrap();
    let reason = error.downcast_ref::<std::num::ParseIntError>().unwrap();
    assert_eq!(reason.kind(), &std::num::IntErrorKind::PosOverflow);

    xhttp::hdr::set(&mut headers, xhttp::SRV_SOURCE_DELETE_MARKER.get(), "sometimes");
    let head = get_head("/records/report", &headers);
    let trusted = with_replication_trust(&ctx, true, true);
    let error = get_opts(&app.buckets, &trusted, &head, "records", "report").await.err().unwrap();
    let invalid = error.downcast_ref::<InvalidArgument>().unwrap();
    assert_eq!((invalid.bucket.as_str(), invalid.object.as_str()), ("records", "report"));
    assert!(invalid.to_string().contains(xhttp::SRV_SOURCE_DELETE_MARKER.get()));
}

#[test]
fn read_defaults_distinguish_a_proxy_flag_from_its_value_and_use_the_storage_encryption() {
    let mut headers = ::http::HeaderMap::new();
    xhttp::hdr::set(&mut headers, xhttp::SRV_SOURCE_PROXY_REQUEST.get(), "false");
    xhttp::hdr::set(&mut headers, GLOBAL_OBJECT_PERF_USER_METADATA.get(), "true");
    xhttp::hdr::set(&mut headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256");
    let metadata = HashMap::from([("x-amz-meta-label".to_string(), "archive".to_string())]);
    let opts = get_default_opts(&headers, Some(metadata.clone())).unwrap();
    assert!(opts.proxy_header_set && !opts.proxy_request);
    assert!(opts.speedtest);
    assert!(opts.server_side_encryption.is_some());
    assert_eq!(opts.user_defined, metadata);

    xhttp::hdr::set(&mut headers, xhttp::SRV_SOURCE_PROXY_REQUEST.get(), "true");
    let opts = get_default_opts(&headers, None).unwrap();
    assert!(opts.proxy_header_set && opts.proxy_request);
}

#[test]
fn an_sse_customer_read_passes_the_validated_key_into_the_storage_options() {
    let key = [7u8; 32];
    let base64 = base64::engine::general_purpose::STANDARD;
    let mut headers = ::http::HeaderMap::new();
    xhttp::hdr::set(
        &mut headers,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM,
        "AES256",
    );
    xhttp::hdr::set(
        &mut headers,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY,
        &base64.encode(key),
    );
    xhttp::hdr::set(
        &mut headers,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5,
        &base64.encode(md5::Md5::digest(key)),
    );

    let options = get_default_opts(&headers, None).unwrap();
    assert_eq!(options.server_side_encryption, Some(encrypt::new_ssec(&key).unwrap()));

    headers.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5);
    assert!(get_default_opts(&headers, None).is_err());
}
