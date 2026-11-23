//! The replication streams of a bucket: the diff of unreplicated versions and the backlog of failed entries.
use super::super::rest_kit::{AdminCall, AdminResult, Frame, StreamKind, json_line, pump, stream_reply};
use crate::cmd::admin_bucket_handlers::part_01_bucket_quota_config_file::query_values;
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_services::cmd::{
    AuthPorts, ClusterMetricStreams, ErrorCodeMapExt, RemoteTargetCatalog, SrDepsPorts, TierLookup,
    extract_replicate_diff_opts, get_replication_diff, to_api_error,
};
use s3lite_types::reloc::api_errors::{ERROR_CODES, ERR_INVALID_REQUEST};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::pkg::policy;
use anyhow::anyhow;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use bytes::Bytes;
use std::time::Duration;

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
    pub(crate) async fn replication_diff_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = call.form("bucket");
        let (object_api, _) = call.auth(policy::REPLICATION_DIFF).await?;
        self.existing_bucket(&call, &object_api, &bucket).await?;
        let options = extract_replicate_diff_opts(&query_values(&call));
        if !options.arn.is_empty() && self.app.repl.bucket_target_sys.get_remote_bucket_target_by_arn(&call.ctx, &bucket, &options.arn).empty() {
            return Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_INVALID_REQUEST, Some(&anyhow!("invalid arn : '{}'", options.arn)))));
        }
        let diff_ch = get_replication_diff(self.app, &call.ctx, object_api, &bucket, options).await.map_err(|error| call.fail_api(to_api_error(&call.ctx, error)))?;
        Ok(stream_reply(&call, StreamKind::JsonLines, move |out, ctx| async move {
            pump(&out, &ctx, diff_ch, STREAM_TICK, json_lines).await;
        }))
    }

    // ReplicationMRFHandler - GET /api/v1/buckets/{bucket}/replication/mrf: the entries of the MRF backlog of the bucket on
    // the node named by `node` (all nodes without it), as JSON lines
    pub async fn replication_mrf_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = call.form("bucket");
        let (object_api, _) = call.auth(policy::REPLICATION_DIFF).await?;
        self.existing_bucket(&call, &object_api, &bucket).await?;
        let mrf_ch = self.app.notify.notification_sys.get_replication_mrf(&call.ctx, &bucket, &call.form("node")).await;
        Ok(stream_reply(&call, StreamKind::JsonLines, move |out, ctx| async move {
            pump(&out, &ctx, mrf_ch, STREAM_TICK, json_lines).await;
        }))
    }
}
