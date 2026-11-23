//! Process-state context `tiers`: Tier configuration manager and metrics.
#![warn(unused_must_use)]
use crate::cmd::hub_ports::TierManagerHandle;
use s3lite_metrics_types::tier_metrics::TierMetrics;
use s3lite_state::Svc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::collections::HashMap;
use parking_lot::RwLock as PLRwLock;
use std::sync::LazyLock;
use s3lite_promkit as prom;

s3lite_state::state_struct! {
    /// Tier configuration manager and metrics.
    pub struct TiersState {
        /// Was `static globalTierConfigMgr`.
        pub tier_config_mgr: Svc<dyn TierManagerHandle> = Svc::new();
        /// Was `static globalTierMetrics`.
        pub tier_metrics: LazyLock<TierMetrics> = LazyLock::new(|| TierMetrics {
    rw_mutex: PLRwLock::new(()),
    requests_count: PLRwLock::new(HashMap::new()),
    histogram: prom::HistogramVec::new(
        prom::HistogramOpts::new("tier_ttlb_seconds", "Time taken by requests served by warm tier")
            .buckets(vec![0.01, 0.1, 1.0, 2.0, 5.0, 10.0, 60.0, 5.0 * 60.0, 15.0 * 60.0, 30.0 * 60.0]),
        &["tier"],
    )
    .expect("tier_ttlb_seconds histogram"),
});
    }
}
