//! Facade over s3lite-rpc-client plus the peer calls whose payload types still live in the root crate (metrics, tier
//! stats, lock maps, metacache, speed test, service signals): they are an extension trait of `peerRESTClient`
//! (call syntax unchanged) and move down with the types they name.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::grid;
use crate::madmin;
use crate::internal::rest;
use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use crate::vendor::net_url as url;
use crate::vendor::time;
use crate::vendor::gob;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use s3lite_time::Timestamp;
use super::metacache::metacache;

pub use s3lite_rpc_client::cmd::peer_rest_client::*;

#[async_trait::async_trait]
pub trait peerRESTClientRoot {
    // GetLocks - fetch older locks for a remote node.
    async fn GetLocks(&self, ctx: &grid::Ctx) -> Result<HashMap<String, Vec<lockRequesterInfo>>>;
    // GetMetrics - fetch metrics from a remote node.
    async fn GetMetrics(&self, ctx: &grid::Ctx, t: madmin::MetricType, opts: collectMetricsOpts) -> Result<realtimeMetrics>;
    // GetSRMetrics loads site replication metrics, optionally for a specific bucket
    async fn GetSRMetrics(&self, ctx: &grid::Ctx) -> Result<SRMetricsSummary>;
    // SignalService - sends signal to peer nodes.
    async fn SignalService(&self, sig: serviceSignal, subSys: &str, dryRun: bool, execAt: Option<&Timestamp>) -> Result<()>;
    // GetMetacacheListing - get a new or existing metacache.
    // client is None for the local node (Go: nil receiver).
    async fn GetMetacacheListing(client: Option<&peerRESTClient>, ctx: &grid::Ctx, o: listPathOptions) -> Result<metacache>;
    // UpdateMetacacheListing - update an existing metacache it will unconditionally be updated to the new state.
    // client is None for the local node (Go: nil receiver).
    async fn UpdateMetacacheListing(client: Option<&peerRESTClient>, ctx: &grid::Ctx, m: metacache) -> Result<metacache>;
    async fn GetResourceMetrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>>;
    async fn GetPeerMetrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>>;
    async fn GetPeerBucketMetrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>>;
    async fn SpeedTest(&self, ctx: &grid::Ctx, opts: speedTestOpts) -> Result<SpeedTestResult>;
    async fn GetLastDayTierStats(&self, ctx: &grid::Ctx) -> Result<DailyAllTierStats>;
}

#[async_trait::async_trait]
impl peerRESTClientRoot for peerRESTClient {
    // GetLocks - fetch older locks for a remote node.
    async fn GetLocks(&self, ctx: &grid::Ctx) -> Result<HashMap<String, Vec<lockRequesterInfo>>> {
        let conn = (self.gridConn)();
        let resp = getLocksRPC.Call(ctx.clone(), asRequester(&conn), grid::NewMSS()).await?;
        Ok(resp)
    }

    // GetMetrics - fetch metrics from a remote node.
    async fn GetMetrics(&self, ctx: &grid::Ctx, t: madmin::MetricType, opts: collectMetricsOpts) -> Result<realtimeMetrics> {
        let mut values = url::Values::default();
        values.Set(peerRESTMetricsTypes, &(t.0 as u64).to_string());
        for disk in opts.disks.iter() {
            values.Add(peerRESTDisk, disk);
        }
        for host in opts.hosts.iter() {
            values.Add(peerRESTHost, host);
        }
        values.Set(peerRESTJobID, &opts.jobID);
        values.Set(peerRESTDepID, &opts.depID);
        let conn = (self.gridConn)();
        let v = getMetricsRPC.Call(ctx.clone(), asRequester(&conn), grid::NewURLValuesWith(values.0.clone())).await?;
        Ok(v.ValueOrZero())
    }

    // GetSRMetrics loads site replication metrics, optionally for a specific bucket
    async fn GetSRMetrics(&self, ctx: &grid::Ctx) -> Result<SRMetricsSummary> {
        let conn = (self.gridConn)();
        let resp = getSRMetricsRPC.Call(ctx.clone(), asRequester(&conn), grid::NewMSS()).await?;
        Ok(resp)
    }

    // SignalService - sends signal to peer nodes.
    async fn SignalService(&self, sig: serviceSignal, subSys: &str, dryRun: bool, execAt: Option<&Timestamp>) -> Result<()> {
        let mut values = grid::NewMSS();
        values.Set(peerRESTSignal, &(sig as isize).to_string());
        values.Set(peerRESTDryRun, &dryRun.to_string());
        values.Set(peerRESTSubSys, subSys);
        if let Some(execAt) = execAt {
            values.Set(peerRESTExecAt, &execAt.Format(time::RFC3339Nano));
        }
        let conn = (self.gridConn)();
        signalServiceRPC.Call(grid::Ctx::default(), asRequester(&conn), values).await?;
        Ok(())
    }

    // GetMetacacheListing - get a new or existing metacache.
    // client is None for the local node (Go: nil receiver).
    async fn GetMetacacheListing(client: Option<&peerRESTClient>, ctx: &grid::Ctx, o: listPathOptions) -> Result<metacache> {
        let client = match client {
            None => {
                let resp = (&localMetacacheMgr.getBucket(ctx, &o.Bucket).await).findCache(o);
                return Ok(resp);
            }
            Some(c) => c,
        };
        let conn = (client.gridConn)();
        getMetacacheListingRPC.Call(ctx.clone(), asRequester(&conn), o).await
    }

    // UpdateMetacacheListing - update an existing metacache it will unconditionally be updated to the new state.
    // client is None for the local node (Go: nil receiver).
    async fn UpdateMetacacheListing(client: Option<&peerRESTClient>, ctx: &grid::Ctx, m: metacache) -> Result<metacache> {
        let client = match client {
            None => {
                return localMetacacheMgr.updateCacheEntry(m).await;
            }
            Some(c) => c,
        };
        let conn = (client.gridConn)();
        let resp = updateMetacacheListingRPC.Call(ctx.clone(), asRequester(&conn), m).await?;
        Ok(resp)
    }

    async fn GetResourceMetrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>> {
        let conn = (self.gridConn)();
        let mut resp = getResourceMetricsRPC.Call(ctx.clone(), asRequester(&conn), grid::NewMSS()).await?;
        let (ch, rx) = mpsc::channel::<MetricV2>(1);
        let items: Vec<MetricV2> = std::mem::take(resp.Value());
        let ctx = ctx.clone();
        tokio::spawn(async move {
            // defer close(ch): ch dropped on exit
            for m in items {
                tokio::select! {
                    _ = ctx.cancelled() => {
                        return;
                    }
                    r = ch.send(m) => {
                        if r.is_err() {
                            return;
                        }
                    }
                }
            }
        });
        Ok(rx)
    }

    async fn GetPeerMetrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>> {
        let conn = (self.gridConn)();
        let mut resp = getPeerMetricsRPC.Call(ctx.clone(), asRequester(&conn), grid::NewMSS()).await?;
        let (ch, rx) = mpsc::channel::<MetricV2>(1);
        let items: Vec<MetricV2> = std::mem::take(resp.Value());
        let ctx = ctx.clone();
        tokio::spawn(async move {
            // defer close(ch): ch dropped on exit
            for m in items {
                tokio::select! {
                    _ = ctx.cancelled() => {
                        return;
                    }
                    r = ch.send(m) => {
                        if r.is_err() {
                            return;
                        }
                    }
                }
            }
        });
        Ok(rx)
    }

    async fn GetPeerBucketMetrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>> {
        let conn = (self.gridConn)();
        let mut resp = getPeerBucketMetricsRPC.Call(ctx.clone(), asRequester(&conn), grid::NewMSS()).await?;
        let (ch, rx) = mpsc::channel::<MetricV2>(1);
        let items: Vec<MetricV2> = std::mem::take(resp.Value());
        let ctx = ctx.clone();
        tokio::spawn(async move {
            // defer close(ch): ch dropped on exit
            for m in items {
                tokio::select! {
                    _ = ctx.cancelled() => {
                        return;
                    }
                    r = ch.send(m) => {
                        if r.is_err() {
                            return;
                        }
                    }
                }
            }
        });
        Ok(rx)
    }

    async fn SpeedTest(&self, ctx: &grid::Ctx, opts: speedTestOpts) -> Result<SpeedTestResult> {
        let mut values = url::Values::default();
        values.Set(peerRESTSize, &opts.objectSize.to_string());
        values.Set(peerRESTConcurrent, &opts.concurrency.to_string());
        values.Set(peerRESTDuration, &s3lite_time::duration_string(opts.duration));
        values.Set(peerRESTStorageClass, &opts.storageClass);
        values.Set(peerRESTBucket, &opts.bucketName);
        values.Set(peerRESTEnableSha256, &opts.enableSha256.to_string());
        values.Set(peerRESTEnableMultipart, &opts.enableMultipart.to_string());
        values.Set(peerRESTAccessKey, &opts.creds.AccessKey);

        let mut respBody = self.callWithContext(&grid::Ctx::default(), peerRESTMethodSpeedTest, Some(values), None, -1).await?;
        let waitReader = peerWaitForHTTPResponse(&mut respBody).await;
        let waitReader = match waitReader {
            Ok(r) => r,
            Err(err) => {
                xhttp::DrainBody(Some(respBody as Box<dyn xioutil::IoReadCloser>));
                return Err(err);
            }
        };

        let result = gob::NewDecoder(std::io::Cursor::new(waitReader)).Decode::<SpeedTestResult>();
        xhttp::DrainBody(Some(respBody as Box<dyn xioutil::IoReadCloser>));
        let result = result?;
        if result.Error != "" {
            return Err(anyhow!("{}", result.Error));
        }
        Ok(result)
    }

    async fn GetLastDayTierStats(&self, ctx: &grid::Ctx) -> Result<DailyAllTierStats> {
        let conn = (self.gridConn)();
        let resp = getLastDayTierStatsRPC.Call(ctx.clone(), asRequester(&conn), grid::NewMSS()).await?;
        Ok(resp)
    }
}
