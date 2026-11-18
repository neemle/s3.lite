//! The replication streams of a bucket: the diff of unreplicated versions and the backlog of failed entries.
use super::super::rest_kit::{AdminCall, AdminResult, Frame, StreamKind, json_line, pump, stream_reply};
use super::super::*;
use crate::pkg::policy;
use crate::prelude::*;
use bytes::Bytes;
use std::time::Duration;
use super::*;

/// How long a replication stream may be silent before it writes the filler that keeps the client connected.
const streamTick: Duration = Duration::from_millis(500);

/// The encoder of a stream of JSON lines: an item is a line, the idle tick a space.
pub fn jsonLines<T: serde::Serialize>(frame: Frame<T>) -> Option<Bytes> {
    match frame {
        Frame::Item(entry) => json_line(&entry).map(Bytes::from),
        Frame::Idle => Some(Bytes::from_static(b" ")),
    }
}

impl adminAPIHandlers {
    // ReplicationDiffHandler - POST /api/v1/buckets/{bucket}/replication/diff: the unreplicated versions of the bucket for a
    // remote target ARN, as JSON lines
    pub(crate) async fn ReplicationDiffHandler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let (objectAPI, _) = c.auth(policy::ReplicationDiff).await?;
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        let opts = extractReplicateDiffOpts(&queryValues(&c));
        if !opts.ARN.is_empty() && self.app.repl.bucket_target_sys.GetRemoteBucketTargetByArn(&c.ctx, &bucket, &opts.ARN).Empty() {
            return Err(c.fail_api(errorCodes.ToAPIErrWithErr(ErrInvalidRequest, Some(&anyhow!("invalid arn : '{}'", opts.ARN)))));
        }
        let diffCh = getReplicationDiff(self.app, &c.ctx, objectAPI, &bucket, opts).await.map_err(|err| c.fail_api(toAPIError(&c.ctx, err)))?;
        Ok(stream_reply(&c, StreamKind::JsonLines, move |out, ctx| async move {
            pump(&out, &ctx, diffCh, streamTick, jsonLines).await;
        }))
    }

    // ReplicationMRFHandler - GET /api/v1/buckets/{bucket}/replication/mrf: the entries of the MRF backlog of the bucket on
    // the node named by `node` (all nodes without it), as JSON lines
    pub async fn ReplicationMRFHandler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let (objectAPI, _) = c.auth(policy::ReplicationDiff).await?;
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        let mrfCh = self.app.notify.notification_sys.GetReplicationMRF(&c.ctx, &bucket, &c.form("node")).await.map_err(|err| c.fail_api(toAPIError(&c.ctx, err)))?;
        Ok(stream_reply(&c, StreamKind::JsonLines, move |out, ctx| async move {
            pump(&out, &ctx, mrfCh, streamTick, jsonLines).await;
        }))
    }
}
