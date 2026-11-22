//! Items lowered out of `cmd/xl_storage_host` so that the crates form a DAG (services split, phase A).

use crate::cmd::AppState;
use s3lite_ctx::Ctx;
use s3lite_xl_storage::host::{NsScanRequest, TraceBus, WalkDirWriter, XlStorageHost};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The host of the drives of the running server: reads the live state it was built over on every call.
#[derive(Clone, Copy)]
pub struct RootXlStorageHost {
    pub app: &'static AppState,
}

impl RootXlStorageHost {
    /// The host over a process state (built by the composition root).
    pub fn of(app: &'static AppState) -> Self {
        Self { app }
    }
}
