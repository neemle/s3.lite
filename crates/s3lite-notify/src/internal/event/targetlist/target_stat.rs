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

// TargetStat is the stats of a single target.
#[derive(Debug, Clone, Default)]
pub struct TargetStat {
    pub current_send_calls: i64, // CurrentSendCalls is the number of concurrent async Send calls to all targets
    pub current_queue: usize,   // Populated if target has a store.
    pub total_events: i64,
    pub failed_events: i64, // Number of failed events per target
}
