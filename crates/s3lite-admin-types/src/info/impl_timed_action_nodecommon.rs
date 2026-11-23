use serde::Deserialize;
use serde::Serialize;
use s3lite_time::Timestamp;

use crate::info::impl_timed_action::NodeInfo;
/// NodeCommon - Common fields across most node-specific health structs
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeCommon {
    #[serde(rename = "addr")]
    pub addr: String,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

impl NodeInfo for NodeCommon {
    fn get_addr(&self) -> String {
        self.addr.clone()
    }
    fn set_addr(&mut self, address: &str) {
        self.addr = address.to_string();
    }
    fn set_error(&mut self, err: &str) {
        self.error = err.to_string();
    }
}

/// SysErrors - contains a system error
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SysErrors {
    #[serde(flatten)]
    pub node_common: NodeCommon,
    #[serde(rename = "errors", skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}
impl_node_info!(SysErrors);

/// SysService - name and state of a system service
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SysService {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "status")]
    pub status: String,
}

/// SysServices - info about services that affect s3.lite
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SysServices {
    #[serde(flatten)]
    pub node_common: NodeCommon,
    #[serde(rename = "services", skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<SysService>,
}
impl_node_info!(SysServices);

/// TimeInfo contains current time with timezone, and
/// the roundtrip duration when fetching it remotely
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeInfo {
    #[serde(rename = "current_time")]
    pub current_time: Timestamp,
    #[serde(rename = "roundtrip_duration")]
    pub roundtrip_duration: i32,
    #[serde(rename = "time_zone")]
    pub time_zone: String,
}
