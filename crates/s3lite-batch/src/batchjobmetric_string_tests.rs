//! The name a batch job metric prints for its kind.
#![warn(unused_must_use)]
use super::*;

#[test]
fn a_batch_job_metric_prints_the_name_of_its_kind() {
    assert_eq!(BatchJobMetric(0).string(), "Replication");
    assert_eq!(BatchJobMetric(1).string(), "KeyRotation");
    assert_eq!(BatchJobMetric(2).string(), "Expire");
    assert_eq!(BatchJobMetric(3).string(), "batchJobMetric(3)", "a kind this build does not know is printed by its number");
}