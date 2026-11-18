//! PORT OF go-src/cmd/rebalance-admin.go (113 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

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
fn time_is_zero(t: &Timestamp) -> bool {
    t.is_zero()
}

pub(crate) async fn rebalance_status(ctx: &Ctx, erasure_server_pools: &ErasureServerPools) -> Result<RebalanceAdminStatus> {
    // Load latest rebalance status
    let mut metadata = RebalanceMeta::default();
    metadata.load(ctx, erasure_server_pools.server_pools[0].as_ref()).await?;

    // Compute disk usage percentage
    let si = erasure_server_pools.storage_info(ctx, true).await;
    #[derive(Clone, Default)]
    struct DiskStat {
        available_space: u64,
        total_space: u64,
    }
    let mut disk_stats: Vec<DiskStat> = vec![DiskStat::default(); erasure_server_pools.server_pools.len()];
    for disk in si.disks.iter() {
        // Ignore invalid.
        if disk.pool_index < 0 || disk_stats.len() <= disk.pool_index as usize {
            // upstream issue 16500
            continue;
        }
        disk_stats[disk.pool_index as usize].available_space += disk.available_space;
        disk_stats[disk.pool_index as usize].total_space += disk.total_space;
    }

    let mut stop_time = metadata.stopped_at;
    let mut r = RebalanceAdminStatus {
        id: metadata.id.clone(),
        stopped_at: metadata.stopped_at,
        pools: vec![RebalancePoolStatus::default(); metadata.pool_stats.len()],
    };
    for (i, ps) in metadata.pool_stats.iter().enumerate() {
        let ps = ps.as_ref().unwrap();
        r.pools[i] = RebalancePoolStatus {
            id: i as i64,
            status: ps.info.status.string(),
            used: (disk_stats[i].total_space.wrapping_sub(disk_stats[i].available_space)) as f64 / disk_stats[i].total_space as f64,
            ..Default::default()
        };
        if !ps.participating {
            continue;
        }
        // for participating pools, total bytes to be rebalanced by this pool is given by,
        // pf_c = (f_i + x)/c_i,
        // pf_c - percentage free space across pools, f_i - ith pool's free space, c_i - ith pool's capacity
        // i.e. x = c_i*pfc -f_i
        let total_bytes_to_rebal = ps.init_capacity as f64 * metadata.percent_free_goal - ps.init_free_space as f64;
        let mut elapsed: i64 = (Timestamp::now() - ps.info.start_time).num_nanoseconds().unwrap_or(0);
        let mut eta: i64 = go_float_to_duration(total_bytes_to_rebal * elapsed as f64 / ps.bytes as f64);
        if !time_is_zero(&ps.info.end_time) {
            stop_time = ps.info.end_time;
        }

        if !time_is_zero(&stop_time) {
            // rebalance is stopped or completed
            elapsed = (stop_time - ps.info.start_time).num_nanoseconds().unwrap_or(0);
            eta = 0;
        }

        r.pools[i].progress = RebalPoolProgress {
            num_objects: ps.num_objects,
            num_versions: ps.num_versions,
            bytes: ps.bytes,
            elapsed: elapsed,
            eta: eta,
            ..Default::default()
        };
    }
    Ok(r)
}
