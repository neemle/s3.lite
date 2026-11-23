use crate::prelude::*;
use crate::*;
use crate::prelude::Arc;
use crate::admin_types;

/// The per-entry heal callback of `listAndHeal`: Go's `healEntry func(bucket string, entry metaCacheEntry, scanMode) error`,
/// asynchronous because healing an entry does storage I/O (the lister awaits it, nothing blocks a worker thread).
pub type HealEntryFn = Arc<dyn Fn(String, MetaCacheEntry, admin_types::HealScanMode) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;
