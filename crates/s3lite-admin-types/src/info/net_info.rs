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
use crate::info::node_common::NodeCommon;
use crate::info::net_settings::NetSettings;

/// NetInfo contains information about a network inerface
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetInfo {
    #[serde(flatten)]
    pub node_common: NodeCommon,
    #[serde(rename = "interface", skip_serializing_if = "String::is_empty")]
    pub interface: String,
    #[serde(rename = "driver", skip_serializing_if = "String::is_empty")]
    pub driver: String,
    #[serde(rename = "firmware_version", skip_serializing_if = "String::is_empty")]
    pub firmware_version: String,
    #[serde(rename = "settings", skip_serializing_if = "Option::is_none")]
    pub settings: Option<NetSettings>,
}
