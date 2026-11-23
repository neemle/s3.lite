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
use crate::info::logger::Logger;
use crate::info::audit::Audit;
use crate::info::ldap::LDAP;

/// Services contains different services information.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Services {
    #[serde(rename = "kms")]
    pub kms: crate::kms::KMS, // deprecated july 2023
    #[serde(rename = "kmsStatus", skip_serializing_if = "Vec::is_empty")]
    pub kms_status: Vec<crate::kms::KMS>,
    #[serde(rename = "ldap")]
    pub ldap: LDAP,
    #[serde(rename = "logger", skip_serializing_if = "Vec::is_empty")]
    pub logger: Vec<Logger>,
    #[serde(rename = "audit", skip_serializing_if = "Vec::is_empty")]
    pub audit: Vec<Audit>,
    #[serde(rename = "notifications", skip_serializing_if = "Vec::is_empty")]
    pub notifications: Vec<HashMap<String, Vec<TargetIDStatus>>>,
}
