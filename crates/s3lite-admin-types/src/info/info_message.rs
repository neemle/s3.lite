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
use crate::info::versions::Versions;
use crate::info::delete_markers::DeleteMarkers;
use crate::info::usage::Usage;
use crate::info::services::Services;
use crate::info::erasure_backend::ErasureBackend;
use crate::info::erasure_set_info::ErasureSetInfo;
use crate::info::server_properties::ServerProperties;

/// InfoMessage container to hold server admin related information.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoMessage {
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
    #[serde(rename = "versions")]
    pub versions: Versions,
    #[serde(rename = "deletemarkers")]
    pub delete_markers: DeleteMarkers,
    #[serde(rename = "usage")]
    pub usage: Usage,
    #[serde(rename = "services")]
    pub services: Services,
    #[serde(rename = "backend")]
    pub backend: ErasureBackend,
    #[serde(rename = "servers", skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<ServerProperties>,
    #[serde(rename = "pools", skip_serializing_if = "HashMap::is_empty")]
    pub pools: HashMap<i64, HashMap<i64, ErasureSetInfo>>,
}
