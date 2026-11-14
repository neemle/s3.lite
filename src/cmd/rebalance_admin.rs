//! PORT OF go-src/cmd/rebalance-admin.go (113 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};
use crate::vendor::context::{self, Context};

/// Go `time.Duration(f)`: float64 -> int64 conversion on x86-64 (CVTTSD2SI) yields the "integer indefinite" value
/// math.MinInt64 for NaN and for values outside the int64 range, where a Rust `as` cast saturates (and maps NaN to 0).
/// Rebalance status shows it as the ETA of a pool that has not moved a byte yet (division by zero bytes).
pub fn goFloatToDuration(f: f64) -> i64 {
    if f.is_nan() || f >= 9_223_372_036_854_775_808.0 || f < -9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    f as i64
}

// NOTE: Go time.Duration is carried as i64 nanoseconds (same JSON wire form).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct rebalPoolProgress {
    #[serde(rename = "objects")]
    pub NumObjects: u64,
    #[serde(rename = "versions")]
    pub NumVersions: u64,
    #[serde(rename = "bytes")]
    pub Bytes: u64,
    #[serde(rename = "bucket")]
    pub Bucket: String,
    #[serde(rename = "object")]
    pub Object: String,
    #[serde(rename = "elapsed")]
    pub Elapsed: i64, // time.Duration (ns)
    #[serde(rename = "eta")]
    pub ETA: i64, // time.Duration (ns)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct rebalancePoolStatus {
    #[serde(rename = "id")]
    pub ID: i64, // Pool index (zero-based)
    #[serde(rename = "status")]
    pub Status: String, // Active if rebalance is running, empty otherwise
    #[serde(rename = "used")]
    pub Used: f64, // Percentage used space
    #[serde(rename = "progress")]
    pub Progress: rebalPoolProgress, // is empty when rebalance is not running
}

// rebalanceAdminStatus holds rebalance status related information exported to mc, console, etc.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct rebalanceAdminStatus {
    pub ID: String, // identifies the ongoing rebalance operation by a uuid
    #[serde(rename = "pools")]
    pub Pools: Vec<rebalancePoolStatus>, // contains all pools, including inactive
    #[serde(rename = "stoppedAt", default, with = "crate::vendor::time::go_json")]
    pub StoppedAt: crate::domain::kernel::gotime::Time,
}

// time.Time.IsZero
fn timeIsZero(t: &crate::domain::kernel::gotime::Time) -> bool {
    t.IsZero()
}

pub async fn rebalanceStatus(ctx: &Context, z: &erasureServerPools) -> Result<rebalanceAdminStatus> {
    let mut r = rebalanceAdminStatus::default();
    // Load latest rebalance status
    let mut meta = rebalanceMeta::default();
    meta.load(ctx, z.serverPools[0].as_ref()).await?;

    // Compute disk usage percentage
    let si = z.StorageInfo(ctx, true).await;
    #[derive(Clone, Default)]
    struct diskStat {
        AvailableSpace: u64,
        TotalSpace: u64,
    }
    let mut diskStats: Vec<diskStat> = vec![diskStat::default(); z.serverPools.len()];
    for disk in si.Disks.iter() {
        // Ignore invalid.
        if disk.PoolIndex < 0 || diskStats.len() <= disk.PoolIndex as usize {
            // https://github.com/minio/minio/issues/16500
            continue;
        }
        diskStats[disk.PoolIndex as usize].AvailableSpace += disk.AvailableSpace;
        diskStats[disk.PoolIndex as usize].TotalSpace += disk.TotalSpace;
    }

    let mut stopTime = meta.StoppedAt;
    r = rebalanceAdminStatus {
        ID: meta.ID.clone(),
        StoppedAt: meta.StoppedAt,
        Pools: vec![rebalancePoolStatus::default(); meta.PoolStats.len()],
    };
    for (i, ps) in meta.PoolStats.iter().enumerate() {
        let ps = ps.as_ref().unwrap();
        r.Pools[i] = rebalancePoolStatus {
            ID: i as i64,
            Status: ps.Info.Status.String(),
            Used: (diskStats[i].TotalSpace.wrapping_sub(diskStats[i].AvailableSpace)) as f64 / diskStats[i].TotalSpace as f64,
            ..Default::default()
        };
        if !ps.Participating {
            continue;
        }
        // for participating pools, total bytes to be rebalanced by this pool is given by,
        // pf_c = (f_i + x)/c_i,
        // pf_c - percentage free space across pools, f_i - ith pool's free space, c_i - ith pool's capacity
        // i.e. x = c_i*pfc -f_i
        let totalBytesToRebal = ps.InitCapacity as f64 * meta.PercentFreeGoal - ps.InitFreeSpace as f64;
        let mut elapsed: i64 = (crate::domain::kernel::gotime::Now() - ps.Info.StartTime).num_nanoseconds().unwrap_or(0);
        let mut eta: i64 = goFloatToDuration(totalBytesToRebal * elapsed as f64 / ps.Bytes as f64);
        if !timeIsZero(&ps.Info.EndTime) {
            stopTime = ps.Info.EndTime;
        }

        if !timeIsZero(&stopTime) {
            // rebalance is stopped or completed
            elapsed = (stopTime - ps.Info.StartTime).num_nanoseconds().unwrap_or(0);
            eta = 0;
        }

        r.Pools[i].Progress = rebalPoolProgress {
            NumObjects: ps.NumObjects,
            NumVersions: ps.NumVersions,
            Bytes: ps.Bytes,
            Elapsed: elapsed,
            ETA: eta,
            ..Default::default()
        };
    }
    Ok(r)
}
