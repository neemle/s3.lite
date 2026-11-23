use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;
use crate::cmd::admin_handlers::constants::OPERATION_TIMEOUT;
use crate::cmd::admin_handlers::object_perf::get_pools_info;
use crate::cmd::admin_handlers::data_usage_summary::DataUsageSummary;

/// The parts of the info of the cluster that the object layer answers: the mode, the data usage, the backend and the pools.
pub(super) struct ObjectLayerInfo {
    pub(super) mode: admin_types::ItemState,
    pub(super) data: DataUsageSummary,
    pub(super) backend: admin_types::ErasureBackend,
    pub(super) pools: HashMap<i64, HashMap<i64, admin_types::ErasureSetInfo>>,
}

impl ObjectLayerInfo {
/// What the info says while there is no object layer yet.
    pub(super) fn initializing() -> ObjectLayerInfo {
        ObjectLayerInfo { mode: admin_types::ITEM_INITIALIZING, data: DataUsageSummary::default(), backend: admin_types::ErasureBackend::default(), pools: HashMap::new() }
    }

pub(super) async fn gather(ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, servers: &[admin_types::ServerProperties], with_pools: bool) -> ObjectLayerInfo {
        let data = DataUsageSummary::load(ctx, object_api).await;
        // Calculate the number of online/offline disks of all nodes
        let all_disks: Vec<admin_types::Disk> = servers.iter().flat_map(|server| server.disks.iter().cloned()).collect();
        let (online_disks, offline_disks) = get_online_offline_disks_stats(&all_disks);
        // Fetching the backend information
        let backend_info = object_api.backend_info();
        let backend = admin_types::ErasureBackend {
            type_: admin_types::ERASURE_TYPE,
            online_disks: online_disks.sum(),
            offline_disks: offline_disks.sum(),
            standard_sc_parity: backend_info.standard_sc_parity,
            rrsc_parity: backend_info.rrsc_parity,
            total_sets: backend_info.total_sets.clone(),
            drives_per_set: backend_info.drives_per_set.clone(),
            ..Default::default()
        };
        let mut pools = HashMap::new();
        if with_pools {
            let pools_ctx = ctx.with_timeout(OPERATION_TIMEOUT);
            pools = get_pools_info(object_api, &pools_ctx, &all_disks).await;
            pools_ctx.cancel();
        }
        ObjectLayerInfo { mode: admin_types::ITEM_ONLINE, data, backend, pools }
    }
}
