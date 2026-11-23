use crate::cmd::*;
use crate::prelude::*;
use crate::internal::{grid, logger};
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::cmd::metacache::Metacache;
use s3lite_services::cmd::get_local_background_heal_status;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::admin_types::logger::log;
use crate::internal::bucket::bandwidth;
use futures::FutureExt;
use crate::cmd::rest_kit::{
    PeerErr, RestReq, empty_reply, gob_bytes, gob_reply, keepalive_response, named, receiver_body,
};
use crate::domain::kernel::units;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_rpc_client::gob;
use std::sync::atomic::Ordering;
use crate::cmd::peer_rest_server::peer_log::{no_payload, reload_tier_config, reply, stream_console_log};
use crate::cmd::peer_rest_server::peer_rest_server::PeerRESTServer;
use crate::cmd::peer_rest_server::peer_reply::PeerReply;

impl PeerRESTServer {
pub(crate) async fn load_transition_tier_config_handler(&self, _mss: &mut grid::MSS) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let np = grid::NoPayload::default();
        let nerr: Option<grid::RemoteErr> = None;
        let Some(obj_api) = self.app.infra.object_layer() else {
            return (np, grid::new_remote_err(Some(&anyhow::Error::new(PeerError::ServerNotInitialized))));
        };
        let app = self.app;
        tokio::spawn(async move { reload_tier_config(&app.tiers, &*obj_api).await });

        (np, nerr)
    }

// ConsoleLogHandler sends console logs of this node back to peer rest client
    pub(crate) async fn console_log_handler(&self, ctx: grid::Ctx, parameters: grid::MSS, out: mpsc::Sender<grid::Bytes>) -> Option<grid::RemoteErr> {
        let mask = parameters.get_value(PEER_REST_LOG_MASK).parse::<isize>().unwrap_or(admin_types::LOG_MASK_ALL.0 as i64 as isize);
        let (entries_sender, entries) = mpsc::channel::<log::Info>(1000);
        let Some(console_sys) = self.app.tele.console_sys.as_ref() else {
            return grid::new_remote_err(Some(&anyhow::Error::new(PeerError::ServerNotInitialized)));
        };
        let subscribed = console_sys.subscribe(entries_sender, ctx.to_token().clone(), LogSubscription { node: "", last: 0, log_kind: admin_types::LogMask(mask as _), filter: None }).await;
        if let Err(err) = subscribed {
            return grid::new_remote_err(Some(&err));
        }
        stream_console_log(&ctx, mask, entries, &out).await
    }

// GetBandwidth gets the bandwidth for the buckets requested.
    pub(crate) async fn get_bandwidth(&self, parameters: &mut grid::URLValues) -> (bandwidth::BucketBandwidthReport, Option<grid::RemoteErr>) {
        let buckets = parameters.get_all_values().get_value("buckets");
        let select_buckets = bandwidth::select_buckets(vec![buckets]);
        (self.app.repl.bucket_monitor.get_report(&select_buckets), None)
    }

/// The metrics of the groups, each labelled with the name of this node.
    pub(super) async fn node_metrics(&self, groups: Vec<Arc<MetricsGroupV2>>) -> (grid::Array<MetricV2>, Option<grid::RemoteErr>) {
        let mut res: Vec<MetricV2> = Vec::with_capacity(groups.len());
        populate_and_publish(&groups, |mut metric: MetricV2| {
            metric.variable_labels.insert(SERVER_NAME.to_string(), self.host.node.local_node_name());
            res.push(metric);
            std::future::ready(true)
        }).await;
        (AO_METRICS_GROUP.new_with(res), None)
    }

pub async fn get_resource_metrics(&self, _: &mut grid::MSS) -> (grid::Array<MetricV2>, Option<grid::RemoteErr>) {
        let groups = self.app.tele.resource_metrics_groups.read().clone();
        self.node_metrics(groups).await
    }

// GetPeerMetrics gets the metrics to be federated across peers.
    pub(crate) async fn get_peer_metrics(&self, _: &mut grid::MSS) -> (grid::Array<MetricV2>, Option<grid::RemoteErr>) {
        let groups = self.app.tele.peer_metrics_groups.read().clone();
        self.node_metrics(groups).await
    }

// GetPeerBucketMetrics gets the metrics to be federated across peers.
    pub(crate) async fn get_peer_bucket_metrics(&self, _: &mut grid::MSS) -> (grid::Array<MetricV2>, Option<grid::RemoteErr>) {
        let groups = self.app.tele.bucket_peer_metrics_groups.read().clone();
        self.node_metrics(groups).await
    }

// GetLastDayTierStatsHandler - returns per-tier stats in the last 24hrs for this server
    pub(crate) async fn get_last_day_tier_stats_handler(&self, _: &mut grid::MSS) -> (DailyAllTierStats, Option<grid::RemoteErr>) {
        let transition_state = self.app.ilm.transition_state_now();
        let (Some(_), Some(transition_state)) = (self.app.infra.object_layer(), transition_state) else {
            return (DailyAllTierStats::default(), grid::new_remote_err(Some(&anyhow::Error::new(PeerError::ServerNotInitialized))));
        };
        (transition_state.get_daily_all_tier_stats(), None)
    }

pub(crate) async fn heal_bucket_handler(&self, mss: &mut grid::MSS) -> (grid::JSON<admin_types::HealResultItem>, Option<grid::RemoteErr>) {
        let np = ADMIN_TYPES_HEAL_RESULT_ITEM.new_json();
        let bucket = mss.get_value(PEER_S3_BUCKET);
        if is_sys_meta_bucket(&self.host.node.sys_dirs(), &bucket) {
            return (np, grid::new_remote_err(Some(&anyhow::Error::new(RequestError::InvalidArgument))));
        }

        let bucket_deleted = mss.get_value(PEER_S3_BUCKET_DELETED) == "true";
        let dry_run = mss.get_value(PEER_S3_BUCKET_DRY_RUN) == "true";
        // Healing a bucket of the local drives reports the state of every drive; it has no way to fail as a whole.
        let res = heal_bucket_local(&self.app.infra.drives, &Ctx::background(), &bucket, admin_types::HealOpts {
            remove: bucket_deleted,
            dry_run: dry_run,
            ..Default::default()
        }, &self.host.node.sys_dirs()).await.expect("healing the local drives reports their state instead of failing");

        (ADMIN_TYPES_HEAL_RESULT_ITEM.new_json_with(Box::new(res)), None)
    }

pub(crate) async fn list_buckets_handler(&self, options: &mut BucketOptions) -> (grid::Array<BucketInfo>, Option<grid::RemoteErr>) {
        let buckets = match list_buckets_local(&self.app.infra.drives, &Ctx::background(), options.clone(), &self.host.node.sys_dirs()).await {
            Ok(buckets_info) => buckets_info,
            Err(error) => {
                return (AO_BUCKET_INFO.new(), grid::new_remote_err(Some(&error)));
            }
        };
        let mut res = AO_BUCKET_INFO.new();
        for i in 0..buckets.len() {
            let bucket = buckets[i].clone();
            res.append(vec![bucket]);
        }
        (res, None)
    }
}

impl PeerRESTServer {
/// The bucket a call names: the buckets of the system itself are not for peers.
    pub(super) fn named_bucket(&self, mss: &grid::MSS) -> Result<String> {
        let bucket = mss.get_value(PEER_S3_BUCKET);
        if is_sys_meta_bucket(&self.host.node.sys_dirs(), &bucket) {
            return Err(RequestError::InvalidArgument.into());
        }
        Ok(bucket)
    }

// HeadBucketHandler implements peer BucketInfo call, returns bucket create date.
    pub(crate) async fn head_bucket_handler(&self, mss: &mut grid::MSS) -> PeerReply<VolInfo> {
        let result = async {
            let bucket = self.named_bucket(mss)?;
            let deleted = mss.get_value(PEER_S3_BUCKET_DELETED) == "true";
            let bucket_info = get_bucket_info_local(&self.app.infra.drives, &Ctx::background(), &bucket, BucketOptions { deleted, ..Default::default() }, &self.host.node.sys_dirs()).await?;
            Ok(VolInfo {
                name: bucket_info.name,
                created: bucket_info.created,
                deleted: bucket_info.deleted, // needed for site replication
                ..Default::default()
            })
        };
        reply(result.await)
    }

// DeleteBucketHandler implements peer delete bucket call.
    pub(crate) async fn delete_bucket_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            let bucket = self.named_bucket(mss)?;
            let force = mss.get_value(PEER_S3_BUCKET_FORCE_DELETE) == "true";
            delete_bucket_local(&self.app.infra.drives, &Ctx::background(), &bucket, DeleteBucketOptions { force, ..Default::default() }).await
        };
        no_payload(result.await)
    }

// MakeBucketHandler implements peer create bucket call.
    pub(crate) async fn make_bucket_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            let bucket = self.named_bucket(mss)?;
            let force_create = mss.get_value(PEER_S3_BUCKET_FORCE_CREATE) == "true";
            make_bucket_local(&self.app.infra.drives, &Ctx::background(), &bucket, MakeBucketOptions { force_create, ..Default::default() }).await
        };
        no_payload(result.await)
    }
}
