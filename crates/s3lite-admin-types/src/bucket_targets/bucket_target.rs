use crate::bucket_targets::admin_duration_ns;
use crate::ServiceType;
use super::bucket_targets_functions::is_zero_i64;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::ser_rfc3339_time;
use crate::{Credentials, LatencyStat};

#[cfg(test)]
#[path = "bucket_target_regression_tests.rs"]
mod regression_tests;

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
    #[serde(rename = "resetBeforeDate", serialize_with = "ser_rfc3339_time")]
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

impl BucketTarget {
    /// Returns a copy for target listings with the secret key and session token removed.
    pub fn duplicate(&self) -> BucketTarget {
        let mut target = self.clone();
        target.credentials.secret_key.clear();
        target.credentials.session_token.clear();
        target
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
        self.credentials == Credentials::default()
    }
}

impl std::fmt::Display for BucketTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&BucketTarget::string(self))
    }
}
