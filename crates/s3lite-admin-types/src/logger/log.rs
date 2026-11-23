use crate::logger::{LogKind, LogMask};
use s3lite_time::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;



/// ObjectVersion object version key/versionId
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectVersion {
    #[serde(rename = "objectName")]
    pub object_name: String,
    #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
    pub version_id: String,
}

/// Args - defines the arguments for the API.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Args {
    #[serde(rename = "bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "object", skip_serializing_if = "String::is_empty")]
    pub object: String,
    #[serde(rename = "versionId", skip_serializing_if = "String::is_empty")]
    pub version_id: String,
    #[serde(rename = "objects", skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<ObjectVersion>,
}

/// Trace - defines the trace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trace {
    #[serde(rename = "message", skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(rename = "source", skip_serializing_if = "Vec::is_empty")]
    pub source: Vec<String>,
    #[serde(rename = "variables", skip_serializing_if = "HashMap::is_empty")]
    pub variables: HashMap<String, serde_json::Value>,
}

/// API - defines the api type and its args.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct API {
    #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "args", skip_serializing_if = "Option::is_none")]
    pub args: Option<Args>,
}

/// Entry - defines fields and values of each log entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    #[serde(rename = "site", skip_serializing_if = "String::is_empty")]
    pub site: String,
    #[serde(rename = "deploymentid", skip_serializing_if = "String::is_empty")]
    pub deployment_id: String,
    #[serde(rename = "level")]
    pub level: String,
    #[serde(rename = "errKind", skip_serializing_if = "String::is_empty")]
    pub log_kind: String,
    #[serde(rename = "time")]
    pub time: Timestamp,
    #[serde(rename = "api", skip_serializing_if = "Option::is_none")]
    pub api: Option<API>,
    #[serde(rename = "remotehost", skip_serializing_if = "String::is_empty")]
    pub remote_host: String,
    #[serde(rename = "host", skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(rename = "requestHost", skip_serializing_if = "String::is_empty")]
    pub request_host: String,
    #[serde(rename = "requestNode", skip_serializing_if = "String::is_empty")]
    pub request_node: String,
    #[serde(rename = "requestID", skip_serializing_if = "String::is_empty")]
    pub request_id: String,
    #[serde(rename = "userAgent", skip_serializing_if = "String::is_empty")]
    pub user_agent: String,
    #[serde(rename = "message", skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub trace: Option<Trace>,
}

impl Default for Entry {
    fn default() -> Self {
        Entry {
            site: String::new(),
            request_host: String::new(),
            request_node: String::new(),
            deployment_id: String::new(),
            level: String::new(),
            log_kind: String::new(),
            time: Timestamp::default(),
            api: None,
            remote_host: String::new(),
            host: String::new(),
            request_id: String::new(),
            user_agent: String::new(),
            message: String::new(),
            trace: None,
        }
    }
}

/// Info holds console log messages
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    #[serde(flatten)]
    pub entry: Entry,
    #[serde(rename = "ConsoleMsg")]
    pub console_msg: String,
    // no omitempty: `"node":""` is written for a single node deployment
    #[serde(rename = "node")]
    pub node_name: String,
}

impl Info {
    /// Mask returns the mask based on the error level.
    pub fn mask(&self) -> u64 {
        LogKind(self.entry.level.clone()).log_mask().mask()
    }

    /// SendLog returns true if log pertains to node specified in args.
    pub fn send_log(&self, node: &str, log_kind: LogMask) -> bool {
        if log_kind.includes(LogKind(self.entry.level.clone()).log_mask()) {
            return node.is_empty() || (self.node_name.eq_ignore_ascii_case(node) && !self.entry.time.is_zero());
        }
        false
    }
}

impl crate::internal::pubsub::Maskable for Info {
    fn mask(&self) -> u64 {
        Info::mask(self)
    }
}
