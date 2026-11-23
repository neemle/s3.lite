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
use crate::cmd::admin_handlers::heal_resp::HealResp;

/// The reply of a heal call while the heal still runs: filler bytes every ten seconds, then the result of the heal.
pub(crate) struct HealStream {
    pub rx: mpsc::Receiver<HealResp>,
    pub ticker: tokio::time::Interval,
    pub ctx: Ctx,
    pub path: String,
    pub deployment_id: String,
    pub first: bool,
    pub done: bool,
}

impl HealStream {
pub(crate) async fn next(mut self) -> Option<(std::io::Result<Bytes>, HealStream)> {
        if self.done {
            return None;
        }
        if std::mem::take(&mut self.first) {
            return Some((Ok(Bytes::from_static(b" ")), self));
        }
        let chunk = tokio::select! {
            () = self.ctx.cancelled() => return None,
            // Send whitespace and keep connection open
            _ = self.ticker.tick() => Bytes::from_static(b" "),
            hr = self.rx.recv() => {
                self.done = true;
                hr?.body(&self.ctx, &self.path, &self.deployment_id)
            }
        };
        Some((Ok(chunk), self))
    }
}
