//! Items lowered out of `cmd/erasure/namespace_scan` so that the crates form a DAG (services split, phase A).

use s3lite_admin_types;
use rand::RngExt;
use rand::seq::SliceRandom;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;

/// The cycle a namespace scan belongs to and how deep it heals.
#[derive(Clone, Copy)]
pub struct ScanCycle {
    pub want_cycle: u32,
    pub heal_scan_mode: admin_types::HealScanMode,
}
