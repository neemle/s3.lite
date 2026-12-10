//! Header names are on the wire, so the compatibility profile does not touch them: with the vendor name of the original server
//! installed (in a process of its own), every name of the HTTP layer is the product's own.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_http::internal::http as x;
use vendor_fixture::{compat_vendor_name, install_compat};

#[test]
fn every_name_is_the_products_own_under_the_profile() {
    install_compat();
    let table = [
        ("SRV_DEPLOYMENT_ID", x::SRV_DEPLOYMENT_ID),
        ("SRV_PEER_CALL", x::SRV_PEER_CALL),
        ("SRV_SERVER_STATUS", x::SRV_SERVER_STATUS),
        ("SRV_FORCE_DELETE", x::SRV_FORCE_DELETE),
        ("SRV_FORCE_CREATE", x::SRV_FORCE_CREATE),
        ("SRV_SOURCE_M_TIME", x::SRV_SOURCE_M_TIME),
        ("SRV_SOURCE_E_TAG", x::SRV_SOURCE_E_TAG),
        ("SRV_WRITE_QUORUM", x::SRV_WRITE_QUORUM),
        ("SRV_READ_QUORUM", x::SRV_READ_QUORUM),
        ("SRV_STORAGE_CLASS_DEFAULTS", x::SRV_STORAGE_CLASS_DEFAULTS),
        ("SRV_HEALING_DRIVES", x::SRV_HEALING_DRIVES),
        ("SRV_SOURCE_DELETE_MARKER", x::SRV_SOURCE_DELETE_MARKER),
        ("SRV_SOURCE_DELETE_MARKER_DELETE", x::SRV_SOURCE_DELETE_MARKER_DELETE),
        ("SRV_DELETE_REPLICATION_STATUS", x::SRV_DELETE_REPLICATION_STATUS),
        ("SRV_DELETE_MARKER_REPLICATION_STATUS", x::SRV_DELETE_MARKER_REPLICATION_STATUS),
        ("SRV_SOURCE_PROXY_REQUEST", x::SRV_SOURCE_PROXY_REQUEST),
        ("SRV_SOURCE_REPLICATION_REQUEST", x::SRV_SOURCE_REPLICATION_REQUEST),
        ("SRV_SOURCE_REPLICATION_CHECK", x::SRV_SOURCE_REPLICATION_CHECK),
        ("SRV_REPLICATION_RESET_STATUS", x::SRV_REPLICATION_RESET_STATUS),
        ("SRV_TARGET_REPLICATION_READY", x::SRV_TARGET_REPLICATION_READY),
        ("SRV_CHECK_DM_REPLICATION_READY", x::SRV_CHECK_DM_REPLICATION_READY),
        ("SRV_SOURCE_TAGGING_TIMESTAMP", x::SRV_SOURCE_TAGGING_TIMESTAMP),
        ("SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP", x::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP),
        ("SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP", x::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP),
        ("SRV_TAGGING_PROXIED", x::SRV_TAGGING_PROXIED),
        ("SRV_REPLICATION_ACTUAL_OBJECT_SIZE", x::SRV_REPLICATION_ACTUAL_OBJECT_SIZE),
        ("SRV_TRANSITION", x::SRV_TRANSITION),
        ("SRV_COMPRESSED", x::SRV_COMPRESSED),
        ("SRV_TIME", x::SRV_TIME),
        ("SRV_TIME_CANONICAL", x::SRV_TIME_CANONICAL),
        ("SRV_REPLICATION_SSE_SEALED_KEY", x::SRV_REPLICATION_SSE_SEALED_KEY),
        ("SRV_REPLICATION_SSE_SEAL_ALGORITHM", x::SRV_REPLICATION_SSE_SEAL_ALGORITHM),
        ("SRV_REPLICATION_SSE_IV", x::SRV_REPLICATION_SSE_IV),
        ("SRV_REPLICATION_ENCRYPTED_MULTIPART", x::SRV_REPLICATION_ENCRYPTED_MULTIPART),
        ("SRV_USER_META_PREFIX", x::SRV_USER_META_PREFIX),
        ("SRV_FANOUT_LIST", x::SRV_FANOUT_LIST),
        ("SRV_ORIGIN_ENDPOINT", x::SRV_ORIGIN_ENDPOINT),
        ("SRV_PREFIXES_TOTAL", x::SRV_PREFIXES_TOTAL),
        ("SRV_VERSIONS", x::SRV_VERSIONS),
        ("SRV_VERSIONS_COUNT", x::SRV_VERSIONS_COUNT),
        ("SRV_VERSIONS_SIZE", x::SRV_VERSIONS_SIZE),
    ];
    let theirs = compat_vendor_name();
    for (name, header) in table {
        let folded = header.to_ascii_lowercase();
        assert!(folded.starts_with("x-s3lite-"), "{name}: {header}");
        assert!(!folded.contains(&theirs), "{name}: {header}");
    }
}
