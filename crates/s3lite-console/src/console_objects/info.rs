//! Deployment summary of the object-layer adapter (`GET /admin/info`).
use super::layer::Layer;
use crate::env::ConsoleEnv;
use crate::console::backend::{AdminInfo, BackendResult, DriveInfo, ServerInfo};
use crate::admin_types;

const ERASURE: admin_types::BackendType = admin_types::Erasure;

fn drive_info(d: &admin_types::Disk) -> DriveInfo {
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
fn online_drives(storage: &admin_types::StorageInfo) -> i64 {
    storage.Disks.iter().filter(|d| d.State == "ok").count() as i64
}

fn server_info(env: &dyn ConsoleEnv, storage: &admin_types::StorageInfo) -> ServerInfo {
    let endpoint = env.server_endpoint();
    let (version, commit) = env.build_info();
    ServerInfo {
        endpoint: if endpoint.is_empty() { "localhost".to_string() } else { endpoint },
        version,
        commit,
        state: "online".to_string(),
        uptime_secs: env.uptime_secs(),
        drives: storage.Disks.iter().map(drive_info).collect(),
    }
}

impl Layer {
    /// admin_info gathers servers, drives and usage; whatever is unknown stays zero.
    pub async fn admin_info(&self) -> BackendResult<AdminInfo> {
        let storage = self.obj.StorageInfo(&self.ctx, false).await;
        let usage = self.env.usage(&self.ctx, self.obj.clone()).await;
        let backend = &storage.Backend;
        Ok(AdminInfo {
            buckets: self.list_buckets().await.map(|b| b.len() as u64).unwrap_or(usage.buckets),
            objects: usage.objects,
            usage: usage.bytes,
            backend_type: if backend.Type == ERASURE { "Erasure" } else { "FS" }.to_string(),
            online_drives: online_drives(&storage),
            offline_drives: storage.Disks.len() as i64 - online_drives(&storage),
            standard_parity: backend.StandardSCParity as i64,
            rr_parity: backend.RRSCParity as i64,
            servers: vec![server_info(&*self.env, &storage)],
        })
    }
}
