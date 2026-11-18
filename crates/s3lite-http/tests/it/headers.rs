//! The header and query-parameter names are wire contract (S3 API and the internode protocol): a typo is a protocol
//! break, so the values are pinned independently of the source.
use s3lite_http::internal::http as x;

// The derived names are written out in full in the source; they must still equal base + suffix.
#[test]
fn sse_names_extend_the_base_name() {
    let base = x::AmzServerSideEncryption;
    assert_eq!(x::AmzServerSideEncryptionKmsID, format!("{base}-Aws-Kms-Key-Id"));
    assert_eq!(x::AmzServerSideEncryptionKmsContext, format!("{base}-Context"));
    assert_eq!(x::AmzServerSideEncryptionCustomerAlgorithm, format!("{base}-Customer-Algorithm"));
    assert_eq!(x::AmzServerSideEncryptionCustomerKey, format!("{base}-Customer-Key"));
    assert_eq!(x::AmzServerSideEncryptionCustomerKeyMD5, format!("{base}-Customer-Key-Md5"));
}

// Internode and replication names keep the legacy `x-minio-` spelling: peers of the Go build speak it.
#[test]
fn internode_and_replication_names() {
    assert_eq!(x::SrvDeploymentID, "x-minio-deployment-id");
    assert_eq!(x::SrvPeerCall, "x-minio-from-peer");
    assert_eq!(x::SrvServerStatus, "x-minio-server-status");
    assert_eq!(x::SrvForceDelete, "x-minio-force-delete");
    assert_eq!(x::SrvSourceMTime, "x-minio-source-mtime");
    assert_eq!(x::SrvSourceETag, "x-minio-source-etag");
    assert_eq!(x::SrvTransition, "X-Minio-Transition");
    assert_eq!(x::SrvCompressed, "X-Minio-Compressed");
    assert_eq!(x::SrvSourceReplicationRequest, "X-Minio-Source-Replication-Request");
    assert_eq!(x::SrvTargetReplicationReady, "X-Minio-Replication-Ready");
}

#[test]
fn server_defaults() {
    assert_eq!(x::DefaultIdleTimeout.as_secs(), 30);
    assert_eq!(x::DefaultReadHeaderTimeout.as_secs(), 30);
    assert_eq!(x::DefaultMaxHeaderBytes, 1 << 20);
}

#[test]
fn neutral_request_headers_are_copied_to_the_upstream_names() {
    let mut h = http::HeaderMap::new();
    h.insert("x-s3lite-force-create", "true".parse().unwrap());
    h.insert("x-minio-force-delete", "false".parse().unwrap());
    h.insert("x-s3lite-force-delete", "true".parse().unwrap());
    x::alias_request_headers(&mut h);
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    assert_eq!(get(x::SrvForceCreate), "true");
    assert_eq!(get(x::SrvForceDelete), "true", "the neutral spelling wins when both are sent");
    assert_eq!(get("x-s3lite-force-create"), "true", "the neutral header stays: a signed request lists it");
    assert!(!h.contains_key("x-s3lite-extract"), "an absent header stays absent");
    for (neutral, upstream) in x::NEUTRAL_REQUEST_HEADERS {
        assert!(neutral.starts_with("x-s3lite-") && upstream.starts_with("x-minio-"), "{neutral} -> {upstream}");
    }
}
