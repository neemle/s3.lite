//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::internal::grid::{ROUTE_LOCK_PATH, ROUTE_PATH, ROUTE_PREFIX};

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("grid", &[
        ("ROUTE_PATH", &ROUTE_PATH),
        ("ROUTE_PREFIX", &ROUTE_PREFIX),
        ("ROUTE_LOCK_PATH", &ROUTE_LOCK_PATH),
    ]);
}
