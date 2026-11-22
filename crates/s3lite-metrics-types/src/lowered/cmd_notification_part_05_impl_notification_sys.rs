//! Items lowered out of `cmd/notification/part_05_impl_notification_sys` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::EndpointServerPools;
use s3lite_admin_types as admin_types;

// Construct a list of offline disks information for a given node.
// If offlineHost is empty, do it for the local disks.
pub fn get_offline_disks(offline_host: &str, endpoints: &EndpointServerPools) -> Vec<admin_types::Disk> {
    let mut offline_disks: Vec<admin_types::Disk> = Vec::new();
    for pool in endpoints.iter() {
        for ep in pool.endpoints.iter() {
            if offline_host.is_empty() && ep.is_local || offline_host == ep.host {
                offline_disks.push(admin_types::Disk {
                    endpoint: ep.string(),
                    state: admin_types::ITEM_OFFLINE.to_string(),
                    pool_index: ep.pool_idx,
                    set_index: ep.set_idx,
                    disk_index: ep.disk_idx,
                    ..Default::default()
                });
            }
        }
    }
    offline_disks
}
