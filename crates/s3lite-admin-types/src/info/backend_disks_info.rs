use serde::Deserialize;
use std::collections::HashMap;
use serde::Serialize;

use crate::info::impl_timed_action::Disk;
use crate::info::macro_static_str_newtype::{is_zero_u64, BackendDisks, BackendType, BackendTypeName};
impl BackendDisks {
    /// Merge - Reduce two endpoint-disk maps into a single one (values of equal keys are summed).
    pub fn merge(&self, d2: &BackendDisks) -> BackendDisks {
        let mut merged: HashMap<String, i32> = HashMap::new();
        for (k, value) in self.0.iter() {
            merged.insert(k.clone(), *value);
        }
        for (k, value) in d2.0.iter() {
            *merged.entry(k.clone()).or_insert(0) += *value;
        }
        BackendDisks(merged)
    }

    /// Sum - Return the sum of the disks in the endpoint-disk map.
    pub fn sum(&self) -> i32 {
        let mut total_disks = 0;
        for (_, value) in self.0.iter() {
            total_disks += *value;
        }
        total_disks
    }
}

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

// Go nil slices / maps marshal as `null`, empty-but-allocated ones as `[]` / `{}`; the Rust values cannot tell them
// apart, so these fields (nil in practice whenever they are empty) serialize as null.
fn vec_null_if_empty<S: serde::Serializer>(value: &Vec<i32>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.is_empty() { serializer.serialize_none() } else { serde::Serialize::serialize(value, serializer) }
}

fn vec_null_ok<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<i32>, D::Error> {
    Ok(<Option<Vec<i32>> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

fn map_null_ok<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<BackendDisks, D::Error> {
    Ok(<Option<BackendDisks> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

fn map_null_if_empty<S: serde::Serializer>(value: &BackendDisks, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.0.is_empty() { serializer.serialize_none() } else { serde::Serialize::serialize(value, serializer) }
}

/// StorageInfo - represents total capacity of underlying storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageInfo {
    #[serde(rename = "Disks")]
    pub disks: Vec<Disk>,

    #[serde(rename = "Backend")]
    pub backend: BackendInfo,
}

/// TimedAction contains a number of actions and their accumulated duration in nanoseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimedAction {
    #[serde(rename = "count")]
    pub count: u64,
    #[serde(rename = "acc_time_ns")]
    pub acc_time: u64,
    #[serde(rename = "min_ns", skip_serializing_if = "is_zero_u64")]
    pub min_time: u64,
    #[serde(rename = "max_ns", skip_serializing_if = "is_zero_u64")]
    pub max_time: u64,
    #[serde(rename = "bytes", skip_serializing_if = "is_zero_u64")]
    pub bytes: u64,
}
