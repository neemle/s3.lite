//! The stored names of this crate that follow the vendor name: the original under the compatibility profile (from the
//! fixture), the same name with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::internal::event::target::mqtt::STORE_PREFIX;

#[test]
fn the_stored_names_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("notify", &[("STORE_PREFIX", &STORE_PREFIX)]);
}
