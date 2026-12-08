//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::metrics::{SRV_COLLECTOR_NAME, SRV_NAMESPACE};
use crate::metrics_v2::{BUCKET_METRIC_NAMESPACE, CLUSTER_METRIC_NAMESPACE, HEAL_METRIC_NAMESPACE, INTER_NODE_METRIC_NAMESPACE, S3_METRIC_NAMESPACE, SRV_METRIC_NAMESPACE};

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("metrics", &[
        ("SRV_NAMESPACE", &SRV_NAMESPACE),
        ("SRV_COLLECTOR_NAME", &SRV_COLLECTOR_NAME),
        ("BUCKET_METRIC_NAMESPACE", &BUCKET_METRIC_NAMESPACE),
        ("CLUSTER_METRIC_NAMESPACE", &CLUSTER_METRIC_NAMESPACE),
        ("HEAL_METRIC_NAMESPACE", &HEAL_METRIC_NAMESPACE),
        ("INTER_NODE_METRIC_NAMESPACE", &INTER_NODE_METRIC_NAMESPACE),
        ("SRV_METRIC_NAMESPACE", &SRV_METRIC_NAMESPACE),
        ("S3_METRIC_NAMESPACE", &S3_METRIC_NAMESPACE),
    ]);
}
