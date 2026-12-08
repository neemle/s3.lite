//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::reloc::iam::SRV_USERS_SYS_TYPE;
use crate::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("types", &[
        ("REPLICATION_SSEC_CHECKSUM_HEADER", &REPLICATION_SSEC_CHECKSUM_HEADER),
        ("SRV_USERS_SYS_TYPE", &SRV_USERS_SYS_TYPE),
    ]);
}
