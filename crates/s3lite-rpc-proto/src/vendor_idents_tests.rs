//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::cmd::peer_rest_common::{PEER_REST_PATH, PEER_REST_PREFIX};
use crate::cmd::storage_rest_common::STORAGE_REST_PREFIX;

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("rpc-proto", &[
        ("PEER_REST_PREFIX", &PEER_REST_PREFIX),
        ("PEER_REST_PATH", &PEER_REST_PATH),
        ("STORAGE_REST_PREFIX", &STORAGE_REST_PREFIX),
    ]);
}
