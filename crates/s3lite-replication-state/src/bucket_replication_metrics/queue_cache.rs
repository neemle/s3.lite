use parking_lot::RwLock as RWMutex;
use std::sync::atomic::Ordering;
use s3lite_types::reloc::replication::{
    InQueueMetric, QStat,
};
use crate::bucket_replication_metrics::queue_cache_data::QueueCacheData;

pub struct QueueCache {
    pub rw_mutex: RWMutex<QueueCacheData>, // mutex for queue stats
}

impl QueueCache {
    pub fn update(&self) {
        let queue_cache = self.rw_mutex.write();
        queue_cache.sr_queue_stats.update();
        for (_, stats) in queue_cache.bucket_stats.iter() {
            stats.update();
        }
    }

    pub fn get_bucket_stats(&self, bucket: &str) -> InQueueMetric {
        let queue_cache = self.rw_mutex.read();
        let Some(bucket_stats) = queue_cache.bucket_stats.get(bucket) else {
            return InQueueMetric::default();
        };
        InQueueMetric {
            curr: QStat { bytes: bucket_stats.now_bytes.load(Ordering::SeqCst) as f64, count: bucket_stats.now_count.load(Ordering::SeqCst) as f64 },
            max: QStat { bytes: bucket_stats.hist_bytes.max(), count: bucket_stats.hist_counts.max() },
            avg: QStat { bytes: bucket_stats.hist_bytes.mean(), count: bucket_stats.hist_counts.mean() },
        }
    }

    pub fn get_site_stats(&self) -> InQueueMetric {
        let queue_cache = self.rw_mutex.read();
        let site_stats = &queue_cache.sr_queue_stats;
        InQueueMetric {
            curr: QStat { bytes: site_stats.now_bytes.load(Ordering::SeqCst) as f64, count: site_stats.now_count.load(Ordering::SeqCst) as f64 },
            max: QStat { bytes: site_stats.hist_bytes.max(), count: site_stats.hist_counts.max() },
            avg: QStat { bytes: site_stats.hist_bytes.mean(), count: site_stats.hist_counts.mean() },
        }
    }
}
