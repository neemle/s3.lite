//! Facade over s3lite-rpc-client plus the peer calls whose payload types still live in the root crate (metrics, tier
//! stats, lock maps, metacache, speed test, service signals): they are an extension trait of `peerRESTClient`
//! (call syntax unchanged) and move down with the types they name.
#![warn(unused_must_use)]
use s3lite_metrics_types::CollectMetricsOpts;
use s3lite_api_vocabulary::DailyAllTierStats;
use s3lite_api_vocabulary::GET_LAST_DAY_TIER_STATS_RPC;
use s3lite_api_vocabulary::GET_LOCKS_RPC;
use s3lite_api_vocabulary::GET_METACACHE_LISTING_RPC;
use s3lite_api_vocabulary::GET_METRICS_RPC;
use s3lite_api_vocabulary::GET_PEER_BUCKET_METRICS_RPC;
use s3lite_api_vocabulary::GET_PEER_METRICS_RPC;
use s3lite_api_vocabulary::GET_RESOURCE_METRICS_RPC;
use s3lite_api_vocabulary::GET_SR_METRICS_RPC;
use std::collections::HashMap;
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_service_core::cmd::LockRequesterInfo;
use s3lite_api_vocabulary::MetricV2;
use s3lite_rpc_proto::cmd::PEER_REST_ACCESS_KEY;
use s3lite_rpc_proto::cmd::PEER_REST_BUCKET;
use s3lite_rpc_proto::cmd::PEER_REST_CONCURRENT;
use s3lite_rpc_proto::cmd::PEER_REST_DEP_ID;
use s3lite_rpc_proto::cmd::PEER_REST_DISK;
use s3lite_rpc_proto::cmd::PEER_REST_DRY_RUN;
use s3lite_rpc_proto::cmd::PEER_REST_DURATION;
use s3lite_rpc_proto::cmd::PEER_REST_ENABLE_MULTIPART;
use s3lite_rpc_proto::cmd::PEER_REST_ENABLE_SHA256;
use s3lite_rpc_proto::cmd::PEER_REST_EXEC_AT;
use s3lite_rpc_proto::cmd::PEER_REST_HOST;
use s3lite_rpc_proto::cmd::PEER_REST_JOB_ID;
use s3lite_rpc_proto::cmd::PEER_REST_METHOD_SPEED_TEST;
use s3lite_rpc_proto::cmd::PEER_REST_METRICS_TYPES;
use s3lite_rpc_proto::cmd::PEER_REST_SIGNAL;
use s3lite_rpc_proto::cmd::PEER_REST_SIZE;
use s3lite_rpc_proto::cmd::PEER_REST_STORAGE_CLASS;
use s3lite_rpc_proto::cmd::PEER_REST_SUB_SYS;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_rpc_client::cmd::PeerRequest;
use s3lite_service_core::cmd::RealtimeMetrics;
use anyhow::Result;
use s3lite_rpc_client::cmd::SIGNAL_SERVICE_RPC;
use s3lite_service_core::cmd::SRMetricsSummary;
use s3lite_service_core::cmd::ServiceSignal;
use s3lite_metrics::SpeedTestOpts;
use s3lite_metrics::SpeedTestResult;
use s3lite_api_vocabulary::UPDATE_METACACHE_LISTING_RPC;
use anyhow::anyhow;
use s3lite_rpc_client::cmd::as_requester;
use s3lite_metrics::get_resource_metrics;
use s3lite_rpc_client::cmd::peer_wait_for_http_response;
use s3lite_grid::internal::grid;
use s3lite_admin_types as admin_types;
use crate::internal::http as xhttp;
use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_urlkit as url;
use s3lite_rpc_client::gob;
use tokio::sync::mpsc;
use s3lite_time::Timestamp;
use s3lite_metacache::cmd::Metacache;


#[expect(async_fn_in_trait, reason = "only implemented by peerRESTClient and never used as a trait object")]
pub trait PeerRESTClientRoot {
    // GetLocks - fetch older locks for a remote node.
    async fn get_locks(&self, ctx: &grid::Ctx) -> Result<HashMap<String, Vec<LockRequesterInfo>>>;
    // GetMetrics - fetch metrics from a remote node.
    async fn get_metrics(&self, ctx: &grid::Ctx, t: admin_types::MetricType, options: CollectMetricsOpts) -> Result<RealtimeMetrics>;
    // GetSRMetrics loads site replication metrics, optionally for a specific bucket
    async fn get_sr_metrics(&self, ctx: &grid::Ctx) -> Result<SRMetricsSummary>;
    // SignalService - sends signal to peer nodes.
    async fn signal_service(&self, signal: ServiceSignal, sub_sys: &str, dry_run: bool, exec_at: Option<&Timestamp>) -> Result<()>;
    // GetMetacacheListing - get a new or existing metacache.
    // client is None for the local node (Go: nil receiver).
    async fn get_metacache_listing(client: &PeerRESTClient, ctx: &grid::Ctx, o: ListPathOptions) -> Result<Metacache>;
    // UpdateMetacacheListing - update an existing metacache it will unconditionally be updated to the new state.
    // client is None for the local node (Go: nil receiver).
    async fn update_metacache_listing(client: &PeerRESTClient, ctx: &grid::Ctx, m: Metacache) -> Result<Metacache>;
    async fn get_resource_metrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>>;
    async fn get_peer_metrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>>;
    async fn get_peer_bucket_metrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>>;
    async fn speed_test(&self, ctx: &grid::Ctx, options: SpeedTestOpts) -> Result<SpeedTestResult>;
    async fn get_last_day_tier_stats(&self, ctx: &grid::Ctx) -> Result<DailyAllTierStats>;
}

impl PeerRESTClientRoot for PeerRESTClient {
    // GetLocks - fetch older locks for a remote node.
    async fn get_locks(&self, ctx: &grid::Ctx) -> Result<HashMap<String, Vec<LockRequesterInfo>>> {
        let connection = (self.grid_conn)();
        let response = GET_LOCKS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response)
    }

    // GetMetrics - fetch metrics from a remote node.
    async fn get_metrics(&self, ctx: &grid::Ctx, t: admin_types::MetricType, options: CollectMetricsOpts) -> Result<RealtimeMetrics> {
        let mut values = url::Values::default();
        values.set(PEER_REST_METRICS_TYPES, (t.0 as u64).to_string());
        for disk in options.disks.iter() {
            values.add_entry(PEER_REST_DISK, disk);
        }
        for host in options.hosts.iter() {
            values.add_entry(PEER_REST_HOST, host);
        }
        values.set(PEER_REST_JOB_ID, &options.job_id);
        values.set(PEER_REST_DEP_ID, &options.dep_id);
        let connection = (self.grid_conn)();
        let v = GET_METRICS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_url_values_with(values.0.clone())).await?;
        Ok(v.value_or_zero())
    }

    // GetSRMetrics loads site replication metrics, optionally for a specific bucket
    async fn get_sr_metrics(&self, ctx: &grid::Ctx) -> Result<SRMetricsSummary> {
        let connection = (self.grid_conn)();
        let response = GET_SR_METRICS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response)
    }

    // SignalService - sends signal to peer nodes.
    async fn signal_service(&self, signal: ServiceSignal, sub_sys: &str, dry_run: bool, exec_at: Option<&Timestamp>) -> Result<()> {
        let mut values = grid::new_mss();
        values.set(PEER_REST_SIGNAL, &(signal as isize).to_string());
        values.set(PEER_REST_DRY_RUN, &dry_run.to_string());
        values.set(PEER_REST_SUB_SYS, sub_sys);
        if let Some(exec_at) = exec_at {
            values.set(PEER_REST_EXEC_AT, &exec_at.to_rfc3339_nano());
        }
        let connection = (self.grid_conn)();
        SIGNAL_SERVICE_RPC.call(grid::Ctx::default(), as_requester(&connection), values).await?;
        Ok(())
    }

    // GetMetacacheListing - get a new or existing metacache.
    // The local node is answered by its metacache manager (`metacacheManager::local_peer`), not here.
    async fn get_metacache_listing(client: &PeerRESTClient, ctx: &grid::Ctx, o: ListPathOptions) -> Result<Metacache> {
        let connection = (client.grid_conn)();
        GET_METACACHE_LISTING_RPC.call(ctx.clone(), as_requester(&connection), o).await
    }

    // UpdateMetacacheListing - update an existing metacache it will unconditionally be updated to the new state.
    // The local node is answered by its metacache manager (`metacacheManager::local_peer`), not here.
    async fn update_metacache_listing(client: &PeerRESTClient, ctx: &grid::Ctx, m: Metacache) -> Result<Metacache> {
        let connection = (client.grid_conn)();
        let response = UPDATE_METACACHE_LISTING_RPC.call(ctx.clone(), as_requester(&connection), m).await?;
        Ok(response)
    }

    async fn get_resource_metrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>> {
        let connection = (self.grid_conn)();
        let mut response = GET_RESOURCE_METRICS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        let (ch, receiver) = mpsc::channel::<MetricV2>(1);
        let items: Vec<MetricV2> = std::mem::take(response.value());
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
        Ok(receiver)
    }

    async fn get_peer_metrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>> {
        let connection = (self.grid_conn)();
        let mut response = GET_PEER_METRICS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        let (ch, receiver) = mpsc::channel::<MetricV2>(1);
        let items: Vec<MetricV2> = std::mem::take(response.value());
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
        Ok(receiver)
    }

    async fn get_peer_bucket_metrics(&self, ctx: &grid::Ctx) -> Result<mpsc::Receiver<MetricV2>> {
        let connection = (self.grid_conn)();
        let mut response = GET_PEER_BUCKET_METRICS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        let (ch, receiver) = mpsc::channel::<MetricV2>(1);
        let items: Vec<MetricV2> = std::mem::take(response.value());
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
        Ok(receiver)
    }

    async fn speed_test(&self, _ctx: &grid::Ctx, options: SpeedTestOpts) -> Result<SpeedTestResult> {
        let mut values = url::Values::default();
        values.set(PEER_REST_SIZE, options.object_size.to_string());
        values.set(PEER_REST_CONCURRENT, options.concurrency.to_string());
        values.set(PEER_REST_DURATION, s3lite_time::duration_string(options.duration));
        values.set(PEER_REST_STORAGE_CLASS, &options.storage_class);
        values.set(PEER_REST_BUCKET, &options.bucket_name);
        values.set(PEER_REST_ENABLE_SHA256, options.enable_sha256.to_string());
        values.set(PEER_REST_ENABLE_MULTIPART, options.enable_multipart.to_string());
        values.set(PEER_REST_ACCESS_KEY, &options.creds.access_key);

        let mut resp_body = self.call_with_context(&grid::Ctx::default(), PEER_REST_METHOD_SPEED_TEST, PeerRequest::query(values)).await?;
        let wait_reader = peer_wait_for_http_response(&mut resp_body).await;
        let wait_reader = match wait_reader {
            Ok(r) => r,
            Err(err) => {
                xhttp::drain_body(Some(resp_body as Box<dyn xioutil::IoReadCloser>));
                return Err(err);
            }
        };

        let result = gob::new_decoder(std::io::Cursor::new(wait_reader)).decode_value::<SpeedTestResult>();
        xhttp::drain_body(Some(resp_body as Box<dyn xioutil::IoReadCloser>));
        let result = result?;
        if !result.error.is_empty() {
            return Err(anyhow!("{}", result.error));
        }
        Ok(result)
    }

    async fn get_last_day_tier_stats(&self, ctx: &grid::Ctx) -> Result<DailyAllTierStats> {
        let connection = (self.grid_conn)();
        let response = GET_LAST_DAY_TIER_STATS_RPC.call(ctx.clone(), as_requester(&connection), grid::new_mss()).await?;
        Ok(response)
    }
}
