//! AppState context `tiers`: Tier configuration manager and metrics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use parking_lot::{Mutex as PLMutex, RwLock as PLRwLock};
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU64, AtomicBool};
use crate::pkg::certs;
use crate::pkg::env;
use crate::pkg::net as xnet;
use crate::pkg::set;
use crate::internal::bpool;
use crate::internal::bucket::bandwidth;
use crate::internal::config;
use crate::internal::config::browser;
use crate::internal::grid;
use crate::internal::handlers;
use crate::internal::kms;
use crate::internal::auth;
use crate::internal::config::callhome;
use crate::internal::config::compress;
use crate::internal::config::dns;
use crate::internal::config::drive;
use crate::internal::config::identity::plugin as idplugin;
use crate::internal::config::policy::plugin as polplugin;
use crate::internal::config::storageclass;
use crate::internal::config::subnet;
use crate::internal::http as xhttp;
use crate::internal::config::lambda::event as levent;
use crate::internal::event;
use crate::internal::pubsub;
use crate::madmin;
use crate::s3_client as s3c;
use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use std::sync::LazyLock;
use crate::internal::crypto;
use crate::internal::hash;
use crate::vendor::prometheus;
use base64::Engine;

s3lite_state::state_struct! {
    /// Tier configuration manager and metrics.
    pub struct TiersState {
        /// Was `static globalTierConfigMgr`.
        pub tier_config_mgr: Svc<TierConfigMgr> = Svc::new();
        /// Was `static globalTierMetrics`.
        pub tier_metrics: LazyLock<tierMetrics> = LazyLock::new(|| tierMetrics {
    RWMutex: PLRwLock::new(()),
    requestsCount: PLRwLock::new(HashMap::new()),
    histogram: prometheus::NewHistogramVec(
        prometheus::HistogramOpts {
            Name: "tier_ttlb_seconds".to_string(),
            Help: "Time taken by requests served by warm tier".to_string(),
            Buckets: vec![0.01, 0.1, 1.0, 2.0, 5.0, 10.0, 60.0, 5.0 * 60.0, 15.0 * 60.0, 30.0 * 60.0],
            ..Default::default()
        },
        &["tier"],
    ),
});
    }
}
