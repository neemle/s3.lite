//! PORT OF go-src/internal/http/lambda-headers.go (57 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Object Lambda headers
pub const AmzRequestRoute: &str = "x-amz-request-route";
pub const AmzRequestToken: &str = "x-amz-request-token";

pub const AmzFwdStatus: &str = "x-amz-fwd-status";
pub const AmzFwdErrorCode: &str = "x-amz-fwd-error-code";
pub const AmzFwdErrorMessage: &str = "x-amz-fwd-error-message";
pub const AmzFwdHeaderAcceptRanges: &str = "x-amz-fwd-header-accept-ranges";
pub const AmzFwdHeaderCacheControl: &str = "x-amz-fwd-header-Cache-Control";
pub const AmzFwdHeaderContentDisposition: &str = "x-amz-fwd-header-Content-Disposition";
pub const AmzFwdHeaderContentEncoding: &str = "x-amz-fwd-header-Content-Encoding";
pub const AmzFwdHeaderContentLanguage: &str = "x-amz-fwd-header-Content-Language";
pub const AmzFwdHeaderContentRange: &str = "x-amz-fwd-header-Content-Range";
pub const AmzFwdHeaderContentType: &str = "x-amz-fwd-header-Content-Type";
pub const AmzFwdHeaderChecksumCrc32: &str = "x-amz-fwd-header-x-amz-checksum-crc32";
pub const AmzFwdHeaderChecksumCrc32c: &str = "x-amz-fwd-header-x-amz-checksum-crc32c";
pub const AmzFwdHeaderChecksumSha1: &str = "x-amz-fwd-header-x-amz-checksum-sha1";
pub const AmzFwdHeaderChecksumSha256: &str = "x-amz-fwd-header-x-amz-checksum-sha256";
pub const AmzFwdHeaderDeleteMarker: &str = "x-amz-fwd-header-x-amz-delete-marker";
pub const AmzFwdHeaderETag: &str = "x-amz-fwd-header-ETag";
pub const AmzFwdHeaderExpires: &str = "x-amz-fwd-header-Expires";
pub const AmzFwdHeaderExpiration: &str = "x-amz-fwd-header-x-amz-expiration";
pub const AmzFwdHeaderLastModified: &str = "x-amz-fwd-header-Last-Modified";

pub const AmzFwdHeaderObjectLockMode: &str = "x-amz-fwd-header-x-amz-object-lock-mode";
pub const AmzFwdHeaderObjectLockLegalHold: &str = "x-amz-fwd-header-x-amz-object-lock-legal-hold";
pub const AmzFwdHeaderObjectLockRetainUntil: &str = "x-amz-fwd-header-x-amz-object-lock-retain-until-date";
pub const AmzFwdHeaderMPPartsCount: &str = "x-amz-fwd-header-x-amz-mp-parts-count";
pub const AmzFwdHeaderReplicationStatus: &str = "x-amz-fwd-header-x-amz-replication-status";
pub const AmzFwdHeaderSSE: &str = "x-amz-fwd-header-x-amz-server-side-encryption";
pub const AmzFwdHeaderSSEC: &str = "x-amz-fwd-header-x-amz-server-side-encryption-customer-algorithm";
pub const AmzFwdHeaderSSEKMSID: &str = "x-amz-fwd-header-x-amz-server-side-encryption-aws-kms-key-id";
pub const AmzFwdHeaderSSECMD5: &str = "x-amz-fwd-header-x-amz-server-side-encryption-customer-key-MD5";
pub const AmzFwdHeaderStorageClass: &str = "x-amz-fwd-header-x-amz-storage-class";
pub const AmzFwdHeaderTaggingCount: &str = "x-amz-fwd-header-x-amz-tagging-count";
pub const AmzFwdHeaderVersionID: &str = "x-amz-fwd-header-x-amz-version-id";
