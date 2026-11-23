use crate::internal::ioutil as xioutil;
use s3lite_time::Timestamp;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo};
use crate::domain::types::last_minute::AccElem;
use crate::reloc::replication::ReplicationState;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::reloc::erasure::{ERASURE_ALGORITHM, VERSION_PURGE_STATUS_KEY, hash_order};
use crate::reloc::misc::BLOCK_SIZE_V2;
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use crate::internal::crypto;
use crate::cmd::storage_datatypes::disk_metrics::DiskMetrics;

// DiskInfo is an extended type which returns current
// disk usage per path.
// The above means that any added/deleted fields are incompatible.
//
// The above means that any added/deleted fields are incompatible.
//
//msgp:tuple DiskInfo
// TODO(port): msgp tuple encoding (serialized as array) -- serde_tuple or custom
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DiskInfo {
    #[serde(rename = "Total")]
    pub total: u64,
    #[serde(rename = "Free")]
    pub free: u64,
    #[serde(rename = "Used")]
    pub used: u64,
    #[serde(rename = "UsedInodes")]
    pub used_inodes: u64,
    #[serde(rename = "FreeInodes")]
    pub free_inodes: u64,
    #[serde(rename = "Major")]
    pub major: u32,
    #[serde(rename = "Minor")]
    pub minor: u32,
    #[serde(rename = "NRRequests")]
    pub nr_requests: u64,
    #[serde(rename = "FSType")]
    pub fs_type: String,
    #[serde(rename = "RootDisk")]
    pub root_disk: bool,
    #[serde(rename = "Healing")]
    pub healing: bool,
    #[serde(rename = "Scanning")]
    pub scanning: bool,
    #[serde(rename = "Endpoint")]
    pub endpoint: String,
    #[serde(rename = "MountPath")]
    pub mount_path: String,
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Rotational")]
    pub rotational: bool,
    #[serde(rename = "Metrics")]
    pub metrics: DiskMetrics,
    #[serde(rename = "Error")]
    pub error: String, // carries the error over the network
}
