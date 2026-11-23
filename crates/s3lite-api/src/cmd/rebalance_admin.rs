//! PORT OF go-src/cmd/rebalance-admin.go (113 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::cmd::admin_handlers::erasure_server_pools;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    ClusterStorageInfo, DataUsageCacheIO, PoolDecommissionControl, PoolInventory, PoolTopology,
    RebalanceMeta, RebalanceStats, pools,
};
use s3lite_sysio::disk;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::prelude::Result;
use s3lite_xl_storage::cmd::rename;
use serde::{Deserialize, Serialize};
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
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ctx::Ctx;
use crate::admin_types;

/// Go `time.Duration(f)`: float64 -> int64 conversion on x86-64 (CVTTSD2SI) yields the "integer indefinite" value
/// math.MinInt64 for NaN and for values outside the int64 range, where a Rust `as` cast saturates (and maps NaN to 0).
/// Rebalance status shows it as the ETA of a pool that has not moved a byte yet (division by zero bytes).
pub fn go_float_to_duration(f: f64) -> i64 {
    if f.is_nan() || f >= 9_223_372_036_854_775_808.0 || f < -9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    f as i64
}

// NOTE: Go time.Duration is carried as i64 nanoseconds (same JSON wire form).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "rebalPoolProgress")]
pub(crate) struct RebalPoolProgress {
    #[serde(rename = "objects")]
    pub num_objects: u64,
    #[serde(rename = "versions")]
    pub num_versions: u64,
    #[serde(rename = "bytes")]
    pub bytes: u64,
    #[serde(rename = "bucket")]
    pub bucket: String,
    #[serde(rename = "object")]
    pub object: String,
    #[serde(rename = "elapsed")]
    pub elapsed: i64, // time.Duration (ns)
    #[serde(rename = "eta")]
    pub eta: i64, // time.Duration (ns)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "rebalancePoolStatus")]
pub(crate) struct RebalancePoolStatus {
    #[serde(rename = "id")]
    pub id: i64, // Pool index (zero-based)
    #[serde(rename = "status")]
    pub status: String, // Active if rebalance is running, empty otherwise
    #[serde(rename = "used")]
    pub used: f64, // Percentage used space
    #[serde(rename = "progress")]
    pub progress: RebalPoolProgress, // is empty when rebalance is not running
}

// rebalanceAdminStatus holds rebalance status related information exported to the admin API and the console.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "rebalanceAdminStatus")]
pub(crate) struct RebalanceAdminStatus {
    #[serde(rename = "ID")]
    pub id: String, // identifies the ongoing rebalance operation by a uuid
    #[serde(rename = "pools")]
    pub pools: Vec<RebalancePoolStatus>, // contains all pools, including inactive
    #[serde(rename = "stoppedAt", default, with = "s3lite_time::go_json")]
    pub stopped_at: Timestamp,
}

// time.Time.IsZero
fn time_is_zero(timestamp: &Timestamp) -> bool {
    timestamp.is_zero()
}

pub(crate) async fn rebalance_status(ctx: &Ctx, object_api: &dyn ObjectLayer) -> Result<RebalanceAdminStatus> {
    let erasure_server_pools = object_api;
    // Load latest rebalance status
    let mut metadata = RebalanceMeta::default();
    metadata.load(ctx, erasure_server_pools.pool_sets(0).expect("the first pool").as_ref()).await?;

    // Compute disk usage percentage
    let storage_info = object_api.storage_info(ctx, true).await;
    let space = pool_space(&storage_info.disks, erasure_server_pools.pool_count());
    let mut report = RebalanceReport { metadata: &metadata, space, stop_time: metadata.stopped_at };
    let pools = metadata.pool_stats.iter().enumerate().filter_map(|(index, stats)| stats.as_ref().map(|stats| report.pool_status(index, stats))).collect();
    Ok(RebalanceAdminStatus { id: metadata.id.clone(), stopped_at: metadata.stopped_at, pools })
}

/// The space of the drives of one pool.
#[derive(Clone, Default)]
pub(crate) struct RebalancePoolSpace {
    pub available: u64,
    pub total: u64,
}

/// The space of each pool: what its drives report. A drive that names no pool of the server is ignored (upstream issue 16500).
pub(crate) fn pool_space(disks: &[admin_types::Disk], pool_count: usize) -> Vec<RebalancePoolSpace> {
    let mut space = vec![RebalancePoolSpace::default(); pool_count];
    for disk in disks {
        let Some(pool) = usize::try_from(disk.pool_index).ok().and_then(|index| space.get_mut(index)) else { continue };
        pool.available += disk.available_space;
        pool.total += disk.total_space;
    }
    space
}

impl RebalancePoolSpace {
    fn used_share(&self) -> f64 {
        self.total.wrapping_sub(self.available) as f64 / self.total as f64
    }
}

/// The status of the pools of one rebalance: the stored metadata of the operation, the space of the pools, and the time
/// the operation stopped (the end of a pool that finished counts for the pools after it).
pub(crate) struct RebalanceReport<'a> {
    pub metadata: &'a RebalanceMeta,
    pub space: Vec<RebalancePoolSpace>,
    pub stop_time: Timestamp,
}

impl RebalanceReport<'_> {
    pub(crate) fn pool_status(&mut self, index: usize, stats: &RebalanceStats) -> RebalancePoolStatus {
        let status = RebalancePoolStatus {
            id: index as i64,
            status: stats.info.status.string(),
            used: self.space[index].used_share(),
            ..Default::default()
        };
        if !stats.participating {
            return status;
        }
        RebalancePoolStatus { progress: self.progress(stats), ..status }
    }

    fn progress(&mut self, stats: &RebalanceStats) -> RebalPoolProgress {
        // for participating pools, total bytes to be rebalanced by this pool is given by,
        // pf_c = (f_i + x)/c_i,
        // pf_c - percentage free space across pools, f_i - ith pool's free space, c_i - ith pool's capacity
        // i.e. x = c_i*pfc -f_i
        let total_bytes_to_rebal = stats.init_capacity as f64 * self.metadata.percent_free_goal - stats.init_free_space as f64;
        let mut elapsed: i64 = (Timestamp::now() - stats.info.start_time).num_nanoseconds().unwrap_or(0);
        let mut eta: i64 = go_float_to_duration(total_bytes_to_rebal * elapsed as f64 / stats.bytes as f64);
        if !time_is_zero(&stats.info.end_time) {
            self.stop_time = stats.info.end_time;
        }
        if !time_is_zero(&self.stop_time) {
            // rebalance is stopped or completed
            elapsed = (self.stop_time - stats.info.start_time).num_nanoseconds().unwrap_or(0);
            eta = 0;
        }
        RebalPoolProgress { num_objects: stats.num_objects, num_versions: stats.num_versions, bytes: stats.bytes, elapsed, eta, ..Default::default() }
    }
}
