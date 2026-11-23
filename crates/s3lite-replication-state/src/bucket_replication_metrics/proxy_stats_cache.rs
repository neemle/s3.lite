use crate::*;
use parking_lot::RwLock as RWMutex;
use crate::admin_types::ProxyMetric;
use crate::bucket_replication_metrics::proxy_stats_cache_data::ProxyStatsCacheData;
use crate::bucket_replication_metrics::constants::{GET_OBJECT_API, GET_OBJECT_TAGGING_API, HEAD_OBJECT_API, PUT_OBJECT_TAGGING_API, REMOVE_OBJECT_TAGGING_API};

pub struct ProxyStatsCache {
    pub rw_mutex: RWMutex<ProxyStatsCacheData>, // mutex for proxy stats
}

impl ProxyStatsCache {
    pub fn inc(&self, bucket: &str, api: ReplProxyAPI, is_err: bool) {
        let mut proxy_cache = self.rw_mutex.write();
        let mut bucket_stats = proxy_cache.bucket_stats.get(bucket).cloned().unwrap_or_default();
        if !Self::count_call(&mut bucket_stats, api, is_err) {
            return;
        }
        Self::count_call(&mut proxy_cache.sr_proxy_stats, api, is_err);
        proxy_cache.bucket_stats.insert(bucket.to_string(), bucket_stats);
    }

    /// Counts a proxied call; false when the API is not one that is proxied.
    fn count_call(stats: &mut ProxyMetric, api: ReplProxyAPI, is_err: bool) -> bool {
        let (total, failed_total) = if api == PUT_OBJECT_TAGGING_API {
            (&mut stats.put_tag_total, &mut stats.put_tag_failed_total)
        } else if api == GET_OBJECT_TAGGING_API {
            (&mut stats.get_tag_total, &mut stats.get_tag_failed_total)
        } else if api == REMOVE_OBJECT_TAGGING_API {
            (&mut stats.rmv_tag_total, &mut stats.rmv_tag_failed_total)
        } else if api == HEAD_OBJECT_API {
            (&mut stats.head_total, &mut stats.head_failed_total)
        } else if api == GET_OBJECT_API {
            (&mut stats.get_total, &mut stats.get_failed_total)
        } else {
            return false;
        };
        *(if is_err { failed_total } else { total }) += 1;
        true
    }

    pub fn get_bucket_stats(&self, bucket: &str) -> ProxyMetric {
        let proxy_cache = self.rw_mutex.read();
        let Some(bucket_stats) = proxy_cache.bucket_stats.get(bucket) else {
            return ProxyMetric::default();
        };
        ProxyMetric {
            put_tag_total: bucket_stats.put_tag_total,
            get_tag_total: bucket_stats.get_tag_total,
            rmv_tag_total: bucket_stats.rmv_tag_total,
            head_total: bucket_stats.head_total,
            get_total: bucket_stats.get_total,

            put_tag_failed_total: bucket_stats.put_tag_failed_total,
            get_tag_failed_total: bucket_stats.get_tag_failed_total,
            rmv_tag_failed_total: bucket_stats.rmv_tag_failed_total,
            head_failed_total: bucket_stats.head_failed_total,
            get_failed_total: bucket_stats.get_failed_total,
        }
    }

    pub fn get_site_stats(&self) -> ProxyMetric {
        let proxy_cache = self.rw_mutex.read();
        let site_stats = &proxy_cache.sr_proxy_stats;
        ProxyMetric {
            put_tag_total: site_stats.put_tag_total,
            get_tag_total: site_stats.get_tag_total,
            rmv_tag_total: site_stats.rmv_tag_total,
            head_total: site_stats.head_total,
            get_total: site_stats.get_total,
            put_tag_failed_total: site_stats.put_tag_failed_total,
            get_tag_failed_total: site_stats.get_tag_failed_total,
            rmv_tag_failed_total: site_stats.rmv_tag_failed_total,
            head_failed_total: site_stats.head_failed_total,
            get_failed_total: site_stats.get_failed_total,
        }
    }
}
