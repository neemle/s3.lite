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

// TargetStore is a shallow version of a target.Store
pub trait TargetStore: Send + Sync {
    fn length(&self) -> usize;
}
