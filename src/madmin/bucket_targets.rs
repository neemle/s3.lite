#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! madmin-go v3 bucket-targets.go (remote replication targets, ARN) and bucket quota (quota-commands.go) types.
use crate::prelude::*;
use chrono::{DateTime, Utc};
use super::users::{is_epoch, ser_go_time, str_newtype};
use super::{Credentials, LatencyStat};

/// serde adapter for Go `time.Duration` (int64 nanoseconds) held as std `Duration`.
pub mod madmin_duration_ns {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(v: &Duration, s: S) -> std::result::Result<S::Ok, S::Error> {
        (v.as_nanos() as i64).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Duration, D::Error> {
        let n = i64::deserialize(d)?;
        Ok(Duration::from_nanos(if n < 0 { 0 } else { n as u64 }))
    }

    pub fn is_zero(v: &Duration) -> bool {
        v.is_zero()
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
pub const ReplicationService: ServiceType = ServiceType::from_static("replication");

impl ServiceType {
    /// IsValid returns true if ARN type represents replication
    pub fn IsValid(&self) -> bool {
        *self == ReplicationService
    }
}

/// ARN is a struct to define arn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ARN {
    pub Type: ServiceType,
    pub ID: String,
    pub Region: String,
    pub Bucket: String,
}

impl ARN {
    /// Empty returns true if arn is empty
    pub fn Empty(&self) -> bool {
        self.ID == ""
    }

    /// String returns string representation of the ARN
    pub fn String(&self) -> String {
        format!("arn:minio:{}:{}:{}:{}", self.Type, self.Region, self.ID, self.Bucket)
    }
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.String())
    }
}

/// ParseARN return ARN struct from string in arn format.
pub fn ParseARN(s: &str) -> Result<ARN> {
    // ARN must be in the format of arn:minio:<Type>:<REGION>:<ID>:<remote-bucket>
    if !s.starts_with("arn:minio:") {
        return Err(anyhow!("Invalid ARN {}", s));
    }

    let tokens: Vec<&str> = s.split(':').collect();
    if tokens.len() != 6 {
        return Err(anyhow!("Invalid ARN {}", s));
    }

    if tokens[4] == "" || tokens[5] == "" {
        return Err(anyhow!("Invalid ARN {}", s));
    }

    Ok(ARN {
        Type: ServiceType::from(tokens[2]),
        Region: tokens[3].to_string(),
        ID: tokens[4].to_string(),
        Bucket: tokens[5].to_string(),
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
    pub SourceBucket: String,
    #[serde(rename = "endpoint")]
    pub Endpoint: String,
    #[serde(rename = "credentials")]
    pub Credentials: Credentials,
    #[serde(rename = "targetbucket")]
    pub TargetBucket: String,
    #[serde(rename = "secure")]
    pub Secure: bool,
    #[serde(rename = "path", skip_serializing_if = "String::is_empty")]
    pub Path: String,
    #[serde(rename = "api", skip_serializing_if = "String::is_empty")]
    pub API: String,
    #[serde(rename = "arn", skip_serializing_if = "String::is_empty")]
    pub Arn: String,
    #[serde(rename = "type")]
    pub Type: ServiceType,
    #[serde(rename = "region", skip_serializing_if = "String::is_empty")]
    pub Region: String,
    #[serde(rename = "bandwidthlimit", skip_serializing_if = "is_zero_i64")]
    pub BandwidthLimit: i64,
    #[serde(rename = "replicationSync")]
    pub ReplicationSync: bool,
    #[serde(rename = "storageclass", skip_serializing_if = "String::is_empty")]
    pub StorageClass: String,
    #[serde(rename = "healthCheckDuration", with = "madmin_duration_ns", skip_serializing_if = "madmin_duration_ns::is_zero")]
    pub HealthCheckDuration: Duration,
    #[serde(rename = "disableProxy")]
    pub DisableProxy: bool,
    #[serde(rename = "resetBeforeDate", serialize_with = "ser_go_time")]
    pub ResetBeforeDate: crate::domain::kernel::gotime::Time,
    #[serde(rename = "resetID", skip_serializing_if = "String::is_empty")]
    pub ResetID: String,
    #[serde(rename = "totalDowntime", with = "madmin_duration_ns")]
    pub TotalDowntime: Duration,
    #[serde(rename = "lastOnline")]
    pub LastOnline: crate::domain::kernel::gotime::Time,
    #[serde(rename = "isOnline")]
    pub Online: bool,
    #[serde(rename = "latency")]
    pub Latency: LatencyStat,
    #[serde(rename = "deploymentID", skip_serializing_if = "String::is_empty")]
    pub DeploymentID: String,
    #[serde(rename = "edge")]
    pub Edge: bool, // target is recipient of edge traffic
    #[serde(rename = "edgeSyncBeforeExpiry")]
    pub EdgeSyncBeforeExpiry: bool, // must be synced to this target before ILM expiry
    #[serde(rename = "offlineCount")]
    pub OfflineCount: i64,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

impl BucketTarget {
    /// Clone returns shallow clone of BucketTarget without secret key in credentials
    pub fn Clone(&self) -> BucketTarget {
        BucketTarget {
            SourceBucket: self.SourceBucket.clone(),
            Endpoint: self.Endpoint.clone(),
            TargetBucket: self.TargetBucket.clone(),
            Credentials: Credentials {
                AccessKey: self.Credentials.AccessKey.clone(),
                SecretKey: self.Credentials.SecretKey.clone(),
                SessionToken: self.Credentials.SessionToken.clone(),
                Expiration: self.Credentials.Expiration,
            },
            Secure: self.Secure,
            Path: self.Path.clone(),
            API: self.API.clone(),
            Arn: self.Arn.clone(),
            Type: self.Type.clone(),
            Region: self.Region.clone(),
            BandwidthLimit: self.BandwidthLimit,
            ReplicationSync: self.ReplicationSync,
            StorageClass: self.StorageClass.clone(), // target storage class
            HealthCheckDuration: self.HealthCheckDuration,
            DisableProxy: self.DisableProxy,
            ResetBeforeDate: self.ResetBeforeDate,
            ResetID: self.ResetID.clone(),
            TotalDowntime: self.TotalDowntime,
            LastOnline: self.LastOnline,
            Online: self.Online,
            Latency: self.Latency.clone(),
            DeploymentID: self.DeploymentID.clone(),
            Edge: self.Edge,
            EdgeSyncBeforeExpiry: self.EdgeSyncBeforeExpiry,
            OfflineCount: self.OfflineCount,
        }
    }

    /// URL returns target url
    pub fn URL(&self) -> crate::vendor::net_url::URL {
        let mut scheme = "http";
        if self.Secure {
            scheme = "https";
        }
        crate::vendor::net_url::URL {
            Scheme: scheme.to_string(),
            Host: self.Endpoint.clone(),
            ..Default::default()
        }
    }

    /// String returns "<endpoint> <target bucket>"
    pub fn String(&self) -> String {
        format!("{} {}", self.Endpoint, self.TargetBucket)
    }

    /// Empty returns true if struct is empty.
    pub fn Empty(&self) -> bool {
        self.String() == "" || self.Credentials == Credentials::default()
    }
}

impl std::fmt::Display for BucketTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&BucketTarget::String(self))
    }
}

/// BucketTargets represents a slice of bucket targets by type and endpoint
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketTargets {
    // madmin-go: `json:"targets"` (the port used "Targets", which dropped every remote target stored by Go)
    #[serde(rename = "targets", alias = "Targets", deserialize_with = "targets_from_json")]
    pub Targets: Vec<BucketTarget>,
}

fn targets_from_json<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<BucketTarget>, D::Error> {
    use serde::Deserialize;
    Ok(Option::<Vec<BucketTarget>>::deserialize(d)?.unwrap_or_default())
}

impl BucketTargets {
    /// Empty returns true if struct is empty.
    pub fn Empty(&self) -> bool {
        if self.Targets.is_empty() || (self.Targets.len() == 1 && self.Targets[0].Empty()) {
            return true;
        }
        for t in self.Targets.iter() {
            if !t.Empty() {
                return false;
            }
        }
        true
    }
}

// ---------------------------------------------------------------------------------------------
// Target update ops (`mc admin bucket remote edit`)
// ---------------------------------------------------------------------------------------------

/// TargetUpdateType - type of update being performed on a remote target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetUpdateType(pub &'static str);

/// ConfigurationUpdateType (placeholder for "no specific op")
pub const ConfigurationUpdateType: TargetUpdateType = TargetUpdateType("");
pub const CredentialsUpdateType: TargetUpdateType = TargetUpdateType("creds");
pub const SyncUpdateType: TargetUpdateType = TargetUpdateType("sync");
pub const ProxyUpdateType: TargetUpdateType = TargetUpdateType("proxy");
pub const BandwidthLimitUpdateType: TargetUpdateType = TargetUpdateType("bandwidth");
pub const HealthCheckDurationUpdateType: TargetUpdateType = TargetUpdateType("healthcheck");
pub const PathUpdateType: TargetUpdateType = TargetUpdateType("path");

impl TargetUpdateType {
    pub fn String(&self) -> String {
        self.0.to_string()
    }
}

impl std::fmt::Display for TargetUpdateType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// GetTargetUpdateOps returns the update operations requested in the query values.
pub fn GetTargetUpdateOps(values: &crate::vendor::net_url::Values) -> Vec<TargetUpdateType> {
    let mut ops: Vec<TargetUpdateType> = Vec::new();
    for op in [
        CredentialsUpdateType,
        SyncUpdateType,
        ProxyUpdateType,
        BandwidthLimitUpdateType,
        HealthCheckDurationUpdateType,
        PathUpdateType,
    ] {
        if values.Get(op.0) == "true" {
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
pub const HardQuota: QuotaType = QuotaType::from_static("hard");

impl QuotaType {
    /// IsValid returns true if quota type is one of Hard
    pub fn IsValid(&self) -> bool {
        *self == HardQuota
    }
}

/// BucketQuota holds bucket quota restrictions
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketQuota {
    #[serde(rename = "quota")]
    pub Quota: u64, // Deprecated Sep 2022
    #[serde(rename = "size")]
    pub Size: u64, // Indicates maximum size allowed per bucket
    #[serde(rename = "rate")]
    pub Rate: u64, // Indicates bandwidth rate allowed per bucket
    #[serde(rename = "requests")]
    pub Requests: u64, // Indicates number of requests allowed per bucket
    #[serde(rename = "quotatype", skip_serializing_if = "QuotaType::is_empty")]
    pub Type: QuotaType,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

impl BucketQuota {
    /// IsValid returns false if quota is invalid
    /// empty quota when Quota == 0 is always true.
    pub fn IsValid(&self) -> bool {
        if self.Quota > 0 {
            return self.Type.IsValid();
        }
        // Empty configs are valid.
        true
    }
}
