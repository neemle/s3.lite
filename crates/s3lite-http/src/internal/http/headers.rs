//! PORT OF go-src/internal/http/headers.go (275 lines)
#![warn(unused_must_use)]

use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use std::sync::LazyLock;

// Standard S3 HTTP response constants
pub const LAST_MODIFIED: &str = "Last-Modified";
pub const E_TAG: &str = "ETag";
pub const CONTENT_TYPE: &str = "Content-Type";
pub const CONTENT_MD5: &str = "Content-Md5";
pub const CONTENT_ENCODING: &str = "Content-Encoding";
pub const EXPIRES: &str = "Expires";
pub const CONTENT_LENGTH: &str = "Content-Length";
pub const CONTENT_LANGUAGE: &str = "Content-Language";
pub const CONTENT_RANGE: &str = "Content-Range";
pub const ACCEPT_RANGES: &str = "Accept-Ranges";
pub const AMZ_BUCKET_REGION: &str = "X-Amz-Bucket-Region";
pub const SERVER_INFO: &str = "Server";
pub const RETRY_AFTER: &str = "Retry-After";
pub const CACHE_CONTROL: &str = "Cache-Control";
pub const CONTENT_DISPOSITION: &str = "Content-Disposition";
pub const AUTHORIZATION: &str = "Authorization";
pub const ACTION: &str = "Action";
pub const RANGE: &str = "Range";


pub const IF_MATCH: &str = "If-Match";
pub const IF_NONE_MATCH: &str = "If-None-Match";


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
pub static SRV_DEPLOYMENT_ID: Ident = Ident::header("deployment-id");

// Peer call
pub static SRV_PEER_CALL: Ident = Ident::header("from-peer");

// Server-Status
pub static SRV_SERVER_STATUS: Ident = Ident::header("server-status");

// Time of an internode call, in the spelling the caller sent it (lower case, header-canonical)
pub static SRV_TIME: Ident = Ident::header("time");
pub static SRV_TIME_CANONICAL: Ident = Ident::header_canonical("Time");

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
pub static SRV_FORCE_DELETE: Ident = Ident::header("force-delete");

// Create special flag to force create a bucket
pub static SRV_FORCE_CREATE: Ident = Ident::header("force-create");

// Header indicates if the mtime should be preserved by client
pub static SRV_SOURCE_M_TIME: Ident = Ident::header("source-mtime");

// Header indicates if the etag should be preserved by client
pub static SRV_SOURCE_E_TAG: Ident = Ident::header("source-etag");

// Writes expected write quorum
pub static SRV_WRITE_QUORUM: Ident = Ident::header("write-quorum");

// Reads expected read quorum
pub static SRV_READ_QUORUM: Ident = Ident::header("read-quorum");

// Indicates if we are using default storage class and there was problem loading config
// if this header is set to "true"
pub static SRV_STORAGE_CLASS_DEFAULTS: Ident = Ident::header("storage-class-defaults");

// Reports number of drives currently healing
pub static SRV_HEALING_DRIVES: Ident = Ident::header("healing-drives");

// Header indicates if the delete marker should be preserved by client
pub static SRV_SOURCE_DELETE_MARKER: Ident = Ident::header("source-deletemarker");

// Header indicates if the delete marker version needs to be purged.
pub static SRV_SOURCE_DELETE_MARKER_DELETE: Ident = Ident::header("source-deletemarker-delete");

// Header indicates permanent delete replication status.
pub static SRV_DELETE_REPLICATION_STATUS: Ident = Ident::header_canonical("Replication-Delete-Status");
// Header indicates delete-marker replication status.
pub static SRV_DELETE_MARKER_REPLICATION_STATUS: Ident = Ident::header_canonical("Replication-DeleteMarker-Status");
// Header indicates if its a GET/HEAD proxy request for active-active replication
pub static SRV_SOURCE_PROXY_REQUEST: Ident = Ident::header_canonical("Source-Proxy-Request");
// Header indicates that this request is a replication request to create a REPLICA
pub static SRV_SOURCE_REPLICATION_REQUEST: Ident = Ident::header_canonical("Source-Replication-Request");
// Header checks replication permissions without actually completing replication
pub static SRV_SOURCE_REPLICATION_CHECK: Ident = Ident::header_canonical("Source-Replication-Check");
// Header indicates replication reset status.
pub static SRV_REPLICATION_RESET_STATUS: Ident = Ident::header_canonical("Replication-Reset-Status");
// Header indicating target cluster can receive delete marker replication requests because object has been replicated
pub static SRV_TARGET_REPLICATION_READY: Ident = Ident::header_canonical("Replication-Ready");
// Header asking if cluster can receive delete marker replication request now.
pub static SRV_CHECK_DM_REPLICATION_READY: Ident = Ident::header_canonical("Check-Replication-Ready");
// Header indiicates last tag update time on source
pub static SRV_SOURCE_TAGGING_TIMESTAMP: Ident = Ident::header_canonical("Source-Replication-Tagging-Timestamp");
// Header indiicates last rtention update time on source
pub static SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP: Ident = Ident::header_canonical("Source-Replication-Retention-Timestamp");
// Header indiicates last rtention update time on source
pub static SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP: Ident = Ident::header_canonical("Source-Replication-LegalHold-Timestamp");
// Header indicates a Tag operation was performed on one/more peers successfully, though the
// current cluster does not have the object yet. This is in a site/bucket replication scenario.
pub static SRV_TAGGING_PROXIED: Ident = Ident::header_canonical("Tagging-Proxied");
// Header indicates the actual replicated object size
// In case of SSEC objects getting replicated (multipart) actual size would be needed at target
pub static SRV_REPLICATION_ACTUAL_OBJECT_SIZE: Ident = Ident::header_canonical("Replication-Actual-Object-Size");
pub static SRV_REPLICATION_SSE_SEALED_KEY: Ident = Ident::header_canonical("Replication-Server-Side-Encryption-Sealed-Key");
pub static SRV_REPLICATION_SSE_SEAL_ALGORITHM: Ident = Ident::header_canonical("Replication-Server-Side-Encryption-Seal-Algorithm");
pub static SRV_REPLICATION_SSE_IV: Ident = Ident::header_canonical("Replication-Server-Side-Encryption-Iv");
pub static SRV_REPLICATION_ENCRYPTED_MULTIPART: Ident = Ident::header_canonical("Replication-Encrypted-Multipart");
pub static SRV_USER_META_PREFIX: Ident = Ident::header("meta-");
pub static SRV_FANOUT_LIST: Ident = Ident::header("fanout-list");
pub static SRV_ORIGIN_ENDPOINT: Ident = Ident::header("origin-endpoint");
pub static SRV_PREFIXES_TOTAL: Ident = Ident::header("prefixes-total");
pub static SRV_VERSIONS: Ident = Ident::header("versions");
pub static SRV_VERSIONS_COUNT: Ident = Ident::header("versions-count");
pub static SRV_VERSIONS_SIZE: Ident = Ident::header("versions-size");

// predicted date/time of transition
pub static SRV_TRANSITION: Ident = Ident::header_canonical("Transition");
// SrvCompressed is returned when object is compressed
pub static SRV_COMPRESSED: Ident = Ident::header_canonical("Compressed");

// Common http query params S3 API
pub const VERSION_ID: &str = "versionId";

pub const PART_NUMBER: &str = "partNumber";


// The client-facing request headers that are also accepted under the neutral default-vendor spelling (`x-s3lite-...`), as
// (neutral, vendor): the vendor spelling is what the handlers read, and it is the neutral one itself in the default profile.
// Only inputs a client chooses to send are listed: the replication, peer and storage headers carry wire semantics between
// nodes and sites and keep the vendor's names (see the spec node of the environment and header names).
pub static NEUTRAL_REQUEST_HEADERS: LazyLock<[(String, &'static str); 2]> = LazyLock::new(|| {
    let neutral = Vendor::default();
    [(SRV_FORCE_DELETE.build(&neutral), SRV_FORCE_DELETE.get()), (SRV_FORCE_CREATE.build(&neutral), SRV_FORCE_CREATE.get())]
});

/// alias_request_headers copies the value of each neutral request header to the vendor's name, which is the one the
/// handlers read; the neutral header stays (a signed request lists it in its SignedHeaders). The neutral spelling wins when a
/// request carries both.
pub fn alias_request_headers(headers: &mut http::HeaderMap) {
    alias_pairs(headers, NEUTRAL_REQUEST_HEADERS.iter().map(|(neutral, vendor)| (neutral.as_str(), *vendor)));
}

pub(crate) fn alias_pairs<'a>(headers: &mut http::HeaderMap, pairs: impl Iterator<Item = (&'a str, &'a str)>) {
    for (neutral, vendor) in pairs {
        if let Some(header_value) = headers.get(neutral).cloned() {
            headers.insert(http::HeaderName::from_bytes(vendor.as_bytes()).expect("a header name of the vendor"), header_value);
        }
    }
}
