//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../../../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use super::target::NAME_PREFIX;
use crate::internal::logger::target::kafka::KAFKA_NAME;
use super::constants::{SRV_DEPLOYMENT_ID, SRV_VERSION, WEBHOOK_EVENT_PAYLOAD_COUNT};

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("logsink", &[
        ("WEBHOOK_EVENT_PAYLOAD_COUNT", &WEBHOOK_EVENT_PAYLOAD_COUNT),
        ("SRV_VERSION", &SRV_VERSION),
        ("SRV_DEPLOYMENT_ID", &SRV_DEPLOYMENT_ID),
        ("HTTP_NAME_PREFIX", &NAME_PREFIX),
        ("KAFKA_NAME", &KAFKA_NAME),
    ]);
}
