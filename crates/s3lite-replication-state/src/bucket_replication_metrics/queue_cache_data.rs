use crate::prelude::*;
use crate::bucket_replication_metrics::in_queue_stats::InQueueStats;

//go:generate msgp -file $GOFILE

// rateMeasurement captures the transfer details for one bucket/target
//msgp:ignore rateMeasurement

// queueCacheData is the part of queueCache guarded by the embedded sync.RWMutex.
// TODO(port): Go embeds sync.RWMutex next to the fields; Rust folds the guarded fields into the lock.
pub struct QueueCacheData {
    pub sr_queue_stats: InQueueStats,
    pub bucket_stats: HashMap<String, InQueueStats>,
}
