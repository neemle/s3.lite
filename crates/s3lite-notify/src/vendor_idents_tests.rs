//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::internal::event::target::mqtt::STORE_PREFIX;

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("notify", &[
        #[cfg(feature = "amqp")]
        ("BUCKET_HEADER", &crate::internal::event::target::amqp::BUCKET_HEADER),
        #[cfg(feature = "amqp")]
        ("EVENT_HEADER", &crate::internal::event::target::amqp::EVENT_HEADER),
        ("STORE_PREFIX", &STORE_PREFIX),
    ]);
}
