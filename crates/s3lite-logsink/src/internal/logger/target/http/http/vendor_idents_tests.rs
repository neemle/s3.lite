//! The stored names of this crate that follow the vendor name: the original under the compatibility profile (from the
//! fixture), the same name with the vendor name of the default profile under that one.
#[path = "../../../../../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use super::target::QUEUE_DIR_PREFIX;
use crate::internal::logger::target::kafka::KAFKA_QUEUE_DIR_NAME;

#[test]
fn the_stored_names_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("logsink", &[
        ("HTTP_QUEUE_DIR_PREFIX", &QUEUE_DIR_PREFIX),
        ("KAFKA_QUEUE_DIR_NAME", &KAFKA_QUEUE_DIR_NAME),
    ]);
}
