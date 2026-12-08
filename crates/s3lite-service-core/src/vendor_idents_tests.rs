//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::cmd::globals::{GLOBAL_OBJECT_PERF_BUCKET, GLOBAL_OBJECT_PERF_USER_METADATA};
use crate::cmd::EVENT_SOURCE;
use crate::cmd::HEALTH_CHECK_PATH_PREFIX;

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("service-core", &[
        ("GLOBAL_OBJECT_PERF_USER_METADATA", &GLOBAL_OBJECT_PERF_USER_METADATA),
        ("GLOBAL_OBJECT_PERF_BUCKET", &GLOBAL_OBJECT_PERF_BUCKET),
        ("HEALTH_CHECK_PATH_PREFIX", &HEALTH_CHECK_PATH_PREFIX),
        ("EVENT_SOURCE", &EVENT_SOURCE),
    ]);
}
