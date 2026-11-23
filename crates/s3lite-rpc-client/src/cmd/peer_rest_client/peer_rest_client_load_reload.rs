use s3lite_urlkit as url;
use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use s3lite_types::cmd::{BucketInfo, BucketStats, BucketStatsMap, StorageInfo, VolInfo};
use s3lite_types::cmd::bucket_options::BucketOptions;
use std::sync::{Arc, LazyLock};
use crate::internal::{grid, logger, rest};
use crate::internal::bucket::bandwidth;
use crate::{admin_types, gob};
use crate::cmd::storage_rest_client::{is_network_error, wait_for_http_response};
use crate::env::{RpcClientHost, internode_transport};
use crate::logging::{bug_log_if, peers_log_if};
use s3lite_rpc_proto::cmd::{
    PEER_RESTURL, PEER_REST_BUCKET, PEER_REST_BUCKETS, PEER_REST_DURATION, PEER_REST_GROUP,
    PEER_REST_IS_GROUP, PEER_REST_LOG_MASK, PEER_REST_METHOD_COMMIT_BINARY,
    PEER_REST_METHOD_DEV_NULL, PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA,
    PEER_REST_METHOD_DRIVE_SPEED_TEST, PEER_REST_METHOD_GET_REPLICATION_MRF,
    PEER_REST_METHOD_HEALTH, PEER_REST_METHOD_NETPERF, PEER_REST_METHOD_START_PROFILING,
    PEER_REST_METHOD_VERIFY_BINARY, PEER_REST_METRICS, PEER_REST_PATH, PEER_REST_POLICY,
    PEER_REST_PROFILER, PEER_REST_RELEASE_INFO, PEER_REST_SHA256_SUM, PEER_REST_START_REBALANCE,
    PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_OR_GROUP, PEER_REST_USER_TEMP,
    PEER_REST_USER_TYPE,
};
use anyhow::anyhow;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::IAMUserType;
use crate::prelude::Result;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::cmd::peer_rest_client::constants::{CLEANUP_UPLOAD_ID_CACHE_META_RPC, CONSOLE_LOG_RPC, GET_BACKGROUND_HEAL_STATUS_RPC, LOAD_GROUP_RPC, LOAD_REBALANCE_META_RPC, LOAD_SVC_ACT_RPC, LOAD_TRANSITION_TIER_CONFIG_RPC, RELOAD_POOL_META_RPC, RELOAD_SITE_REPLICATION_CONFIG_RPC, STOP_REBALANCE_RPC};
use crate::cmd::peer_rest_client::peer_rest::{as_requester, as_streamer, forward_log_frame, forward_trace_frame, pause_before_retry};
use crate::cmd::peer_rest_client::peer_rest_client::PeerRESTClient;
use crate::cmd::peer_rest_client::peer_request::PeerRequest;
use crate::cmd::peer_rest_client::binary_release::BinaryRelease;

impl PeerRESTClient {
// LoadServiceAccount - reload a specific service account.
    pub async fn load_service_account(&self, ctx: &grid::Ctx, access_key: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        LOAD_SVC_ACT_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_USER.to_string(), access_key.to_string()),
        ]))).await?;
        Ok(())
    }

// LoadGroup - send load group command to peers.
    pub async fn load_group(&self, ctx: &grid::Ctx, group: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        LOAD_GROUP_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_GROUP.to_string(), group.to_string()),
        ]))).await?;
        Ok(())
    }

pub async fn reload_site_replication_config(&self, ctx: &grid::Ctx) -> Result<()> {
        let connection = (self.grid_conn)();
        if connection.is_none() {
            return Ok(());
        }

        RELOAD_SITE_REPLICATION_CONFIG_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(())
    }

// VerifyBinary - sends verify binary message to remote peers.
    pub async fn verify_binary(&self, ctx: &grid::Ctx, release: &BinaryRelease<'_>, reader: rest::RequestBody) -> Result<()> {
        let mut values = url::Values::default();
        values.set(PEER_RESTURL, &release.url.string());
        values.set(PEER_REST_SHA256_SUM, &hex::encode(release.sha256_sum));
        values.set(PEER_REST_RELEASE_INFO, release.release_info);

        let resp_body = self.call_with_context(ctx, PEER_REST_METHOD_VERIFY_BINARY, PeerRequest::query(values).with_body(reader)).await?;
        xhttp::drain_body(Some(resp_body));
        Ok(())
    }

// CommitBinary - sends commit binary message to remote peers.
    pub async fn commit_binary(&self, ctx: &grid::Ctx) -> Result<()> {
        let resp_body = self.call_with_context(ctx, PEER_REST_METHOD_COMMIT_BINARY, PeerRequest::empty()).await?;
        xhttp::drain_body(Some(resp_body));
        Ok(())
    }

pub async fn background_heal_status(&self, ctx: &grid::Ctx) -> Result<admin_types::BgHealState> {
        let connection = (self.grid_conn)();
        let response = GET_BACKGROUND_HEAL_STATUS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response.value_or_zero())
    }
}

impl PeerRESTClient {
pub async fn reload_pool_meta(&self, ctx: &grid::Ctx) -> Result<()> {
        let connection = (self.grid_conn)();
        if connection.is_none() {
            return Ok(());
        }
        RELOAD_POOL_META_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::new())).await?;
        Ok(())
    }

pub async fn delete_upload_id(&self, ctx: &grid::Ctx, upload_id: &str) -> Result<()> {
        let connection = (self.grid_conn)();
        if connection.is_none() {
            return Ok(());
        }
        CLEANUP_UPLOAD_ID_CACHE_META_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_UPLOAD_ID.to_string(), upload_id.to_string()),
        ]))).await?;
        Ok(())
    }

pub async fn stop_rebalance(&self, ctx: &grid::Ctx) -> Result<()> {
        let connection = (self.grid_conn)();
        if connection.is_none() {
            return Ok(());
        }
        STOP_REBALANCE_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::new())).await?;
        Ok(())
    }

pub async fn load_rebalance_meta(&self, ctx: &grid::Ctx, start_rebalance: bool) -> Result<()> {
        let connection = (self.grid_conn)();
        if connection.is_none() {
            return Ok(());
        }
        LOAD_REBALANCE_META_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_START_REBALANCE.to_string(), start_rebalance.to_string()),
        ]))).await?;
        Ok(())
    }

pub async fn load_transition_tier_config(&self, ctx: &grid::Ctx) -> Result<()> {
        let connection = (self.grid_conn)();
        if connection.is_none() {
            return Ok(());
        }
        LOAD_TRANSITION_TIER_CONFIG_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss_with(HashMap::new())).await?;
        Ok(())
    }

pub(crate) async fn do_trace(&self, ctx: &grid::Ctx, trace_ch: &mpsc::Sender<Vec<u8>>, trace_opts: admin_types::ServiceTraceOpts) {
        let grid_conn = (self.grid_conn)();
        if grid_conn.is_none() {
            return;
        }

        let payload = match gojson::to_vec(&trace_opts).map_err(anyhow::Error::from) {
            Ok(value) => value,
            Err(err) => {
                bug_log_if(&Ctx::background(), Some(&err), &[]);
                return;
            }
        };

        let state = as_streamer(&grid_conn).unwrap().new_stream(ctx.clone(), grid::HANDLER_TRACE, &payload).await;
        let mut state = match state {
            Ok(value) => value,
            Err(_err) => return,
        };
        // Go ignores the stream error (the stream ends when the connection closes).
        let _ = state.results(|bytes: Vec<u8>| -> Result<()> {
            forward_trace_frame(trace_ch, bytes);
            Ok(())
        }).await;
    }

// Trace - send http trace request to peer nodes
    pub fn trace(self: &Arc<Self>, ctx: grid::Ctx, trace_ch: mpsc::Sender<Vec<u8>>, trace_opts: admin_types::ServiceTraceOpts) {
        let client = self.clone();
        tokio::spawn(async move {
            let mut again = true;
            while again {
                // Blocks until context is canceled or an error occurs.
                client.do_trace(&ctx, &trace_ch, trace_opts.clone()).await;
                again = pause_before_retry(&ctx).await;
            }
        });
    }

pub(crate) async fn do_console_log(&self, ctx: &grid::Ctx, kind: admin_types::LogMask, log_ch: &mpsc::Sender<Vec<u8>>) {
        let connection = (self.grid_conn)();
        let state = CONSOLE_LOG_RPC.call(ctx.clone(), as_streamer(&connection), grid::new_mss_with(HashMap::from([
            (PEER_REST_LOG_MASK.to_string(), (kind.0 as isize).to_string()),
        ]))).await;
        let mut state = match state {
            Ok(value) => value,
            Err(_err) => return,
        };
        // Go ignores the stream error (the stream ends when the connection closes).
        let _ = state.results(|bytes: grid::Bytes| -> Result<()> {
            forward_log_frame(log_ch, bytes);
            Ok(())
        }).await;
    }

// ConsoleLog - sends request to peer nodes to get console logs
    pub fn console_log(self: &Arc<Self>, ctx: grid::Ctx, kind: admin_types::LogMask, log_ch: mpsc::Sender<Vec<u8>>) {
        let client = self.clone();
        tokio::spawn(async move {
            let mut again = true;
            while again {
                client.do_console_log(&ctx, kind.clone(), &log_ch).await;
                again = pause_before_retry(&ctx).await;
            }
        });
    }
}
