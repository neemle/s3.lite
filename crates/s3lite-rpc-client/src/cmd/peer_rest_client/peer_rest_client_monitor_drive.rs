use s3lite_urlkit as url;
use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::internal::{grid, rest};
use crate::internal::bucket::bandwidth;
use crate::{admin_types, gob};
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_BUCKETS, PEER_REST_DURATION,
    PEER_REST_METHOD_DEV_NULL,
    PEER_REST_METHOD_DRIVE_SPEED_TEST, PEER_REST_METHOD_GET_REPLICATION_MRF, PEER_REST_METHOD_NETPERF,
};
use anyhow::anyhow;
use std::collections::HashMap;
use crate::prelude::Result;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::cmd::peer_rest_client::GET_BANDWIDTH_RPC;
use crate::cmd::peer_rest_client::peer_rest::{as_requester, peer_wait_for_http_response};
use crate::cmd::peer_rest_client::PeerRESTClient;
use crate::cmd::peer_rest_client::PeerRequest;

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
