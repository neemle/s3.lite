//! Items lowered out of `cmd/erasure_healing/part_01_healing_metric` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use s3lite_metacache::cmd::MetaCacheEntry;
use anyhow::Result;
use s3lite_admin_types as admin_types;

/// The per-entry heal callback of `listAndHeal`: Go's `healEntry func(bucket string, entry metaCacheEntry, scanMode) error`,
/// asynchronous because healing an entry does storage I/O (the lister awaits it, nothing blocks a worker thread).
pub type HealEntryFn = Arc<dyn Fn(String, MetaCacheEntry, admin_types::HealScanMode) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;

/// What `list_and_heal` lists and how deep it heals.
pub struct HealListing<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub recursive: bool,
    pub scan_mode: admin_types::HealScanMode,
}
