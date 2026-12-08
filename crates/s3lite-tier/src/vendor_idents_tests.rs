//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::tier::{TIER_CFG_REFRESH_AT_HDR, TIER_CLIENT_PREFIX};

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_header_parity("tier", &[
        ("TIER_CFG_REFRESH_AT_HDR", &TIER_CFG_REFRESH_AT_HDR),
        ("TIER_CLIENT_PREFIX", &TIER_CLIENT_PREFIX),
    ]);
}
