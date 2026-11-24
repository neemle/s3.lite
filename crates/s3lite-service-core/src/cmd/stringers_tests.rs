//! The names of the numbered kinds of the pool layer: the name of each kind, and a number of no kind.
use super::{RebalStatus, RebalanceMetric};

#[test]
fn a_rebalance_metric_is_named_and_a_number_of_no_metric_is_shown_as_it_is() {
    assert_eq!(RebalanceMetric(0).to_string(), "RebalanceBuckets");
    assert_eq!(RebalanceMetric(4).string(), "SaveMetadata");
    assert_eq!(RebalanceMetric(9).to_string(), "rebalanceMetric(9)");
}

#[test]
fn a_rebalance_status_is_named_and_a_number_of_no_status_is_shown_as_it_is() {
    assert_eq!(RebalStatus(1).to_string(), "Started");
    assert_eq!(RebalStatus(4).string(), "Failed");
    assert_eq!(RebalStatus(9).to_string(), "rebalStatus(9)");
}
