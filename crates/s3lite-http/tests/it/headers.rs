//! The header and query-parameter names are wire contract (S3 API and the internode protocol): a typo is a protocol
//! break, so the values are pinned independently of the source.
use s3lite_http::internal::http as x;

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

// Internode and replication names carry the vendor name (the default profile here); the compatibility profile is in `vendor_compat.rs`.
fn assert_internode_names() {
    assert_eq!(x::SRV_DEPLOYMENT_ID.get(), "x-s3lite-deployment-id");
    assert_eq!(x::SRV_PEER_CALL.get(), "x-s3lite-from-peer");
    assert_eq!(x::SRV_SERVER_STATUS.get(), "x-s3lite-server-status");
    assert_eq!(x::SRV_FORCE_DELETE.get(), "x-s3lite-force-delete");
    assert_eq!(x::SRV_SOURCE_M_TIME.get(), "x-s3lite-source-mtime");
    assert_eq!(x::SRV_SOURCE_E_TAG.get(), "x-s3lite-source-etag");
}

#[test]
fn internode_and_replication_names() {
    assert_internode_names();
    assert_eq!(x::SRV_TRANSITION.get(), "X-S3lite-Transition");
    assert_eq!(x::SRV_COMPRESSED.get(), "X-S3lite-Compressed");
    assert_eq!(x::SRV_SOURCE_REPLICATION_REQUEST.get(), "X-S3lite-Source-Replication-Request");
    assert_eq!(x::SRV_TARGET_REPLICATION_READY.get(), "X-S3lite-Replication-Ready");
}

#[test]
fn server_defaults() {
    assert_eq!(x::DEFAULT_IDLE_TIMEOUT.as_secs(), 30);
    assert_eq!(x::DEFAULT_READ_HEADER_TIMEOUT.as_secs(), 30);
    assert_eq!(x::DEFAULT_MAX_HEADER_BYTES, 1 << 20);
}

#[test]
fn neutral_request_headers_are_copied_to_the_vendor_names() {
    let mut dir = http::HeaderMap::new();
    dir.insert("x-s3lite-force-create", "true".parse().unwrap());
    dir.insert("x-s3lite-force-delete", "false".parse().unwrap());
    dir.insert("x-s3lite-force-delete", "true".parse().unwrap());
    x::alias_request_headers(&mut dir);
    let get = |k: &str| dir.get(k).and_then(|value| value.to_str().ok()).unwrap_or_default().to_string();
    assert_eq!(get(x::SRV_FORCE_CREATE.get()), "true");
    assert_eq!(get(x::SRV_FORCE_DELETE.get()), "true", "the neutral spelling wins when both are sent");
    assert_eq!(get("x-s3lite-force-create"), "true", "the neutral header stays: a signed request lists it");
    assert!(!dir.contains_key("x-s3lite-extract"), "an absent header stays absent");
    for (neutral, vendor) in x::NEUTRAL_REQUEST_HEADERS.iter() {
        assert_eq!(neutral, vendor, "in the default profile the neutral spelling is the vendor's own");
    }
}
