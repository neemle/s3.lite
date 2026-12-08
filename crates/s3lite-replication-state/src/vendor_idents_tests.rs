//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::bucket_targets::REPLICATION_APP_NAME;

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("replication-state", &[
        ("REPLICATION_APP_NAME", &REPLICATION_APP_NAME),
    ]);
}
