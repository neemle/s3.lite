//! Contract of the inbound crate through its public API: the health endpoints' paths, the legacy cross-domain policy, the
//! copy-part range rules (S3 UploadPartCopy).
use s3lite_api::cmd::{HEALTH_CHECK_CLUSTER_PATH, HEALTH_CHECK_CLUSTER_READ_PATH};
use base64::Engine as _;

#[test]
fn health_endpoint_paths_are_the_documented_ones() {
    assert_eq!(HEALTH_CHECK_CLUSTER_PATH, "/cluster");
    assert_eq!(HEALTH_CHECK_CLUSTER_READ_PATH, "/cluster/read");
}
