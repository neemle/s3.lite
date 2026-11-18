#![warn(unused_must_use)]
//! madmin-go v3 bucket-targets.go (remote replication targets, ARN) and bucket quota (quota-commands.go) types.
use s3lite_time::Timestamp;
use crate::prelude::*;
use super::users::{ser_go_time, str_newtype};
use super::{Credentials, LatencyStat};

/// serde adapter for Go `time.Duration` (int64 nanoseconds) held as std `Duration`.
pub(crate) mod admin_duration_ns {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(value: &Duration, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        (value.as_nanos() as i64).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Duration, D::Error> {
        let n = i64::deserialize(deserializer)?;
        Ok(Duration::from_nanos(if n < 0 { 0 } else { n as u64 }))
    }

    pub fn is_zero(value: &Duration) -> bool {
        value.is_zero()
    }
}

// ---------------------------------------------------------------------------------------------
// ServiceType / ARN
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// ServiceType represents service type
    ServiceType
);

/// ReplicationService specifies replication service
pub const REPLICATION_SERVICE: ServiceType = ServiceType::from_static("replication");

impl ServiceType {
    /// IsValid returns true if ARN type represents replication
    pub fn is_valid(&self) -> bool {
        *self == REPLICATION_SERVICE
    }
}

/// ARN is a struct to define arn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ARN {
    #[serde(rename = "Type")]
    pub type_: ServiceType,
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Region")]
    pub region: String,
    #[serde(rename = "Bucket")]
    pub bucket: String,
}

impl ARN {
    /// Empty returns true if arn is empty
    pub fn empty(&self) -> bool {
        self.id == ""
    }

    /// String returns string representation of the ARN
    pub fn string(&self) -> String {
        format!("arn:minio:{}:{}:{}:{}", self.type_, self.region, self.id, self.bucket)
    }
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}

/// ParseARN return ARN struct from string in arn format.
pub fn parse_arn(text: &str) -> Result<ARN> {
    // ARN must be in the format of arn:minio:<Type>:<REGION>:<ID>:<remote-bucket>
    if !text.starts_with("arn:minio:") {
        return Err(anyhow!("Invalid ARN {text}"));
    }

    let tokens: Vec<&str> = text.split(':').collect();
    if tokens.len() != 6 {
        return Err(anyhow!("Invalid ARN {text}"));
    }

    if tokens[4] == "" || tokens[5] == "" {
        return Err(anyhow!("Invalid ARN {text}"));
    }

    Ok(ARN {
        type_: ServiceType::from(tokens[2]),
        region: tokens[3].to_string(),
        id: tokens[4].to_string(),
        bucket: tokens[5].to_string(),
    })
}

// ---------------------------------------------------------------------------------------------
// BucketTarget(s)
// ---------------------------------------------------------------------------------------------

/// BucketTarget represents the target bucket and site association.
// TODO(port): Go has `Credentials *Credentials`; held by value here because most callers read
// `tgt.Credentials.AccessKey` directly (cmd/site_replication.rs wraps it in Some(..)).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketTarget {
    #[serde(rename = "sourcebucket")]
    pub source_bucket: String,
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "credentials")]
    pub credentials: Credentials,
    #[serde(rename = "targetbucket")]
    pub target_bucket: String,
    #[serde(rename = "secure")]
    pub secure: bool,
    #[serde(rename = "path", skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(rename = "api", skip_serializing_if = "String::is_empty")]
    pub api: String,
    #[serde(rename = "arn", skip_serializing_if = "String::is_empty")]
    pub arn: String,
    #[serde(rename = "type")]
    pub type_: ServiceType,
    #[serde(rename = "region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "bandwidthlimit", skip_serializing_if = "is_zero_i64")]
    pub bandwidth_limit: i64,
    #[serde(rename = "replicationSync")]
    pub replication_sync: bool,
    #[serde(rename = "storageclass", skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
    #[serde(rename = "healthCheckDuration", with = "admin_duration_ns", skip_serializing_if = "admin_duration_ns::is_zero")]
    pub health_check_duration: Duration,
    #[serde(rename = "disableProxy")]
    pub disable_proxy: bool,
    #[serde(rename = "resetBeforeDate", serialize_with = "ser_go_time")]
    pub reset_before_date: Timestamp,
    #[serde(rename = "resetID", skip_serializing_if = "String::is_empty")]
    pub reset_id: String,
    #[serde(rename = "totalDowntime", with = "admin_duration_ns")]
    pub total_downtime: Duration,
    #[serde(rename = "lastOnline")]
    pub last_online: Timestamp,
    #[serde(rename = "isOnline")]
    pub online: bool,
    #[serde(rename = "latency")]
    pub latency: LatencyStat,
    #[serde(rename = "deploymentID", skip_serializing_if = "String::is_empty")]
    pub deployment_id: String,
    #[serde(rename = "edge")]
    pub edge: bool, // target is recipient of edge traffic
    #[serde(rename = "edgeSyncBeforeExpiry")]
    pub edge_sync_before_expiry: bool, // must be synced to this target before ILM expiry
    #[serde(rename = "offlineCount")]
    pub offline_count: i64,
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

impl BucketTarget {
    /// Clone returns shallow clone of BucketTarget without secret key in credentials
    pub fn duplicate(&self) -> BucketTarget {
        self.clone()
    }

    /// URL returns target url
    pub fn url(&self) -> s3lite_urlkit::URL {
        let mut scheme = "http";
        if self.secure {
            scheme = "https";
        }
        s3lite_urlkit::URL {
            scheme: scheme.to_string(),
            host: self.endpoint.clone(),
            ..Default::default()
        }
    }

    /// String returns "<endpoint> <target bucket>"
    pub fn string(&self) -> String {
        format!("{} {}", self.endpoint, self.target_bucket)
    }

    /// Empty returns true if struct is empty.
    pub fn empty(&self) -> bool {
        self.string() == "" || self.credentials == Credentials::default()
    }
}

impl std::fmt::Display for BucketTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&BucketTarget::string(self))
    }
}

/// BucketTargets represents a slice of bucket targets by type and endpoint
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketTargets {
    // madmin-go: `json:"targets"` (the port used "Targets", which dropped every remote target stored by Go)
    #[serde(rename = "targets", alias = "Targets", deserialize_with = "targets_from_json")]
    pub targets: Vec<BucketTarget>,
}

fn targets_from_json<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<BucketTarget>, D::Error> {
    use serde::Deserialize;
    Ok(Option::<Vec<BucketTarget>>::deserialize(deserializer)?.unwrap_or_default())
}

impl BucketTargets {
    /// Empty returns true if struct is empty.
    pub fn empty(&self) -> bool {
        if self.targets.is_empty() || (self.targets.len() == 1 && self.targets[0].empty()) {
            return true;
        }
        for text in self.targets.iter() {
            if !text.empty() {
                return false;
            }
        }
        true
    }
}

// ---------------------------------------------------------------------------------------------
// Target update ops (the remote target edit)
// ---------------------------------------------------------------------------------------------

/// TargetUpdateType - type of update being performed on a remote target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetUpdateType(pub &'static str);

/// ConfigurationUpdateType (placeholder for "no specific op")
pub const CONFIGURATION_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("");
pub const CREDENTIALS_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("creds");
pub const SYNC_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("sync");
pub const PROXY_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("proxy");
pub const BANDWIDTH_LIMIT_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("bandwidth");
pub const HEALTH_CHECK_DURATION_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("healthcheck");
pub const PATH_UPDATE_TYPE: TargetUpdateType = TargetUpdateType("path");

impl TargetUpdateType {
    pub fn string(&self) -> String {
        self.0.to_string()
    }
}

impl std::fmt::Display for TargetUpdateType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// GetTargetUpdateOps returns the update operations requested in the query values.
pub fn get_target_update_ops(values: &s3lite_urlkit::Values) -> Vec<TargetUpdateType> {
    let mut ops: Vec<TargetUpdateType> = Vec::new();
    for op in [
        CREDENTIALS_UPDATE_TYPE,
        SYNC_UPDATE_TYPE,
        PROXY_UPDATE_TYPE,
        BANDWIDTH_LIMIT_UPDATE_TYPE,
        HEALTH_CHECK_DURATION_UPDATE_TYPE,
        PATH_UPDATE_TYPE,
    ] {
        if values.get_value(op.0) == "true" {
            ops.push(op);
        }
    }
    ops
}

// ---------------------------------------------------------------------------------------------
// Bucket quota
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// QuotaType represents bucket quota type
    QuotaType
);

/// HardQuota specifies a hard quota of usage for bucket
pub const HARD_QUOTA: QuotaType = QuotaType::from_static("hard");

impl QuotaType {
    /// IsValid returns true if quota type is one of Hard
    pub fn is_valid(&self) -> bool {
        *self == HARD_QUOTA
    }
}

/// BucketQuota holds bucket quota restrictions
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketQuota {
    #[serde(rename = "quota")]
    pub quota: u64, // Deprecated Sep 2022
    #[serde(rename = "size")]
    pub size: u64, // Indicates maximum size allowed per bucket
    #[serde(rename = "rate")]
    pub rate: u64, // Indicates bandwidth rate allowed per bucket
    #[serde(rename = "requests")]
    pub requests: u64, // Indicates number of requests allowed per bucket
    #[serde(rename = "quotatype", skip_serializing_if = "QuotaType::is_empty")]
    pub type_: QuotaType,
}

impl BucketQuota {
    /// IsValid returns false if quota is invalid
    /// empty quota when Quota == 0 is always true.
    pub fn is_valid(&self) -> bool {
        if self.quota > 0 {
            return self.type_.is_valid();
        }
        // Empty configs are valid.
        true
    }
}
