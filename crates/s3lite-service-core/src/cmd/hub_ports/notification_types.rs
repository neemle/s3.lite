//! Values the cluster notification system returns to its callers.
#![warn(unused_must_use)]
use anyhow::Error;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use crate::pkg::net as xnet;

// NotificationPeerErr returns error associated for a remote peer.
#[derive(Default)]
pub struct NotificationPeerErr {
    pub host: xnet::Host,   // Remote host on which the rpc call was initiated
    pub err: Option<Error>, // Error returned by the remote peer for an rpc call
}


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
