//! The vendor-derived header names the client speaks, resolved once from the active vendor profile.
use s3lite_kernel::domain::kernel::vendor_ident::Ident;

pub(crate) static REPLICATION_READY: Ident = Ident::header("replication-ready");
pub(crate) static ERROR_CODE: Ident = Ident::header("error-code");
pub(crate) static ERROR_DESC: Ident = Ident::header("error-desc");
pub(crate) static FORCE_DELETE: Ident = Ident::header_canonical("Force-Delete");
pub(crate) static CHECK_REPLICATION_READY: Ident = Ident::header_canonical("Check-Replication-Ready");
pub(crate) static SOURCE_DELETE_MARKER: Ident = Ident::header_canonical("Source-DeleteMarker");
pub(crate) static SOURCE_MTIME: Ident = Ident::header_canonical("Source-Mtime");
pub(crate) static SOURCE_ETAG: Ident = Ident::header_canonical("Source-Etag");
pub(crate) static SOURCE_PROXY_REQUEST: Ident = Ident::header_canonical("Source-Proxy-Request");
pub(crate) static SOURCE_REPLICATION_REQUEST: Ident = Ident::header_canonical("Source-Replication-Request");
pub(crate) static SOURCE_REPLICATION_CHECK: Ident = Ident::header_canonical("Source-Replication-Check");
pub(crate) static SOURCE_LEGAL_HOLD_TIMESTAMP: Ident = Ident::header_canonical("Source-Replication-LegalHold-Timestamp");
pub(crate) static SOURCE_RETENTION_TIMESTAMP: Ident = Ident::header_canonical("Source-Replication-Retention-Timestamp");
pub(crate) static SOURCE_TAGGING_TIMESTAMP: Ident = Ident::header_canonical("Source-Replication-Tagging-Timestamp");

/// Whether the lower-case header name `lk` is one of the vendor's own (`x-{vendor}-...`).
pub(crate) fn is_vendor_header(lk: &str) -> bool {
    lk.starts_with(s3lite_kernel::domain::kernel::vendor::active().header_prefix())
}
