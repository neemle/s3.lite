use parking_lot::RwLock as PlRwLock;
use s3lite_bucket_rules::internal::event::{Event, TargetID, TargetIDSet, TargetLookup};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio_util::sync::CancellationToken;
use crate::internal::{logger, store};
use s3lite_ctx::Ctx;
use crate::internal::event::targetlist::target_stat::TargetStat;

// Stats is a collection of stats for multiple targets.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub total_events: i64, // Deprecated
    pub events_skipped: i64,
    pub current_queued_calls: i64, // Deprecated
    pub events_errors_total: i64,  // Deprecated
    pub current_send_calls: i64,   // Deprecated

    pub target_stats: HashMap<TargetID, TargetStat>,
}
