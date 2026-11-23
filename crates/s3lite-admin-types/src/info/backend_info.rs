use crate::info::zero_info::map_null_if_empty;
use crate::info::zero_info::map_null_ok;
use crate::info::zero_info::vec_null_if_empty;
use crate::info::zero_info::vec_null_ok;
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
use crate::info::backend_type::BackendType;
use crate::info::backend_disks::BackendDisks;

/// BackendInfo - contains info of the underlying backend (Go: no json tags, so the keys are the field names)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackendInfo {
    // Represents various backend types, currently on FS, Erasure and Gateway
    #[serde(rename = "Type")]
    pub type_: BackendType,

    // Following fields are only meaningful if BackendType is Gateway.
    #[serde(rename = "GatewayOnline")]
    pub gateway_online: bool,

    // Following fields are only meaningful if BackendType is Erasure.
    #[serde(rename = "OnlineDisks", serialize_with = "map_null_if_empty", deserialize_with = "map_null_ok")]
    pub online_disks: BackendDisks, // Online disks during server startup.
    #[serde(rename = "OfflineDisks", serialize_with = "map_null_if_empty", deserialize_with = "map_null_ok")]
    pub offline_disks: BackendDisks, // Offline disks during server startup.

    // Following fields are only meaningful if BackendType is Erasure.
    #[serde(rename = "StandardSCData", serialize_with = "vec_null_if_empty", deserialize_with = "vec_null_ok")]
    pub standard_sc_data: Vec<i32>, // Data disks for currently configured Standard storage class.
    #[serde(rename = "StandardSCParities", serialize_with = "vec_null_if_empty", deserialize_with = "vec_null_ok")]
    pub standard_sc_parities: Vec<i32>, // Parity disks per pool for currently configured Standard storage class
    #[serde(rename = "RRSCData", serialize_with = "vec_null_if_empty", deserialize_with = "vec_null_ok")]
    pub rrsc_data: Vec<i32>, // Data disks for currently configured Reduced Redundancy storage class.
    #[serde(rename = "RRSCParities", serialize_with = "vec_null_if_empty", deserialize_with = "vec_null_ok")]
    pub rrsc_parities: Vec<i32>, // Parity disks per pool for currently configured Reduced Redundancy storage class.

    // Adds number of erasure sets and drives per set.
    #[serde(rename = "TotalSets", serialize_with = "vec_null_if_empty", deserialize_with = "vec_null_ok")]
    pub total_sets: Vec<i32>, // Each index value corresponds to per pool
    #[serde(rename = "DrivesPerSet", serialize_with = "vec_null_if_empty", deserialize_with = "vec_null_ok")]
    pub drives_per_set: Vec<i32>, // Each index value corresponds to per pool

    // Deprecated Aug 2023
    #[serde(rename = "StandardSCParity")]
    pub standard_sc_parity: i32, // Parity disks for currently configured Standard storage class.
    #[serde(rename = "RRSCParity")]
    pub rrsc_parity: i32, // Parity disks for currently configured Reduced Redundancy storage class.
}
