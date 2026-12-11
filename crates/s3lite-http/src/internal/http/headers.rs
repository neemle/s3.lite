#![warn(unused_must_use)]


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
pub const SRV_DEPLOYMENT_ID: &str = "x-s3lite-deployment-id";

// Peer call
pub const SRV_PEER_CALL: &str = "x-s3lite-from-peer";

// Server-Status
pub const SRV_SERVER_STATUS: &str = "x-s3lite-server-status";

// Time of an internode call, in the spelling the caller sent it (lower case, header-canonical)
pub const SRV_TIME: &str = "x-s3lite-time";
pub const SRV_TIME_CANONICAL: &str = "X-S3lite-Time";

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
pub const SRV_FORCE_DELETE: &str = "x-s3lite-force-delete";

// Create special flag to force create a bucket
pub const SRV_FORCE_CREATE: &str = "x-s3lite-force-create";

// Header indicates if the mtime should be preserved by client
pub const SRV_SOURCE_M_TIME: &str = "x-s3lite-source-mtime";

// Header indicates if the etag should be preserved by client
pub const SRV_SOURCE_E_TAG: &str = "x-s3lite-source-etag";

// Writes expected write quorum
pub const SRV_WRITE_QUORUM: &str = "x-s3lite-write-quorum";

// Reads expected read quorum
pub const SRV_READ_QUORUM: &str = "x-s3lite-read-quorum";

// Indicates if we are using default storage class and there was problem loading config
// if this header is set to "true"
pub const SRV_STORAGE_CLASS_DEFAULTS: &str = "x-s3lite-storage-class-defaults";

// Reports number of drives currently healing
pub const SRV_HEALING_DRIVES: &str = "x-s3lite-healing-drives";

// Header indicates if the delete marker should be preserved by client
pub const SRV_SOURCE_DELETE_MARKER: &str = "x-s3lite-source-deletemarker";

// Header indicates if the delete marker version needs to be purged.
pub const SRV_SOURCE_DELETE_MARKER_DELETE: &str = "x-s3lite-source-deletemarker-delete";

// Header indicates permanent delete replication status.
pub const SRV_DELETE_REPLICATION_STATUS: &str = "X-S3lite-Replication-Delete-Status";
// Header indicates delete-marker replication status.
pub const SRV_DELETE_MARKER_REPLICATION_STATUS: &str = "X-S3lite-Replication-DeleteMarker-Status";
// Header indicates if its a GET/HEAD proxy request for active-active replication
pub const SRV_SOURCE_PROXY_REQUEST: &str = "X-S3lite-Source-Proxy-Request";
// Header indicates that this request is a replication request to create a REPLICA
pub const SRV_SOURCE_REPLICATION_REQUEST: &str = "X-S3lite-Source-Replication-Request";
// Header checks replication permissions without actually completing replication
pub const SRV_SOURCE_REPLICATION_CHECK: &str = "X-S3lite-Source-Replication-Check";
// Header indicates replication reset status.
pub const SRV_REPLICATION_RESET_STATUS: &str = "X-S3lite-Replication-Reset-Status";
// Header indicating target cluster can receive delete marker replication requests because object has been replicated
pub const SRV_TARGET_REPLICATION_READY: &str = "X-S3lite-Replication-Ready";
// Header asking if cluster can receive delete marker replication request now.
pub const SRV_CHECK_DM_REPLICATION_READY: &str = "X-S3lite-Check-Replication-Ready";
// Header indiicates last tag update time on source
pub const SRV_SOURCE_TAGGING_TIMESTAMP: &str = "X-S3lite-Source-Replication-Tagging-Timestamp";
// Header indiicates last rtention update time on source
pub const SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP: &str = "X-S3lite-Source-Replication-Retention-Timestamp";
// Header indiicates last rtention update time on source
pub const SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP: &str = "X-S3lite-Source-Replication-LegalHold-Timestamp";
// Header indicates a Tag operation was performed on one/more peers successfully, though the
// current cluster does not have the object yet. This is in a site/bucket replication scenario.
pub const SRV_TAGGING_PROXIED: &str = "X-S3lite-Tagging-Proxied";
// Header indicates the actual replicated object size
// In case of SSEC objects getting replicated (multipart) actual size would be needed at target
pub const SRV_REPLICATION_ACTUAL_OBJECT_SIZE: &str = "X-S3lite-Replication-Actual-Object-Size";
pub const SRV_REPLICATION_SSE_SEALED_KEY: &str = "X-S3lite-Replication-Server-Side-Encryption-Sealed-Key";
pub const SRV_REPLICATION_SSE_SEAL_ALGORITHM: &str = "X-S3lite-Replication-Server-Side-Encryption-Seal-Algorithm";
pub const SRV_REPLICATION_SSE_IV: &str = "X-S3lite-Replication-Server-Side-Encryption-Iv";
pub const SRV_REPLICATION_ENCRYPTED_MULTIPART: &str = "X-S3lite-Replication-Encrypted-Multipart";
pub const SRV_USER_META_PREFIX: &str = "x-s3lite-meta-";
pub const SRV_FANOUT_LIST: &str = "x-s3lite-fanout-list";
pub const SRV_ORIGIN_ENDPOINT: &str = "x-s3lite-origin-endpoint";
pub const SRV_PREFIXES_TOTAL: &str = "x-s3lite-prefixes-total";
pub const SRV_VERSIONS: &str = "x-s3lite-versions";
pub const SRV_VERSIONS_COUNT: &str = "x-s3lite-versions-count";
pub const SRV_VERSIONS_SIZE: &str = "x-s3lite-versions-size";

// predicted date/time of transition
pub const SRV_TRANSITION: &str = "X-S3lite-Transition";
// SrvCompressed is returned when object is compressed
pub const SRV_COMPRESSED: &str = "X-S3lite-Compressed";

// Common http query params S3 API
pub const VERSION_ID: &str = "versionId";

pub const PART_NUMBER: &str = "partNumber";


