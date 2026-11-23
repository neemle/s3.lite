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

// Target - event target interface (Go `event.Target`); the root crate re-exports it as `ports::events::EventTarget`.
pub trait EventTarget: Send + Sync {
    fn id(&self) -> TargetID;
    fn is_active(&self) -> Result<bool>;
    fn save(&self, event: Event) -> Result<()>;
    fn send_from_store(&self, key: store::Key) -> Result<()>;
    fn close(&self) -> Result<()>;
    fn store(&self) -> Option<&dyn store::Store<Event>>;
}
