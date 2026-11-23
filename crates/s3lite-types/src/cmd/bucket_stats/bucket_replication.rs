use std::collections::HashMap;
use crate::cmd::bucket_stats::BucketReplicationStats;

pub fn new_bucket_replication_stats() -> Box<BucketReplicationStats> {
    Box::new(BucketReplicationStats {
        stats: HashMap::new(),
        ..Default::default()
    })
}
