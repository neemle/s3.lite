//! AppState context `tiers`: Tier configuration manager and metrics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use parking_lot::{Mutex as PLMutex, RwLock as PLRwLock};
use std::sync::LazyLock;
use s3lite_promkit as prom;

s3lite_state::state_struct! {
    /// Tier configuration manager and metrics.
    pub struct TiersState {
        /// Was `static globalTierConfigMgr`.
        pub tier_config_mgr: Svc<TierConfigMgr> = Svc::new();
        /// Was `static globalTierMetrics`.
        pub tier_metrics: LazyLock<tierMetrics> = LazyLock::new(|| tierMetrics {
    RWMutex: PLRwLock::new(()),
    requestsCount: PLRwLock::new(HashMap::new()),
    histogram: prom::HistogramVec::new(
        prom::HistogramOpts::new("tier_ttlb_seconds", "Time taken by requests served by warm tier")
            .buckets(vec![0.01, 0.1, 1.0, 2.0, 5.0, 10.0, 60.0, 5.0 * 60.0, 15.0 * 60.0, 30.0 * 60.0]),
        &["tier"],
    )
    .expect("tier_ttlb_seconds histogram"),
});
    }
}
