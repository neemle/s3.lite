//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::batch_replicate::BATCH_JOB_REPLICATE_RESOURCE_REMOTE_NAME;

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("batch", &[
        ("BATCH_JOB_REPLICATE_RESOURCE_REMOTE_NAME", &BATCH_JOB_REPLICATE_RESOURCE_REMOTE_NAME),
    ]);
}
