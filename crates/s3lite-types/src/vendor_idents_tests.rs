//! The stored names of this crate that follow the vendor name: the original under the compatibility profile (from the
//! fixture), the same name with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::cmd::xl_storage_format_v1::{XL_V1_SECTION_JSON, XL_V1_SECTION_MSGP};

#[test]
fn the_stored_names_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("types", &[
        ("XL_V1_SECTION_JSON", &XL_V1_SECTION_JSON),
        ("XL_V1_SECTION_MSGP", &XL_V1_SECTION_MSGP),
    ]);
}
