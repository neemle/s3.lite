//! Contract of the inbound crate through its public API: the health endpoints' paths, the legacy cross-domain policy, the
//! POST policy condition operators, the copy-part range rules (S3 UploadPartCopy) and the update release-time static.
#![allow(non_snake_case)]
use s3lite_api::cmd::*;
use s3lite_api::vendor::time::GoTime;

#[test]
fn health_endpoint_paths_are_the_documented_ones() {
    assert_eq!(healthCheckPath, "/health");
    assert_eq!(healthCheckClusterPath, "/cluster");
    assert_eq!(healthCheckClusterReadPath, "/cluster/read");
}

#[test]
fn the_cross_domain_policy_is_served_for_the_legacy_entity_only() {
    assert_eq!(crossDomainXMLEntity, "/crossdomain.xml");
    assert!(crossDomainXML.contains("<allow-access-from domain=\"*\""));
}

#[test]
fn post_policy_conditions_compare_by_operator() {
    assert!(checkPolicyCond(policyCondEqual, "bucket", "bucket"));
    assert!(!checkPolicyCond(policyCondEqual, "bucket", "Bucket"));
    assert!(checkPolicyCond(policyCondStartsWith, "photos/2024/a.jpg", "photos/"));
    assert!(!checkPolicyCond(policyCondStartsWith, "docs/a.txt", "photos/"));
    assert!(!checkPolicyCond("unknown-op", "a", "a"));
}

#[test]
fn copy_part_range_needs_explicit_first_and_last_bytes() {
    let spec = parseCopyPartRangeSpec("bytes=3-10").unwrap().unwrap();
    assert_eq!((spec.Start, spec.End), (3, 10));
    assert!(parseCopyPartRangeSpec("bytes=-5").is_err(), "suffix ranges are rejected");
    assert!(checkCopyPartRangeWithSize(Some(&spec), 11).is_ok());
    assert!(checkCopyPartRangeWithSize(Some(&spec), 10).is_err(), "last byte beyond the source object");
    assert!(checkCopyPartRangeWithSize(None, 0).is_ok(), "no range copies the whole source");
}

#[test]
fn the_release_time_is_unset_until_start_up_reads_it() {
    assert!(currentReleaseTime.read().is_zero());
}
