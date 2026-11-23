use crate::*;

pub(super) const ENV_REBALANCE_WORKERS: &str = "_S3LITE_REBALANCE_WORKERS";

pub const REBAL_SAVE_STATS: RebalSaveOpts = RebalSaveOpts(0);

pub const REBAL_SAVE_STOPPED_AT: RebalSaveOpts = RebalSaveOpts(1);

pub const REBALANCE_METRIC_REBALANCE_BUCKETS: RebalanceMetric = RebalanceMetric(0);

pub const REBALANCE_METRIC_REBALANCE_BUCKET: RebalanceMetric = RebalanceMetric(1);

pub const REBALANCE_METRIC_REBALANCE_OBJECT: RebalanceMetric = RebalanceMetric(2);

pub const REBALANCE_METRIC_REBALANCE_REMOVE_OBJECT: RebalanceMetric = RebalanceMetric(3);

pub const REBALANCE_METRIC_SAVE_METADATA: RebalanceMetric = RebalanceMetric(4);
