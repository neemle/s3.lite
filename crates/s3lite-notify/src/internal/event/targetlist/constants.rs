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

// pkg/workers

pub(crate) const LOG_SUBSYS: &str = "notify";

// The maximum allowed number of concurrent Send() calls to all configured notifications targets
pub(crate) const MAX_CONCURRENT_ASYNC_SEND: usize = 50000;
