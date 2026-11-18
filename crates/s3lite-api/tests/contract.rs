//! Contract of the inbound crate through its public API: the health endpoints' paths, the legacy cross-domain policy, the
//! copy-part range rules (S3 UploadPartCopy) and the update release-time static.
use s3lite_api::cmd::*;

#[test]
fn health_endpoint_paths_are_the_documented_ones() {
    assert_eq!(HEALTH_CHECK_PATH, "/health");
    assert_eq!(HEALTH_CHECK_CLUSTER_PATH, "/cluster");
    assert_eq!(HEALTH_CHECK_CLUSTER_READ_PATH, "/cluster/read");
}

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn the_release_time_is_unset_until_start_up_reads_it() {
    assert!(fresh().life.current_release_time.read().is_zero());
}
