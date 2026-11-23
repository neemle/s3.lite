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
use crate::cmd::peer_rest_server::peer_log::{no_payload, required_value};
use crate::cmd::peer_rest_server::peer_rest_server::PeerRESTServer;
use crate::cmd::peer_rest_server::peer_reply::PeerReply;

impl PeerRESTServer {
// GetSysConfigHandler - returns system config information.
    // (only the config that are of concern to s3.lite)
    pub(crate) async fn get_sys_config_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::SysConfig>, Option<grid::RemoteErr>) {
        let info = admin_types::get_sys_config(&Ctx::background(), &self.host.node.local_node_name()).await;
        (ADMIN_TYPES_SYS_CONFIG.new_json_with(Box::new(info)), None)
    }

// GetSysServicesHandler - returns system services information.
    // (only the services that are of concern to s3.lite)
    pub(crate) async fn get_sys_services_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::SysServices>, Option<grid::RemoteErr>) {
        let info = admin_types::get_sys_services(&Ctx::background(), &self.host.node.local_node_name()).await;
        (ADMIN_TYPES_SYS_SERVICES.new_json_with(Box::new(info)), None)
    }

// GetSysErrorsHandler - returns system level errors
    pub(crate) async fn get_sys_errors_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::SysErrors>, Option<grid::RemoteErr>) {
        let info = admin_types::get_sys_errors(&Ctx::background(), &self.host.node.local_node_name()).await;
        (ADMIN_TYPES_SYS_ERRORS.new_json_with(Box::new(info)), None)
    }

// DeleteBucketMetadataHandler - Delete in memory bucket metadata
    pub(crate) async fn delete_bucket_metadata_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let bucket_name = match required_value(mss, PEER_REST_BUCKET, "Bucket name is missing") {
            Ok(bucket_name) => bucket_name,
            Err(error) => return no_payload::<()>(Err(error)),
        };

        current_replication_stats(&self.app.repl).delete(&bucket_name);
        self.app.buckets.bucket_metadata_sys.remove_entries(&[bucket_name.clone()]);
        self.app.repl.bucket_target_sys.delete(&bucket_name);
        self.app.notify.event_notifier.remove_notification(&bucket_name);
        self.app.tele.bucket_conn_stats.delete(&bucket_name);
        self.app.tele.bucket_http_stats.delete(&bucket_name);
        // if localMetacacheMgr != nil
        self.app.infra.metacache().delete_bucket_cache(&bucket_name).await;
        no_payload(Ok(()))
    }

// GetAllBucketStatsHandler - fetches bucket replication stats for all buckets from this peer.
    pub(crate) async fn get_all_bucket_stats_handler(&self, _mss: &mut grid::MSS) -> (BucketStatsMap, Option<grid::RemoteErr>) {
        let replication_stats = current_replication_stats(&self.app.repl).get_all();
        let mut bucket_stats_map: HashMap<String, BucketStats> = HashMap::with_capacity(replication_stats.len());
        for (k, stats) in replication_stats.iter() {
            bucket_stats_map.insert(k.clone(), BucketStats {
                replication_stats: stats.clone(),
                proxy_stats: current_replication_stats(&self.app.repl).get_proxy_stats(k),
                ..Default::default()
            });
        }
        (BucketStatsMap { stats: bucket_stats_map, timestamp: Timestamp::now() }, None)
    }

// GetBucketStatsHandler - fetches current in-memory bucket stats, currently only
    // returns BucketStats, that currently includes the replication statistics.
    pub(crate) async fn get_bucket_stats_handler(&self, vars: &mut grid::MSS) -> (BucketStats, Option<grid::RemoteErr>) {
        let Ok(bucket_name) = required_value(vars, PEER_REST_BUCKET, "Bucket name is missing") else {
            return (BucketStats::default(), grid::new_remote_err_string("Bucket name is missing"));
        };
        let state = current_replication_stats(&self.app.repl);
        let bs = BucketStats {
            replication_stats: state.get_value(&bucket_name),
            queue_stats: ReplicationQueueStats { nodes: vec![state.get_node_queue_stats(&bucket_name)], ..Default::default() },
            proxy_stats: state.get_proxy_stats(&bucket_name), ..Default::default()
        };
        (bs, None)
    }

// GetSRMetricsHandler - fetches current in-memory replication stats at site level from this peer
    pub(crate) async fn get_sr_metrics_handler(&self, _mss: &mut grid::MSS) -> (SRMetricsSummary, Option<grid::RemoteErr>) {
        if let Err(error) = self.object_layer() {
            return (SRMetricsSummary::default(), grid::new_remote_err(Some(&error)));
        }
        (current_replication_stats(&self.app.repl).get_sr_metrics_for_node(), None)
    }

// LoadBucketMetadataHandler - reloads in memory bucket metadata
    pub(crate) async fn load_bucket_metadata_handler(&self, mss: &mut grid::MSS) -> PeerReply<grid::NoPayload> {
        let result = async {
            let bucket_name = required_value(mss, PEER_REST_BUCKET, "Bucket name is missing")?;
            let obj_api = self.object_layer()?;
            let metadata = load_bucket_metadata(self.app, &Ctx::background(), &obj_api, &bucket_name).await?;

            // Publish the reloaded metadata unconditionally. Overlapping peer reloads
            // may briefly leave the resident cache a revision behind, or momentarily
            // apply an older reload's derived registries. The resident cache may lag
            // until another authoritative update advances it; the periodic metadata
            // refresh is only best-effort here and cannot repair a divergence whose
            // maximum per-config timestamp already equals the resident record's (its
            // staleness check compares the same lastUpdate() and would see no change).
            // This acceptable-until-refresh behavior is deliberate: lastUpdate() is the
            // max of per-config timestamps and cannot order whole-record revisions, so a
            // publication guard keyed on it would wrongly reject legitimately newer
            // records (issue #105 follow-up dropped that guard).
            self.app.buckets.bucket_metadata_sys.set(&bucket_name, metadata.clone());

            // A reloaded record always holds both configs (a bucket without them has the empty ones).
            metadata.notification_config.iter().for_each(|notification_config| self.app.notify.event_notifier.add_rules_map(&bucket_name, notification_config.to_rules_map()));
            metadata.bucket_target_config.iter().for_each(|targets| self.app.repl.bucket_target_sys.update_all_targets(&bucket_name, Some(targets)));
            Ok(())
        };
        no_payload(result.await)
    }

pub(crate) async fn get_metacache_listing_handler(&self, options: &mut ListPathOptions) -> (Metacache, Option<grid::RemoteErr>) {
        let response = self.app.infra.metacache().get_bucket(&Ctx::background(), &options.bucket).await.find_cache(options.clone());
        (response, None)
    }

pub(crate) async fn update_metacache_listing_handler(&self, request: &mut Metacache) -> (Metacache, Option<grid::RemoteErr>) {
        let cache = match self.app.infra.metacache().update_cache_entry(request.clone()).await {
            Ok(cache) => cache,
            Err(error) => {
                return (Metacache::default(), grid::new_remote_err(Some(&error)));
            }
        };
        (cache, None)
    }
}
