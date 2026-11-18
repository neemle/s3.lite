//! The replication streams of a bucket: the diff of unreplicated versions and the backlog of failed entries.
use super::super::rest_kit::{AdminCall, AdminResult, Frame, StreamKind, json_line, pump, stream_reply};
use super::super::*;
use crate::pkg::policy;
use crate::prelude::*;
use bytes::Bytes;
use std::time::Duration;
use super::*;

/// How long a replication stream may be silent before it writes the filler that keeps the client connected.
const STREAM_TICK: Duration = Duration::from_millis(500);

/// The encoder of a stream of JSON lines: an item is a line, the idle tick a space.
pub fn json_lines<T: serde::Serialize>(frame: Frame<T>) -> Option<Bytes> {
    match frame {
        Frame::Item(entry) => json_line(&entry).map(Bytes::from),
        Frame::Idle => Some(Bytes::from_static(b" ")),
    }
}

impl AdminAPIHandlers {
    // ReplicationDiffHandler - POST /api/v1/buckets/{bucket}/replication/diff: the unreplicated versions of the bucket for a
    // remote target ARN, as JSON lines
    pub(crate) async fn replication_diff_handler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let (object_api, _) = c.auth(policy::REPLICATION_DIFF).await?;
        self.existing_bucket(&c, &object_api, &bucket).await?;
        let opts = extract_replicate_diff_opts(&query_values(&c));
        if !opts.arn.is_empty() && self.app.repl.bucket_target_sys.get_remote_bucket_target_by_arn(&c.ctx, &bucket, &opts.arn).empty() {
            return Err(c.fail_api(ERROR_CODES.to_api_err_with_err(ERR_INVALID_REQUEST, Some(&anyhow!("invalid arn : '{}'", opts.arn)))));
        }
        let diff_ch = get_replication_diff(self.app, &c.ctx, object_api, &bucket, opts).await.map_err(|err| c.fail_api(to_api_error(&c.ctx, err)))?;
        Ok(stream_reply(&c, StreamKind::JsonLines, move |out, ctx| async move {
            pump(&out, &ctx, diff_ch, STREAM_TICK, json_lines).await;
        }))
    }

    // ReplicationMRFHandler - GET /api/v1/buckets/{bucket}/replication/mrf: the entries of the MRF backlog of the bucket on
    // the node named by `node` (all nodes without it), as JSON lines
    pub async fn replication_mrf_handler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let (object_api, _) = c.auth(policy::REPLICATION_DIFF).await?;
        self.existing_bucket(&c, &object_api, &bucket).await?;
        let mrf_ch = self.app.notify.notification_sys.get_replication_mrf(&c.ctx, &bucket, &c.form("node")).await.map_err(|err| c.fail_api(to_api_error(&c.ctx, err)))?;
        Ok(stream_reply(&c, StreamKind::JsonLines, move |out, ctx| async move {
            pump(&out, &ctx, mrf_ch, STREAM_TICK, json_lines).await;
        }))
    }
}
