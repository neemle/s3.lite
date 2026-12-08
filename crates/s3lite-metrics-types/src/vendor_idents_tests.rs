//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::metrics_v2_node_collector::NODE_METRIC_NAMESPACE;
use crate::metrics_v3_types_collector_path::METRIC_PREFIX;

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("metrics-types", &[
        ("NODE_METRIC_NAMESPACE", &NODE_METRIC_NAMESPACE),
        ("METRIC_PREFIX", &METRIC_PREFIX),
    ]);
}
