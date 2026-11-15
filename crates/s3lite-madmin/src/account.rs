#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! madmin-go v3 account info, server update status and bucket metadata import report types (part B).
use s3lite_time::Timestamp;
use crate::prelude::*;
use chrono::{DateTime, Utc};

// ---------------------------------------------------------------------------------------------
// Account info
// ---------------------------------------------------------------------------------------------

/// AccountAccess contains information about
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountAccess {
    #[serde(rename = "read")]
    pub Read: bool,
    #[serde(rename = "write")]
    pub Write: bool,
}

/// BucketDetails provides information about features currently turned-on per bucket.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketDetails {
    #[serde(rename = "versioning")]
    pub Versioning: bool,
    #[serde(rename = "versioningSuspended")]
    pub VersioningSuspended: bool,
    #[serde(rename = "locking")]
    pub Locking: bool,
    #[serde(rename = "replication")]
    pub Replication: bool,
    #[serde(rename = "tags")]
    pub Tagging: Option<Arc<crate::s3_client::pkg::tags::Tags>>,
    #[serde(rename = "quota")]
    pub Quota: Option<Arc<super::BucketQuota>>,
}

/// BucketAccessInfo represents bucket usage of a bucket, and its relevant
/// access type for an account
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketAccessInfo {
    #[serde(rename = "name")]
    pub Name: String,
    #[serde(rename = "size")]
    pub Size: u64,
    #[serde(rename = "objects")]
    pub Objects: u64,
    #[serde(rename = "objectHistogram")]
    pub ObjectSizesHistogram: HashMap<String, u64>,
    #[serde(rename = "objectsVersionsHistogram")]
    pub ObjectVersionsHistogram: HashMap<String, u64>,
    #[serde(rename = "details")]
    pub Details: Option<BucketDetails>,
    #[serde(rename = "prefixUsage", serialize_with = "ser_map_nil", deserialize_with = "de_map_nil")]
    pub PrefixUsage: HashMap<String, u64>,
    #[serde(rename = "created")]
    pub Created: Timestamp,
    #[serde(rename = "access")]
    pub Access: AccountAccess,
}

/// AccountInfo represents the account usage info of an
/// account across buckets.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountInfo {
    #[serde(rename = "AccountName")]
    pub AccountName: String,
    #[serde(rename = "Server")]
    pub Server: super::BackendInfo,
    #[serde(rename = "Policy", with = "super::users::madmin_rawjson")]
    pub Policy: Vec<u8>, // Use iam/policy.Parse to parse the result, to be done by the caller.
    #[serde(rename = "Buckets")]
    pub Buckets: Vec<BucketAccessInfo>,
}

// ---------------------------------------------------------------------------------------------
// Server update status
// ---------------------------------------------------------------------------------------------

/// ServerPeerUpdateStatus server update peer binary update result
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerPeerUpdateStatus {
    #[serde(rename = "host")]
    pub Host: String,
    #[serde(rename = "err", skip_serializing_if = "String::is_empty")]
    pub Err: String,
    #[serde(rename = "currentVersion")]
    pub CurrentVersion: String,
    #[serde(rename = "updatedVersion")]
    pub UpdatedVersion: String,
    #[serde(rename = "waitingDrives", skip_serializing_if = "HashMap::is_empty")]
    pub WaitingDrives: HashMap<String, super::DiskMetrics>,
}

/// ServerUpdateStatusV2 server update status (v2)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerUpdateStatusV2 {
    #[serde(rename = "dryRun")]
    pub DryRun: bool,
    #[serde(rename = "results", skip_serializing_if = "Vec::is_empty")]
    pub Results: Vec<ServerPeerUpdateStatus>,
}

/// ServerUpdateStatus - contains the response of service update API
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerUpdateStatus {
    #[serde(rename = "currentVersion")]
    pub CurrentVersion: String,
    #[serde(rename = "updatedVersion")]
    pub UpdatedVersion: String,
}

// ---------------------------------------------------------------------------------------------
// Bucket metadata import report
// ---------------------------------------------------------------------------------------------

/// MetaStatus status of metadata import
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MetaStatus {
    #[serde(rename = "isSet")]
    pub IsSet: bool,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub Err: String,
}

/// BucketStatus reflects status of bucket metadata import
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketStatus {
    #[serde(rename = "olock")]
    pub ObjectLock: MetaStatus,
    #[serde(rename = "versioning")]
    pub Versioning: MetaStatus,
    #[serde(rename = "policy")]
    pub Policy: MetaStatus,
    #[serde(rename = "tagging")]
    pub Tagging: MetaStatus,
    #[serde(rename = "sse")]
    pub SSEConfig: MetaStatus,
    #[serde(rename = "lifecycle")]
    pub Lifecycle: MetaStatus,
    #[serde(rename = "notification")]
    pub Notification: MetaStatus,
    #[serde(rename = "quota")]
    pub Quota: MetaStatus,
    #[serde(rename = "cors")]
    pub Cors: MetaStatus,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub Err: String,
}

/// BucketMetaImportErrs reports on bucket metadata import status.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketMetaImportErrs {
    #[serde(rename = "buckets", skip_serializing_if = "HashMap::is_empty")]
    pub Buckets: HashMap<String, BucketStatus>,
}

// Go nil map marshals as `null`; the Rust map cannot tell nil from empty (prefix usage is only filled on request).
fn ser_map_nil<S: serde::Serializer>(v: &HashMap<String, u64>, s: S) -> std::result::Result<S::Ok, S::Error> {
    if v.is_empty() { s.serialize_none() } else { serde::Serialize::serialize(v, s) }
}

fn de_map_nil<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<HashMap<String, u64>, D::Error> {
    Ok(<Option<HashMap<String, u64>> as serde::Deserialize>::deserialize(d)?.unwrap_or_default())
}
