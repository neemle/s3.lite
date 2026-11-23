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
use crate::cmd::admin_handlers::metrics_params::MetricsParams;

/// The metrics of a streaming reply: one JSON report per interval until `n` reports are sent or the client is gone.
pub(crate) struct MetricsStream {
    pub app: &'static AppState,
    pub ctx: Ctx,
    pub params: MetricsParams,
    pub ticker: tokio::time::Interval,
    pub left: i64,
    pub first: bool,
}

impl MetricsStream {
/// Collects one report from this node and the others.
    async fn report(&self) -> RealtimeMetrics {
        let mut metrics = RealtimeMetrics::default();
        let m_local = collect_local_metrics(self.app, self.params.types.clone(), &self.params.opts).await;
        metrics.merge(Some(&m_local));
        // Allow half the interval for collecting remote...
        let cctx = self.ctx.with_timeout(self.params.interval / 2);
        let m_remote = collect_remote_metrics(&self.app.notify, self.app.host_ports(), &cctx, self.params.types.clone(), &self.params.opts).await;
        cctx.cancel();
        metrics.merge(Some(&m_remote));
        if !self.params.by_host {
            metrics.by_host = Default::default();
        }
        if !self.params.by_disk {
            metrics.realtime_metrics.by_disk = Default::default();
        }
        metrics.realtime_metrics.final_ = self.left <= 1;
        metrics
    }

/// The next report as a line of JSON; `None` once the stream is over.
    pub(crate) async fn next(mut self) -> Option<(std::io::Result<bytes::Bytes>, MetricsStream)> {
        if self.left <= 0 {
            return None;
        }
        if !std::mem::take(&mut self.first) {
            tokio::select! {
                _ = self.ticker.tick() => {}
                () = self.ctx.cancelled() => return None,
            }
        }
        let mut line = serde_json::to_vec(&self.report().await).expect("the metrics are plain data");
        line.push(b'\n');
        self.left -= 1;
        Some((Ok(line.into()), self))
    }
}
