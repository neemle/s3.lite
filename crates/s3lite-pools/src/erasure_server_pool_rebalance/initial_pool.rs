use s3lite_time::Timestamp;
use crate::erasure_server_pool_rebalance::rebalance_stats::RebalanceStats;
use crate::erasure_server_pool_rebalance::constants::REBAL_STARTED;
use crate::erasure_server_pool_rebalance::rebalance_info::RebalanceInfo;
use crate::erasure_server_pool_rebalance::pool_space::PoolSpace;

// The statistics of a pool when a rebalance starts; a pool with less free space than the goal takes part.
pub fn initial_pool_stats(buckets: &[String], space: &PoolSpace, percent_free_goal: f64, now: Timestamp) -> RebalanceStats {
    let mut stats = RebalanceStats {
        buckets: buckets.to_vec(),
        rebalanced_buckets: Vec::with_capacity(buckets.len()),
        init_free_space: space.available_space,
        init_capacity: space.total_space,
        ..Default::default()
    };
    let percent_free = space.available_space as f64 / space.total_space as f64;
    if percent_free < percent_free_goal {
        stats.participating = true;
        stats.info = RebalanceInfo {
            start_time: now,
            status: REBAL_STARTED,
            ..Default::default()
        };
    }
    stats
}
