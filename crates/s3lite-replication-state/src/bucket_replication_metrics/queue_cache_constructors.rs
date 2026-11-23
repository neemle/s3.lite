use crate::prelude::*;
use parking_lot::RwLock as RWMutex;
use std::sync::atomic::AtomicI64;
use s3lite_types::reloc::replication::RunningStat;
use crate::bucket_replication_metrics::queue_cache_data::QueueCacheData;
use crate::bucket_replication_metrics::queue_cache::QueueCache;
use crate::bucket_replication_metrics::in_queue_stats::InQueueStats;
use crate::bucket_replication_metrics::proxy_stats_cache_data::ProxyStatsCacheData;
use crate::bucket_replication_metrics::proxy_stats_cache::ProxyStatsCache;

pub fn new_queue_cache() -> QueueCache {
    QueueCache {
        rw_mutex: RWMutex::new(QueueCacheData {
            bucket_stats: HashMap::new(),
            sr_queue_stats: new_in_queue_stats(),
        }),
    }
}

pub fn new_in_queue_stats() -> InQueueStats {
    InQueueStats {
        now_bytes: AtomicI64::new(0),
        now_count: AtomicI64::new(0),
        hist_counts: RunningStat::default(),
        hist_bytes: RunningStat::default(),
    }
}

pub fn new_proxy_stats_cache() -> ProxyStatsCache {
    ProxyStatsCache {
        rw_mutex: RWMutex::new(ProxyStatsCacheData {
            bucket_stats: HashMap::new(),
            ..Default::default()
        }),
    }
}
