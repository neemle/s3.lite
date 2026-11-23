use crate::prelude::*;
use crate::admin_types::ProxyMetric;

// proxyStatsCacheData is the part of proxyStatsCache guarded by the embedded sync.RWMutex.
// TODO(port): Go embeds sync.RWMutex next to the fields and uses sync/atomic on the counters;
// Rust folds the guarded fields into the lock, so the counters are plain u64 under it.
#[derive(Default)]
pub struct ProxyStatsCacheData {
    pub sr_proxy_stats: ProxyMetric,
    pub bucket_stats: HashMap<String, ProxyMetric>,
}
