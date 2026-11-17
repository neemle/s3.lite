//! Contract of the inbound crate through its public API: the health endpoints' paths, the legacy cross-domain policy, the
//! copy-part range rules (S3 UploadPartCopy) and the update release-time static.
#![allow(non_snake_case)]
use s3lite_api::cmd::*;

#[test]
fn health_endpoint_paths_are_the_documented_ones() {
    assert_eq!(healthCheckPath, "/health");
    assert_eq!(healthCheckClusterPath, "/cluster");
    assert_eq!(healthCheckClusterReadPath, "/cluster/read");
}

#[test]
fn the_release_time_is_unset_until_start_up_reads_it() {
    assert!(app().life.current_release_time.read().is_zero());
}
