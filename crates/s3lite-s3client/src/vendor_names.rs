//! The header names of the server's own that the client speaks.

pub(crate) const REPLICATION_READY: &str = "x-s3lite-replication-ready";
pub(crate) const ERROR_CODE: &str = "x-s3lite-error-code";
pub(crate) const ERROR_DESC: &str = "x-s3lite-error-desc";
pub(crate) const FORCE_DELETE: &str = "X-S3lite-Force-Delete";
pub(crate) const CHECK_REPLICATION_READY: &str = "X-S3lite-Check-Replication-Ready";
pub(crate) const SOURCE_DELETE_MARKER: &str = "X-S3lite-Source-DeleteMarker";
pub(crate) const SOURCE_MTIME: &str = "X-S3lite-Source-Mtime";
pub(crate) const SOURCE_ETAG: &str = "X-S3lite-Source-Etag";
pub(crate) const SOURCE_PROXY_REQUEST: &str = "X-S3lite-Source-Proxy-Request";
pub(crate) const SOURCE_REPLICATION_REQUEST: &str = "X-S3lite-Source-Replication-Request";
pub(crate) const SOURCE_REPLICATION_CHECK: &str = "X-S3lite-Source-Replication-Check";
pub(crate) const SOURCE_LEGAL_HOLD_TIMESTAMP: &str = "X-S3lite-Source-Replication-LegalHold-Timestamp";
pub(crate) const SOURCE_RETENTION_TIMESTAMP: &str = "X-S3lite-Source-Replication-Retention-Timestamp";
pub(crate) const SOURCE_TAGGING_TIMESTAMP: &str = "X-S3lite-Source-Replication-Tagging-Timestamp";

/// Whether the lower-case header name `lk` is one of the server's own (`x-s3lite-...`).
pub(crate) fn is_vendor_header(lk: &str) -> bool {
    lk.starts_with("x-s3lite-")
}
