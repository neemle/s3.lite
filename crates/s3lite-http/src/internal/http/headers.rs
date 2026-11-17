//! PORT OF go-src/internal/http/headers.go (275 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Standard S3 HTTP response constants
pub const LastModified: &str = "Last-Modified";
pub const Date: &str = "Date";
pub const ETag: &str = "ETag";
pub const ContentType: &str = "Content-Type";
pub const ContentMD5: &str = "Content-Md5";
pub const ContentEncoding: &str = "Content-Encoding";
pub const Expires: &str = "Expires";
pub const ContentLength: &str = "Content-Length";
pub const ContentLanguage: &str = "Content-Language";
pub const ContentRange: &str = "Content-Range";
pub const Connection: &str = "Connection";
pub const AcceptRanges: &str = "Accept-Ranges";
pub const AmzBucketRegion: &str = "X-Amz-Bucket-Region";
pub const ServerInfo: &str = "Server";
pub const RetryAfter: &str = "Retry-After";
pub const Location: &str = "Location";
pub const CacheControl: &str = "Cache-Control";
pub const ContentDisposition: &str = "Content-Disposition";
pub const Authorization: &str = "Authorization";
pub const Action: &str = "Action";
pub const Range: &str = "Range";

// Non standard S3 HTTP response constants
pub const XCache: &str = "X-Cache";
pub const XCacheLookup: &str = "X-Cache-Lookup";

// Standard S3 HTTP request constants
pub const IfModifiedSince: &str = "If-Modified-Since";
pub const IfUnmodifiedSince: &str = "If-Unmodified-Since";
pub const IfMatch: &str = "If-Match";
pub const IfNoneMatch: &str = "If-None-Match";

// Request tags used in GetObjectAttributes
pub const Checksum: &str = "Checksum";
pub const StorageClass: &str = "StorageClass";
pub const ObjectSize: &str = "ObjectSize";
pub const ObjectParts: &str = "ObjectParts";

// S3 storage class
pub const AmzStorageClass: &str = "x-amz-storage-class";

// S3 object version ID
pub const AmzVersionID: &str = "x-amz-version-id";
pub const AmzDeleteMarker: &str = "x-amz-delete-marker";

// S3 object tagging
pub const AmzObjectTagging: &str = "X-Amz-Tagging";
pub const AmzTagCount: &str = "x-amz-tagging-count";
pub const AmzTagDirective: &str = "X-Amz-Tagging-Directive";

// S3 transition restore
pub const AmzRestore: &str = "x-amz-restore";
pub const AmzRestoreExpiryDays: &str = "X-Amz-Restore-Expiry-Days";
pub const AmzRestoreRequestDate: &str = "X-Amz-Restore-Request-Date";
pub const AmzRestoreOutputPath: &str = "x-amz-restore-output-path";

// S3 extensions
pub const AmzCopySourceIfModifiedSince: &str = "x-amz-copy-source-if-modified-since";
pub const AmzCopySourceIfUnmodifiedSince: &str = "x-amz-copy-source-if-unmodified-since";

pub const AmzCopySourceIfNoneMatch: &str = "x-amz-copy-source-if-none-match";
pub const AmzCopySourceIfMatch: &str = "x-amz-copy-source-if-match";

pub const AmzCopySource: &str = "X-Amz-Copy-Source";
pub const AmzCopySourceVersionID: &str = "X-Amz-Copy-Source-Version-Id";
pub const AmzCopySourceRange: &str = "X-Amz-Copy-Source-Range";
pub const AmzMetadataDirective: &str = "X-Amz-Metadata-Directive";
pub const AmzObjectLockMode: &str = "X-Amz-Object-Lock-Mode";
pub const AmzObjectLockRetainUntilDate: &str = "X-Amz-Object-Lock-Retain-Until-Date";
pub const AmzObjectLockLegalHold: &str = "X-Amz-Object-Lock-Legal-Hold";
pub const AmzObjectLockBypassGovernance: &str = "X-Amz-Bypass-Governance-Retention";
pub const AmzBucketReplicationStatus: &str = "X-Amz-Replication-Status";

// AmzSnowballExtract will trigger unpacking of an archive content
pub const AmzSnowballExtract: &str = "X-Amz-Meta-Snowball-Auto-Extract";
// SrvSnowballIgnoreDirs will skip creating empty directory objects.
pub const SrvSnowballIgnoreDirs: &str = "X-Amz-Meta-Minio-Snowball-Ignore-Dirs";
// SrvSnowballIgnoreErrors will ignore recoverable errors, typically single files failing to upload.
// An error will be printed to console instead.
pub const SrvSnowballIgnoreErrors: &str = "X-Amz-Meta-Minio-Snowball-Ignore-Errors";
// SrvSnowballPrefix will apply this prefix (plus / at end) to all extracted objects
pub const SrvSnowballPrefix: &str = "X-Amz-Meta-Minio-Snowball-Prefix";

// Object lock enabled
pub const AmzObjectLockEnabled: &str = "x-amz-bucket-object-lock-enabled";

// Multipart parts count
pub const AmzMpPartsCount: &str = "x-amz-mp-parts-count";

// Object date/time of expiration
pub const AmzExpiration: &str = "x-amz-expiration";

// Dummy putBucketACL
pub const AmzACL: &str = "x-amz-acl";

// Signature V4 related constants.
pub const AmzContentSha256: &str = "X-Amz-Content-Sha256";
pub const AmzDate: &str = "X-Amz-Date";
pub const AmzAlgorithm: &str = "X-Amz-Algorithm";
pub const AmzExpires: &str = "X-Amz-Expires";
pub const AmzSignedHeaders: &str = "X-Amz-SignedHeaders";
pub const AmzSignature: &str = "X-Amz-Signature";
pub const AmzCredential: &str = "X-Amz-Credential";
pub const AmzSecurityToken: &str = "X-Amz-Security-Token";
pub const AmzDecodedContentLength: &str = "X-Amz-Decoded-Content-Length";
pub const AmzTrailer: &str = "X-Amz-Trailer";
pub const AmzMaxParts: &str = "X-Amz-Max-Parts";
pub const AmzPartNumberMarker: &str = "X-Amz-Part-Number-Marker";

// Constants used for GetObjectAttributes and GetObjectVersionAttributes
pub const AmzObjectAttributes: &str = "X-Amz-Object-Attributes";

pub const AmzMetaUnencryptedContentLength: &str = "X-Amz-Meta-X-Amz-Unencrypted-Content-Length";
pub const AmzMetaUnencryptedContentMD5: &str = "X-Amz-Meta-X-Amz-Unencrypted-Content-Md5";

// AWS server-side encryption headers for SSE-S3, SSE-KMS and SSE-C.
pub const AmzServerSideEncryption: &str = "X-Amz-Server-Side-Encryption";
pub const AmzServerSideEncryptionKmsID: &str = "X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id";  // = AmzServerSideEncryption + "-Aws-Kms-Key-Id"
pub const AmzServerSideEncryptionKmsContext: &str = "X-Amz-Server-Side-Encryption-Context";  // = AmzServerSideEncryption + "-Context"
pub const AmzServerSideEncryptionCustomerAlgorithm: &str = "X-Amz-Server-Side-Encryption-Customer-Algorithm";  // = AmzServerSideEncryption + "-Customer-Algorithm"
pub const AmzServerSideEncryptionCustomerKey: &str = "X-Amz-Server-Side-Encryption-Customer-Key";  // = AmzServerSideEncryption + "-Customer-Key"
pub const AmzServerSideEncryptionCustomerKeyMD5: &str = "X-Amz-Server-Side-Encryption-Customer-Key-Md5";  // = AmzServerSideEncryption + "-Customer-Key-Md5"
pub const AmzServerSideEncryptionCopyCustomerAlgorithm: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Algorithm";
pub const AmzServerSideEncryptionCopyCustomerKey: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Key";
pub const AmzServerSideEncryptionCopyCustomerKeyMD5: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Key-Md5";

pub const AmzEncryptionAES: &str = "AES256";
pub const AmzEncryptionKMS: &str = "aws:kms";

// Signature v2 related constants
pub const AmzSignatureV2: &str = "Signature";
pub const AmzAccessKeyID: &str = "AWSAccessKeyId";

// Response request id.
pub const AmzRequestID: &str = "x-amz-request-id";
pub const AmzRequestHostID: &str = "x-amz-id-2";

// Deployment id.
pub const SrvDeploymentID: &str = "x-minio-deployment-id";

// Peer call
pub const SrvPeerCall: &str = "x-minio-from-peer";

// Server-Status
pub const SrvServerStatus: &str = "x-minio-server-status";

// Content Checksums
pub const AmzChecksumAlgo: &str = "x-amz-checksum-algorithm";
pub const AmzChecksumCRC32: &str = "x-amz-checksum-crc32";
pub const AmzChecksumCRC32C: &str = "x-amz-checksum-crc32c";
pub const AmzChecksumSHA1: &str = "x-amz-checksum-sha1";
pub const AmzChecksumSHA256: &str = "x-amz-checksum-sha256";
pub const AmzChecksumCRC64NVME: &str = "x-amz-checksum-crc64nvme";
pub const AmzChecksumMode: &str = "x-amz-checksum-mode";
pub const AmzChecksumType: &str = "x-amz-checksum-type";
pub const AmzChecksumTypeFullObject: &str = "FULL_OBJECT";
pub const AmzChecksumTypeComposite: &str = "COMPOSITE";

// S3 Express API related constant reject it.
pub const AmzWriteOffsetBytes: &str = "x-amz-write-offset-bytes";

// Post Policy related
pub const AmzMetaUUID: &str = "X-Amz-Meta-Uuid";
pub const AmzMetaName: &str = "X-Amz-Meta-Name";

// Delete special flag to force delete a bucket or a prefix
pub const SrvForceDelete: &str = "x-minio-force-delete";

// Create special flag to force create a bucket
pub const SrvForceCreate: &str = "x-minio-force-create";

// Header indicates if the mtime should be preserved by client
pub const SrvSourceMTime: &str = "x-minio-source-mtime";

// Header indicates if the etag should be preserved by client
pub const SrvSourceETag: &str = "x-minio-source-etag";

// Writes expected write quorum
pub const SrvWriteQuorum: &str = "x-minio-write-quorum";

// Reads expected read quorum
pub const SrvReadQuorum: &str = "x-minio-read-quorum";

// Indicates if we are using default storage class and there was problem loading config
// if this header is set to "true"
pub const SrvStorageClassDefaults: &str = "x-minio-storage-class-defaults";

// Reports number of drives currently healing
pub const SrvHealingDrives: &str = "x-minio-healing-drives";

// Header indicates if the delete marker should be preserved by client
pub const SrvSourceDeleteMarker: &str = "x-minio-source-deletemarker";

// Header indicates if the delete marker version needs to be purged.
pub const SrvSourceDeleteMarkerDelete: &str = "x-minio-source-deletemarker-delete";

// Header indicates permanent delete replication status.
pub const SrvDeleteReplicationStatus: &str = "X-Minio-Replication-Delete-Status";
// Header indicates delete-marker replication status.
pub const SrvDeleteMarkerReplicationStatus: &str = "X-Minio-Replication-DeleteMarker-Status";
// Header indicates if its a GET/HEAD proxy request for active-active replication
pub const SrvSourceProxyRequest: &str = "X-Minio-Source-Proxy-Request";
// Header indicates that this request is a replication request to create a REPLICA
pub const SrvSourceReplicationRequest: &str = "X-Minio-Source-Replication-Request";
// Header checks replication permissions without actually completing replication
pub const SrvSourceReplicationCheck: &str = "X-Minio-Source-Replication-Check";
// Header indicates replication reset status.
pub const SrvReplicationResetStatus: &str = "X-Minio-Replication-Reset-Status";
// Header indicating target cluster can receive delete marker replication requests because object has been replicated
pub const SrvTargetReplicationReady: &str = "X-Minio-Replication-Ready";
// Header asking if cluster can receive delete marker replication request now.
pub const SrvCheckDMReplicationReady: &str = "X-Minio-Check-Replication-Ready";
// Header indiicates last tag update time on source
pub const SrvSourceTaggingTimestamp: &str = "X-Minio-Source-Replication-Tagging-Timestamp";
// Header indiicates last rtention update time on source
pub const SrvSourceObjectRetentionTimestamp: &str = "X-Minio-Source-Replication-Retention-Timestamp";
// Header indiicates last rtention update time on source
pub const SrvSourceObjectLegalHoldTimestamp: &str = "X-Minio-Source-Replication-LegalHold-Timestamp";
// Header indicates a Tag operation was performed on one/more peers successfully, though the
// current cluster does not have the object yet. This is in a site/bucket replication scenario.
pub const SrvTaggingProxied: &str = "X-Minio-Tagging-Proxied";
// Header indicates the actual replicated object size
// In case of SSEC objects getting replicated (multipart) actual size would be needed at target
pub const SrvReplicationActualObjectSize: &str = "X-Minio-Replication-Actual-Object-Size";

// predicted date/time of transition
pub const SrvTransition: &str = "X-Minio-Transition";
pub const SrvLifecycleCfgUpdatedAt: &str = "X-Minio-LifecycleConfig-UpdatedAt";
// SrvCompressed is returned when object is compressed
pub const SrvCompressed: &str = "X-Minio-Compressed";

// SUBNET related
pub const SubnetAPIKey: &str = "x-subnet-api-key";

// Common http query params S3 API
pub const VersionID: &str = "versionId";

pub const PartNumber: &str = "partNumber";

pub const UploadID: &str = "uploadId";

// http headers sent to webhook targets
// Reports the version of s3.lite server
pub const SrvVersion: &str = "x-minio-version";
pub const WebhookEventPayloadCount: &str = "x-minio-webhook-payload-count";

// The client-facing request headers that are also accepted under a neutral `x-s3lite-` spelling, as (neutral, upstream).
// Only inputs a client chooses to send are listed: the replication, peer and storage headers carry wire semantics between
// nodes and sites and keep their upstream names (see the spec node of the environment and header names).
pub const NEUTRAL_REQUEST_HEADERS: [(&str, &str); 3] = [
    ("x-s3lite-extract", "x-minio-extract"),
    ("x-s3lite-force-delete", SrvForceDelete),
    ("x-s3lite-force-create", SrvForceCreate),
];

/// alias_request_headers copies the value of each neutral request header to its upstream name, which is the one the
/// handlers read; the neutral header stays (a signed request lists it in its SignedHeaders). The neutral spelling wins when a
/// request carries both.
pub fn alias_request_headers(h: &mut s3lite_gostd::vendor::net_textproto::MIMEHeader) {
    for (neutral, upstream) in NEUTRAL_REQUEST_HEADERS {
        if h.Has(neutral) {
            let v = h.Get(neutral);
            h.Set(upstream, v);
        }
    }
}
