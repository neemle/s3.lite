//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::vendor_names::{CHECK_REPLICATION_READY, ERROR_CODE, ERROR_DESC, FORCE_DELETE, REPLICATION_READY, SOURCE_DELETE_MARKER, SOURCE_ETAG, SOURCE_LEGAL_HOLD_TIMESTAMP, SOURCE_MTIME, SOURCE_PROXY_REQUEST, SOURCE_REPLICATION_CHECK, SOURCE_REPLICATION_REQUEST, SOURCE_RETENTION_TIMESTAMP, SOURCE_TAGGING_TIMESTAMP};

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("s3client", &[
        ("REPLICATION_READY", &REPLICATION_READY),
        ("ERROR_CODE", &ERROR_CODE),
        ("ERROR_DESC", &ERROR_DESC),
        ("FORCE_DELETE", &FORCE_DELETE),
        ("CHECK_REPLICATION_READY", &CHECK_REPLICATION_READY),
        ("SOURCE_DELETE_MARKER", &SOURCE_DELETE_MARKER),
        ("SOURCE_MTIME", &SOURCE_MTIME),
        ("SOURCE_ETAG", &SOURCE_ETAG),
        ("SOURCE_PROXY_REQUEST", &SOURCE_PROXY_REQUEST),
        ("SOURCE_REPLICATION_REQUEST", &SOURCE_REPLICATION_REQUEST),
        ("SOURCE_REPLICATION_CHECK", &SOURCE_REPLICATION_CHECK),
        ("SOURCE_LEGAL_HOLD_TIMESTAMP", &SOURCE_LEGAL_HOLD_TIMESTAMP),
        ("SOURCE_RETENTION_TIMESTAMP", &SOURCE_RETENTION_TIMESTAMP),
        ("SOURCE_TAGGING_TIMESTAMP", &SOURCE_TAGGING_TIMESTAMP),
    ]);
}
