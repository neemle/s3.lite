use crate::cmd::peer_rest_server::peer_block_on;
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
use futures::future::{BoxFuture};
use http::StatusCode;
use s3lite_rpc_client::gob;
use std::sync::atomic::Ordering;
use crate::cmd::peer_rest_server::PeerRESTServer;

/// The registration of the grid calls of the peer server.
pub(super) struct PeerRegistration<'a> {
    pub(super) server: Arc<PeerRESTServer>,
    pub(super) manager: &'a grid::Manager,
}

impl PeerRegistration<'_> {
pub(super) fn register_all(&self) {
        self.register_iam_calls();
        self.register_bucket_calls();
        self.register_pool_calls();
        self.register_information_calls();
        self.register_streams();
    }

fn register_iam_calls(&self) {
        register_peer_call!(self, DELETE_POLICY_RPC, delete_policy_handler);
        register_peer_call!(self, DELETE_SVC_ACT_RPC, delete_service_account_handler);
        register_peer_call!(self, DELETE_USER_RPC, delete_user_handler);
        register_peer_call!(self, LOAD_GROUP_RPC, load_group_handler);
        register_peer_call!(self, LOAD_POLICY_MAPPING_RPC, load_policy_mapping_handler);
        register_peer_call!(self, LOAD_POLICY_RPC, load_policy_handler);
        register_peer_call!(self, LOAD_SVC_ACT_RPC, load_service_account_handler);
        register_peer_call!(self, LOAD_USER_RPC, load_user_handler);
    }

fn register_bucket_calls(&self) {
        register_peer_call!(self, DELETE_BUCKET_METADATA_RPC, delete_bucket_metadata_handler);
        register_peer_call!(self, DELETE_BUCKET_RPC, delete_bucket_handler);
        register_peer_call!(self, GET_ALL_BUCKET_STATS_RPC, get_all_bucket_stats_handler);
        register_peer_call!(self, GET_BUCKET_STATS_RPC, get_bucket_stats_handler);
        register_peer_call!(self, GET_METACACHE_LISTING_RPC, get_metacache_listing_handler);
        register_peer_call!(self, HEAD_BUCKET_RPC, head_bucket_handler);
        register_peer_call!(self, HEAL_BUCKET_RPC, heal_bucket_handler);
        register_peer_call!(self, LIST_BUCKETS_RPC, list_buckets_handler);
        register_peer_call!(self, LOAD_BUCKET_METADATA_RPC, load_bucket_metadata_handler);
        register_peer_call!(self, MAKE_BUCKET_RPC, make_bucket_handler);
        register_peer_call!(self, UPDATE_METACACHE_LISTING_RPC, update_metacache_listing_handler);
        register_peer_call!(self, CLEANUP_UPLOAD_ID_CACHE_META_RPC, handler_clear_upload_id);
    }

fn register_pool_calls(&self) {
        register_peer_call!(self, LOAD_REBALANCE_META_RPC, load_rebalance_meta_handler);
        register_peer_call!(self, LOAD_TRANSITION_TIER_CONFIG_RPC, load_transition_tier_config_handler);
        register_peer_call!(self, RELOAD_POOL_META_RPC, reload_pool_meta_handler);
        register_peer_call!(self, RELOAD_SITE_REPLICATION_CONFIG_RPC, reload_site_replication_config_handler);
        register_peer_call!(self, STOP_REBALANCE_RPC, stop_rebalance_handler);
        register_peer_call!(self, SIGNAL_SERVICE_RPC, signal_service_handler);
    }

fn register_information_calls(&self) {
        register_peer_call!(self, GET_BACKGROUND_HEAL_STATUS_RPC, background_heal_status_handler);
        register_peer_call!(self, GET_BANDWIDTH_RPC, get_bandwidth);
        register_peer_call!(self, GET_CP_US_HANDLER, get_cp_us_handler);
        register_peer_call!(self, GET_LAST_DAY_TIER_STATS_RPC, get_last_day_tier_stats_handler);
        register_peer_call!(self, GET_LOCKS_RPC, get_locks_handler);
        register_peer_call!(self, GET_MEM_INFO_RPC, get_mem_info_handler);
        register_peer_call!(self, GET_METRICS_RPC, get_metrics_handler);
        register_peer_call!(self, GET_NET_INFO_RPC, get_net_info_handler);
        register_peer_call!(self, GET_OS_INFO_RPC, get_os_info_handler);
        register_peer_call!(self, GET_PARTITIONS_RPC, get_partitions_handler);
        register_peer_call!(self, GET_PEER_BUCKET_METRICS_RPC, get_peer_bucket_metrics);
        register_peer_call!(self, GET_PEER_METRICS_RPC, get_peer_metrics);
        register_peer_call!(self, GET_PROC_INFO_RPC, get_proc_info_handler);
        register_peer_call!(self, GET_RESOURCE_METRICS_RPC, get_resource_metrics);
        register_peer_call!(self, GET_SR_METRICS_RPC, get_sr_metrics_handler);
        register_peer_call!(self, GET_SYS_CONFIG_RPC, get_sys_config_handler);
        register_peer_call!(self, GET_SYS_ERRORS_RPC, get_sys_errors_handler);
        register_peer_call!(self, GET_SYS_SERVICES_RPC, get_sys_services_handler);
        register_peer_call!(self, LOCAL_STORAGE_INFO_RPC, local_storage_info_handler);
        register_peer_call!(self, SERVER_INFO_RPC, server_info_handler);
    }

/// The calls that stream (console log, trace) and the one that needs no server.
    fn register_streams(&self) {
        let server = self.server.clone();
        let console_log_handler = Arc::new(move |ctx: grid::Ctx, parameters: grid::MSS, out: mpsc::Sender<grid::Bytes>| {
            let server = server.clone();
            async move { server.console_log_handler(ctx, parameters, out).await }.boxed()
        });
        logger::fatal_if(CONSOLE_LOG_RPC.register(self.manager, console_log_handler, &[]).err().as_ref(), "unable to register handler", &[]);
        logger::fatal_if(
            RESTORE_CAPABILITY_RPC.register_handler(self.manager, Arc::new(|params: &mut grid::MSS| restore_capability_handler(params)), &[]).err().as_ref(),
            "unable to register handler",
            &[],
        );
        let server = self.server.clone();
        let trace = grid::StreamHandler {
            handle: Arc::new(move |ctx: grid::Ctx, payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>| {
                let server = server.clone();
                async move { server.trace_handler(ctx, payload, out).await }.boxed()
            }),
            subroute: "".to_string(),
            out_capacity: 100000,
        };
        logger::fatal_if(self.manager.register_streaming_handler(grid::HANDLER_TRACE, trace).err().as_ref(), "unable to register handler", &[]);
    }
}
