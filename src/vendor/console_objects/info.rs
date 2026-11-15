//! Deployment summary of the object-layer adapter (`GET /admin/info`).
use super::layer::Layer;
use crate::cmd::{globalBootTime, globalSrvEndpoint, loadDataUsageFromBackend, CommitID, ReleaseTag};
use crate::console::backend::{AdminInfo, BackendResult, DriveInfo, ServerInfo};
use crate::madmin;

const ERASURE: madmin::BackendType = madmin::Erasure;

fn drive_info(d: &madmin::Disk) -> DriveInfo {
    DriveInfo {
        endpoint: d.Endpoint.clone(),
        path: d.DrivePath.clone(),
        state: d.State.clone(),
        uuid: d.UUID.clone(),
        total: d.TotalSpace,
        used: d.UsedSpace,
        available: d.AvailableSpace,
        healing: d.Healing,
    }
}

/// online_drives counts the drives reporting "ok".
fn online_drives(storage: &madmin::StorageInfo) -> i64 {
    storage.Disks.iter().filter(|d| d.State == "ok").count() as i64
}

fn uptime_secs() -> u64 {
    globalBootTime.elapsed().map(|d| d.as_secs()).unwrap_or(0)
}

fn server_info(storage: &madmin::StorageInfo) -> ServerInfo {
    let endpoint = globalSrvEndpoint.read().clone();
    ServerInfo {
        endpoint: if endpoint.is_empty() { "localhost".to_string() } else { endpoint },
        version: ReleaseTag.to_string(),
        commit: CommitID.to_string(),
        state: "online".to_string(),
        uptime_secs: uptime_secs(),
        drives: storage.Disks.iter().map(drive_info).collect(),
    }
}

impl Layer {
    /// admin_info gathers servers, drives and usage; whatever is unknown stays zero.
    pub async fn admin_info(&self) -> BackendResult<AdminInfo> {
        let storage = self.obj.StorageInfo(&self.ctx, false).await;
        let usage = loadDataUsageFromBackend(&self.ctx.to_token(), self.obj.clone()).await.unwrap_or_default();
        let backend = &storage.Backend;
        Ok(AdminInfo {
            buckets: self.list_buckets().await.map(|b| b.len() as u64).unwrap_or(usage.BucketsCount),
            objects: usage.ObjectsTotalCount,
            usage: usage.ObjectsTotalSize,
            backend_type: if backend.Type == ERASURE { "Erasure" } else { "FS" }.to_string(),
            online_drives: online_drives(&storage),
            offline_drives: storage.Disks.len() as i64 - online_drives(&storage),
            standard_parity: backend.StandardSCParity as i64,
            rr_parity: backend.RRSCParity as i64,
            servers: vec![server_info(&storage)],
        })
    }
}
