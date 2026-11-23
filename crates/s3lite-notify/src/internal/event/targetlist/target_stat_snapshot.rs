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

#[derive(Debug, Clone, Default)]
pub(crate) struct TargetStatSnapshot {
    // The number of concurrent async Send calls per targets
    pub current_send_calls: i64,
    // The number of total events per target
    pub total_events: i64,
    // The number of failed events per target
    pub failed_events: i64,
}
