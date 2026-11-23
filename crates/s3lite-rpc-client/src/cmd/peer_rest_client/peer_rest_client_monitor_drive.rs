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
use crate::cmd::peer_rest_client::constants::GET_BANDWIDTH_RPC;
use crate::cmd::peer_rest_client::peer_rest::{as_requester, peer_wait_for_http_response};
use crate::cmd::peer_rest_client::peer_rest_client::PeerRESTClient;
use crate::cmd::peer_rest_client::peer_request::PeerRequest;

impl PeerRESTClient {
// MonitorBandwidth - send http trace request to peer nodes
    pub async fn monitor_bandwidth(&self, ctx: &grid::Ctx, buckets: Vec<String>) -> Result<bandwidth::BucketBandwidthReport> {
        let values = grid::new_url_values_with(HashMap::from([
            (PEER_REST_BUCKETS.to_string(), buckets),
        ]));
        let connection = (self.grid_conn)();
        GET_BANDWIDTH_RPC.call(ctx.clone(), as_requester(&connection), values).await
    }

pub async fn drive_speed_test(&self, ctx: &grid::Ctx, options: admin_types::DriveSpeedTestOpts) -> Result<admin_types::DriveSpeedTestResult> {
        let mut query_vals = url::Values::default();
        if options.serial {
            query_vals.set("serial", "true");
        }
        query_vals.set("blocksize", &options.block_size.to_string());
        query_vals.set("filesize", &options.file_size.to_string());

        let mut resp_body = self.call_with_context(ctx, PEER_REST_METHOD_DRIVE_SPEED_TEST, PeerRequest::query(query_vals)).await?;
        let wait_reader = peer_wait_for_http_response(&mut resp_body).await;
        let wait_reader = match wait_reader {
            Ok(value) => value,
            Err(err) => {
                xhttp::drain_body(Some(resp_body as Box<dyn xioutil::IoReadCloser>));
                return Err(err);
            }
        };

        let result = gob::new_decoder(std::io::Cursor::new(wait_reader)).decode_value::<admin_types::DriveSpeedTestResult>();
        xhttp::drain_body(Some(resp_body as Box<dyn xioutil::IoReadCloser>));
        let result = result?;
        if result.error != "" {
            return Err(anyhow!("{}", result.error));
        }
        Ok(result)
    }

// DevNull - Used by netperf to pump data to peer
    pub async fn dev_null(&self, ctx: &grid::Ctx, body: rest::RequestBody) -> Result<()> {
        let resp_body = self.call_with_context(ctx, PEER_REST_METHOD_DEV_NULL, PeerRequest::empty().with_body(body)).await?;
        xhttp::drain_body(Some(resp_body));
        Ok(())
    }

// Netperf - To initiate netperf on peer
    pub async fn netperf(&self, _ctx: &grid::Ctx, duration: Duration) -> Result<admin_types::NetperfNodeResult> {
        let mut values = url::Values::default();
        values.set(PEER_REST_DURATION, &s3lite_time::duration_string(duration));
        let mut resp_body = self.call_with_context(&grid::Ctx::default(), PEER_REST_METHOD_NETPERF, PeerRequest::query(values)).await?;
        let result = gob::new_decoder(&mut *resp_body).decode_value::<admin_types::NetperfNodeResult>();
        xhttp::drain_body(Some(resp_body));
        result
    }

// GetReplicationMRF - get replication MRF for bucket
    pub async fn get_replication_mrf(&self, ctx: &grid::Ctx, bucket: &str) -> Result<mpsc::Receiver<admin_types::ReplicationMRF>> {
        let mut values = url::Values::default();
        values.set(PEER_REST_BUCKET, bucket);

        let mut resp_body = self.call_with_context(ctx, PEER_REST_METHOD_GET_REPLICATION_MRF, PeerRequest::query(values)).await?;
        let (ch, receiver) = mpsc::channel::<admin_types::ReplicationMRF>(1);
        let ctx = ctx.clone();
        tokio::spawn(async move {
            let mut dec = gob::new_decoder(&mut *resp_body);
            loop {
                let entry = match dec.decode_value::<admin_types::ReplicationMRF>() {
                    Ok(entry) => entry,
                    Err(_) => break,
                };
                tokio::select! {
                    _ = ctx.cancelled() => {
                        break;
                    }
                    result = ch.send(entry) => {
                        if result.is_err() {
                            break;
                        }
                    }
                }
            }
            // defer: xhttp.DrainBody(respBody); close(ch)
            drop(dec);
            xhttp::drain_body(Some(resp_body));
        });
        Ok(receiver)
    }
}
