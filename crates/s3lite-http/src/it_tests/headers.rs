//! The header and query-parameter names are wire contract (S3 API and the internode protocol): a typo is a protocol
//! break, so the values are pinned independently of the source.
use crate::internal::http as x;

// The derived names are written out in full in the source; they must still equal base + suffix.
#[test]
fn sse_names_extend_the_base_name() {
    let base = x::AMZ_SERVER_SIDE_ENCRYPTION;
    assert_eq!(x::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, format!("{base}-Aws-Kms-Key-Id"));
    assert_eq!(x::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, format!("{base}-Context"));
    assert_eq!(x::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, format!("{base}-Customer-Algorithm"));
    assert_eq!(x::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, format!("{base}-Customer-Key"));
    assert_eq!(x::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, format!("{base}-Customer-Key-Md5"));
}

// Internode and replication names keep the legacy `x-minio-` spelling: peers of the Go build speak it.
fn assert_internode_names() {
    assert_eq!(x::SRV_DEPLOYMENT_ID, "x-minio-deployment-id");
    assert_eq!(x::SRV_PEER_CALL, "x-minio-from-peer");
    assert_eq!(x::SRV_SERVER_STATUS, "x-minio-server-status");
    assert_eq!(x::SRV_FORCE_DELETE, "x-minio-force-delete");
    assert_eq!(x::SRV_SOURCE_M_TIME, "x-minio-source-mtime");
    assert_eq!(x::SRV_SOURCE_E_TAG, "x-minio-source-etag");
}

#[test]
fn internode_and_replication_names() {
    assert_internode_names();
    assert_eq!(x::SRV_TRANSITION, "X-Minio-Transition");
    assert_eq!(x::SRV_COMPRESSED, "X-Minio-Compressed");
    assert_eq!(x::SRV_SOURCE_REPLICATION_REQUEST, "X-Minio-Source-Replication-Request");
    assert_eq!(x::SRV_TARGET_REPLICATION_READY, "X-Minio-Replication-Ready");
}

#[test]
fn server_defaults() {
    assert_eq!(x::DEFAULT_IDLE_TIMEOUT.as_secs(), 30);
    assert_eq!(x::DEFAULT_READ_HEADER_TIMEOUT.as_secs(), 30);
    assert_eq!(x::DEFAULT_MAX_HEADER_BYTES, 1 << 20);
}

#[test]
fn neutral_request_headers_are_copied_to_the_upstream_names() {
    let mut dir = http::HeaderMap::new();
    dir.insert("x-s3lite-force-create", "true".parse().unwrap());
    dir.insert("x-minio-force-delete", "false".parse().unwrap());
    dir.insert("x-s3lite-force-delete", "true".parse().unwrap());
    x::alias_request_headers(&mut dir);
    let get = |k: &str| dir.get(k).and_then(|value| value.to_str().ok()).unwrap_or_default().to_string();
    assert_eq!(get(x::SRV_FORCE_CREATE), "true");
    assert_eq!(get(x::SRV_FORCE_DELETE), "true", "the neutral spelling wins when both are sent");
    assert_eq!(get("x-s3lite-force-create"), "true", "the neutral header stays: a signed request lists it");
    assert!(!dir.contains_key("x-s3lite-extract"), "an absent header stays absent");
    for (neutral, upstream) in x::NEUTRAL_REQUEST_HEADERS {
        assert!(neutral.starts_with("x-s3lite-") && upstream.starts_with("x-minio-"), "{neutral} -> {upstream}");
    }
}

#[test]
fn legacy_headers_keep_their_values_when_neutral_spellings_are_absent() {
    use http::HeaderValue;

    let mut headers = http::HeaderMap::new();
    x::alias_request_headers(&mut headers);
    assert!(headers.is_empty());

    headers.insert(x::SRV_FORCE_CREATE, HeaderValue::from_static("false"));
    headers.insert("x-s3lite-force-delete", HeaderValue::from_static("true"));
    headers.insert(x::SRV_PEER_CALL, HeaderValue::from_static("node-3"));
    x::alias_request_headers(&mut headers);
    assert_eq!(headers[x::SRV_FORCE_CREATE], "false");
    assert!(!headers.contains_key("x-s3lite-force-create"));
    assert_eq!(headers[x::SRV_FORCE_DELETE], "true");
    assert_eq!(headers["x-s3lite-force-delete"], "true");
    assert_eq!(headers[x::SRV_PEER_CALL], "node-3");
}
