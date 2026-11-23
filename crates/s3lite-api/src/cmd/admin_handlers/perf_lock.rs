use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;

/// The namespace lock of a speed test: released when dropped.
pub(crate) struct PerfLock {
    pub(super) lock: Arc<dyn RWLocker>,
    pub(super) held: LockContext,
}

impl PerfLock {
/// The context of the lock: it ends when the lock is lost.
    pub fn ctx(&self) -> Ctx {
        self.held.context()
    }
}

impl Drop for PerfLock {
    fn drop(&mut self) {
        self.lock.unlock_exclusive(self.held.clone());
    }
}
