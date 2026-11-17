//! The header and query-parameter names are wire contract (S3 API and the internode protocol): a typo is a protocol
//! break, so the values are pinned independently of the source.
use s3lite_http::internal::http as x;

#[test]
fn standard_http_header_names() {
    let table = [
        (x::ContentMD5, "Content-Md5"),
        (x::ETag, "ETag"),
        (x::LastModified, "Last-Modified"),
        (x::ContentType, "Content-Type"),
        (x::ContentLength, "Content-Length"),
        (x::ContentRange, "Content-Range"),
        (x::ContentEncoding, "Content-Encoding"),
        (x::AcceptRanges, "Accept-Ranges"),
        (x::RetryAfter, "Retry-After"),
        (x::Authorization, "Authorization"),
        (x::IfMatch, "If-Match"),
        (x::IfNoneMatch, "If-None-Match"),
        (x::IfModifiedSince, "If-Modified-Since"),
        (x::IfUnmodifiedSince, "If-Unmodified-Since"),
        (x::ServerInfo, "Server"),
        (x::Range, "Range"),
    ];
    for (got, want) in table {
        assert_eq!(got, want);
    }
}

#[test]
fn s3_request_header_names() {
    let table = [
        (x::AmzRequestID, "x-amz-request-id"),
        (x::AmzRequestHostID, "x-amz-id-2"),
        (x::AmzVersionID, "x-amz-version-id"),
        (x::AmzDeleteMarker, "x-amz-delete-marker"),
        (x::AmzStorageClass, "x-amz-storage-class"),
        (x::AmzContentSha256, "X-Amz-Content-Sha256"),
        (x::AmzDate, "X-Amz-Date"),
        (x::AmzSecurityToken, "X-Amz-Security-Token"),
        (x::AmzDecodedContentLength, "X-Amz-Decoded-Content-Length"),
        (x::AmzCopySource, "X-Amz-Copy-Source"),
        (x::AmzCopySourceRange, "X-Amz-Copy-Source-Range"),
        (x::AmzMetadataDirective, "X-Amz-Metadata-Directive"),
        (x::AmzObjectLockMode, "X-Amz-Object-Lock-Mode"),
        (x::AmzObjectLockLegalHold, "X-Amz-Object-Lock-Legal-Hold"),
        (x::AmzObjectTagging, "X-Amz-Tagging"),
        (x::AmzServerSideEncryption, "X-Amz-Server-Side-Encryption"),
        (x::AmzChecksumCRC32, "x-amz-checksum-crc32"),
        (x::AmzChecksumCRC64NVME, "x-amz-checksum-crc64nvme"),
        (x::AmzEncryptionAES, "AES256"),
        (x::AmzEncryptionKMS, "aws:kms"),
        (x::VersionID, "versionId"),
        (x::PartNumber, "partNumber"),
        (x::UploadID, "uploadId"),
    ];
    for (got, want) in table {
        assert_eq!(got, want);
    }
}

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
fn every_lambda_forward_header_carries_the_fwd_prefix() {
    let all = [
        x::AmzFwdHeaderAcceptRanges,
        x::AmzFwdHeaderCacheControl,
        x::AmzFwdHeaderContentDisposition,
        x::AmzFwdHeaderContentEncoding,
        x::AmzFwdHeaderContentLanguage,
        x::AmzFwdHeaderContentRange,
        x::AmzFwdHeaderContentType,
        x::AmzFwdHeaderETag,
        x::AmzFwdHeaderExpires,
        x::AmzFwdHeaderLastModified,
        x::AmzFwdHeaderStorageClass,
        x::AmzFwdHeaderVersionID,
    ];
    for h in all {
        assert!(h.starts_with("x-amz-fwd-header-"), "{h}");
    }
    assert_eq!(x::AmzRequestRoute, "x-amz-request-route");
    assert_eq!(x::AmzRequestToken, "x-amz-request-token");
    assert_eq!(x::AmzFwdStatus, "x-amz-fwd-status");
}

#[test]
fn server_defaults() {
    assert_eq!(x::DefaultIdleTimeout.as_secs(), 30);
    assert_eq!(x::DefaultReadHeaderTimeout.as_secs(), 30);
    assert_eq!(x::DefaultMaxHeaderBytes, 1 << 20);
}

#[test]
fn neutral_request_headers_are_copied_to_the_upstream_names() {
    use s3lite_gostd::vendor::net_textproto::MIMEHeader;
    let mut h = MIMEHeader::new();
    h.Set("x-s3lite-extract", "true");
    h.Set("x-minio-force-delete", "false");
    h.Set("x-s3lite-force-delete", "true");
    x::alias_request_headers(&mut h);
    assert_eq!(h.Get("x-minio-extract"), "true");
    assert_eq!(h.Get(x::SrvForceDelete), "true", "the neutral spelling wins when both are sent");
    assert_eq!(h.Get("x-s3lite-extract"), "true", "the neutral header stays: a signed request lists it");
    assert!(!h.Has(x::SrvForceCreate), "an absent header stays absent");
    for (neutral, upstream) in x::NEUTRAL_REQUEST_HEADERS {
        assert!(neutral.starts_with("x-s3lite-") && upstream.starts_with("x-minio-"), "{neutral} -> {upstream}");
    }
}
