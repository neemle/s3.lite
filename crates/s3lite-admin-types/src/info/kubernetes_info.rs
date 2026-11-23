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

/// KubernetesInfo - Information about the kubernetes platform
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KubernetesInfo {
    #[serde(rename = "major", skip_serializing_if = "String::is_empty")]
    pub major: String,
    #[serde(rename = "minor", skip_serializing_if = "String::is_empty")]
    pub minor: String,
    #[serde(rename = "gitVersion", skip_serializing_if = "String::is_empty")]
    pub git_version: String,
    #[serde(rename = "gitCommit", skip_serializing_if = "String::is_empty")]
    pub git_commit: String,
    #[serde(rename = "buildDate")]
    pub build_date: Timestamp,
    #[serde(rename = "platform", skip_serializing_if = "String::is_empty")]
    pub platform: String,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}
