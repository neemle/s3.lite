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
use crate::info::buckets::Buckets;
use crate::info::objects::Objects;
use crate::info::usage::Usage;
use crate::info::services::Services;
use crate::info::erasure_backend::ErasureBackend;
use crate::info::tls_info::TLSInfo;
use crate::info::server_info::ServerInfo;

/// SrvInfo contains s3.lite server and object storage information.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SrvInfo {
    #[serde(rename = "mode", skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(rename = "domain", skip_serializing_if = "Vec::is_empty")]
    pub domain: Vec<String>,
    #[serde(rename = "region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "sqsARN", skip_serializing_if = "Vec::is_empty")]
    pub sqsarn: Vec<String>,
    #[serde(rename = "deploymentID", skip_serializing_if = "String::is_empty")]
    pub deployment_id: String,
    #[serde(rename = "buckets")]
    pub buckets: Buckets,
    #[serde(rename = "objects")]
    pub objects: Objects,
    #[serde(rename = "usage")]
    pub usage: Usage,
    #[serde(rename = "services")]
    pub services: Services,
    #[serde(rename = "backend")]
    pub backend: ErasureBackend,
    #[serde(rename = "servers", skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<ServerInfo>,
    #[serde(rename = "tls")]
    pub tls: Option<TLSInfo>,
    #[serde(rename = "is_kubernetes")]
    pub is_kubernetes: Option<bool>,
    #[serde(rename = "is_docker")]
    pub is_docker: Option<bool>,
    #[serde(rename = "metrics", skip_serializing_if = "Option::is_none")]
    pub metrics: Option<super::super::RealtimeMetrics>,
}
