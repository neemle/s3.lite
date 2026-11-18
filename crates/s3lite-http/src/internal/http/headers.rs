//! PORT OF go-src/internal/http/headers.go (275 lines)
#![warn(unused_must_use)]

// Standard S3 HTTP response constants
pub const LAST_MODIFIED: &str = "Last-Modified";
pub const DATE: &str = "Date";
pub const E_TAG: &str = "ETag";
pub const CONTENT_TYPE: &str = "Content-Type";
pub const CONTENT_MD5: &str = "Content-Md5";
pub const CONTENT_ENCODING: &str = "Content-Encoding";
pub const EXPIRES: &str = "Expires";
pub const CONTENT_LENGTH: &str = "Content-Length";
pub const CONTENT_LANGUAGE: &str = "Content-Language";
pub const CONTENT_RANGE: &str = "Content-Range";
pub const CONNECTION: &str = "Connection";
pub const ACCEPT_RANGES: &str = "Accept-Ranges";
pub const AMZ_BUCKET_REGION: &str = "X-Amz-Bucket-Region";
pub const SERVER_INFO: &str = "Server";
pub const RETRY_AFTER: &str = "Retry-After";
pub const LOCATION: &str = "Location";
pub const CACHE_CONTROL: &str = "Cache-Control";
pub const CONTENT_DISPOSITION: &str = "Content-Disposition";
pub const AUTHORIZATION: &str = "Authorization";
pub const ACTION: &str = "Action";
pub const RANGE: &str = "Range";


pub const IF_MATCH: &str = "If-Match";
pub const IF_NONE_MATCH: &str = "If-None-Match";

// Request tags used in GetObjectAttributes
pub const CHECKSUM: &str = "Checksum";
pub const STORAGE_CLASS: &str = "StorageClass";
pub const OBJECT_SIZE: &str = "ObjectSize";
pub const OBJECT_PARTS: &str = "ObjectParts";

// S3 storage class
pub const AMZ_STORAGE_CLASS: &str = "x-amz-storage-class";

// S3 object version ID
pub const AMZ_VERSION_ID: &str = "x-amz-version-id";
pub const AMZ_DELETE_MARKER: &str = "x-amz-delete-marker";

// S3 object tagging
pub const AMZ_OBJECT_TAGGING: &str = "X-Amz-Tagging";
pub const AMZ_TAG_COUNT: &str = "x-amz-tagging-count";
pub const AMZ_TAG_DIRECTIVE: &str = "X-Amz-Tagging-Directive";

// S3 transition restore
pub const AMZ_RESTORE: &str = "x-amz-restore";
pub const AMZ_RESTORE_EXPIRY_DAYS: &str = "X-Amz-Restore-Expiry-Days";
pub const AMZ_RESTORE_REQUEST_DATE: &str = "X-Amz-Restore-Request-Date";

// S3 extensions
pub const AMZ_COPY_SOURCE_IF_MODIFIED_SINCE: &str = "x-amz-copy-source-if-modified-since";
pub const AMZ_COPY_SOURCE_IF_UNMODIFIED_SINCE: &str = "x-amz-copy-source-if-unmodified-since";

pub const AMZ_COPY_SOURCE_IF_NONE_MATCH: &str = "x-amz-copy-source-if-none-match";
pub const AMZ_COPY_SOURCE_IF_MATCH: &str = "x-amz-copy-source-if-match";

pub const AMZ_COPY_SOURCE: &str = "X-Amz-Copy-Source";
pub const AMZ_COPY_SOURCE_RANGE: &str = "X-Amz-Copy-Source-Range";
pub const AMZ_METADATA_DIRECTIVE: &str = "X-Amz-Metadata-Directive";
pub const AMZ_OBJECT_LOCK_MODE: &str = "X-Amz-Object-Lock-Mode";
pub const AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE: &str = "X-Amz-Object-Lock-Retain-Until-Date";
pub const AMZ_OBJECT_LOCK_LEGAL_HOLD: &str = "X-Amz-Object-Lock-Legal-Hold";
pub const AMZ_BUCKET_REPLICATION_STATUS: &str = "X-Amz-Replication-Status";

// Multipart parts count
pub const AMZ_MP_PARTS_COUNT: &str = "x-amz-mp-parts-count";

// Object date/time of expiration
pub const AMZ_EXPIRATION: &str = "x-amz-expiration";

// Dummy putBucketACL
pub const AMZ_ACL: &str = "x-amz-acl";

// Signature V4 related constants.
pub const AMZ_CONTENT_SHA256: &str = "X-Amz-Content-Sha256";
pub const AMZ_DATE: &str = "X-Amz-Date";
pub const AMZ_CREDENTIAL: &str = "X-Amz-Credential";
pub const AMZ_SECURITY_TOKEN: &str = "X-Amz-Security-Token";
pub const AMZ_TRAILER: &str = "X-Amz-Trailer";

pub const AMZ_META_UNENCRYPTED_CONTENT_LENGTH: &str = "X-Amz-Meta-X-Amz-Unencrypted-Content-Length";
pub const AMZ_META_UNENCRYPTED_CONTENT_MD5: &str = "X-Amz-Meta-X-Amz-Unencrypted-Content-Md5";

// AWS server-side encryption headers for SSE-S3, SSE-KMS and SSE-C.
pub const AMZ_SERVER_SIDE_ENCRYPTION: &str = "X-Amz-Server-Side-Encryption";
pub const AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID: &str = "X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id";  // = AmzServerSideEncryption + "-Aws-Kms-Key-Id"
pub const AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT: &str = "X-Amz-Server-Side-Encryption-Context";  // = AmzServerSideEncryption + "-Context"
pub const AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM: &str = "X-Amz-Server-Side-Encryption-Customer-Algorithm";  // = AmzServerSideEncryption + "-Customer-Algorithm"
pub const AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY: &str = "X-Amz-Server-Side-Encryption-Customer-Key";  // = AmzServerSideEncryption + "-Customer-Key"
pub const AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5: &str = "X-Amz-Server-Side-Encryption-Customer-Key-Md5";  // = AmzServerSideEncryption + "-Customer-Key-Md5"
pub const AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Algorithm";
pub const AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Key";
pub const AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Key-Md5";

pub const AMZ_ENCRYPTION_AES: &str = "AES256";
pub const AMZ_ENCRYPTION_KMS: &str = "aws:kms";

pub const AMZ_ACCESS_KEY_ID: &str = "AWSAccessKeyId";

// Response request id.
pub const AMZ_REQUEST_ID: &str = "x-amz-request-id";
pub const AMZ_REQUEST_HOST_ID: &str = "x-amz-id-2";

// Deployment id.
pub const SRV_DEPLOYMENT_ID: &str = "x-minio-deployment-id";

// Peer call
pub const SRV_PEER_CALL: &str = "x-minio-from-peer";

// Server-Status
pub const SRV_SERVER_STATUS: &str = "x-minio-server-status";

// Content Checksums
pub const AMZ_CHECKSUM_ALGO: &str = "x-amz-checksum-algorithm";
pub const AMZ_CHECKSUM_CRC32: &str = "x-amz-checksum-crc32";
pub const AMZ_CHECKSUM_CRC32_C: &str = "x-amz-checksum-crc32c";
pub const AMZ_CHECKSUM_SHA1: &str = "x-amz-checksum-sha1";
pub const AMZ_CHECKSUM_SHA256: &str = "x-amz-checksum-sha256";
pub const AMZ_CHECKSUM_CRC64_NVME: &str = "x-amz-checksum-crc64nvme";
pub const AMZ_CHECKSUM_MODE: &str = "x-amz-checksum-mode";
pub const AMZ_CHECKSUM_TYPE: &str = "x-amz-checksum-type";
pub const AMZ_CHECKSUM_TYPE_FULL_OBJECT: &str = "FULL_OBJECT";
pub const AMZ_CHECKSUM_TYPE_COMPOSITE: &str = "COMPOSITE";


// Delete special flag to force delete a bucket or a prefix
pub const SRV_FORCE_DELETE: &str = "x-minio-force-delete";

// Create special flag to force create a bucket
pub const SRV_FORCE_CREATE: &str = "x-minio-force-create";

// Header indicates if the mtime should be preserved by client
pub const SRV_SOURCE_M_TIME: &str = "x-minio-source-mtime";

// Header indicates if the etag should be preserved by client
pub const SRV_SOURCE_E_TAG: &str = "x-minio-source-etag";

// Writes expected write quorum
pub const SRV_WRITE_QUORUM: &str = "x-minio-write-quorum";

// Reads expected read quorum
pub const SRV_READ_QUORUM: &str = "x-minio-read-quorum";

// Indicates if we are using default storage class and there was problem loading config
// if this header is set to "true"
pub const SRV_STORAGE_CLASS_DEFAULTS: &str = "x-minio-storage-class-defaults";

// Reports number of drives currently healing
pub const SRV_HEALING_DRIVES: &str = "x-minio-healing-drives";

// Header indicates if the delete marker should be preserved by client
pub const SRV_SOURCE_DELETE_MARKER: &str = "x-minio-source-deletemarker";

// Header indicates if the delete marker version needs to be purged.
pub const SRV_SOURCE_DELETE_MARKER_DELETE: &str = "x-minio-source-deletemarker-delete";

// Header indicates permanent delete replication status.
pub const SRV_DELETE_REPLICATION_STATUS: &str = "X-Minio-Replication-Delete-Status";
// Header indicates delete-marker replication status.
pub const SRV_DELETE_MARKER_REPLICATION_STATUS: &str = "X-Minio-Replication-DeleteMarker-Status";
// Header indicates if its a GET/HEAD proxy request for active-active replication
pub const SRV_SOURCE_PROXY_REQUEST: &str = "X-Minio-Source-Proxy-Request";
// Header indicates that this request is a replication request to create a REPLICA
pub const SRV_SOURCE_REPLICATION_REQUEST: &str = "X-Minio-Source-Replication-Request";
// Header checks replication permissions without actually completing replication
pub const SRV_SOURCE_REPLICATION_CHECK: &str = "X-Minio-Source-Replication-Check";
// Header indicates replication reset status.
pub const SRV_REPLICATION_RESET_STATUS: &str = "X-Minio-Replication-Reset-Status";
// Header indicating target cluster can receive delete marker replication requests because object has been replicated
pub const SRV_TARGET_REPLICATION_READY: &str = "X-Minio-Replication-Ready";
// Header asking if cluster can receive delete marker replication request now.
pub const SRV_CHECK_DM_REPLICATION_READY: &str = "X-Minio-Check-Replication-Ready";
// Header indiicates last tag update time on source
pub const SRV_SOURCE_TAGGING_TIMESTAMP: &str = "X-Minio-Source-Replication-Tagging-Timestamp";
// Header indiicates last rtention update time on source
pub const SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP: &str = "X-Minio-Source-Replication-Retention-Timestamp";
// Header indiicates last rtention update time on source
pub const SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP: &str = "X-Minio-Source-Replication-LegalHold-Timestamp";
// Header indicates a Tag operation was performed on one/more peers successfully, though the
// current cluster does not have the object yet. This is in a site/bucket replication scenario.
pub const SRV_TAGGING_PROXIED: &str = "X-Minio-Tagging-Proxied";
// Header indicates the actual replicated object size
// In case of SSEC objects getting replicated (multipart) actual size would be needed at target
pub const SRV_REPLICATION_ACTUAL_OBJECT_SIZE: &str = "X-Minio-Replication-Actual-Object-Size";

// predicted date/time of transition
pub const SRV_TRANSITION: &str = "X-Minio-Transition";
// SrvCompressed is returned when object is compressed
pub const SRV_COMPRESSED: &str = "X-Minio-Compressed";

// Common http query params S3 API
pub const VERSION_ID: &str = "versionId";

pub const PART_NUMBER: &str = "partNumber";

pub const UPLOAD_ID: &str = "uploadId";

// http headers sent to webhook targets
// Reports the version of s3.lite server
pub const SRV_VERSION: &str = "x-minio-version";
pub const WEBHOOK_EVENT_PAYLOAD_COUNT: &str = "x-minio-webhook-payload-count";

// The client-facing request headers that are also accepted under a neutral `x-s3lite-` spelling, as (neutral, upstream).
// Only inputs a client chooses to send are listed: the replication, peer and storage headers carry wire semantics between
// nodes and sites and keep their upstream names (see the spec node of the environment and header names).
pub const NEUTRAL_REQUEST_HEADERS: [(&str, &str); 2] = [
    ("x-s3lite-force-delete", SRV_FORCE_DELETE),
    ("x-s3lite-force-create", SRV_FORCE_CREATE),
];

/// alias_request_headers copies the value of each neutral request header to its upstream name, which is the one the
/// handlers read; the neutral header stays (a signed request lists it in its SignedHeaders). The neutral spelling wins when a
/// request carries both.
pub fn alias_request_headers(headers: &mut http::HeaderMap) {
    for (neutral, upstream) in NEUTRAL_REQUEST_HEADERS {
        if let Some(header_value) = headers.get(neutral).cloned() {
            headers.insert(upstream, header_value);
        }
    }
}
