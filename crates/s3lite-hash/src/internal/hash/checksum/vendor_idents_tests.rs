//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use super::{SRV_MULTIPART_CHECKSUM, SRV_MULTIPART_CHECKSUM_TYPE};

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("hash", &[
        ("SRV_MULTIPART_CHECKSUM", &SRV_MULTIPART_CHECKSUM),
        ("SRV_MULTIPART_CHECKSUM_TYPE", &SRV_MULTIPART_CHECKSUM_TYPE),
    ]);
}
