#![warn(unused_must_use)]
//! madmin-go v3 account info, server update status and bucket metadata import report types (part B).
use s3lite_time::Timestamp;
use crate::prelude::*;

// ---------------------------------------------------------------------------------------------
// Account info
// ---------------------------------------------------------------------------------------------

/// AccountAccess contains information about
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountAccess {
    #[serde(rename = "read")]
    pub read: bool,
    #[serde(rename = "write")]
    pub write: bool,
}

/// BucketDetails provides information about features currently turned-on per bucket.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketDetails {
    #[serde(rename = "versioning")]
    pub versioning: bool,
    #[serde(rename = "versioningSuspended")]
    pub versioning_suspended: bool,
    #[serde(rename = "locking")]
    pub locking: bool,
    #[serde(rename = "replication")]
    pub replication: bool,
    #[serde(rename = "tags")]
    pub tagging: Option<Arc<crate::s3_client::pkg::tags::Tags>>,
    #[serde(rename = "quota")]
    pub quota: Option<Arc<super::BucketQuota>>,
}

/// BucketAccessInfo represents bucket usage of a bucket, and its relevant
/// access type for an account
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketAccessInfo {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "size")]
    pub size: u64,
    #[serde(rename = "objects")]
    pub objects: u64,
    #[serde(rename = "objectHistogram")]
    pub object_sizes_histogram: HashMap<String, u64>,
    #[serde(rename = "objectsVersionsHistogram")]
    pub object_versions_histogram: HashMap<String, u64>,
    #[serde(rename = "details")]
    pub details: Option<BucketDetails>,
    #[serde(rename = "prefixUsage", serialize_with = "ser_map_nil", deserialize_with = "de_map_nil")]
    pub prefix_usage: HashMap<String, u64>,
    #[serde(rename = "created")]
    pub created: Timestamp,
    #[serde(rename = "access")]
    pub access: AccountAccess,
}

/// AccountInfo represents the account usage info of an
/// account across buckets.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountInfo {
    #[serde(rename = "AccountName")]
    pub account_name: String,
    #[serde(rename = "Server")]
    pub server: super::BackendInfo,
    #[serde(rename = "Policy", with = "super::users::admin_rawjson")]
    pub policy: Vec<u8>, // Use iam/policy.Parse to parse the result, to be done by the caller.
    #[serde(rename = "Buckets")]
    pub buckets: Vec<BucketAccessInfo>,
}

// ---------------------------------------------------------------------------------------------
// Server update status
// ---------------------------------------------------------------------------------------------

/// ServerPeerUpdateStatus server update peer binary update result
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerPeerUpdateStatus {
    #[serde(rename = "host")]
    pub host: String,
    #[serde(rename = "err", skip_serializing_if = "String::is_empty")]
    pub err: String,
    #[serde(rename = "currentVersion")]
    pub current_version: String,
    #[serde(rename = "updatedVersion")]
    pub updated_version: String,
    #[serde(rename = "waitingDrives", skip_serializing_if = "HashMap::is_empty")]
    pub waiting_drives: HashMap<String, super::DiskMetrics>,
}

/// ServerUpdateStatusV2 server update status (v2)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerUpdateStatusV2 {
    #[serde(rename = "dryRun")]
    pub dry_run: bool,
    #[serde(rename = "results", skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<ServerPeerUpdateStatus>,
}

/// ServerUpdateStatus - contains the response of service update API
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerUpdateStatus {
    #[serde(rename = "currentVersion")]
    pub current_version: String,
    #[serde(rename = "updatedVersion")]
    pub updated_version: String,
}

// ---------------------------------------------------------------------------------------------
// Bucket metadata import report
// ---------------------------------------------------------------------------------------------

/// MetaStatus status of metadata import
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MetaStatus {
    #[serde(rename = "isSet")]
    pub is_set: bool,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub err: String,
}

/// BucketStatus reflects status of bucket metadata import
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketStatus {
    #[serde(rename = "olock")]
    pub object_lock: MetaStatus,
    #[serde(rename = "versioning")]
    pub versioning: MetaStatus,
    #[serde(rename = "policy")]
    pub policy: MetaStatus,
    #[serde(rename = "tagging")]
    pub tagging: MetaStatus,
    #[serde(rename = "sse")]
    pub sse_config: MetaStatus,
    #[serde(rename = "lifecycle")]
    pub lifecycle: MetaStatus,
    #[serde(rename = "notification")]
    pub notification: MetaStatus,
    #[serde(rename = "quota")]
    pub quota: MetaStatus,
    #[serde(rename = "cors")]
    pub cors: MetaStatus,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub err: String,
}

/// BucketMetaImportErrs reports on bucket metadata import status.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketMetaImportErrs {
    #[serde(rename = "buckets", skip_serializing_if = "HashMap::is_empty")]
    pub buckets: HashMap<String, BucketStatus>,
}

// Go nil map marshals as `null`; the Rust map cannot tell nil from empty (prefix usage is only filled on request).
fn ser_map_nil<S: serde::Serializer>(value: &HashMap<String, u64>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.is_empty() { serializer.serialize_none() } else { serde::Serialize::serialize(value, serializer) }
}

fn de_map_nil<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<HashMap<String, u64>, D::Error> {
    Ok(<Option<HashMap<String, u64>> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}
