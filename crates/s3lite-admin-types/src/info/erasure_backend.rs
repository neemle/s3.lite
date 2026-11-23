use crate::BackendTypeName;
use std::time::Duration as StdDuration;
use crate::logger::{
    LOG_KIND_ALL, LOG_KIND_APPLICATION, LOG_KIND_ERROR, LOG_KIND_EVENT, LOG_KIND_FATAL,
    LOG_KIND_INFO, LOG_KIND_SRV, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_APPLICATION,
    LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING,
    LogKind, LogMask,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use crate::misc::TargetIDStatus;
use s3lite_time::Timestamp;
use crate::info::sysroot::sys_path;
use std::io;
use std::path::Path;

/// ErasureBackend contains specific erasure storage information
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ErasureBackend {
    #[serde(rename = "backendType")]
    pub type_: BackendTypeName,
    #[serde(rename = "onlineDisks")]
    pub online_disks: i32,
    #[serde(rename = "offlineDisks")]
    pub offline_disks: i32,
    // Parity disks for currently configured Standard storage class.
    #[serde(rename = "standardSCParity")]
    pub standard_sc_parity: i32,
    // Parity disks for currently configured Reduced Redundancy storage class.
    #[serde(rename = "rrSCParity")]
    pub rrsc_parity: i32,
    // Per pool total number of sets
    #[serde(rename = "totalSets")]
    pub total_sets: Vec<i32>,
    // Per pool number of disks per set
    #[serde(rename = "totalDrivesPerSet")]
    pub drives_per_set: Vec<i32>,
}
