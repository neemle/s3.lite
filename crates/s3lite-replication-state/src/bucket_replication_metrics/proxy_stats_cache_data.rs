use crate::prelude::*;
use crate::admin_types::ProxyMetric;

// proxyStatsCacheData is the part of proxyStatsCache guarded by the embedded sync.RWMutex.
#[derive(Default)]
pub struct ProxyStatsCacheData {
    pub sr_proxy_stats: ProxyMetric,
    pub bucket_stats: HashMap<String, ProxyMetric>,
}
